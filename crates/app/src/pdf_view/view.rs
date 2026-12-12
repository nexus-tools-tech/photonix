use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

use gpui::{
    canvas, div, img, prelude::*, px, App, Context, Entity, EventEmitter, FocusHandle, Focusable,
    ImageSource, IntoElement, KeyDownEvent, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, Render, RenderImage, ScrollHandle, Window,
};
use image::{Frame, RgbaImage};
use smallvec::SmallVec;

use photonix_i18n::{t, translate};
use photonix_pdf::{
    click_unit, extract_all_text, extract_page_text, pdf_to_markdown, MarkdownExportOptions,
    OutlineItem, PdfDocument, PdfError, PdfPageText, PdfSelection, PdfSelectionSpan, RasterPool,
    RasterRequest, RasterResult,
};

use crate::chrome::icon_button;
use crate::color_util::theme_token;
use crate::icons::{icon_sized, IconName};
use crate::inline_input::{InlineInput, InlineInputEvent};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SidebarTab {
    Outline,
    Pages,
    Search,
}

#[derive(Debug, Clone)]
pub struct PdfSearchResult {
    pub page: u32,
    pub snippet: String,
}

pub enum PdfViewEvent {
    ExportMarkdown(String),
    OpenExtractedText(String),
    OpenInHex(PathBuf),
}

pub struct PdfView {
    path: PathBuf,
    title: String,
    doc: Option<Arc<PdfDocument>>,
    raster_pool: Option<Arc<RasterPool>>,
    current_page: u32,
    total_pages: u32,
    scale: f32,
    rendered_image: Option<Arc<RenderImage>>,
    rendered_size: (f32, f32),
    is_loading: bool,
    error_message: Option<String>,
    password_required: bool,
    focus_handle: FocusHandle,
    scroll_handle: ScrollHandle,
    request_tag: u64,

    // Navigation and sidebar state
    show_sidebar: bool,
    active_sidebar_tab: SidebarTab,
    search_input: Entity<InlineInput>,
    search_query: String,
    search_results: Vec<PdfSearchResult>,
    is_searching: bool,
    toast_message: Option<(String, Instant)>,
    active_search_index: Option<usize>,
    page_highlight_rects: Vec<(f32, f32, f32, f32)>,

    // Text selection and layout state
    page_text: Option<Arc<PdfPageText>>,
    page_text_cache: std::collections::HashMap<u32, Arc<PdfPageText>>,
    selection: Option<PdfSelection>,
    selection_drag: bool,
    drag_start_pt: Option<(f32, f32)>,
    page_bounds: Option<gpui::Bounds<gpui::Pixels>>,
    actions_dismissed: Option<PdfSelection>,
}

impl Focusable for PdfView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl EventEmitter<PdfViewEvent> for PdfView {}

