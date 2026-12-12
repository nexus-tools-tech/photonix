use std::collections::{HashMap, VecDeque};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::Arc;
use std::thread::{self, JoinHandle};

use parking_lot::{Condvar, Mutex};

use crate::error::{PdfError, Result};
use crate::loader::PdfDocument;
use crate::text::extract_page_text;
use std::sync::OnceLock;
use swash::scale::{Render, ScaleContext, Source, StrikeWith};
use swash::zeno::Format;
use swash::FontRef;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RasterRequest {
    /// 1-based page number.
    pub page: u32,
    /// Device pixels per PDF point. 1.0 = 72 dpi, 2.0 = 144 dpi.
    pub scale: f32,
    /// Caller tag echoed back to identify request generations / zoom tokens.
    pub tag: u64,
}

#[derive(Clone)]
pub struct RasterResult {
    pub page: u32,
    pub width: u32,
    pub height: u32,
    /// RGBA8 bytes, row-major (len == width * height * 4).
    pub rgba: Vec<u8>,
    pub tag: u64,
    pub error: Option<String>,
}

impl std::fmt::Debug for RasterResult {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RasterResult")
            .field("page", &self.page)
            .field("width", &self.width)
            .field("height", &self.height)
            .field("rgba_len", &self.rgba.len())
            .field("tag", &self.tag)
            .field("error", &self.error)
            .finish()
    }
}

/// LRU raster cache bounded to a maximum number of rendered pages.
pub struct LruRasterCache {
    entries: HashMap<(u32, u32), RasterResult>,
    order: VecDeque<(u32, u32)>,
    capacity: usize,
}

impl LruRasterCache {
    pub fn new(capacity: usize) -> Self {
        Self {
            entries: HashMap::new(),
            order: VecDeque::new(),
            capacity: capacity.max(8),
        }
    }

    pub fn get(&mut self, key: &(u32, u32)) -> Option<RasterResult> {
        if let Some(res) = self.entries.get(key) {
            if let Some(idx) = self.order.iter().position(|k| k == key) {
                self.order.remove(idx);
                self.order.push_back(*key);
            }
            Some(res.clone())
        } else {
            None
        }
    }

    pub fn insert(&mut self, key: (u32, u32), result: RasterResult) {
        if self.entries.contains_key(&key) {
            if let Some(idx) = self.order.iter().position(|k| k == &key) {
                self.order.remove(idx);
            }
        } else {
            while self.entries.len() >= self.capacity {
                if let Some(oldest) = self.order.pop_front() {
                    self.entries.remove(&oldest);
                } else {
                    break;
                }
            }
        }
        self.order.push_back(key);
        self.entries.insert(key, result);
    }

    pub fn clear(&mut self) {
        self.entries.clear();
        self.order.clear();
    }
}

struct WorkItem {
    req: RasterRequest,
    reply: Option<Box<dyn FnOnce(RasterResult) + Send + 'static>>,
}

struct PoolQueue {
    queue: VecDeque<WorkItem>,
    shutdown: bool,
}

/// A background worker pool for rendering PDF pages off the UI thread.
pub struct RasterPool {
    doc: Arc<PdfDocument>,
    cache: Arc<Mutex<LruRasterCache>>,
    queue_state: Arc<(Mutex<PoolQueue>, Condvar)>,
    _workers: Vec<JoinHandle<()>>,
}

impl RasterPool {
    pub fn new(doc: Arc<PdfDocument>) -> Self {
        let num_workers = std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(2)
            .clamp(2, 4);

        let cache = Arc::new(Mutex::new(LruRasterCache::new(48)));
        let queue_state = Arc::new((
            Mutex::new(PoolQueue {
                queue: VecDeque::new(),
                shutdown: false,
            }),
            Condvar::new(),
        ));

        let mut workers = Vec::with_capacity(num_workers);
        for i in 0..num_workers {
            let doc_clone = doc.clone();
            let cache_clone = cache.clone();
            let queue_clone = queue_state.clone();
            if let Ok(worker) = thread::Builder::new()
                .name(format!("pdf-raster-worker-{i}"))
                .spawn(move || {
                    worker_loop(doc_clone, cache_clone, queue_clone);
                })
            {
                workers.push(worker);
            }
        }

        Self {
            doc,
            cache,
            queue_state,
            _workers: workers,
        }
    }

    pub fn doc(&self) -> &Arc<PdfDocument> {
        &self.doc
    }

    /// Request a page to be rasterized with high interactive priority.
    /// Fast path: if already in cache, invokes callback immediately (0 ms).
    pub fn request(
        &self,
        req: RasterRequest,
        callback: impl FnOnce(RasterResult) + Send + 'static,
    ) {
        let key = (req.page, (req.scale * 100.0).round() as u32);
        {
            let mut cache = self.cache.lock();
            if let Some(mut cached) = cache.get(&key) {
                cached.tag = req.tag;
                drop(cache);
                callback(cached);
                return;
            }
        }

        let (lock, cvar) = &*self.queue_state;
        let mut state = lock.lock();
        // Remove duplicate prefetch if pending for the same page/scale
        state.queue.retain(|item| {
            !(item.req.page == req.page && (item.req.scale * 100.0).round() as u32 == key.1)
        });
        // Interactive requests are queued at the front
        state.queue.push_front(WorkItem {
            req,
                        reply: Some(Box::new(callback)),
        });
        cvar.notify_one();
    }

