use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui::{
    canvas, div, img, prelude::*, px, App, Context, EventEmitter, FocusHandle, Focusable,
    ImageSource, IntoElement, KeyDownEvent, MouseButton, MouseDownEvent, MouseMoveEvent,
    Render, RenderImage, ScrollWheelEvent, Window,
};
use image::{Frame, RgbaImage};
use smallvec::SmallVec;

use photonix_i18n::{t, translate};
use photonix_image::{
    load_image_from_path, DecodedImage, ExifMetadata, ImageResult,
};

use crate::color_util::theme_token;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SamplingMode {
    Smooth, // Bilinear
    Pixel,  // Nearest Neighbor
}

pub enum ImageViewEvent {
    OpenInHex(PathBuf),
    ExportPng(PathBuf),
}

static REQUEST_COUNTER: AtomicU64 = AtomicU64::new(1);

pub struct ImageView {
    path: PathBuf,
    title: String,
    decoded: Option<Arc<DecodedImage>>,
    rendered_image: Option<Arc<RenderImage>>,
    animation_rendered_frames: Vec<Arc<RenderImage>>,

    // Transform state
    scale: f32,
    pan_x: f32,
    pan_y: f32,
    rotation: i32, // 0, 90, 180, 270
    flip_h: bool,
    flip_v: bool,

    // Viewport & auto-fit state
    viewport_w: f32,
    viewport_h: f32,
    is_fit_mode: bool,
    has_auto_fitted: bool,

    // Drag interaction
    is_dragging: bool,
    drag_last_pos: (f32, f32),

    // Animation state
    current_frame: usize,
    is_playing: bool,
    playback_speed: f32,

    // Inspection & UI state
    sampling_mode: SamplingMode,
    hover_pixel: Option<(u32, u32, [u8; 4])>,
    show_exif: bool,
    is_loading: bool,
    error_message: Option<String>,
    _toast_message: Option<(String, Instant)>,

    focus_handle: FocusHandle,
    request_tag: u64,
}

impl Focusable for ImageView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl EventEmitter<ImageViewEvent> for ImageView {}