impl PdfView {
    pub fn new(path: PathBuf, cx: &mut Context<Self>) -> Self {
        let title = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("document.pdf")
            .to_string();

        let search_input = cx.new(|cx| InlineInput::new(cx, "pdf.search.placeholder").compact());

        cx.subscribe(
            &search_input,
            |this, input, event: &InlineInputEvent, cx| match event {
                InlineInputEvent::Changed => {
                    let q = input.read(cx).value.clone();
                    this.perform_search(&q, cx);
                }
            },
        )
        .detach();

        let mut view = Self {
            path,
            title,
            doc: None,
            raster_pool: None,
            current_page: 1,
            total_pages: 1,
            scale: 1.25,
            rendered_image: None,
            rendered_size: (0.0, 0.0),
            is_loading: true,
            error_message: None,
            password_required: false,
            focus_handle: cx.focus_handle(),
            scroll_handle: ScrollHandle::new(),
            request_tag: 1,
            show_sidebar: false,
            active_sidebar_tab: SidebarTab::Outline,
            search_input,
            search_query: String::new(),
            search_results: Vec::new(),
            is_searching: false,
            toast_message: None,
            active_search_index: None,
            page_highlight_rects: Vec::new(),
            page_text: None,
            page_text_cache: std::collections::HashMap::new(),
            selection: None,
            selection_drag: false,
            drag_start_pt: None,
            page_bounds: None,
            actions_dismissed: None,
        };

        view.load_document(None, cx);
        view
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn title(&self) -> &str {
        &self.title
    }

    pub fn current_page(&self) -> u32 {
        self.current_page
    }

    pub fn total_pages(&self) -> u32 {
        self.total_pages
    }

    pub fn load_document(&mut self, password: Option<&str>, cx: &mut Context<Self>) {
        self.is_loading = true;
        self.error_message = None;
        self.password_required = false;

        let path = self.path.clone();
        let pwd = password.map(|s| s.to_string());

        cx.spawn(async move |view, cx| {
            let res = crate::async_util::run_blocking(move || {
                if let Some(pw) = pwd {
                    PdfDocument::open_with_password(&path, &pw)
                } else {
                    PdfDocument::open(&path)
                }
            })
            .await;

            let _ = view.update(cx, |this, cx| {
                this.is_loading = false;
                match res {
                    Ok(doc) => {
                        let doc_arc = Arc::new(doc);
                        this.total_pages = doc_arc.page_count().max(1);
                        this.current_page = 1;
                        this.raster_pool = Some(Arc::new(RasterPool::new(doc_arc.clone())));
                        this.doc = Some(doc_arc);
                        this.page_text_cache.clear();
                        this.page_text = None;
                        this.selection = None;
                        this.selection_drag = false;
                        this.drag_start_pt = None;
                        this.actions_dismissed = None;
                        this.request_current_page_render(cx);
                        this.request_current_page_text(cx);
                    }
                    Err(PdfError::NeedsPassword) => {
                        this.password_required = true;
                        this.error_message = Some(t("pdf.password_required"));
                    }
                    Err(PdfError::WrongPassword) => {
                        this.password_required = true;
                        this.error_message = Some(t("pdf.wrong_password"));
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

#[inline]
fn compute_render_scale(zoom: f32) -> f32 {
    let supersample = if zoom <= 1.0 {
        1.5
    } else if zoom <= 1.5 {
        1.35
    } else if zoom <= 2.0 {
        1.2
    } else {
        1.0
    };
    (zoom * supersample).clamp(1.0, 3.5)
}

    pub fn request_current_page_render(&mut self, cx: &mut Context<Self>) {
        let Some(pool) = &self.raster_pool else {
            return;
        };

        self.is_loading = true;
        self.request_tag = self.request_tag.wrapping_add(1);
        let tag = self.request_tag;

        // Dynamic supersampling: Keep razor-sharp text without generating millions of wasteful pixels
        let render_scale = Self::compute_render_scale(self.scale);

        let req = RasterRequest {
            page: self.current_page,
            scale: render_scale,
            tag,
        };

        // Determine logical display size in pt * zoom scale
        let (page_w_pt, page_h_pt) = self
            .doc
            .as_ref()
            .and_then(|d| d.page_size(self.current_page))
            .map(|(w, h)| (w as f32, h as f32))
            .unwrap_or((595.0, 842.0));
        let logical_w = page_w_pt * self.scale;
        let logical_h = page_h_pt * self.scale;

        let pool_clone = pool.clone();
        let target_scale = render_scale;

        cx.spawn(async move |view, cx| {
            let (tx, rx) = tokio::sync::oneshot::channel::<RasterResult>();
            pool_clone.request(req, move |result| {
                let _ = tx.send(result);
            });

            if let Ok(result) = rx.await {
                let _ = view.update(cx, |this, cx| {
                    if this.request_tag == result.tag {
                        this.is_loading = false;
                        if let Some(err) = result.error {
                            this.error_message = Some(err);
                        } else if result.width > 0 && result.height > 0 {
                            if let Some(img) =
                                RgbaImage::from_raw(result.width, result.height, result.rgba)
                            {
                                // Buffer is already converted to BGRA in the background worker thread.
                                // Zero UI-thread pixel swapping overhead!
                                this.rendered_image = Some(Arc::new(RenderImage::new(
                                    SmallVec::from_elem(Frame::new(img), 1),
                                )));
                                // Logical container size downsamples high-res texture crisply
                                this.rendered_size = (logical_w, logical_h);
                                this.error_message = None;
                            }
                        }
                        cx.notify();

                        // Predictive prefetching: automatically warm up neighboring pages
                        if let Some(pool) = &this.raster_pool {
                            let curr = this.current_page;
                            let total = this.total_pages;
                            if curr < total {
                                pool.prefetch(curr + 1, target_scale);
                            }
                            if curr > 1 {
                                pool.prefetch(curr - 1, target_scale);
                            }
                            if curr + 2 <= total {
                                pool.prefetch(curr + 2, target_scale);
                            }
                        }
                    }
                });
            }
        })
        .detach();
    }

    pub fn next_page(&mut self, cx: &mut Context<Self>) {
        if self.current_page < self.total_pages {
            self.current_page += 1;
            self.selection = None;
            self.selection_drag = false;
            self.drag_start_pt = None;
            self.actions_dismissed = None;
            self.page_text = self.page_text_cache.get(&self.current_page).cloned();
            self.request_current_page_render(cx);
            self.request_current_page_text(cx);
            cx.notify();
        }
    }

    pub fn prev_page(&mut self, cx: &mut Context<Self>) {
        if self.current_page > 1 {
            self.current_page -= 1;
            self.selection = None;
            self.selection_drag = false;
            self.drag_start_pt = None;
            self.actions_dismissed = None;
            self.page_text = self.page_text_cache.get(&self.current_page).cloned();
            self.request_current_page_render(cx);
            self.request_current_page_text(cx);
            cx.notify();
        }
    }

    pub fn go_to_page(&mut self, page: u32, cx: &mut Context<Self>) {
        let p = page.clamp(1, self.total_pages);
        if self.current_page != p {
            self.current_page = p;
            self.selection = None;
            self.selection_drag = false;
            self.drag_start_pt = None;
            self.actions_dismissed = None;
            self.page_text = self.page_text_cache.get(&self.current_page).cloned();
            self.request_current_page_render(cx);
            self.request_current_page_text(cx);
            cx.notify();
        }
    }

    pub fn zoom_in(&mut self, cx: &mut Context<Self>) {
        if self.scale < 3.0 {
            self.scale = (self.scale + 0.25).min(3.0);
            self.request_current_page_render(cx);
            cx.notify();
        }
    }

    pub fn zoom_out(&mut self, cx: &mut Context<Self>) {
        if self.scale > 0.5 {
            self.scale = (self.scale - 0.25).max(0.5);
            self.request_current_page_render(cx);
            cx.notify();
        }
    }

    pub fn reset_zoom(&mut self, cx: &mut Context<Self>) {
        if (self.scale - 1.25).abs() > 0.01 {
            self.scale = 1.25;
            self.request_current_page_render(cx);
            cx.notify();
        }
    }

    pub fn trigger_export_markdown(&self, cx: &mut Context<Self>) {
        let Some(doc) = &self.doc else {
            return;
        };
        match pdf_to_markdown(doc, &MarkdownExportOptions::default()) {
            Ok(md) => {
                cx.emit(PdfViewEvent::ExportMarkdown(md));
            }
            Err(e) => {
                tracing::error!(error = %e, "Failed to export PDF to Markdown");
            }
        }
    }

    pub fn trigger_extract_text(&self, cx: &mut Context<Self>) {
        let Some(doc) = &self.doc else {
            return;
        };
        match extract_all_text(doc) {
            Ok(text) => {
                cx.emit(PdfViewEvent::OpenExtractedText(text));
            }
            Err(e) => {
                tracing::error!(error = %e, "Failed to extract text from PDF");
            }
        }
    }

    pub fn copy_current_page_text(&mut self, cx: &mut Context<Self>) {
        let Some(doc) = &self.doc else {
            return;
        };
        if let Ok(pt) = extract_page_text(doc, self.current_page) {
            let text = pt.text;
            if !text.is_empty() {
                cx.write_to_clipboard(gpui::ClipboardItem::new_string(text));
                self.toast_message = Some((t("pdf.copied_to_clipboard"), Instant::now()));
                cx.notify();
            }
        }
    }

    pub fn request_current_page_text(&mut self, cx: &mut Context<Self>) {
        let page = self.current_page;
        if let Some(cached) = self.page_text_cache.get(&page) {
            self.page_text = Some(cached.clone());
            return;
        }

        let Some(doc) = self.doc.clone() else {
            return;
        };

        cx.spawn(async move |view, cx| {
            let res = crate::async_util::run_blocking(move || {
                doc.extract_page_layout(page)
            })
            .await;

            let _ = view.update(cx, |this, cx| {
                if let Ok(layout) = res {
                    let arc_layout = Arc::new(layout);
                    this.page_text_cache.insert(page, arc_layout.clone());
                    if this.current_page == page {
                        this.page_text = Some(arc_layout);
                        cx.notify();
                    }

                    // Warm up adjacent page text layout
                    if let Some(doc) = &this.doc {
                        let doc_clone = doc.clone();
                        let next_page = page + 1;
                        if next_page <= this.total_pages && !this.page_text_cache.contains_key(&next_page) {
                            cx.spawn(async move |view, cx| {
                                let r = crate::async_util::run_blocking(move || {
                                    doc_clone.extract_page_layout(next_page)
                                })
                                .await;
                                if let Ok(l) = r {
                                    let _ = view.update(cx, |this, _| {
                                        this.page_text_cache.insert(next_page, Arc::new(l));
                                    });
                                }
                            })
                            .detach();
                        }
                    }
                }
            });
        })
        .detach();
    }

    pub fn copy_selection_or_page(&mut self, cx: &mut Context<Self>) {
        if let (Some(sel), Some(text)) = (&self.selection, &self.page_text) {
            if sel.page == self.current_page {
                let selected = sel.text(text);
                if !selected.is_empty() {
                    cx.write_to_clipboard(gpui::ClipboardItem::new_string(selected));
                    self.toast_message = Some((t("pdf.selection_copied"), Instant::now()));
                    cx.notify();
                    return;
                }
            }
        }
        self.copy_current_page_text(cx);
    }

    pub fn select_all_current_page(&mut self, cx: &mut Context<Self>) {
        if let Some(text) = &self.page_text {
            if !text.glyphs.is_empty() {
                let last = text.glyphs.len() - 1;
                self.selection = Some(PdfSelection::run(self.current_page, 0, last));
                self.selection_drag = false;
                self.drag_start_pt = None;
                self.actions_dismissed = None;
                cx.notify();
            }
        }
    }

    pub fn clear_selection(&mut self, cx: &mut Context<Self>) {
        if self.selection.is_some() || self.selection_drag {
            self.selection = None;
            self.selection_drag = false;
            self.drag_start_pt = None;
            self.actions_dismissed = None;
            cx.notify();
        }
    }

    pub fn handle_page_mouse_down(&mut self, event: &MouseDownEvent, cx: &mut Context<Self>) {
        cx.stop_propagation();
        self.actions_dismissed = None;

        let Some(bounds) = self.page_bounds else {
            return;
        };
        let Some(text) = &self.page_text else {
            return;
        };
        if text.glyphs.is_empty() {
            return;
        }

        let x = f32::from(event.position.x);
        let y = f32::from(event.position.y);
        let ox = f32::from(bounds.origin.x);
        let oy = f32::from(bounds.origin.y);
        let bw = f32::from(bounds.size.width);
        let bh = f32::from(bounds.size.height);

        let local_x = (x - ox).clamp(0.0, bw);
        let local_y = (y - oy).clamp(0.0, bh);
        let pt_x = local_x / self.scale;
        let pt_y = local_y / self.scale;

        // Shift + click: extend existing run selection
        if event.modifiers.shift {
            if let Some(mut sel) = self.selection {
                if sel.page == self.current_page {
                    if let PdfSelectionSpan::Run { anchor, .. } = sel.span {
                        if let Some(hit) = text.nearest(pt_x, pt_y) {
                            sel.span = PdfSelectionSpan::Run { anchor, head: hit };
                            self.selection = Some(sel);
                            self.selection_drag = false;
                            cx.notify();
                            return;
                        }
                    }
                }
            }
        }

        // Multi-click selection (2 = word, 3 = line, 4+ = whole page)
        if event.click_count >= 2 {
            if let Some(anchor) = text.nearest(pt_x, pt_y) {
                let clicks = event.click_count as u32;
                if let Some((first, last)) = click_unit(text, clicks, anchor) {
                    self.selection = Some(PdfSelection::run(self.current_page, first, last));
                    self.selection_drag = false;
                    self.drag_start_pt = None;
                    cx.notify();
                    return;
                }
            }
        }

        // Single click (start drag)
        if event.modifiers.alt {
            self.selection = Some(PdfSelection::column(
                self.current_page,
                [pt_x, pt_y, pt_x, pt_y],
            ));
            self.selection_drag = true;
            self.drag_start_pt = Some((pt_x, pt_y));
            cx.notify();
        } else {
            if let Some(anchor) = text.nearest(pt_x, pt_y) {
                self.selection = Some(PdfSelection::run(self.current_page, anchor, anchor));
                self.selection_drag = true;
                self.drag_start_pt = Some((pt_x, pt_y));
                cx.notify();
            }
        }
    }

    pub fn handle_page_mouse_move(&mut self, event: &MouseMoveEvent, cx: &mut Context<Self>) {
        if !self.selection_drag {
            return;
        }
        let Some(bounds) = self.page_bounds else {
            return;
        };
        let Some(text) = &self.page_text else {
            return;
        };
        if text.glyphs.is_empty() {
            return;
        }

        let local_x = (f32::from(event.position.x) - f32::from(bounds.origin.x))
            .clamp(0.0, f32::from(bounds.size.width));
        let local_y = (f32::from(event.position.y) - f32::from(bounds.origin.y))
            .clamp(0.0, f32::from(bounds.size.height));
        let pt_x = local_x / self.scale;
        let pt_y = local_y / self.scale;

        let Some(sel) = self.selection.as_mut() else {
            return;
        };
        if sel.page != self.current_page {
            return;
        }

        match &mut sel.span {
            PdfSelectionSpan::Run { head, .. } => {
                if let Some(hit) = text.nearest(pt_x, pt_y) {
                    if *head != hit {
                        *head = hit;
                        cx.notify();
                    }
                }
            }
            PdfSelectionSpan::Column { rect } => {
                rect[2] = pt_x;
                rect[3] = pt_y;
                cx.notify();
            }
        }
    }

    pub fn handle_page_mouse_up(&mut self, event: &MouseUpEvent, cx: &mut Context<Self>) {
        if !self.selection_drag {
            return;
        }
        self.selection_drag = false;

        if let (Some(sel), Some(text)) = (&self.selection, &self.page_text) {
            match sel.span {
                PdfSelectionSpan::Run { anchor, head } => {
                    if anchor == head {
                        let mut moved = false;
                        if let (Some((sx, sy)), Some(bounds)) = (self.drag_start_pt, self.page_bounds) {
                            let x = f32::from(event.position.x);
                            let y = f32::from(event.position.y);
                            let ox = f32::from(bounds.origin.x);
                            let oy = f32::from(bounds.origin.y);
                            let cur_pt_x = (x - ox) / self.scale;
                            let cur_pt_y = (y - oy) / self.scale;
                            let dist_sq = (cur_pt_x - sx).powi(2) + (cur_pt_y - sy).powi(2);
                            if dist_sq > 16.0 {
                                moved = true;
                            }
                        }
                        if !moved {
                            self.selection = None;
                        }
                    }
                }
                PdfSelectionSpan::Column { .. } => {
                    if sel.text(text).trim().is_empty() {
                        self.selection = None;
                    }
                }
            }
        }
        self.drag_start_pt = None;
        cx.notify();
    }

    pub fn handle_page_right_click(&mut self, event: &MouseDownEvent, cx: &mut Context<Self>) {
        cx.stop_propagation();
        if let (Some(sel), Some(text)) = (&self.selection, &self.page_text) {
            if sel.page == self.current_page {
                let selected = sel.text(text);
                if !selected.is_empty() {
                    self.copy_selection_or_page(cx);
                    return;
                }
            }
        }

        let Some(bounds) = self.page_bounds else {
            return;
        };
        let Some(text) = &self.page_text else {
            return;
        };
        let x = f32::from(event.position.x);
        let y = f32::from(event.position.y);
        let ox = f32::from(bounds.origin.x);
        let oy = f32::from(bounds.origin.y);
        let pt_x = (x - ox) / self.scale;
        let pt_y = (y - oy) / self.scale;

        if let Some(anchor) = text.nearest(pt_x, pt_y) {
            if let Some((first, last)) = text.word_at(anchor) {
                self.selection = Some(PdfSelection::run(self.current_page, first, last));
                self.copy_selection_or_page(cx);
            }
        }
    }

    pub fn prompt_password(&mut self, cx: &mut Context<Self>) {
        cx.spawn(async move |view, cx| {
            let pwd =
                crate::file_dialog::text_prompt_blocking("pdf.password_prompt_title", "").await;
            if let Some(pwd) = pwd {
                let _ = view.update(cx, |this, cx| {
                    this.load_document(Some(&pwd), cx);
                });
            }
        })
        .detach();
    }

    pub fn prompt_jump_page(&mut self, cx: &mut Context<Self>) {
        cx.spawn(async move |view, cx| {
            let input = crate::file_dialog::text_prompt_blocking("pdf.page_jump", "").await;
            if let Some(s) = input {
                if let Ok(num) = s.trim().parse::<u32>() {
                    let _ = view.update(cx, |this, cx| {
                        this.go_to_page(num, cx);
                    });
                }
            }
        })
        .detach();
    }

    pub fn close_sidebar(&mut self, cx: &mut Context<Self>) {
        self.show_sidebar = false;
        self.active_search_index = None;
        self.page_highlight_rects.clear();
        cx.notify();
    }

    pub fn set_sidebar_tab(&mut self, tab: SidebarTab, cx: &mut Context<Self>) {
        if self.active_sidebar_tab != tab {
            self.active_sidebar_tab = tab;
            if tab != SidebarTab::Search {
                self.active_search_index = None;
                self.page_highlight_rects.clear();
            }
            cx.notify();
        }
    }

    pub fn select_search_result(&mut self, idx: usize, cx: &mut Context<Self>) {
        if let Some(res) = self.search_results.get(idx).cloned() {
            self.active_search_index = Some(idx);
            if let Some(doc) = &self.doc {
                self.page_highlight_rects =
                    photonix_pdf::find_page_text_rects(doc, res.page, &self.search_query);
            }
            if self.current_page != res.page {
                self.go_to_page(res.page, cx);
            } else {
                cx.notify();
            }
        }
    }

    pub fn prompt_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.show_sidebar = true;
        self.active_sidebar_tab = SidebarTab::Search;
        let handle = self.search_input.read(cx).focus_handle(cx);
        window.focus(&handle);
        cx.notify();
    }

    pub fn perform_search(&mut self, query: &str, cx: &mut Context<Self>) {
        self.active_search_index = None;
        self.page_highlight_rects.clear();

        let q = query.trim().to_string();
        if q.is_empty() {
            self.search_query.clear();
            self.search_results.clear();
            self.is_searching = false;
            cx.notify();
            return;
        }
        self.search_query = q.clone();
        self.is_searching = true;
        self.search_results.clear();
        cx.notify();

        let Some(doc) = &self.doc else {
            return;
        };
        let doc_clone = doc.clone();

        cx.spawn(async move |view, cx| {
            let matches = crate::async_util::run_blocking(move || {
                let mut results = Vec::new();
                let lower_q = photonix_pdf::clean_extracted_text(&q).to_lowercase();
                if lower_q.is_empty() {
                    return results;
                }

                for page_num in 1..=doc_clone.page_count() {
                    if let Ok(pt) = extract_page_text(&doc_clone, page_num) {
                        for line in &pt.lines {
                            let clean_l = photonix_pdf::clean_extracted_text(line);
                            let lower_line = clean_l.to_lowercase();
                            if let Some(pos) = lower_line.find(&lower_q) {
                                // Character-safe snippet extraction (prevents UTF-8 slice panics)
                                let char_pos = lower_line[..pos].chars().count();
                                let char_q_len = lower_q.chars().count();
                                let line_chars: Vec<char> = clean_l.chars().collect();
                                let start = char_pos.saturating_sub(15);
                                let end = (char_pos + char_q_len + 15).min(line_chars.len());
                                let prefix = if start > 0 { "..." } else { "" };
                                let suffix = if end < line_chars.len() { "..." } else { "" };
                                let middle: String = line_chars[start..end].iter().collect();
                                let snippet = format!("{prefix}{middle}{suffix}");

                                results.push(PdfSearchResult {
                                    page: page_num,
                                    snippet,
                                });
                                if results.len() >= 100 {
                                    break;
                                }
                            }
                        }
                    }
                    if results.len() >= 100 {
                        break;
                    }
                }
                results
            })
            .await;

            let _ = view.update(cx, |this, cx| {
                this.is_searching = false;
                this.search_results = matches;
                cx.notify();
            });
        })
        .detach();
    }

    fn handle_key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if (event.keystroke.modifiers.control || event.keystroke.modifiers.platform)
            && event.keystroke.key.eq_ignore_ascii_case("c")
        {
            self.copy_selection_or_page(cx);
            return;
        }
        if (event.keystroke.modifiers.control || event.keystroke.modifiers.platform)
            && event.keystroke.key.eq_ignore_ascii_case("a")
        {
            self.select_all_current_page(cx);
            return;
        }
        if (event.keystroke.modifiers.control || event.keystroke.modifiers.platform)
            && event.keystroke.key.eq_ignore_ascii_case("f")
        {
            self.prompt_search(window, cx);
            return;
        }
        if (event.keystroke.modifiers.control || event.keystroke.modifiers.platform)
            && event.keystroke.modifiers.shift
            && event.keystroke.key.eq_ignore_ascii_case("m")
        {
            self.trigger_export_markdown(cx);
            return;
        }
        if (event.keystroke.modifiers.control || event.keystroke.modifiers.platform)
            && (event.keystroke.key == "0")
        {
            self.reset_zoom(cx);
            return;
        }
        match event.keystroke.key.as_str() {
            "pageup" | "left" | "up" => {
                self.prev_page(cx);
            }
            "pagedown" | "right" | "down" => {
                self.next_page(cx);
            }
            "+" | "=" => {
                self.zoom_in(cx);
            }
            "-" => {
                self.zoom_out(cx);
            }
            "escape" => {
                if self.selection.is_some() {
                    self.clear_selection(cx);
                    return;
                }
                if self.show_sidebar {
                    self.close_sidebar(cx);
                }
            }
            _ => {}
        }
    }
}

impl Render for PdfView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let current_page = self.current_page;
        let total_pages = self.total_pages;
        let zoom_pct = (self.scale * 100.0).round() as u32;
        let has_selection = self.selection.as_ref().map_or(false, |s| s.page == current_page);

        div()
            .track_focus(&self.focus_handle)
            .size_full()
            .flex()
            .flex_col()
            .bg(theme_token("editor.bg"))
            .on_key_down(cx.listener(|this, event, window, cx| {
                this.handle_key_down(event, window, cx);
            }))
            .on_scroll_wheel(cx.listener(|this, event: &gpui::ScrollWheelEvent, _, cx| {
                if event.modifiers.control || event.modifiers.platform {
                    let dy = event.delta.pixel_delta(px(16.0)).y;
                    if dy > px(0.0) {
                        this.zoom_in(cx);
                    } else if dy < px(0.0) {
                        this.zoom_out(cx);
                    }
                }
            }))
            // Top Toolbar
            .child(
                div()
                    .h(px(40.))
                    .w_full()
                    .flex()
                    .items_center()
                    .justify_between()
                    .px_3()
                    .bg(theme_token("chrome.bar"))
                    .border_b_1()
                    .border_color(theme_token("chrome.border"))
                    // Left toolbar: Sidebar toggle + Document title
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(
                                icon_button(IconName::ListTree, t("pdf.sidebar.title"))
                                    .id("pdf-toggle-sidebar")
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|this, _, _, cx| {
                                            if this.show_sidebar {
                                                this.close_sidebar(cx);
                                            } else {
                                                this.show_sidebar = true;
                                                cx.notify();
                                            }
                                        }),
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .text_sm()
                                    .font_weight(gpui::FontWeight::MEDIUM)
                                    .child(icon_sized(
                                        IconName::FileTypeDoc,
                                        crate::ui::metrics::icon_md(),
                                        theme_token("accent.primary"),
                                    ))
                                    .child(self.title.clone()),
                            ),
                    )
                    // Center toolbar: Navigation & Zoom
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            // Prev page
                            .child(
                                icon_button(IconName::ChevronLeft, t("pdf.prev_page"))
                                    .id("pdf-prev-page")
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|this, _, _, cx| {
                                            this.prev_page(cx);
                                        }),
                                    ),
                            )
                            // Page indicator (clickable to jump)
                            .child(
                                div()
                                    .px_2()
                                    .py_1()
                                    .rounded_md()
                                    .text_xs()
                                    .font_weight(gpui::FontWeight::MEDIUM)
                                    .hover(|s| s.bg(theme_token("list.hover")))
                                    .cursor_pointer()
                                    .child(format!("{current_page} / {total_pages}"))
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|this, _, _, cx| {
                                            this.prompt_jump_page(cx);
                                        }),
                                    ),
                            )
                            // Next page
                            .child(
                                icon_button(IconName::ChevronRight, t("pdf.next_page"))
                                    .id("pdf-next-page")
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|this, _, _, cx| {
                                            this.next_page(cx);
                                        }),
                                    ),
                            )
                            // Divider
                            .child(
                                div()
                                    .w(px(1.))
                                    .h(px(16.))
                                    .bg(theme_token("chrome.border"))
                                    .mx_1(),
                            )
                            // Zoom out
                            .child(
                                icon_button(IconName::Minimize, t("pdf.zoom_out"))
                                    .id("pdf-zoom-out")
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|this, _, _, cx| {
                                            this.zoom_out(cx);
                                        }),
                                    ),
                            )
                            // Zoom reset
                            .child(
                                div()
                                    .px_1()
                                    .py_0p5()
                                    .rounded_md()
                                    .text_xs()
                                    .cursor_pointer()
                                    .hover(|s| s.bg(theme_token("list.hover")))
                                    .child(format!("{zoom_pct}%"))
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|this, _, _, cx| {
                                            this.reset_zoom(cx);
                                        }),
                                    ),
                            )
                            // Zoom in
                            .child(
                                icon_button(IconName::Plus, t("pdf.zoom_in"))
                                    .id("pdf-zoom-in")
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|this, _, _, cx| {
                                            this.zoom_in(cx);
                                        }),
                                    ),
                            ),
                    )
                    // Right toolbar: Search, Copy & Markdown export (icon buttons with hover tooltips)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1()
                            // Copy button (copies selection if selected, or current page text)
                            .child(
                                icon_button(
                                    IconName::Copy,
                                    if has_selection {
                                        t("pdf.copy_selection")
                                    } else {
                                        t("action.copy")
                                    },
                                )
                                .id("pdf-btn-copy")
                                .when(has_selection, |s| {
                                    s.bg(theme_token("list.selected"))
                                        .border_1()
                                        .border_color(theme_token("accent.primary").opacity(0.4))
                                })
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(|this, _, _, cx| {
                                        this.copy_selection_or_page(cx);
                                    }),
                                ),
                            )
                            // Search icon button
                            .child(
                                icon_button(IconName::Search, t("pdf.sidebar.search"))
                                    .id("pdf-btn-search")
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|this, _, window, cx| {
                                            this.prompt_search(window, cx);
                                        }),
                                    ),
                            )
                            // Export Markdown icon button
                            .child(
                                icon_button(IconName::FileOutput, t("pdf.export_markdown"))
                                    .id("pdf-btn-export-markdown")
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|this, _, _, cx| {
                                            this.trigger_export_markdown(cx);
                                        }),
                                    ),
                            ),
                    ),
            )
            // Body container: Sidebar + Viewport
            .child(
                div()
                    .flex_1()
                    .w_full()
                    .flex()
                    .flex_row()
                    .overflow_hidden()
                    // Optional Sidebar
                    .when(self.show_sidebar, |el| el.child(self.render_sidebar(cx)))
                    // Main canvas viewport
                    .child(
                        div()
                            .id("pdf-viewport")
                            .flex_1()
                            .w_full()
                            .overflow_y_scroll()
                            .track_scroll(&self.scroll_handle)
                            .p_6()
                            .flex()
                            .flex_col()
                            .items_center()
                            .justify_start()
                            .relative()
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _, _, cx| {
                                    if !this.selection_drag {
                                        this.clear_selection(cx);
                                    }
                                }),
                            )
                            .on_mouse_move(
                                cx.listener(|this, event: &gpui::MouseMoveEvent, _, cx| {
                                    if this.selection_drag {
                                        this.handle_page_mouse_move(event, cx);
                                    }
                                }),
                            )
                            .on_mouse_up(
                                MouseButton::Left,
                                cx.listener(|this, event: &gpui::MouseUpEvent, _, cx| {
                                    if this.selection_drag {
                                        this.handle_page_mouse_up(event, cx);
                                    }
                                }),
                            )
                            .child(if self.password_required {
                                // Password prompt view
                                div()
                                    .p_6()
                                    .rounded_xl()
                                    .bg(theme_token("chrome.bar"))
                                    .border_1()
                                    .border_color(theme_token("chrome.border"))
                                    .flex()
                                    .flex_col()
                                    .items_center()
                                    .gap_3()
                                    .child(
                                        div()
                                            .text_base()
                                            .font_weight(gpui::FontWeight::SEMIBOLD)
                                            .child(t("pdf.password_prompt_title")),
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(theme_token("chrome.muted"))
                                            .child(t("pdf.password_prompt_desc")),
                                    )
                                    .child(
                                        div()
                                            .w_64()
                                            .px_3()
                                            .py_2()
                                            .rounded_md()
                                            .bg(theme_token("button.secondary.bg"))
                                            .hover(|s| {
                                                s.bg(theme_token("button.secondary.hover_bg"))
                                            })
                                            .cursor_pointer()
                                            .text_center()
                                            .text_sm()
                                            .child(t("pdf.password_prompt_title"))
                                            .on_mouse_down(
                                                MouseButton::Left,
                                                cx.listener(|this, _, _, cx| {
                                                    this.prompt_password(cx);
                                                }),
                                            ),
                                    )
                                    .into_any_element()
                            } else if let Some(err) = &self.error_message {
                                // Error view + Degrade to Hex View
                                div()
                                    .p_6()
                                    .rounded_xl()
                                    .bg(theme_token("chrome.bar"))
                                    .border_1()
                                    .border_color(theme_token("chrome.border"))
                                    .flex()
                                    .flex_col()
                                    .items_center()
                                    .gap_3()
                                    .child(
                                        div()
                                            .text_sm()
                                            .text_color(theme_token("status.error"))
                                            .child(err.clone()),
                                    )
                                    .child(
                                        div()
                                            .px_4()
                                            .py_2()
                                            .rounded_md()
                                            .bg(theme_token("button.secondary.bg"))
                                            .hover(|s| {
                                                s.bg(theme_token("button.secondary.hover_bg"))
                                            })
                                            .cursor_pointer()
                                            .text_sm()
                                            .child(t("pdf.open_in_hex"))
                                            .on_mouse_down(
                                                MouseButton::Left,
                                                cx.listener(|this, _, _, cx| {
                                                    cx.emit(PdfViewEvent::OpenInHex(
                                                        this.path.clone(),
                                                    ));
                                                }),
                                            ),
                                    )
                                    .into_any_element()
                            } else if let Some(render_img) = &self.rendered_image {
                                // Rendered Page image container (sized to logical pixels for crisp downsampling)
                                let (w, h) = self.rendered_size;
                                let show_highlights = self.show_sidebar
                                    && self.active_sidebar_tab == SidebarTab::Search
                                    && self.active_search_index.is_some()
                                    && !self.page_highlight_rects.is_empty();

                                let selection_rects: Vec<[f32; 4]> = if let (Some(sel), Some(text)) = (&self.selection, &self.page_text) {
                                    if sel.page == self.current_page {
                                        sel.rects(text)
                                    } else {
                                        Vec::new()
                                    }
                                } else {
                                    Vec::new()
                                };
                                let has_selection = !selection_rects.is_empty();

                                div()
                                    .flex()
                                    .flex_col()
                                    .items_center()
                                    .child(
                                        div()
                                            .w(px(w))
                                            .h(px(h))
                                            .rounded_lg()
                                            .shadow_lg()
                                            .bg(theme_token("editor.bg"))
                                            .border_1()
                                            .border_color(theme_token("chrome.border"))
                                            .overflow_hidden()
                                            .relative()
                                            .cursor(gpui::CursorStyle::IBeam)
                                            .child(
                                                canvas(
                                                    {
                                                        let entity = cx.entity().clone();
                                                        move |bounds, _, cx| {
                                                            let _ = entity.update(cx, |this, _| {
                                                                this.page_bounds = Some(bounds);
                                                            });
                                                        }
                                                    },
                                                    |_, _, _, _| {},
                                                )
                                                .size_full()
                                                .absolute(),
                                            )
                                            .child(
                                                img(ImageSource::Render(render_img.clone()))
                                                    .size_full(),
                                            )
                                            .when(show_highlights, |el| {
                                                el.children(self.page_highlight_rects.iter().map(|rect| {
                                                    div()
                                                        .absolute()
                                                        .left(px(rect.0 * self.scale))
                                                        .top(px(rect.1 * self.scale))
                                                        .w(px(rect.2 * self.scale))
                                                        .h(px(rect.3 * self.scale))
                                                        .bg(gpui::hsla(48.0 / 360.0, 1.0, 0.5, 0.40))
                                                        .border_1()
                                                        .border_color(gpui::hsla(45.0 / 360.0, 1.0, 0.40, 0.85))
                                                        .rounded_xs()
                                                }))
                                            })
                                            .when(has_selection, |el| {
                                                el.children(selection_rects.iter().map(|rect| {
                                                    let rx = rect[0].min(rect[2]) * self.scale;
                                                    let ry = rect[1].min(rect[3]) * self.scale;
                                                    let rw = (rect[2] - rect[0]).abs() * self.scale;
                                                    let rh = (rect[3] - rect[1]).abs() * self.scale;
                                                    div()
                                                        .absolute()
                                                        .left(px(rx))
                                                        .top(px(ry))
                                                        .w(px(rw.max(2.0)))
                                                        .h(px(rh.max(2.0)))
                                                        .bg(theme_token("accent.primary").opacity(0.32))
                                                        .border_1()
                                                        .border_color(theme_token("accent.primary").opacity(0.60))
                                                        .rounded_xs()
                                                }))
                                            })
                                            .when(has_selection && !self.selection_drag && self.actions_dismissed != self.selection, |el| {
                                                if let Some(last_rect) = selection_rects.last() {
                                                    let rx = last_rect[0].min(last_rect[2]) * self.scale;
                                                    let ry = last_rect[3].max(last_rect[1]) * self.scale + 6.0;
                                                    let pill_x = rx.clamp(8.0, (w - 120.0).max(8.0));
                                                    let pill_y = if ry + 36.0 < h {
                                                        ry
                                                    } else {
                                                        (last_rect[1].min(last_rect[3]) * self.scale - 38.0).max(8.0)
                                                    };
                                                    el.child(
                                                        div()
                                                            .absolute()
                                                            .left(px(pill_x))
                                                            .top(px(pill_y))
                                                            .shadow_lg()
                                                            .rounded_lg()
                                                            .bg(theme_token("chrome.bar"))
                                                            .border_1()
                                                            .border_color(theme_token("chrome.border"))
                                                            .px_2()
                                                            .py_1()
                                                            .flex()
                                                            .items_center()
                                                            .gap_1p5()
                                                            .cursor_pointer()
                                                            .hover(|s| s.bg(theme_token("list.hover")))
                                                            .child(icon_sized(
                                                                IconName::Copy,
                                                                crate::ui::metrics::icon_sm(),
                                                                theme_token("accent.primary"),
                                                            ))
                                                            .child(
                                                                div()
                                                                    .text_xs()
                                                                    .font_weight(gpui::FontWeight::MEDIUM)
                                                                    .text_color(theme_token("fg.primary"))
                                                                    .child(t("action.copy")),
                                                            )
                                                            .child(
                                                                div()
                                                                    .text_xs()
                                                                    .text_color(theme_token("chrome.muted"))
                                                                    .child("Ctrl+C"),
                                                            )
                                                            .on_mouse_down(
                                                                MouseButton::Left,
                                                                cx.listener(|this, _, _, cx| {
                                                                    cx.stop_propagation();
                                                                    this.copy_selection_or_page(cx);
                                                                    this.actions_dismissed = this.selection;
                                                                }),
                                                            ),
                                                    )
                                                } else {
                                                    el
                                                }
                                            })
                                            .on_mouse_down(
                                                MouseButton::Left,
                                                cx.listener(|this, event: &gpui::MouseDownEvent, _, cx| {
                                                    this.handle_page_mouse_down(event, cx);
                                                }),
                                            )
                                            .on_mouse_down(
                                                MouseButton::Right,
                                                cx.listener(|this, event: &gpui::MouseDownEvent, _, cx| {
                                                    this.handle_page_right_click(event, cx);
                                                }),
                                            )
                                            .on_mouse_move(
                                                cx.listener(|this, event: &gpui::MouseMoveEvent, _, cx| {
                                                    this.handle_page_mouse_move(event, cx);
                                                }),
                                            )
                                            .on_mouse_up(
                                                MouseButton::Left,
                                                cx.listener(|this, event: &gpui::MouseUpEvent, _, cx| {
                                                    this.handle_page_mouse_up(event, cx);
                                                }),
                                            )
                                            .on_mouse_up_out(
                                                MouseButton::Left,
                                                cx.listener(|this, event: &gpui::MouseUpEvent, _, cx| {
                                                    this.handle_page_mouse_up(event, cx);
                                                }),
                                            ),
                                    )
                                    .into_any_element()
                            } else {
                                // Loading skeleton
                                div()
                                    .p_8()
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .text_sm()
                                    .text_color(theme_token("chrome.muted"))
                                    .child(t("pdf.loading"))
                                    .into_any_element()
                            })
                            // Floating toast notification (e.g. copied to clipboard)
                            .when_some(self.toast_message.as_ref(), |el, (msg, instant)| {
                                if instant.elapsed().as_secs() < 3 {
                                    el.child(
                                        div()
                                            .absolute()
                                            .bottom_6()
                                            .px_4()
                                            .py_2()
                                            .rounded_full()
                                            .bg(theme_token("chrome.bar"))
                                            .border_1()
                                            .border_color(theme_token("accent.primary"))
                                            .text_xs()
                                            .font_weight(gpui::FontWeight::MEDIUM)
                                            .shadow_md()
                                            .child(msg.clone()),
                                    )
                                } else {
                                    el
                                }
                            }),
                    ),
            )
    }
}