    /// Speculatively prefetch a page in the background at low priority.
    /// If the page is already cached or queued, does nothing.
    pub fn prefetch(&self, page: u32, scale: f32) {
        if page == 0 || page > self.doc.page_count() {
            return;
        }

        let key = (page, (scale * 100.0).round() as u32);
        {
            let cache = self.cache.lock();
            if cache.entries.contains_key(&key) {
                return;
            }
        }

        let (lock, cvar) = &*self.queue_state;
        let mut state = lock.lock();
        if state.shutdown {
            return;
        }
        if state
            .queue
            .iter()
            .any(|item| item.req.page == page && (item.req.scale * 100.0).round() as u32 == key.1)
        {
            return;
        }

        // Prefetch requests go to the back of the queue
        state.queue.push_back(WorkItem {
            req: RasterRequest {
                page,
                scale,
                tag: 0,
            },
                        reply: None,
        });
        cvar.notify_one();
    }

    /// Clear cached page rasters (e.g. on memory pressure).
    pub fn clear_cache(&self) {
        self.cache.lock().clear();
    }
}

impl Drop for RasterPool {
    fn drop(&mut self) {
        let (lock, cvar) = &*self.queue_state;
        {
            let mut state = lock.lock();
            state.shutdown = true;
            state.queue.clear();
        }
        cvar.notify_all();
    }
}

fn worker_loop(
    doc: Arc<PdfDocument>,
    cache: Arc<Mutex<LruRasterCache>>,
    queue_state: Arc<(Mutex<PoolQueue>, Condvar)>,
) {
    let (lock, cvar) = &*queue_state;
    let mut render_cache = hayro::RenderCache::new();

    loop {
        let item = {
            let mut state = lock.lock();
            loop {
                if state.shutdown {
                    return;
                }
                if let Some(item) = state.queue.pop_front() {
                    break item;
                }
                cvar.wait(&mut state);
            }
        };

        let key = (item.req.page, (item.req.scale * 100.0).round() as u32);

        // Check if already in cache
        {
            let mut c = cache.lock();
            if let Some(mut cached) = c.get(&key) {
                if let Some(reply) = item.reply {
                    cached.tag = item.req.tag;
                    drop(c);
                    reply(cached);
                }
                continue;
            }
        }

        // Render with persistent per-worker cache
        let result = render_page_safe_cached(&doc, item.req, Some(&render_cache));

        if result.error.is_some() {
            render_cache = hayro::RenderCache::new();
        }

        if result.error.is_none() && result.width > 0 && result.height > 0 {
            let mut c = cache.lock();
            c.insert(key, result.clone());
        }

        if let Some(reply) = item.reply {
            reply(result);
        }
    }
}

/// Safely render page with `catch_unwind` protection against panics.
pub fn render_page_safe(doc: &PdfDocument, req: RasterRequest) -> RasterResult {
    render_page_safe_cached(doc, req, None)
}

/// Safely render page with optional RenderCache reuse across renders.
pub fn render_page_safe_cached<'a>(
    doc: &'a PdfDocument,
    req: RasterRequest,
    cache: Option<&hayro::RenderCache<'a>>,
) -> RasterResult {
    let result = catch_unwind(AssertUnwindSafe(|| render_page_core(doc, req, cache)));
    match result {
        Ok(Ok(res)) => res,
        Ok(Err(err)) => RasterResult {
            page: req.page,
            width: 0,
            height: 0,
            rgba: Vec::new(),
            tag: req.tag,
            error: Some(err.to_string()),
        },
        Err(panic) => {
            let msg = panic
                .downcast_ref::<&str>()
                .map(|s| s.to_string())
                .or_else(|| panic.downcast_ref::<String>().cloned())
                .unwrap_or_else(|| "Unknown rasterizer panic".into());
            RasterResult {
                page: req.page,
                width: 0,
                height: 0,
                rgba: Vec::new(),
                tag: req.tag,
                error: Some(format!("Rasterizer crashed: {msg}")),
            }
        }
    }
}

fn render_page_core<'a>(
    doc: &'a PdfDocument,
    req: RasterRequest,
    cache: Option<&hayro::RenderCache<'a>>,
) -> Result<RasterResult> {
    match render_with_hayro(doc, req, cache) {
        Ok(res) => Ok(res),
        Err(err) => {
            tracing::warn!("Hayro render failed for page {}: {}, falling back to text layout", req.page, err);
            render_page_fallback(doc, req)
        }
    }
}