impl ImageView {
    pub fn new(path: PathBuf, cx: &mut Context<Self>) -> Self {
        let title = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("image")
            .to_string();

        let mut view = Self {
            path,
            title,
            decoded: None,
            rendered_image: None,
            animation_rendered_frames: Vec::new(),
            scale: 1.0,
            pan_x: 0.0,
            pan_y: 0.0,
            rotation: 0,
            flip_h: false,
            flip_v: false,
            viewport_w: 1000.0,
            viewport_h: 700.0,
            is_fit_mode: true,
            has_auto_fitted: false,
            is_dragging: false,
            drag_last_pos: (0.0, 0.0),
            current_frame: 0,
            is_playing: false,
            playback_speed: 1.0,
            sampling_mode: SamplingMode::Smooth,
            hover_pixel: None,
            show_exif: false,
            is_loading: true,
            error_message: None,
            _toast_message: None,
            focus_handle: cx.focus_handle(),
            request_tag: REQUEST_COUNTER.fetch_add(1, Ordering::Relaxed),
        };

        view.load_image(cx);
        view
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn title(&self) -> &str {
        &self.title
    }

    pub fn load_image(&mut self, cx: &mut Context<Self>) {
        self.is_loading = true;
        self.error_message = None;

        let path = self.path.clone();
        self.request_tag = REQUEST_COUNTER.fetch_add(1, Ordering::Relaxed);
        let tag = self.request_tag;

        cx.spawn(async move |view, cx| {
            // Perform decoding AND RGBA->BGRA swap in background worker thread so UI never hitches!
            let res: ImageResult<_> = crate::async_util::run_blocking(move || {
                let decoded = load_image_from_path(&path)?;

                // GPUI RenderImage expects BGRA texture format on Windows D3D / Metal.
                let mut main_bgra = decoded.rgba.clone();
                for pixel in main_bgra.chunks_exact_mut(4) {
                    pixel.swap(0, 2);
                }

                let anim_bgra = if let Some(ref anim) = decoded.animation {
                    let mut list = Vec::with_capacity(anim.frames.len());
                    for frame in &anim.frames {
                        let mut bgra = frame.rgba.clone();
                        for pixel in bgra.chunks_exact_mut(4) {
                            pixel.swap(0, 2);
                        }
                        list.push((frame.width, frame.height, bgra));
                    }
                    Some(list)
                } else {
                    None
                };

                Ok((decoded, main_bgra, anim_bgra))
            })
            .await;

            let _ = view.update(cx, |this, cx| {
                if this.request_tag != tag {
                    return;
                }
                this.is_loading = false;
                match res {
                    Ok((decoded_img, main_bgra, anim_bgra)) => {
                        let is_preview = decoded_img.is_preview;
                        let arc_decoded = Arc::new(decoded_img);
                        this.decoded = Some(arc_decoded.clone());

                        // If animated, pre-render all BGRA frames into GPU RenderImages
                        if let Some(frames) = anim_bgra {
                            this.animation_rendered_frames.clear();
                            for (w, h, bgra) in frames {
                                if let Some(buf) = RgbaImage::from_raw(w, h, bgra) {
                                    this.animation_rendered_frames.push(Arc::new(RenderImage::new(
                                        SmallVec::from_elem(Frame::new(buf), 1),
                                    )));
                                }
                            }
                            this.current_frame = 0;
                            this.is_playing = true;
                            this.start_animation_loop(cx);
                        } else {
                            // Static image: upload BGRA buffer to GPUI RenderImage
                            if let Some(buf) = RgbaImage::from_raw(
                                arc_decoded.width,
                                arc_decoded.height,
                                main_bgra,
                            ) {
                                this.rendered_image = Some(Arc::new(RenderImage::new(
                                    SmallVec::from_elem(Frame::new(buf), 1),
                                )));
                            }
                        }

                        // Automatically compute and apply fit scale so the image is fully visible!
                        this.has_auto_fitted = false;
                        this.zoom_fit();

                        // If this was an instantaneous embedded preview (e.g. from a 60MB RAW file),
                        // kick off the secondary background pass to load the full-res RAW image!
                        if is_preview {
                            this.start_full_raw_decode(cx);
                        }
                    }
                    Err(e) => {
                        this.error_message = Some(format!("{e}"));
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Background task for decoding full RAW after embedded preview is shown.
    fn start_full_raw_decode(&mut self, cx: &mut Context<Self>) {
        let path = self.path.clone();
        let tag = self.request_tag;

        cx.spawn(async move |view, cx| {
            let res: ImageResult<_> = crate::async_util::run_blocking(move || {
                let bytes = std::fs::read(&path)?;
                let full_raw = photonix_image::decode_camera_raw(&bytes, None)?;
                let mut bgra = full_raw.rgba.clone();
                for pixel in bgra.chunks_exact_mut(4) {
                    pixel.swap(0, 2);
                }
                Ok((full_raw, bgra))
            })
            .await;

            let _ = view.update(cx, |this, cx| {
                if this.request_tag != tag {
                    return;
                }
                if let Ok((full_raw, bgra)) = res {
                    let arc_decoded = Arc::new(full_raw);
                    this.decoded = Some(arc_decoded.clone());
                    if let Some(buf) =
                        RgbaImage::from_raw(arc_decoded.width, arc_decoded.height, bgra)
                    {
                        this.rendered_image = Some(Arc::new(RenderImage::new(
                            SmallVec::from_elem(Frame::new(buf), 1),
                        )));
                    }
                    if this.is_fit_mode {
                        this.zoom_fit();
                    }
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// Start 60fps frame loop for animated GIF/APNG/WebP.
    fn start_animation_loop(&mut self, cx: &mut Context<Self>) {
        let tag = self.request_tag;
        cx.spawn(async move |view, cx| {
            loop {
                let delay = {
                    let mut d = Duration::from_millis(100);
                    let _ = view.update(cx, |this, _| {
                        if this.request_tag != tag || !this.is_playing {
                            return;
                        }
                        if let Some(ref decoded) = this.decoded {
                            if let Some(ref anim) = decoded.animation {
                                if !anim.frames.is_empty() {
                                    let speed = this.playback_speed.max(0.1);
                                    let raw_ms =
                                        anim.frames[this.current_frame].delay_ms.max(20) as f32;
                                    d = Duration::from_secs_f32((raw_ms / 1000.0) / speed);
                                }
                            }
                        }
                    });
                    d
                };

                tokio::time::sleep(delay).await;

                let should_continue = view.update(cx, |this, cx| {
                    if this.request_tag != tag || !this.is_playing {
                        return false;
                    }
                    let total = this.animation_rendered_frames.len();
                    if total > 1 {
                        this.current_frame = (this.current_frame + 1) % total;
                        cx.notify();
                    }
                    true
                });

                if should_continue.is_err() || !should_continue.unwrap_or(false) {
                    break;
                }
            }
        })
        .detach();
    }

    pub fn toggle_play_pause(&mut self, cx: &mut Context<Self>) {
        self.is_playing = !self.is_playing;
        if self.is_playing {
            self.start_animation_loop(cx);
        }
        cx.notify();
    }

    pub fn step_next_frame(&mut self, cx: &mut Context<Self>) {
        let total = self.animation_rendered_frames.len();
        if total > 0 {
            self.current_frame = (self.current_frame + 1) % total;
            cx.notify();
        }
    }

    pub fn step_prev_frame(&mut self, cx: &mut Context<Self>) {
        let total = self.animation_rendered_frames.len();
        if total > 0 {
            self.current_frame = if self.current_frame == 0 {
                total - 1
            } else {
                self.current_frame - 1
            };
            cx.notify();
        }
    }

    pub fn compute_fit_scale(&self) -> f32 {
        let Some(ref decoded) = self.decoded else {
            return 1.0;
        };
        let img_w = decoded.width as f32;
        let img_h = decoded.height as f32;
        if img_w <= 0.0 || img_h <= 0.0 {
            return 1.0;
        }

        // Available area with comfortable 48px padding (24px each side)
        let avail_w = (self.viewport_w - 48.0).max(60.0);
        let avail_h = (self.viewport_h - 48.0).max(60.0);

        let sx = avail_w / img_w;
        let sy = avail_h / img_h;
        let fit = sx.min(sy);

        // If the image is smaller than viewport, keep 100% (1.0) so small icons don't get blown up;
        // if it exceeds the viewport, scale down so the entire image is 100% visible!
        if fit < 1.0 {
            fit
        } else {
            1.0
        }
    }

    pub fn zoom_fit(&mut self) {
        self.pan_x = 0.0;
        self.pan_y = 0.0;
        self.scale = self.compute_fit_scale();
        self.is_fit_mode = true;
    }

    pub fn zoom_1_to_1(&mut self) {
        self.pan_x = 0.0;
        self.pan_y = 0.0;
        self.scale = 1.0;
        self.is_fit_mode = false;
    }

    pub fn set_zoom_scale(&mut self, target_scale: f32, cx: &mut Context<Self>) {
        self.scale = target_scale.clamp(0.01, 50.0);
        self.pan_x = 0.0;
        self.pan_y = 0.0;
        self.is_fit_mode = false;
        cx.notify();
    }

    pub fn zoom_in(&mut self, cx: &mut Context<Self>) {
        self.scale = (self.scale * 1.25).min(50.0);
        self.is_fit_mode = false;
        cx.notify();
    }

    pub fn zoom_out(&mut self, cx: &mut Context<Self>) {
        self.scale = (self.scale / 1.25).max(0.01);
        self.is_fit_mode = false;
        cx.notify();
    }

    pub fn zoom_reset(&mut self, cx: &mut Context<Self>) {
        if self.is_fit_mode {
            self.zoom_1_to_1();
        } else {
            self.zoom_fit();
        }
        cx.notify();
    }

    pub fn rotate_clockwise(&mut self, cx: &mut Context<Self>) {
        self.rotation = (self.rotation + 90) % 360;
        cx.notify();
    }

    pub fn flip_horizontal(&mut self, cx: &mut Context<Self>) {
        self.flip_h = !self.flip_h;
        cx.notify();
    }

    pub fn flip_vertical(&mut self, cx: &mut Context<Self>) {
        self.flip_v = !self.flip_v;
        cx.notify();
    }

    pub fn toggle_sampling_mode(&mut self, cx: &mut Context<Self>) {
        self.sampling_mode = match self.sampling_mode {
            SamplingMode::Smooth => SamplingMode::Pixel,
            SamplingMode::Pixel => SamplingMode::Smooth,
        };
        cx.notify();
    }

    pub fn toggle_exif(&mut self, cx: &mut Context<Self>) {
        self.show_exif = !self.show_exif;
        cx.notify();
    }

    fn handle_key_down(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) {
        let key = event.keystroke.key.to_lowercase();
        match key.as_str() {
            "+" | "=" => self.zoom_in(cx),
            "-" => self.zoom_out(cx),
            "0" => {
                self.zoom_1_to_1();
                cx.notify();
            }
            "f" => {
                self.zoom_fit();
                cx.notify();
            }
            "r" => self.rotate_clockwise(cx),
            "h" => self.flip_horizontal(cx),
            "v" => self.flip_vertical(cx),
            "p" => self.toggle_sampling_mode(cx),
            "i" => self.toggle_exif(cx),
            " " => {
                if self.is_animated() {
                    self.toggle_play_pause(cx);
                }
            }
            _ => {}
        }
    }

    fn current_render_image(&self) -> Option<Arc<RenderImage>> {
        if !self.animation_rendered_frames.is_empty() {
            self.animation_rendered_frames
                .get(self.current_frame)
                .cloned()
        } else {
            self.rendered_image.clone()
        }
    }

    fn is_animated(&self) -> bool {
        self.decoded
            .as_ref()
            .and_then(|d| d.animation.as_ref())
            .map(|a| a.frames.len() > 1)
            .unwrap_or(false)
    }

    fn format_file_size(bytes: u64) -> String {
        if bytes < 1024 {
            format!("{bytes} B")
        } else if bytes < 1024 * 1024 {
            format!("{:.1} KB", bytes as f64 / 1024.0)
        } else {
            format!("{:.2} MB", bytes as f64 / (1024.0 * 1024.0))
        }
    }
}

impl Render for ImageView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let win_size = window.viewport_size();
        let win_w = f32::from(win_size.width);
        let win_h = f32::from(win_size.height);

        // Fallback viewport dimension estimation before canvas prepaint runs
        if self.viewport_w <= 50.0 {
            self.viewport_w = (win_w - 280.0).max(400.0);
            self.viewport_h = (win_h - 120.0).max(300.0);
        }

        // Trigger initial fit if decoded and haven't auto-fitted yet
        if !self.has_auto_fitted && self.decoded.is_some() {
            self.has_auto_fitted = true;
            self.zoom_fit();
        }

        let (img_w, img_h, fmt_name, file_size, exif_info) = self
            .decoded
            .as_ref()
            .map(|d| {
                (
                    d.width,
                    d.height,
                    d.format.display_name(),
                    Self::format_file_size(d.file_size),
                    d.exif.clone(),
                )
            })
            .unwrap_or((0, 0, "Image", "0 B".into(), ExifMetadata::default()));

        let active_render_img = self.current_render_image();
        let is_animated = self.is_animated();
        let total_frames = self
            .decoded
            .as_ref()
            .and_then(|d| d.animation.as_ref())
            .map(|a| a.frames.len())
            .unwrap_or(1);

        let scale = self.scale;
        let pan_x = self.pan_x;
        let pan_y = self.pan_y;

        // Container
        div()
            .id("image-view-root")
            .key_context("ImageView")
            .track_focus(&self.focus_handle)
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| {
                this.handle_key_down(event, cx);
            }))
            .size_full()
            .flex()
            .flex_col()
            .bg(theme_token("surface.canvas"))
            .text_color(theme_token("text.primary"))
            .overflow_hidden()
            .child(
                // Top Toolbar
                div()
                    .h(px(38.0))
                    .w_full()
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .justify_between()
                    .px(px(12.0))
                    .bg(theme_token("toolbar.bg"))
                    .border_b_1()
                    .border_color(theme_token("border.default"))
                    // Left: Title + Format Badge + Dimension
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .child(
                                div()
                                    .text_sm()
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(theme_token("text.primary"))
                                    .child(self.title.clone()),
                            )
                            .child(
                                div()
                                    .px(px(6.0))
                                    .py(px(2.0))
                                    .rounded(px(4.0))
                                    .bg(theme_token("surface.hover"))
                                    .border_1()
                                    .border_color(theme_token("border.default"))
                                    .text_color(theme_token("text.secondary"))
                                    .text_xs()
                                    .font_weight(gpui::FontWeight::BOLD)
                                    .child(fmt_name),
                            )
                            .when(img_w > 0, |el| {
                                el.child(
                                    div()
                                        .text_xs()
                                        .text_color(theme_token("text.muted"))
                                        .child(format!("{img_w} × {img_h} px")),
                                )
                            }),
                    )
                    // Center: Zoom & View Controls
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(4.0))
                            // Zoom Out
                            .child(
                                div()
                                    .cursor_pointer()
                                    .w(px(26.0))
                                    .h(px(26.0))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .rounded(px(4.0))
                                    .bg(theme_token("surface.subtle"))
                                    .border_1()
                                    .border_color(theme_token("border.default"))
                                    .hover(|s| s.bg(theme_token("surface.hover")))
                                    .text_sm()
                                    .font_weight(gpui::FontWeight::BOLD)
                                    .text_color(theme_token("text.primary"))
                                    .on_mouse_down(MouseButton::Left, cx.listener(|this, _, _, cx| {
                                        this.zoom_out(cx);
                                    }))
                                    .child("−"),
                            )
                            // Zoom percentage indicator / Toggle Reset
                            .child(
                                div()
                                    .cursor_pointer()
                                    .px(px(10.0))
                                    .h(px(26.0))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .rounded(px(4.0))
                                    .bg(theme_token("surface.subtle"))
                                    .border_1()
                                    .border_color(theme_token("border.default"))
                                    .hover(|s| s.bg(theme_token("surface.hover")))
                                    .text_xs()
                                    .font_weight(gpui::FontWeight::BOLD)
                                    .text_color(theme_token("text.primary"))
                                    .on_mouse_down(MouseButton::Left, cx.listener(|this, _, _, cx| {
                                        if this.is_fit_mode {
                                            this.zoom_1_to_1();
                                        } else {
                                            this.zoom_fit();
                                        }
                                        cx.notify();
                                    }))
                                    .child(format!("{:.0}%", scale * 100.0)),
                            )
                            // Zoom In
                            .child(
                                div()
                                    .cursor_pointer()
                                    .w(px(26.0))
                                    .h(px(26.0))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .rounded(px(4.0))
                                    .bg(theme_token("surface.subtle"))
                                    .border_1()
                                    .border_color(theme_token("border.default"))
                                    .hover(|s| s.bg(theme_token("surface.hover")))
                                    .text_sm()
                                    .font_weight(gpui::FontWeight::BOLD)
                                    .text_color(theme_token("text.primary"))
                                    .on_mouse_down(MouseButton::Left, cx.listener(|this, _, _, cx| {
                                        this.zoom_in(cx);
                                    }))
                                    .child("+"),
                            )
                            // Separator
                            .child(
                                div()
                                    .w(px(1.0))
                                    .h(px(16.0))
                                    .mx(px(2.0))
                                    .bg(theme_token("border.default")),
                            )
                            // Fit to window (自动适应)
                            .child(
                                div()
                                    .cursor_pointer()
                                    .px(px(8.0))
                                    .h(px(26.0))
                                    .flex()
                                    .items_center()
                                    .rounded(px(4.0))
                                    .bg(if self.is_fit_mode {
                                        theme_token("surface.selected")
                                    } else {
                                        theme_token("surface.subtle")
                                    })
                                    .border_1()
                                    .border_color(if self.is_fit_mode {
                                        theme_token("accent.primary")
                                    } else {
                                        theme_token("border.default")
                                    })
                                    .hover(|s| s.bg(theme_token("surface.hover")))
                                    .text_xs()
                                    .font_weight(if self.is_fit_mode {
                                        gpui::FontWeight::BOLD
                                    } else {
                                        gpui::FontWeight::MEDIUM
                                    })
                                    .text_color(if self.is_fit_mode {
                                        theme_token("accent.primary")
                                    } else {
                                        theme_token("text.primary")
                                    })
                                    .on_mouse_down(MouseButton::Left, cx.listener(|this, _, _, cx| {
                                        this.zoom_fit();
                                        cx.notify();
                                    }))
                                    .child(t("image.zoom.fit")),
                            )
                            // 1:1 Actual Size (原图)
                            .child({
                                let is_1_1 = !self.is_fit_mode && (scale - 1.0).abs() < 0.01;
                                div()
                                    .cursor_pointer()
                                    .px(px(8.0))
                                    .h(px(26.0))
                                    .flex()
                                    .items_center()
                                    .rounded(px(4.0))
                                    .bg(if is_1_1 {
                                        theme_token("surface.selected")
                                    } else {
                                        theme_token("surface.subtle")
                                    })
                                    .border_1()
                                    .border_color(if is_1_1 {
                                        theme_token("accent.primary")
                                    } else {
                                        theme_token("border.default")
                                    })
                                    .hover(|s| s.bg(theme_token("surface.hover")))
                                    .text_xs()
                                    .font_weight(if is_1_1 {
                                        gpui::FontWeight::BOLD
                                    } else {
                                        gpui::FontWeight::MEDIUM
                                    })
                                    .text_color(if is_1_1 {
                                        theme_token("accent.primary")
                                    } else {
                                        theme_token("text.primary")
                                    })
                                    .on_mouse_down(MouseButton::Left, cx.listener(|this, _, _, cx| {
                                        this.zoom_1_to_1();
                                        cx.notify();
                                    }))
                                    .child(t("image.zoom.actual"))
                            })
                            // Preset scale pills
                            .child(
                                div()
                                    .cursor_pointer()
                                    .px(px(6.0))
                                    .h(px(26.0))
                                    .flex()
                                    .items_center()
                                    .rounded(px(4.0))
                                    .hover(|s| s.bg(theme_token("surface.hover")))
                                    .text_xs()
                                    .text_color(theme_token("text.secondary"))
                                    .on_mouse_down(MouseButton::Left, cx.listener(|this, _, _, cx| {
                                        this.set_zoom_scale(0.5, cx);
                                    }))
                                    .child("50%"),
                            )
                            .child(
                                div()
                                    .cursor_pointer()
                                    .px(px(6.0))
                                    .h(px(26.0))
                                    .flex()
                                    .items_center()
                                    .rounded(px(4.0))
                                    .hover(|s| s.bg(theme_token("surface.hover")))
                                    .text_xs()
                                    .text_color(theme_token("text.secondary"))
                                    .on_mouse_down(MouseButton::Left, cx.listener(|this, _, _, cx| {
                                        this.set_zoom_scale(2.0, cx);
                                    }))
                                    .child("200%"),
                            )
                            // Separator
                            .child(
                                div()
                                    .w(px(1.0))
                                    .h(px(16.0))
                                    .mx(px(2.0))
                                    .bg(theme_token("border.default")),
                            )
                            // Rotate 90 CW
                            .child(
                                div()
                                    .cursor_pointer()
                                    .px(px(8.0))
                                    .h(px(26.0))
                                    .flex()
                                    .items_center()
                                    .rounded(px(4.0))
                                    .bg(theme_token("surface.subtle"))
                                    .border_1()
                                    .border_color(theme_token("border.default"))
                                    .hover(|s| s.bg(theme_token("surface.hover")))
                                    .text_xs()
                                    .text_color(theme_token("text.primary"))
                                    .on_mouse_down(MouseButton::Left, cx.listener(|this, _, _, cx| {
                                        this.rotate_clockwise(cx);
                                    }))
                                    .child("⟳ 90°"),
                            )
                            // Sampling Mode
                            .child(
                                div()
                                    .cursor_pointer()
                                    .px(px(8.0))
                                    .h(px(26.0))
                                    .flex()
                                    .items_center()
                                    .rounded(px(4.0))
                                    .bg(if self.sampling_mode == SamplingMode::Pixel {
                                        theme_token("surface.selected")
                                    } else {
                                        theme_token("surface.subtle")
                                    })
                                    .border_1()
                                    .border_color(theme_token("border.default"))
                                    .hover(|s| s.bg(theme_token("surface.hover")))
                                    .text_xs()
                                    .text_color(theme_token("text.primary"))
                                    .on_mouse_down(MouseButton::Left, cx.listener(|this, _, _, cx| {
                                        this.toggle_sampling_mode(cx);
                                    }))
                                    .child(if self.sampling_mode == SamplingMode::Pixel {
                                        "像素网格"
                                    } else {
                                        "平滑 (Smooth)"
                                    }),
                            ),
                    )
                    // Right: Animation controls & EXIF info button
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .when(is_animated, |el| {
                                el.flex()
                                    .items_center()
                                    .gap(px(4.0))
                                    // Prev Frame
                                    .child(
                                        div()
                                            .cursor_pointer()
                                            .px(px(6.0))
                                            .py(px(3.0))
                                            .rounded(px(4.0))
                                            .bg(theme_token("surface.subtle"))
                                            .border_1()
                                            .border_color(theme_token("border.default"))
                                            .hover(|s| s.bg(theme_token("surface.hover")))
                                            .text_xs()
                                            .text_color(theme_token("text.primary"))
                                            .on_mouse_down(MouseButton::Left, cx.listener(|this, _, _, cx| {
                                                this.step_prev_frame(cx);
                                            }))
                                            .child("⏮"),
                                    )
                                    // Play / Pause
                                    .child(
                                        div()
                                            .cursor_pointer()
                                            .px(px(8.0))
                                            .py(px(3.0))
                                            .rounded(px(4.0))
                                            .bg(theme_token("surface.subtle"))
                                            .border_1()
                                            .border_color(theme_token("border.default"))
                                            .hover(|s| s.bg(theme_token("surface.hover")))
                                            .text_xs()
                                            .font_weight(gpui::FontWeight::BOLD)
                                            .text_color(theme_token("text.primary"))
                                            .on_mouse_down(MouseButton::Left, cx.listener(|this, _, _, cx| {
                                                this.toggle_play_pause(cx);
                                            }))
                                            .child(if self.is_playing { "⏸ 暂停" } else { "▶ 播放" }),
                                    )
                                    // Next Frame
                                    .child(
                                        div()
                                            .cursor_pointer()
                                            .px(px(6.0))
                                            .py(px(3.0))
                                            .rounded(px(4.0))
                                            .bg(theme_token("surface.subtle"))
                                            .border_1()
                                            .border_color(theme_token("border.default"))
                                            .hover(|s| s.bg(theme_token("surface.hover")))
                                            .text_xs()
                                            .text_color(theme_token("text.primary"))
                                            .on_mouse_down(MouseButton::Left, cx.listener(|this, _, _, cx| {
                                                this.step_next_frame(cx);
                                            }))
                                            .child("⏭"),
                                    )
                                    // Frame Counter
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(theme_token("text.muted"))
                                            .child(format!("{}/{}", self.current_frame + 1, total_frames)),
                                    )
                            })
                            // EXIF Info toggle
                            .child(
                                div()
                                    .cursor_pointer()
                                    .px(px(8.0))
                                    .h(px(26.0))
                                    .flex()
                                    .items_center()
                                    .rounded(px(4.0))
                                    .bg(if self.show_exif {
                                        theme_token("surface.selected")
                                    } else {
                                        theme_token("surface.subtle")
                                    })
                                    .border_1()
                                    .border_color(if self.show_exif {
                                        theme_token("accent.primary")
                                    } else {
                                        theme_token("border.default")
                                    })
                                    .hover(|s| s.bg(theme_token("surface.hover")))
                                    .text_xs()
                                    .font_weight(gpui::FontWeight::MEDIUM)
                                    .text_color(theme_token("text.primary"))
                                    .on_mouse_down(MouseButton::Left, cx.listener(|this, _, _, cx| {
                                        this.toggle_exif(cx);
                                    }))
                                    .child(t("image.details_btn")),
                            ),
                    ),
            )
            // Main Viewport Canvas (Auto-fit canvas + Pan/Zoom layer)
            .child(
                div()
                    .id("image-canvas-viewport")
                    .size_full()
                    .flex_1()
                    .relative()
                    .overflow_hidden()
                    .cursor_grab()
                    // Real-time canvas viewport dimension measurement
                    .child(
                        canvas(
                            {
                                let entity = cx.entity().clone();
                                move |bounds, _, cx| {
                                    let w = f32::from(bounds.size.width);
                                    let h = f32::from(bounds.size.height);
                                    if w > 20.0 && h > 20.0 {
                                        let _ = entity.update(cx, |this, _| {
                                            let changed = (this.viewport_w - w).abs() > 4.0 || (this.viewport_h - h).abs() > 4.0;
                                            this.viewport_w = w;
                                            this.viewport_h = h;
                                            if (!this.has_auto_fitted || this.is_fit_mode) && changed {
                                                this.has_auto_fitted = true;
                                                if this.is_fit_mode {
                                                    this.scale = this.compute_fit_scale();
                                                }
                                            }
                                        });
                                    }
                                }
                            },
                            |_, _, _, _| {},
                        )
                        .size_full()
                        .absolute(),
                    )
                    // Viewport background
                    .child(
                        div()
                            .size_full()
                            .absolute()
                            .bg(theme_token("surface.subtle")),
                    )
                    // Mouse Wheel: Pan or Zoom (Ctrl+Wheel)
                    .on_scroll_wheel(cx.listener(|this, event: &ScrollWheelEvent, _, cx| {
                        let delta = event.delta.pixel_delta(px(16.0));
                        let (dx, dy) = (f32::from(delta.x), f32::from(delta.y));

                        if event.modifiers.control || event.modifiers.platform {
                            // Zoom centered
                            let factor = if dy > 0.0 { 1.15 } else { 0.87 };
                            this.scale = (this.scale * factor).clamp(0.01, 50.0);
                            this.is_fit_mode = false;
                        } else {
                            // Pan viewport
                            this.pan_x += dx;
                            this.pan_y += dy;
                            this.is_fit_mode = false;
                        }
                        cx.notify();
                    }))
                    // Mouse Down: Start Pan Drag or Double Click to Toggle Fit / 1:1
                    .on_mouse_down(MouseButton::Left, cx.listener(|this, event: &MouseDownEvent, _, cx| {
                        if event.click_count == 2 {
                            if this.is_fit_mode {
                                this.zoom_1_to_1();
                            } else {
                                this.zoom_fit();
                            }
                            cx.notify();
                            return;
                        }
                        this.is_dragging = true;
                        this.drag_last_pos = (f32::from(event.position.x), f32::from(event.position.y));
                        cx.notify();
                    }))
                    // Mouse Move: Pan Displacement + Debounced Pixel Inspector
                    .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _, cx| {
                        let cur_pos = (f32::from(event.position.x), f32::from(event.position.y));
                        if this.is_dragging {
                            let dx = cur_pos.0 - this.drag_last_pos.0;
                            let dy = cur_pos.1 - this.drag_last_pos.1;
                            this.pan_x += dx;
                            this.pan_y += dy;
                            this.drag_last_pos = cur_pos;
                            this.is_fit_mode = false;
                            cx.notify();
                        }

                        // Pixel inspection logic (debounced: notify only on value change)
                        if let Some(ref decoded) = this.decoded {
                            let disp_w = decoded.width as f32 * this.scale;
                            let disp_h = decoded.height as f32 * this.scale;
                            let origin_x = this.pan_x - disp_w / 2.0;
                            let origin_y = this.pan_y - disp_h / 2.0;
                            let local_x = (cur_pos.0 - origin_x) / this.scale;
                            let local_y = (cur_pos.1 - origin_y) / this.scale;

                            let new_hover = if local_x >= 0.0
                                && local_x < decoded.width as f32
                                && local_y >= 0.0
                                && local_y < decoded.height as f32
                            {
                                let px_x = local_x as u32;
                                let px_y = local_y as u32;
                                decoded.get_pixel(px_x, px_y).map(|rgba| (px_x, px_y, rgba))
                            } else {
                                None
                            };

                            if this.hover_pixel != new_hover {
                                this.hover_pixel = new_hover;
                                cx.notify();
                            }
                        }
                    }))
                    // Mouse Up: End Pan Drag
                    .on_mouse_up(MouseButton::Left, cx.listener(|this, _, _, cx| {
                        this.is_dragging = false;
                        cx.notify();
                    }))
                    // Rendered Image Container (Centered + Scaled + Panned + Shadow/Border)
                    .child(
                        div()
                            .size_full()
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(
                                div()
                                    .relative()
                                    .left(px(pan_x))
                                    .top(px(pan_y))
                                    .when_some(active_render_img, |el, render_img| {
                                        let disp_w = (img_w as f32 * scale).round().max(1.0);
                                        let disp_h = (img_h as f32 * scale).round().max(1.0);

                                        el.w(px(disp_w))
                                            .h(px(disp_h))
                                            .shadow_md()
                                            .border_1()
                                            .border_color(theme_token("border.default"))
                                            .child(
                                                img(ImageSource::Render(render_img))
                                                    .size_full(),
                                            )
                                    })
                                    .when(self.is_loading, |el| {
                                        el.child(
                                            div()
                                                .text_sm()
                                                .text_color(theme_token("text.muted"))
                                                .child(t("image.loading")),
                                        )
                                    })
                                    .when_some(self.error_message.as_ref(), |el, err| {
                                        el.child(
                                            div()
                                                .p(px(16.0))
                                                .rounded(px(8.0))
                                                .bg(theme_token("surface.panel"))
                                                .border_1()
                                                .border_color(theme_token("border.default"))
                                                .text_sm()
                                                .text_color(theme_token("sem.error"))
                                                .child(
                                                    translate(
                                                        "image.load_failed",
                                                        &[("err", err)],
                                                    )
                                                    .unwrap_or_else(|_| err.clone()),
                                                ),
                                        )
                                    }),
                            ),
                    )
                    // Floating EXIF / Metadata Sidebar Panel (when toggled)
                    .when(self.show_exif, |el| {
                        el.child(
                            self.render_exif_panel(&exif_info, img_w, img_h, fmt_name, &file_size, cx),
                        )
                    }),
            )
            // Bottom Status Bar (Resolution, File Size, Format, Zoom Scale, Pixel Inspector)
            .child(
                div()
                    .h(px(26.0))
                    .w_full()
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .justify_between()
                    .px(px(12.0))
                    .bg(theme_token("statusbar.bg"))
                    .border_t_1()
                    .border_color(theme_token("border.default"))
                    .text_xs()
                    .text_color(theme_token("text.secondary"))
                    // Left: Dimension, Size, Color, Scale Percentage
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(10.0))
                            .child(format!("{img_w} × {img_h} px"))
                            .child("•")
                            .child(file_size)
                            .child("•")
                            .child(fmt_name)
                            .child("•")
                            .child(
                                div()
                                    .cursor_pointer()
                                    .hover(|s| s.text_color(theme_token("text.primary")))
                                    .on_mouse_down(MouseButton::Left, cx.listener(|this, _, _, cx| {
                                        if this.is_fit_mode {
                                            this.zoom_1_to_1();
                                        } else {
                                            this.zoom_fit();
                                        }
                                        cx.notify();
                                    }))
                                    .child({
                                        let pct = format!("{:.0}", scale * 100.0);
                                        if self.is_fit_mode {
                                            translate("image.status.zoom_fit", &[("pct", &pct)])
                                                .unwrap_or_else(|_| format!("{pct}%"))
                                        } else {
                                            translate("image.status.zoom", &[("pct", &pct)])
                                                .unwrap_or_else(|_| format!("{pct}%"))
                                        }
                                    }),
                            ),
                    )
                    // Right: Pixel Inspector Info
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .when_some(self.hover_pixel, |el, (x, y, rgba)| {
                                let color_hex_u32 = ((rgba[0] as u32) << 24)
                                    | ((rgba[1] as u32) << 16)
                                    | ((rgba[2] as u32) << 8)
                                    | (rgba[3] as u32);
                                el.flex()
                                    .items_center()
                                    .gap(px(6.0))
                                    .child(
                                        div()
                                            .w(px(12.0))
                                            .h(px(12.0))
                                            .rounded(px(2.0))
                                            .border_1()
                                            .border_color(theme_token("border.default"))
                                            .bg(gpui::rgba(color_hex_u32)),
                                    )
                                    .child(format!(
                                        "X: {x}  Y: {y}  RGBA: ({}, {}, {}, {})  #{:02X}{:02X}{:02X}",
                                        rgba[0], rgba[1], rgba[2], rgba[3], rgba[0], rgba[1], rgba[2]
                                    ))
                            }),
                    ),
            )
    }
}