impl PdfView {
    fn render_sidebar(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let active_tab = self.active_sidebar_tab;
        let is_searching = self.is_searching;
        let total_pages = self.total_pages;

        div()
            .w(px(280.))
            .h_full()
            .bg(theme_token("chrome.bar"))
            .border_r_1()
            .border_color(theme_token("chrome.border"))
            .flex()
            .flex_col()
            // Sidebar Header
            .child(
                div()
                    .h(px(36.))
                    .px_3()
                    .flex()
                    .items_center()
                    .justify_between()
                    .border_b_1()
                    .border_color(theme_token("chrome.border"))
                    .child(
                        div()
                            .text_xs()
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .child(t("pdf.sidebar.title")),
                    )
                    .child(
                        icon_button(IconName::Close, t("action.close"))
                            .id("pdf-close-sidebar")
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _, _, cx| {
                                    this.close_sidebar(cx);
                                }),
                            ),
                    ),
            )
            // Sidebar Tab selector (icon buttons with tooltips)
            .child(
                div()
                    .h(px(36.))
                    .px_2()
                    .flex()
                    .items_center()
                    .gap_1p5()
                    .border_b_1()
                    .border_color(theme_token("chrome.border"))
                    // Outline tab
                    .child(
                        icon_button(IconName::ListTree, t("pdf.sidebar.outline"))
                            .id("pdf-tab-outline")
                            .when(active_tab == SidebarTab::Outline, |s| {
                                s.bg(theme_token("list.selected"))
                                    .border_1()
                                    .border_color(theme_token("accent.primary").opacity(0.4))
                            })
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _, _, cx| {
                                    this.set_sidebar_tab(SidebarTab::Outline, cx);
                                }),
                            ),
                    )
                    // Pages tab
                    .child(
                        icon_button(IconName::Files, t("pdf.sidebar.pages"))
                            .id("pdf-tab-pages")
                            .when(active_tab == SidebarTab::Pages, |s| {
                                s.bg(theme_token("list.selected"))
                                    .border_1()
                                    .border_color(theme_token("accent.primary").opacity(0.4))
                            })
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _, _, cx| {
                                    this.set_sidebar_tab(SidebarTab::Pages, cx);
                                }),
                            ),
                    )
                    // Search tab
                    .child(
                        icon_button(IconName::Search, t("pdf.sidebar.search"))
                            .id("pdf-tab-search")
                            .when(active_tab == SidebarTab::Search, |s| {
                                s.bg(theme_token("list.selected"))
                                    .border_1()
                                    .border_color(theme_token("accent.primary").opacity(0.4))
                            })
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _, _, cx| {
                                    this.set_sidebar_tab(SidebarTab::Search, cx);
                                }),
                            ),
                    ),
            )
            // Sidebar Content
            .child(
                div()
                    .id("pdf-sidebar-content")
                    .flex_1()
                    .overflow_y_scroll()
                    .p_2()
                    .child(match active_tab {
                        SidebarTab::Outline => self.render_outline_list(cx).into_any_element(),
                        SidebarTab::Pages => {
                            let current_page = self.current_page;
                            div()
                                .flex()
                                .flex_col()
                                .gap_1()
                                .children((1..=total_pages).map(|p| {
                                    let is_current = p == current_page;
                                    div()
                                        .px_3()
                                        .py_1p5()
                                        .rounded_md()
                                        .text_xs()
                                        .cursor_pointer()
                                        .when(is_current, |s| {
                                            s.bg(theme_token("list.selected"))
                                                .text_color(theme_token("accent.primary"))
                                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                                .border_1()
                                                .border_color(theme_token("accent.primary").opacity(0.4))
                                        })
                                        .when(!is_current, |s| {
                                            s.text_color(theme_token("fg.primary"))
                                                .hover(|s| s.bg(theme_token("list.hover")))
                                        })
                                        .child(
                                            translate("pdf.page_label", &[("page", &p.to_string())])
                                                .unwrap_or_else(|_| p.to_string()),
                                        )
                                        .on_mouse_down(
                                            MouseButton::Left,
                                            cx.listener(move |this, _, _, cx| {
                                                this.go_to_page(p, cx);
                                            }),
                                        )
                                }))
                                .into_any_element()
                        }
                        SidebarTab::Search => {
                            let results_count = self.search_results.len();
                            div()
                                .flex()
                                .flex_col()
                                .gap_2()
                                // Embedded native search input row with clear icon button
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap_1()
                                        .w_full()
                                        .child(
                                            div()
                                                .flex_1()
                                                .child(self.search_input.clone()),
                                        )
                                        .when(!self.search_query.is_empty(), |el| {
                                            el.child(
                                                icon_button(IconName::Close, t("action.clear"))
                                                    .id("pdf-search-clear")
                                                    .on_mouse_down(
                                                        MouseButton::Left,
                                                        cx.listener(|this, _, _, cx| {
                                                            this.search_input.update(cx, |input, _| {
                                                                 input.clear();
                                                            });
                                                            this.perform_search("", cx);
                                                        }),
                                                    ),
                                            )
                                        }),
                                )
                                .when(is_searching, |el| {
                                    el.child(
                                        div()
                                            .p_3()
                                            .text_xs()
                                            .text_color(theme_token("chrome.muted"))
                                            .child(t("pdf.loading")),
                                    )
                                })
                                .when(!is_searching && !self.search_query.is_empty(), |el| {
                                    el.child(
                                        div()
                                            .px_1()
                                            .text_xs()
                                            .text_color(theme_token("chrome.muted"))
                                            .child(if results_count == 0 {
                                                t("pdf.search.no_matches")
                                            } else {
                                                translate(
                                                    "pdf.search.results_count",
                                                    &[("count", &results_count.to_string())],
                                                )
                                                .unwrap_or_else(|_| results_count.to_string())
                                            }),
                                    )
                                })
                                .children(self.search_results.clone().into_iter().enumerate().map(|(idx, res)| {
                                    let is_selected = self.active_search_index == Some(idx);
                                    div()
                                        .px_3()
                                        .py_2()
                                        .rounded_md()
                                        .cursor_pointer()
                                        .border_1()
                                        .when(is_selected, |s| {
                                            s.bg(theme_token("list.selected"))
                                                .border_color(theme_token("accent.primary"))
                                        })
                                        .when(!is_selected, |s| {
                                            s.bg(theme_token("chrome.bar"))
                                                .border_color(theme_token("chrome.border").opacity(0.4))
                                                .hover(|h| h.bg(theme_token("list.hover")).border_color(theme_token("chrome.border")))
                                        })
                                        .flex()
                                        .flex_col()
                                        .gap_1()
                                        .child(
                                            div()
                                                .flex()
                                                .items_center()
                                                .justify_between()
                                                .child(
                                                    div()
                                                        .text_xs()
                                                        .font_weight(gpui::FontWeight::SEMIBOLD)
                                                        .text_color(theme_token("accent.primary"))
                                                        .child(
                                                            translate(
                                                                "pdf.page_label",
                                                                &[("page", &res.page.to_string())],
                                                            )
                                                            .unwrap_or_else(|_| res.page.to_string()),
                                                        ),
                                                )
                                                .when(is_selected, |el| {
                                                    el.child(
                                                        div()
                                                            .text_xs()
                                                            .text_color(theme_token("accent.primary"))
                                                            .font_weight(gpui::FontWeight::BOLD)
                                                            .child("●"),
                                                    )
                                                }),
                                        )
                                        .child(render_search_snippet(&res.snippet, &self.search_query))
                                        .on_mouse_down(
                                            MouseButton::Left,
                                            cx.listener(move |this, _, _, cx| {
                                                this.select_search_result(idx, cx);
                                            }),
                                        )
                                }))
                                .into_any_element()
                        }
                    }),
            )
    }

    fn render_outline_list(&self, cx: &mut Context<Self>) -> gpui::Div {
        let outlines: Vec<OutlineItem> = self
            .doc
            .as_ref()
            .map(|d| d.outlines().to_vec())
            .unwrap_or_default();

        if outlines.is_empty() {
            return div()
                .p_4()
                .text_xs()
                .text_color(theme_token("chrome.muted"))
                .child(t("pdf.sidebar.no_outline"));
        }

        let current_page = self.current_page;
        div()
            .flex()
            .flex_col()
            .gap_1()
            .children(outlines.into_iter().map(|item| {
                let page = item.page.unwrap_or(1);
                let level = item.level.min(4) as f32;
                let is_current = page == current_page;
                div()
                    .pl(px(level * 12.0 + 4.0))
                    .pr_2()
                    .py_1()
                    .rounded_md()
                    .text_xs()
                    .cursor_pointer()
                    .when(is_current, |s| {
                        s.bg(theme_token("list.selected"))
                            .text_color(theme_token("accent.primary"))
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                    })
                    .when(!is_current, |s| {
                        s.text_color(theme_token("fg.primary"))
                            .hover(|s| s.bg(theme_token("list.hover")))
                    })
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .flex_1()
                            .overflow_hidden()
                            .child(item.title),
                    )
                    .child(
                        div()
                            .text_color(theme_token("chrome.muted"))
                            .text_xs()
                            .child(format!("{page}")),
                    )
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _, _, cx| {
                            this.go_to_page(page, cx);
                        }),
                    )
            }))
    }
}