fn render_with_hayro<'a>(
    doc: &'a PdfDocument,
    req: RasterRequest,
    cache: Option<&hayro::RenderCache<'a>>,
) -> Result<RasterResult> {
    let hayro_pdf = doc.hayro_pdf().ok_or_else(|| {
        PdfError::RenderError("Hayro PDF syntax parser not available".into())
    })?;

    if req.page == 0 {
        return Err(PdfError::PageOutOfRange {
            requested: 0,
            total: doc.page_count(),
        });
    }

    let page_idx = (req.page - 1) as usize;
    let pages = hayro_pdf.pages();
    let page = pages.get(page_idx).ok_or_else(|| {
        PdfError::PageOutOfRange {
            requested: req.page,
            total: doc.page_count(),
        }
    })?;

    let (w_pt, h_pt) = page.render_dimensions();
    if !(w_pt.is_finite() && h_pt.is_finite()) || w_pt < 0.5 || h_pt < 0.5 {
        return Err(PdfError::RenderError(format!(
            "Page {} has empty or invalid dimensions ({w_pt}x{h_pt})",
            req.page
        )));
    }

    let scale = req.scale.clamp(0.1, 8.0);
    let render_settings = hayro::RenderSettings {
        x_scale: scale,
        y_scale: scale,
        bg_color: hayro::vello_cpu::color::palette::css::WHITE,
        ..Default::default()
    };

    let (pix_width, pix_height) = hayro::render_size(page, &render_settings);
    let width = pix_width as u32;
    let height = pix_height as u32;

    if width == 0 || height == 0 || width > 16384 || height > 16384 {
        return Err(PdfError::RenderError(format!(
            "Invalid raster dimensions: {width}x{height}"
        )));
    }

    let total_bytes = (width as usize)
        .checked_mul(height as usize)
        .and_then(|n| n.checked_mul(4))
        .ok_or_else(|| PdfError::RenderError("Raster buffer size overflow".into()))?;

    let mut rgba = vec![255u8; total_bytes];

    let defaults = hayro::hayro_interpret::InterpreterSettings::default();
    let standard = defaults.font_resolver.clone();
    let interpreter_settings = hayro::hayro_interpret::InterpreterSettings {
        font_resolver: Arc::new(move |query| {
            crate::system_font::fallback(query).or_else(|| standard(query))
        }),
        ..defaults
    };

    let local_cache;
    let cache_ref = match cache {
        Some(c) => c,
        None => {
            local_cache = hayro::RenderCache::new();
            &local_cache
        }
    };

    hayro::render_into(
        page,
        cache_ref,
        &interpreter_settings,
        &render_settings,
        &mut rgba,
    );

    // Fast in-place BGRA conversion on the background thread:
    // UI thread will not need to iterate over millions of pixels.
    rgba.chunks_exact_mut(4).for_each(|p| p.swap(0, 2));

    // In-place RGBA to BGRA conversion so output is uniformly BGRA for GPU presentation
    rgba.chunks_exact_mut(4).for_each(|p| p.swap(0, 2));

    Ok(RasterResult {
        page: req.page,
        width,
        height,
        rgba,
        tag: req.tag,
        error: None,
    })
}

fn render_page_fallback(doc: &PdfDocument, req: RasterRequest) -> Result<RasterResult> {
    let info = doc.page_info(req.page)?;
    let scale = req.scale.clamp(0.2, 4.0);

    let width = (info.width_pt * scale).round() as u32;
    let height = (info.height_pt * scale).round() as u32;

    if width == 0 || height == 0 || width > 8192 || height > 8192 {
        return Err(PdfError::RenderError(format!(
            "Invalid raster dimensions: {width}x{height}"
        )));
    }

    // Allocate RGBA buffer (default: crisp white paper background)
    let total_pixels = (width * height) as usize;
    let mut rgba = vec![255u8; total_pixels * 4];

    // Draw subtle 1px border around the page edge
    draw_rect_border(&mut rgba, width, height, 0, 0, width, height, [210, 215, 225, 255]);

    // Extract text for this page
    if let Ok(page_text) = extract_page_text(doc, req.page) {
        render_text_lines(
            &mut rgba,
            width,
            height,
            scale,
            &page_text.lines,
            req.page,
            doc.page_count(),
        );
    }

    Ok(RasterResult {
        page: req.page,
        width,
        height,
        rgba,
        tag: req.tag,
        error: None,
    })
}

fn draw_rect_border(
    buf: &mut [u8],
    stride_w: u32,
    stride_h: u32,
    x: u32,
    y: u32,
    w: u32,
    h: u32,
    color: [u8; 4],
) {
    if w == 0 || h == 0 {
        return;
    }
    let x_end = (x + w).min(stride_w);
    let y_end = (y + h).min(stride_h);

    for px in x..x_end {
        set_pixel(buf, stride_w, px, y, color);
        if y_end > 0 {
            set_pixel(buf, stride_w, px, y_end - 1, color);
        }
    }
    for py in y..y_end {
        set_pixel(buf, stride_w, x, py, color);
        if x_end > 0 {
            set_pixel(buf, stride_w, x_end - 1, py, color);
        }
    }
}