impl ImageView {
    fn render_exif_panel(
        &self,
        exif: &ExifMetadata,
        width: u32,
        height: u32,
        format_name: &str,
        file_size: &str,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        div()
            .absolute()
            .top(px(12.0))
            .right(px(12.0))
            .w(px(280.0))
            .rounded(px(8.0))
            .bg(crate::design::color::bg_panel())
            .border_1()
            .border_color(crate::design::color::border_default())
            .shadow_md()
            .p(px(14.0))
            .flex()
            .flex_col()
            .gap(px(8.0))
            .text_xs()
            .text_color(crate::design::color::text_primary())
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .border_b_1()
                    .border_color(crate::design::color::border_default())
                    .pb(px(6.0))
                    .child(
                        div()
                            .font_weight(gpui::FontWeight::BOLD)
                            .text_sm()
                            .text_color(crate::design::color::text_primary())
                            .child(t("image.exif.title")),
                    )
                    .child(
                        div()
                            .cursor_pointer()
                            .text_color(crate::design::color::text_muted())
                            .hover(|s| s.text_color(crate::design::color::text_primary()))
                            .on_mouse_down(MouseButton::Left, cx.listener(|this, _, _, cx| {
                                this.toggle_exif(cx);
                            }))
                            .child("✕"),
                    ),
            )
            // Basic File properties
            .child(Self::exif_row(&t("image.exif.dimensions"), format!("{width} × {height} px")))
            .child(Self::exif_row(&t("image.exif.format"), format_name.to_string()))
            .child(Self::exif_row(&t("image.exif.file_size"), file_size.to_string()))
            // Camera / Lens EXIF
            .when_some(exif.camera_make.as_ref(), |el, make| {
                el.child(Self::exif_row(&t("image.exif.make"), make.clone()))
            })
            .when_some(exif.camera_model.as_ref(), |el, model| {
                el.child(Self::exif_row(&t("image.exif.model"), model.clone()))
            })
            .when_some(exif.lens_model.as_ref(), |el, lens| {
                el.child(Self::exif_row(&t("image.exif.lens"), lens.clone()))
            })
            .when_some(exif.f_number, |el, f| {
                el.child(Self::exif_row(&t("image.exif.aperture"), format!("f/{f:.1}")))
            })
            .when_some(exif.exposure_time.as_ref(), |el, exp| {
                el.child(Self::exif_row(&t("image.exif.exposure"), exp.clone()))
            })
            .when_some(exif.iso, |el, iso| {
                el.child(Self::exif_row(&t("image.exif.iso"), iso.to_string()))
            })
            .when_some(exif.focal_length, |el, fl| {
                el.child(Self::exif_row(&t("image.exif.focal_length"), format!("{fl:.1} mm")))
            })
            .when_some(exif.date_time.as_ref(), |el, dt| {
                el.child(Self::exif_row(&t("image.exif.date_taken"), dt.clone()))
            })
            .when_some(exif.software.as_ref(), |el, sw| {
                el.child(Self::exif_row(&t("image.exif.software"), sw.clone()))
            })
    }

    fn exif_row(label: &str, value: String) -> impl IntoElement {
        div()
            .flex()
            .items_center()
            .justify_between()
            .py(px(2.0))
            .child(div().text_color(crate::design::color::text_muted()).child(label.to_string()))
            .child(
                div()
                    .font_weight(gpui::FontWeight::MEDIUM)
                    .text_color(crate::design::color::text_primary())
                    .child(value),
            )
    }
}