fn render_search_snippet(snippet: &str, query: &str) -> gpui::Div {
    let q = query.trim();
    if q.is_empty() {
        return div()
            .text_xs()
            .text_color(theme_token("fg.primary"))
            .child(snippet.to_string());
    }

    let snip_lower = snippet.to_lowercase();
    let q_lower = q.to_lowercase();

    let mut spans: Vec<gpui::AnyElement> = Vec::new();
    let mut last_idx = 0;

    let push_chunked = |out: &mut Vec<gpui::AnyElement>, text: &str| {
        if text.is_empty() {
            return;
        }
        let chars: Vec<char> = text.chars().collect();
        for chunk in chars.chunks(6) {
            let chunk_s: String = chunk.iter().collect();
            out.push(
                div()
                    .text_xs()
                    .text_color(theme_token("fg.primary"))
                    .child(chunk_s)
                    .into_any_element(),
            );
        }
    };

    while let Some(rel_idx) = snip_lower[last_idx..].find(&q_lower) {
        let match_start = last_idx + rel_idx;
        let match_end = match_start + q_lower.len();

        if match_start > last_idx {
            push_chunked(&mut spans, &snippet[last_idx..match_start]);
        }

        spans.push(
            div()
                .px_0p5()
                .rounded_xs()
                .bg(gpui::hsla(48.0 / 360.0, 1.0, 0.5, 0.45))
                .text_color(gpui::hsla(35.0 / 360.0, 1.0, 0.15, 1.0))
                .font_weight(gpui::FontWeight::BOLD)
                .text_xs()
                .child(snippet[match_start..match_end].to_string())
                .into_any_element(),
        );

        last_idx = match_end;
    }

    if last_idx < snippet.len() {
        push_chunked(&mut spans, &snippet[last_idx..]);
    }

    div().flex().flex_wrap().items_center().children(spans)
}