#[inline(always)]
fn set_pixel(buf: &mut [u8], stride_w: u32, x: u32, y: u32, color: [u8; 4]) {
    let offset = ((y * stride_w + x) * 4) as usize;
    if offset + 3 < buf.len() {
        buf[offset..offset + 4].copy_from_slice(&color);
    }
}

static SYSTEM_FONT_DATA: OnceLock<Option<Vec<u8>>> = OnceLock::new();

fn get_system_font_data() -> Option<&'static [u8]> {
    SYSTEM_FONT_DATA
        .get_or_init(|| {
            let candidates = [
                // Windows fonts (Microsoft YaHei covers Chinese, Latin, digits, symbols)
                "C:\\Windows\\Fonts\\msyh.ttc",
                "C:\\Windows\\Fonts\\msyh.ttf",
                "C:\\Windows\\Fonts\\simsun.ttc",
                "C:\\Windows\\Fonts\\simhei.ttf",
                "C:\\Windows\\Fonts\\simkai.ttf",
                "C:\\Windows\\Fonts\\arial.ttf",
                "C:\\Windows\\Fonts\\segoeui.ttf",
                // macOS fonts
                "/System/Library/Fonts/PingFang.ttc",
                "/System/Library/Fonts/Hiragino Sans GB.ttc",
                "/Library/Fonts/Songti.ttc",
                // Linux fonts
                "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc",
                "/usr/share/fonts/truetype/wqy/wqy-microhei.ttc",
                "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
            ];

            for path in &candidates {
                if let Ok(bytes) = std::fs::read(path) {
                    if !bytes.is_empty() {
                        return Some(bytes);
                    }
                }
            }
            None
        })
        .as_deref()
}

struct FontRasterizer {
    scale_context: ScaleContext,
}

impl FontRasterizer {
    fn new() -> Self {
        Self {
            scale_context: ScaleContext::new(),
        }
    }

    fn render_glyph(
        &mut self,
        font: FontRef,
        c: char,
        size_px: f32,
    ) -> Option<(swash::scale::image::Image, f32)> {
        let glyph_id = font.charmap().map(c);
        if glyph_id == 0 {
            return None;
        }

        let upem = font.metrics(&[]).units_per_em as f32;
        let adv_units = font.glyph_metrics(&[]).advance_width(glyph_id);
        let adv_px = if upem > 0.0 {
            (adv_units / upem) * size_px
        } else {
            size_px * 0.6
        };

        let mut scaler = self.scale_context.builder(font).size(size_px).build();

        let img = Render::new(&[
            Source::ColorOutline(0),
            Source::ColorBitmap(StrikeWith::BestFit),
            Source::Outline,
        ])
        .format(Format::Alpha)
        .render(&mut scaler, glyph_id)?;

        Some((img, adv_px))
    }
}

fn blend_glyph(
    buf: &mut [u8],
    stride_w: u32,
    stride_h: u32,
    start_x: i32,
    start_y: i32,
    w: u32,
    h: u32,
    alpha_mask: &[u8],
    color: [u8; 4],
) {
    for gy in 0..h {
        let py = start_y + gy as i32;
        if py < 0 || py >= stride_h as i32 {
            continue;
        }
        let py_u32 = py as u32;
        let gy_w = (gy * w) as usize;

        for gx in 0..w {
            let px = start_x + gx as i32;
            if px < 0 || px >= stride_w as i32 {
                continue;
            }
            let a = alpha_mask[gy_w + gx as usize];
            if a == 0 {
                continue;
            }
            let offset = ((py_u32 * stride_w + px as u32) * 4) as usize;
            if offset + 3 < buf.len() {
                if a == 255 {
                    buf[offset] = color[0];
                    buf[offset + 1] = color[1];
                    buf[offset + 2] = color[2];
                } else {
                    let a_u32 = a as u32;
                    let inv_a = 255 - a_u32;
                    buf[offset] = ((buf[offset] as u32 * inv_a + color[0] as u32 * a_u32) / 255) as u8;
                    buf[offset + 1] =
                        ((buf[offset + 1] as u32 * inv_a + color[1] as u32 * a_u32) / 255) as u8;
                    buf[offset + 2] =
                        ((buf[offset + 2] as u32 * inv_a + color[2] as u32 * a_u32) / 255) as u8;
                }
            }
        }
    }
}

/// Render page text lines with high-legibility Unicode typography (Chinese, Latin, symbols).
pub fn render_text_lines(
    buf: &mut [u8],
    width: u32,
    height: u32,
    scale: f32,
    lines: &[String],
    page_num: u32,
    page_count: u32,
) {
    let margin_x = (36.0 * scale).round() as i32;
    let margin_y = (42.0 * scale).round() as i32;
    let base_font_size = 13.5 * scale;
    let line_height = (base_font_size * 1.55).round() as i32;
    let max_y = height.saturating_sub((margin_y as u32) + (35.0 * scale) as u32) as i32;

    let text_color = [32, 36, 44, 255];
    let heading_color = [12, 16, 24, 255];

    let font_bytes = get_system_font_data();
    let maybe_font = font_bytes.and_then(|b| FontRef::from_index(b, 0));

    let mut rasterizer = FontRasterizer::new();
    let mut cur_y = margin_y;

    for (line_idx, line) in lines.iter().enumerate() {
        if cur_y + line_height > max_y {
            break;
        }

        let trimmed = line.trim();
        if trimmed.is_empty() {
            cur_y += (line_height / 2).max(6);
            continue;
        }

        let is_heading = (line_idx == 0 && trimmed.chars().count() < 40)
            || (trimmed.starts_with('#') || (trimmed.chars().count() < 30 && !trimmed.ends_with('。') && !trimmed.ends_with('.')));
        
        let font_size = if is_heading {
            base_font_size * 1.25
        } else {
            base_font_size
        };
        let effective_line_h = if is_heading {
            (font_size * 1.6).round() as i32
        } else {
            line_height
        };

        let baseline_y = cur_y + (font_size * 0.82).round() as i32;
        let mut cur_x = margin_x;
        let right_limit = width as i32 - margin_x;

        for c in line.chars() {
            if c == ' ' {
                cur_x += (font_size * 0.32).round() as i32;
                continue;
            }
            if c == '\t' {
                cur_x += (font_size * 1.3).round() as i32;
                continue;
            }

            if cur_x + (font_size as i32) > right_limit {
                cur_y += effective_line_h;
                if cur_y + effective_line_h > max_y {
                    break;
                }
                cur_x = margin_x;
            }

            let color = if is_heading { heading_color } else { text_color };

            if let Some(font) = maybe_font {
                if let Some((img, adv_px)) = rasterizer.render_glyph(font, c, font_size) {
                    let start_x = cur_x + img.placement.left;
                    let start_y = baseline_y - img.placement.top;

                    blend_glyph(
                        buf,
                        width,
                        height,
                        start_x,
                        start_y,
                        img.placement.width,
                        img.placement.height,
                        &img.data,
                        color,
                    );

                    cur_x += adv_px.round().max(1.0) as i32;
                    continue;
                }
            }

            if c.is_ascii() {
                let char_scale = (scale.round() as u32).max(1);
                draw_bitmap_glyph(buf, width, cur_x as u32, cur_y as u32, c as u8, char_scale, color);
                cur_x += (8 * char_scale) as i32;
            } else {
                cur_x += (font_size * 0.8).round() as i32;
            }
        }

        cur_y += effective_line_h;
    }

    // Page footer: "Page X of Y" centered at bottom
    let footer = format!("Page {page_num} of {page_count}");
    let footer_font_size = (11.0 * scale).max(9.0);
    let footer_y = height as i32 - (24.0 * scale).round() as i32;
    let footer_color = [120, 130, 145, 255];

    let est_footer_w = (footer.len() as f32 * footer_font_size * 0.55).round() as i32;
    let mut fx = ((width as i32 - est_footer_w) / 2).max(margin_x);

    for c in footer.chars() {
        if let Some(font) = maybe_font {
            if let Some((img, adv_px)) = rasterizer.render_glyph(font, c, footer_font_size) {
                let start_x = fx + img.placement.left;
                let start_y = footer_y - img.placement.top;
                blend_glyph(
                    buf,
                    width,
                    height,
                    start_x,
                    start_y,
                    img.placement.width,
                    img.placement.height,
                    &img.data,
                    footer_color,
                );
                fx += adv_px.round() as i32;
                continue;
            }
        }
        if c.is_ascii() {
            let char_scale = (scale.round() as u32).max(1);
            draw_bitmap_glyph(buf, width, fx as u32, footer_y as u32, c as u8, char_scale, footer_color);
            fx += (8 * char_scale) as i32;
        }
    }
}

/// Simple 8x16 IBM/VGA style bitmap font rendering for ASCII characters 32..=126.
fn draw_bitmap_glyph(
    buf: &mut [u8],
    stride_w: u32,
    x: u32,
    y: u32,
    ascii: u8,
    scale: u32,
    color: [u8; 4],
) {
    if !(32..=126).contains(&ascii) {
        return;
    }
    let glyph_data = get_font_glyph_bits(ascii);

    for row in 0..16 {
        let byte = glyph_data[row];
        for col in 0..8 {
            if (byte & (0x80 >> col)) != 0 {
                if scale == 1 {
                    set_pixel(buf, stride_w, x + col as u32, y + row as u32, color);
                } else {
                    for dy in 0..scale {
                        for dx in 0..scale {
                            set_pixel(
                                buf,
                                stride_w,
                                x + (col as u32) * scale + dx,
                                y + (row as u32) * scale + dy,
                                color,
                            );
                        }
                    }
                }
            }
        }
    }
}

/// Minimal 8x16 font bitmask table for standard ASCII characters.
fn get_font_glyph_bits(ascii: u8) -> [u8; 16] {
    match ascii {
        b'A' => [0, 0, 0x18, 0x24, 0x42, 0x42, 0x7E, 0x42, 0x42, 0x42, 0x42, 0, 0, 0, 0, 0],
        b'B' => [0, 0, 0x7C, 0x42, 0x42, 0x7C, 0x42, 0x42, 0x7C, 0, 0, 0, 0, 0, 0, 0],
        b'C' => [0, 0, 0x3C, 0x42, 0x40, 0x40, 0x40, 0x42, 0x3C, 0, 0, 0, 0, 0, 0, 0],
        b'D' => [0, 0, 0x78, 0x44, 0x42, 0x42, 0x42, 0x44, 0x78, 0, 0, 0, 0, 0, 0, 0],
        b'E' => [0, 0, 0x7E, 0x40, 0x40, 0x78, 0x40, 0x40, 0x7E, 0, 0, 0, 0, 0, 0, 0],
        b'F' => [0, 0, 0x7E, 0x40, 0x40, 0x78, 0x40, 0x40, 0x40, 0, 0, 0, 0, 0, 0, 0],
        b'G' => [0, 0, 0x3C, 0x42, 0x40, 0x4E, 0x42, 0x42, 0x3C, 0, 0, 0, 0, 0, 0, 0],
        b'H' => [0, 0, 0x42, 0x42, 0x42, 0x7E, 0x42, 0x42, 0x42, 0, 0, 0, 0, 0, 0, 0],
        b'I' => [0, 0, 0x38, 0x10, 0x10, 0x10, 0x10, 0x10, 0x38, 0, 0, 0, 0, 0, 0, 0],
        b'J' => [0, 0, 0x1C, 0x08, 0x08, 0x08, 0x08, 0x48, 0x30, 0, 0, 0, 0, 0, 0, 0],
        b'K' => [0, 0, 0x44, 0x48, 0x50, 0x60, 0x50, 0x48, 0x44, 0, 0, 0, 0, 0, 0, 0],
        b'L' => [0, 0, 0x40, 0x40, 0x40, 0x40, 0x40, 0x40, 0x7E, 0, 0, 0, 0, 0, 0, 0],
        b'M' => [0, 0, 0x42, 0x66, 0x5A, 0x42, 0x42, 0x42, 0x42, 0, 0, 0, 0, 0, 0, 0],
        b'N' => [0, 0, 0x42, 0x62, 0x52, 0x4A, 0x46, 0x42, 0x42, 0, 0, 0, 0, 0, 0, 0],
        b'O' => [0, 0, 0x3C, 0x42, 0x42, 0x42, 0x42, 0x42, 0x3C, 0, 0, 0, 0, 0, 0, 0],
        b'P' => [0, 0, 0x7C, 0x42, 0x42, 0x7C, 0x40, 0x40, 0x40, 0, 0, 0, 0, 0, 0, 0],
        b'Q' => [0, 0, 0x3C, 0x42, 0x42, 0x42, 0x42, 0x4A, 0x3C, 0x02, 0, 0, 0, 0, 0, 0],
        b'R' => [0, 0, 0x7C, 0x42, 0x42, 0x7C, 0x50, 0x48, 0x44, 0, 0, 0, 0, 0, 0, 0],
        b'S' => [0, 0, 0x3C, 0x42, 0x40, 0x3C, 0x02, 0x42, 0x3C, 0, 0, 0, 0, 0, 0, 0],
        b'T' => [0, 0, 0x7E, 0x18, 0x18, 0x18, 0x18, 0x18, 0x18, 0, 0, 0, 0, 0, 0, 0],
        b'U' => [0, 0, 0x42, 0x42, 0x42, 0x42, 0x42, 0x42, 0x3C, 0, 0, 0, 0, 0, 0, 0],
        b'V' => [0, 0, 0x42, 0x42, 0x42, 0x42, 0x24, 0x24, 0x18, 0, 0, 0, 0, 0, 0, 0],
        b'W' => [0, 0, 0x42, 0x42, 0x42, 0x5A, 0x5A, 0x66, 0x42, 0, 0, 0, 0, 0, 0, 0],
        b'X' => [0, 0, 0x42, 0x24, 0x18, 0x18, 0x24, 0x42, 0x42, 0, 0, 0, 0, 0, 0, 0],
        b'Y' => [0, 0, 0x42, 0x42, 0x24, 0x18, 0x18, 0x18, 0x18, 0, 0, 0, 0, 0, 0, 0],
        b'Z' => [0, 0, 0x7E, 0x04, 0x08, 0x10, 0x20, 0x40, 0x7E, 0, 0, 0, 0, 0, 0, 0],
        b'a' => [0, 0, 0, 0, 0x3C, 0x02, 0x3E, 0x42, 0x3E, 0, 0, 0, 0, 0, 0, 0],
        b'b' => [0, 0, 0x40, 0x40, 0x7C, 0x42, 0x42, 0x42, 0x7C, 0, 0, 0, 0, 0, 0, 0],
        b'c' => [0, 0, 0, 0, 0x3C, 0x42, 0x40, 0x42, 0x3C, 0, 0, 0, 0, 0, 0, 0],
        b'd' => [0, 0, 0x02, 0x02, 0x3E, 0x42, 0x42, 0x42, 0x3E, 0, 0, 0, 0, 0, 0, 0],
        b'e' => [0, 0, 0, 0, 0x3C, 0x42, 0x7E, 0x40, 0x3C, 0, 0, 0, 0, 0, 0, 0],
        b'f' => [0, 0, 0x1C, 0x22, 0x20, 0x78, 0x20, 0x20, 0x20, 0, 0, 0, 0, 0, 0, 0],
        b'g' => [0, 0, 0, 0, 0x3E, 0x42, 0x42, 0x3E, 0x02, 0x3C, 0, 0, 0, 0, 0, 0],
        b'h' => [0, 0, 0x40, 0x40, 0x7C, 0x42, 0x42, 0x42, 0x42, 0, 0, 0, 0, 0, 0, 0],
        b'i' => [0, 0, 0x18, 0, 0x38, 0x18, 0x18, 0x18, 0x3C, 0, 0, 0, 0, 0, 0, 0],
        b'j' => [0, 0, 0x08, 0, 0x18, 0x08, 0x08, 0x08, 0x48, 0x30, 0, 0, 0, 0, 0, 0],
        b'k' => [0, 0, 0x40, 0x40, 0x44, 0x48, 0x70, 0x48, 0x44, 0, 0, 0, 0, 0, 0, 0],
        b'l' => [0, 0, 0x38, 0x18, 0x18, 0x18, 0x18, 0x18, 0x3C, 0, 0, 0, 0, 0, 0, 0],
        b'm' => [0, 0, 0, 0, 0x66, 0x5A, 0x5A, 0x42, 0x42, 0, 0, 0, 0, 0, 0, 0],
        b'n' => [0, 0, 0, 0, 0x7C, 0x42, 0x42, 0x42, 0x42, 0, 0, 0, 0, 0, 0, 0],
        b'o' => [0, 0, 0, 0, 0x3C, 0x42, 0x42, 0x42, 0x3C, 0, 0, 0, 0, 0, 0, 0],
        b'p' => [0, 0, 0, 0, 0x7C, 0x42, 0x42, 0x7C, 0x40, 0x40, 0, 0, 0, 0, 0, 0],
        b'q' => [0, 0, 0, 0, 0x3E, 0x42, 0x42, 0x3E, 0x02, 0x02, 0, 0, 0, 0, 0, 0],
        b'r' => [0, 0, 0, 0, 0x5C, 0x62, 0x40, 0x40, 0x40, 0, 0, 0, 0, 0, 0, 0],
        b's' => [0, 0, 0, 0, 0x3C, 0x40, 0x3C, 0x02, 0x3C, 0, 0, 0, 0, 0, 0, 0],
        b't' => [0, 0, 0x20, 0x20, 0x78, 0x20, 0x20, 0x22, 0x1C, 0, 0, 0, 0, 0, 0, 0],
        b'u' => [0, 0, 0, 0, 0x42, 0x42, 0x42, 0x46, 0x3A, 0, 0, 0, 0, 0, 0, 0],
        b'v' => [0, 0, 0, 0, 0x42, 0x42, 0x24, 0x24, 0x18, 0, 0, 0, 0, 0, 0, 0],
        b'w' => [0, 0, 0, 0, 0x42, 0x5A, 0x5A, 0x66, 0x24, 0, 0, 0, 0, 0, 0, 0],
        b'x' => [0, 0, 0, 0, 0x42, 0x24, 0x18, 0x24, 0x42, 0, 0, 0, 0, 0, 0, 0],
        b'y' => [0, 0, 0, 0, 0x42, 0x42, 0x3E, 0x02, 0x3C, 0, 0, 0, 0, 0, 0, 0],
        b'z' => [0, 0, 0, 0, 0x7E, 0x08, 0x10, 0x20, 0x7E, 0, 0, 0, 0, 0, 0, 0],
        b'0' => [0, 0, 0x3C, 0x46, 0x4A, 0x52, 0x62, 0x42, 0x3C, 0, 0, 0, 0, 0, 0, 0],
        b'1' => [0, 0, 0x18, 0x28, 0x08, 0x08, 0x08, 0x08, 0x3E, 0, 0, 0, 0, 0, 0, 0],
        b'2' => [0, 0, 0x3C, 0x42, 0x02, 0x0C, 0x30, 0x40, 0x7E, 0, 0, 0, 0, 0, 0, 0],
        b'3' => [0, 0, 0x3C, 0x42, 0x02, 0x1C, 0x02, 0x42, 0x3C, 0, 0, 0, 0, 0, 0, 0],
        b'4' => [0, 0, 0x0C, 0x14, 0x24, 0x44, 0x7E, 0x04, 0x04, 0, 0, 0, 0, 0, 0, 0],
        b'5' => [0, 0, 0x7E, 0x40, 0x7C, 0x02, 0x02, 0x42, 0x3C, 0, 0, 0, 0, 0, 0, 0],
        b'6' => [0, 0, 0x1C, 0x20, 0x40, 0x7C, 0x42, 0x42, 0x3C, 0, 0, 0, 0, 0, 0, 0],
        b'7' => [0, 0, 0x7E, 0x02, 0x04, 0x08, 0x10, 0x20, 0x20, 0, 0, 0, 0, 0, 0, 0],
        b'8' => [0, 0, 0x3C, 0x42, 0x42, 0x3C, 0x42, 0x42, 0x3C, 0, 0, 0, 0, 0, 0, 0],
        b'9' => [0, 0, 0x3C, 0x42, 0x42, 0x3E, 0x02, 0x04, 0x38, 0, 0, 0, 0, 0, 0, 0],
        b'.' => [0, 0, 0, 0, 0, 0, 0, 0x18, 0x18, 0, 0, 0, 0, 0, 0, 0],
        b',' => [0, 0, 0, 0, 0, 0, 0, 0x18, 0x18, 0x08, 0x10, 0, 0, 0, 0, 0],
        b':' => [0, 0, 0, 0x18, 0x18, 0, 0, 0x18, 0x18, 0, 0, 0, 0, 0, 0, 0],
        b';' => [0, 0, 0, 0x18, 0x18, 0, 0, 0x18, 0x18, 0x08, 0x10, 0, 0, 0, 0, 0],
        b'-' => [0, 0, 0, 0, 0, 0x7E, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
        b'_' => [0, 0, 0, 0, 0, 0, 0, 0, 0, 0x7E, 0, 0, 0, 0, 0, 0],
        b'(' => [0, 0x0C, 0x18, 0x30, 0x30, 0x30, 0x18, 0x0C, 0, 0, 0, 0, 0, 0, 0, 0],
        b')' => [0, 0x30, 0x18, 0x0C, 0x0C, 0x0C, 0x18, 0x30, 0, 0, 0, 0, 0, 0, 0, 0],
        b'[' => [0, 0x3C, 0x30, 0x30, 0x30, 0x30, 0x30, 0x3C, 0, 0, 0, 0, 0, 0, 0, 0],
        b']' => [0, 0x3C, 0x0C, 0x0C, 0x0C, 0x0C, 0x0C, 0x3C, 0, 0, 0, 0, 0, 0, 0, 0],
        b'{' => [0, 0x0E, 0x18, 0x18, 0x70, 0x18, 0x18, 0x0E, 0, 0, 0, 0, 0, 0, 0, 0],
        b'}' => [0, 0x70, 0x18, 0x18, 0x0E, 0x18, 0x18, 0x70, 0, 0, 0, 0, 0, 0, 0, 0],
        b'/' => [0, 0x02, 0x04, 0x08, 0x10, 0x20, 0x40, 0, 0, 0, 0, 0, 0, 0, 0, 0],
        b'\\' => [0, 0x40, 0x20, 0x10, 0x08, 0x04, 0x02, 0, 0, 0, 0, 0, 0, 0, 0, 0],
        b'|' => [0, 0x18, 0x18, 0x18, 0x18, 0x18, 0x18, 0x18, 0x18, 0, 0, 0, 0, 0, 0, 0],
        b'#' => [0, 0x24, 0x24, 0x7E, 0x24, 0x7E, 0x24, 0x24, 0, 0, 0, 0, 0, 0, 0, 0],
        b'+' => [0, 0, 0x18, 0x18, 0x7E, 0x18, 0x18, 0, 0, 0, 0, 0, 0, 0, 0, 0],
        b'=' => [0, 0, 0, 0x7E, 0, 0x7E, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
        b'*' => [0, 0x24, 0x18, 0x7E, 0x18, 0x24, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
        b'<' => [0, 0x06, 0x18, 0x60, 0x18, 0x06, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
        b'>' => [0, 0x60, 0x18, 0x06, 0x18, 0x60, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
        b'!' => [0, 0x18, 0x18, 0x18, 0x18, 0x18, 0, 0x18, 0, 0, 0, 0, 0, 0, 0, 0],
        b'?' => [0, 0x3C, 0x42, 0x04, 0x08, 0x10, 0, 0x10, 0, 0, 0, 0, 0, 0, 0, 0],
        b'@' => [0, 0x3C, 0x42, 0x4E, 0x52, 0x4E, 0x40, 0x3C, 0, 0, 0, 0, 0, 0, 0, 0],
        b'$' => [0, 0x10, 0x3C, 0x50, 0x38, 0x14, 0x78, 0x10, 0, 0, 0, 0, 0, 0, 0, 0],
        b'%' => [0, 0x42, 0x24, 0x10, 0x08, 0x24, 0x42, 0, 0, 0, 0, 0, 0, 0, 0, 0],
        b'&' => [0, 0x38, 0x44, 0x38, 0x4E, 0x4A, 0x44, 0x3A, 0, 0, 0, 0, 0, 0, 0, 0],
        b'\'' => [0, 0x18, 0x18, 0x08, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
        b'"' => [0, 0x36, 0x36, 0x12, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
        b'`' => [0, 0x18, 0x08, 0x04, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
        b'~' => [0, 0x32, 0x4C, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
        _ => [0; 16],
    }
}
