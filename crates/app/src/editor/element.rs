use std::hash::{Hash, Hasher};
use std::ops::Range;
use std::sync::Arc;
use std::time::Instant;

use gpui::{
    fill, point, px, relative, App, Bounds, Element, ElementInputHandler, Entity, Focusable, Font,
    GlobalElementId, IntoElement, LayoutId, Pixels, Style, TextRun, Window,
};

use super::view::{
    line_height_for_scale, scrollbar_min_thumb, EditorView, CONTENT_LEFT_PAD, GUTTER_LEFT_PAD,
    GUTTER_MARK_W,
};
use crate::color_util::theme_token;
use crate::design::typography;
use crate::editor::large_file::{minimap_bar_count, minimap_bar_width_px, MinimapBar};
use crate::scrollbar::{
    h_scrollbar_thumb_metrics, paint_scrollbar_thumb, paint_scrollbar_thumb_horizontal,
    scrollbar_width_hover_f32, ScrollbarThumb,
};
use crate::text_util::normalize_text_runs;

pub struct EditorElement {
    pub view: Entity<EditorView>,
}

impl EditorElement {
    pub fn new(view: Entity<EditorView>) -> Self {
        Self { view }
    }
}

struct PrepaintIdleGuard;

impl PrepaintIdleGuard {
    fn enter() -> Self {
        crate::idle_guard::enter_editor_prepaint();
        Self
    }
}

impl Drop for PrepaintIdleGuard {
    fn drop(&mut self) {
        crate::idle_guard::exit_editor_prepaint();
    }
}

impl IntoElement for EditorElement {
    type Element = Self;

    fn into_element(self) -> Self::Element {
        self
    }
}

#[derive(Clone)]
pub(crate) struct PrepaintLine {
    pub(crate) line_index: usize,
    pub(crate) segment_char_offset: usize,
    /// Character length of this wrap segment (avoids O(seg) `chars().count()` in paint).
    pub(crate) segment_char_count: usize,
    pub(crate) gutter: gpui::ShapedLine,
    pub(crate) content: gpui::ShapedLine,
    pub(crate) ghost: Option<gpui::ShapedLine>,
    /// Character column within segment where ghost starts (caret-aligned infill).
    pub(crate) ghost_col_in_seg: Option<usize>,
    pub(crate) indent_level: usize,
    /// Paint x relative to the content origin (wrap-off horizontal scroll).
    pub(crate) paint_origin_x: f32,
    /// Virtual row below anchor for multi-line ghost continuation.
    pub(crate) is_ghost_extra_row: bool,
}

impl PrepaintLine {
    fn with_origin(mut self, paint_origin_x: f32) -> Self {
        self.paint_origin_x = paint_origin_x;
        self
    }
}

fn content_area_bounds(bounds: Bounds<Pixels>, gutter_w: f32, minimap_w: f32) -> Bounds<Pixels> {
    let left = bounds.left() + px(gutter_w + CONTENT_LEFT_PAD);
    let width = (f32::from(bounds.size.width)
        - gutter_w
        - CONTENT_LEFT_PAD
        - minimap_w
        - scrollbar_width_hover_f32())
    .max(0.0);
    Bounds {
        origin: point(left, bounds.top()),
        size: gpui::size(px(width), bounds.size.height),
    }
}

fn content_paint_origin(bounds: Bounds<Pixels>, gutter_w: f32, paint_origin_x: f32) -> Pixels {
    bounds.left() + px(gutter_w + CONTENT_LEFT_PAD) + px(paint_origin_x)
}

fn paint_ghost_wait_spinner(
    window: &mut Window,
    caret_origin: gpui::Point<Pixels>,
    line_h: f32,
    frame: u8,
) {
    let active = theme_token("sem.ai");
    let idle = theme_token("chrome.muted");
    let cx = f32::from(caret_origin.x) + 10.0;
    let cy = f32::from(caret_origin.y) + line_h * 0.45;
    let r = 4.5;
    let dots = [(cx, cy - r), (cx + r, cy), (cx, cy + r), (cx - r, cy)];
    let frame = frame as usize % 4;
    for (i, (dx, dy)) in dots.iter().enumerate() {
        let on = i == frame;
        let s = if on { 3.6 } else { 2.2 };
        let color = if on { active } else { idle };
        window.paint_quad(fill(
            Bounds {
                origin: point(px(dx - s / 2.0), px(dy - s / 2.0)),
                size: gpui::size(px(s), px(s)),
            },
            color,
        ));
    }
}

fn shape_ghost_for_line(
    view: &EditorView,
    line_index: usize,
    segment_char_offset: usize,
    segment_char_count: usize,
    window: &mut Window,
    font: &Font,
    font_size: Pixels,
) -> Option<(gpui::ShapedLine, usize)> {
    let ghost_text = view.ghost_append_for_line(line_index)?;
    let col = view.ghost_col_in_segment(line_index, segment_char_offset, segment_char_count)?;
    let token = if view.ai_preview_active() {
        "sem.ai"
    } else {
        "chrome.muted"
    };
    let ghost_color = theme_token(token);
    let ghost_run = TextRun {
        len: ghost_text.len(),
        font: font.clone(),
        color: ghost_color,
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    let shaped = window
        .text_system()
        .shape_line(ghost_text.into(), font_size, &[ghost_run], None);
    Some((shaped, col))
}

/// Line-shape cache must not own ghost glyphs: ghost arrives without dirtying the buffer.
fn live_ghost_shape(
    view: &EditorView,
    line_index: usize,
    segment_char_offset: usize,
    segment_char_count: usize,
    window: &mut Window,
    font: &Font,
    font_size: Pixels,
) -> (Option<gpui::ShapedLine>, Option<usize>) {
    let pair = shape_ghost_for_line(
        view,
        line_index,
        segment_char_offset,
        segment_char_count,
        window,
        font,
        font_size,
    );
    (pair.as_ref().map(|(g, _)| g.clone()), pair.map(|(_, c)| c))
}

fn insert_ghost_extra_rows(
    lines: &mut Vec<PrepaintLine>,
    view: &EditorView,
    blank_gutter: &gpui::ShapedLine,
    font: &gpui::Font,
    font_size: Pixels,
    window: &mut Window,
) {
    if lines.iter().any(|l| l.is_ghost_extra_row) {
        return;
    }
    let max_chars = if view.wrap_max_chars() > 0 {
        view.wrap_max_chars()
    } else {
        80
    };
    let wide_cols = view.wide_col_ratio();
    let indent_chars = view.ghost_extra_indent_chars();
    let anchor_col_in_row = view.ghost_anchor_col_in_row();
    let (_, extra) = super::ghost::layout_wrapped_ghost(
        view.ghost_text_for_paint(),
        view.ghost_anchor_pos(),
        anchor_col_in_row,
        max_chars,
        indent_chars,
        wide_cols,
    );
    if extra.is_empty() {
        return;
    }
    let Some((anchor_line, _)) = view.ghost_anchor_pos() else {
        return;
    };
    let line_keys: Vec<(usize, bool)> = lines
        .iter()
        .map(|l| (l.line_index, l.is_ghost_extra_row))
        .collect();
    let start_insert =
        super::ghost::ghost_extra_insert_index(&line_keys, anchor_line, view.scroll_line());
    let indent_px = view.editor_char_w(window) * indent_chars as f32;
    let ghost_color = if view.ai_preview_active() {
        theme_token("sem.ai")
    } else {
        theme_token("chrome.muted")
    };
    let anchor_origin = lines
        .get(start_insert.saturating_sub(1))
        .filter(|l| !l.is_ghost_extra_row)
        .map(|l| l.paint_origin_x)
        .or_else(|| {
            lines
                .iter()
                .rev()
                .find(|l| l.line_index == anchor_line && !l.is_ghost_extra_row)
                .map(|l| l.paint_origin_x)
        })
        .unwrap_or(0.0);
    let paint_origin_x = if view.ghost_extra_flush_left() {
        0.0
    } else {
        anchor_origin + indent_px
    };
    for (offset, line_text) in extra.into_iter().enumerate() {
        let insert_pos = start_insert + offset;
        let (text_to_shape, run_len): (gpui::SharedString, usize) = if line_text.is_empty() {
            (" ".into(), 1)
        } else {
            let len = line_text.len();
            (line_text.into(), len)
        };
        let ghost_run = TextRun {
            len: run_len,
            font: font.clone(),
            color: ghost_color,
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        let shaped_ghost = window.text_system().shape_line(
            text_to_shape,
            font_size,
            &[ghost_run],
            None,
        );
        let blank_content = window.text_system().shape_line(
            " ".into(),
            font_size,
            &[TextRun {
                len: 1,
                font: font.clone(),
                color: theme_token("editor.fg"),
                background_color: None,
                underline: None,
                strikethrough: None,
            }],
            None,
        );
        lines.insert(
            insert_pos,
            PrepaintLine {
                line_index: anchor_line,
                segment_char_offset: 0,
                segment_char_count: 0,
                gutter: blank_gutter.clone(),
                content: blank_content,
                ghost: Some(shaped_ghost),
                ghost_col_in_seg: Some(0),
                indent_level: 0,
                paint_origin_x,
                is_ghost_extra_row: true,
            },
        );
    }
}

#[derive(Clone)]
pub struct PrepaintState {
    pub(crate) lines: Vec<PrepaintLine>,
    pub(crate) line_segments: std::collections::HashMap<usize, Vec<PrepaintLine>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PrepaintRebuildMode {
    None,
    Partial,
    Full,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum GutterMarkKind {
    Ai,
    Modified,
    Bookmark,
}

/// Gutter digits stay `editor.gutter.fg`. Change/bookmark state is a mark
/// in the reserved `GUTTER_MARK_W` lane (Kate/VS Code style), never a
/// recolored line number.
pub(crate) fn gutter_mark_kind(
    is_ai: bool,
    is_modified: bool,
    is_bookmark: bool,
) -> Option<GutterMarkKind> {
    if is_ai {
        Some(GutterMarkKind::Ai)
    } else if is_modified {
        Some(GutterMarkKind::Modified)
    } else if is_bookmark {
        Some(GutterMarkKind::Bookmark)
    } else {
        None
    }
}

fn gutter_mark_token(kind: GutterMarkKind) -> &'static str {
    match kind {
        GutterMarkKind::Ai => "sem.ai",
        GutterMarkKind::Modified => "sem.warn",
        GutterMarkKind::Bookmark => "accent.primary",
    }
}

fn paint_gutter_mark(
    window: &mut Window,
    gutter_left: gpui::Pixels,
    y: gpui::Pixels,
    line_h: f32,
    kind: GutterMarkKind,
) {
    let bar_w = px((GUTTER_MARK_W - 4.0).clamp(2.0, 4.0));
    let inset = px(2.0);
    window.paint_quad(gpui::fill(
        Bounds {
            origin: point(gutter_left + px(GUTTER_LEFT_PAD), y + inset),
            size: gpui::size(bar_w, px((line_h - 4.0).max(2.0))),
        },
        theme_token(gutter_mark_token(kind)),
    ));
}

fn prepaint_layout_key(view: &EditorView, bounds: &Bounds<Pixels>, font_size: Pixels) -> u64 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    // Highlight render epoch busts the frame cache when syntax colors arrive.
    // Gutter marks (bookmark/modified/ai) are painted every frame, not shaped.
    view.scroll_line.hash(&mut hasher);
    view.scroll_wrap_row().hash(&mut hasher);
    view.buffer.version().hash(&mut hasher);
    ((view.scroll_x() * 100.0).round() as i32).hash(&mut hasher);
    view.viewport_lines().hash(&mut hasher);
    (f32::from(bounds.size.width).round() as i32).hash(&mut hasher);
    (f32::from(bounds.size.height).round() as i32).hash(&mut hasher);
    (f32::from(font_size).round() as i32).hash(&mut hasher);
    view.font_scale().to_bits().hash(&mut hasher);
    view.show_whitespace.hash(&mut hasher);
    view.word_wrap_enabled().hash(&mut hasher);
    view.effective_word_wrap().hash(&mut hasher);
    view.file_scale().uses_fast_rendering().hash(&mut hasher);
    view.highlight_render_epoch().hash(&mut hasher);
    view.buffer.hex_window_start_byte().hash(&mut hasher);
    (view.gutter_width_px() as i32).hash(&mut hasher);
    // Overlay is not a buffer edit; without this stamp a cache hit paints
    // yesterday's frame and the ghost text never appears.
    view.ghost_paint_stamp().hash(&mut hasher);
    hasher.finish()
}

impl Element for EditorElement {
    type RequestLayoutState = ();
    type PrepaintState = Arc<PrepaintState>;

    fn id(&self) -> Option<gpui::ElementId> {
        Some(("editor", self.view.entity_id()).into())
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&gpui::InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let mut style = Style::default();
        style.size.width = relative(1.).into();
        style.size.height = relative(1.).into();
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&gpui::InspectorElementId>,
        bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        let _prepaint_guard = PrepaintIdleGuard::enter();
        // K5.6 resize relayout debounce (Kate kateviewinternal 16ms
        // singleShot): decide *before* any entity read-guard is held, since
        // arming the deferred notify needs `cx.update`.
        let frame_width = f32::from(bounds.size.width).round() as i32;
        let mut resize_serve_stale = false;
        self.view.update(cx, |view, cx| {
            if view.try_apply_hex_prefetch() {
                cx.notify();
            }
            resize_serve_stale = view.resize_relayout_pending(cx, frame_width);
        });
        let _frame_id = crate::perf_counters::bump_frame_id();
        let prepaint_started = Instant::now();
        self.view.update(cx, |view, _| {
            if let Some(ms) = view.take_input_to_prepaint_ms() {
                crate::perf_counters::record_input_to_prepaint_ms(ms);
            }
        });
        let scale = self.view.read(cx).font_scale();
        let line_h = line_height_for_scale(scale);
        let viewport = (bounds.size.height / px(line_h)).ceil() as usize;
        let viewport_lines = viewport.max(1);
        self.view.read(cx).set_viewport_lines(viewport_lines);
        let view = self.view.read(cx);
        let gutter_w = EditorView::compute_gutter_width(view.buffer.virtual_line_count());
        view.set_gutter_width(gutter_w);
        let char_w = view.editor_char_w(window);
        let content_width_px = (f32::from(bounds.size.width)
            - gutter_w
            - CONTENT_LEFT_PAD
            - view.minimap_width_px()
            - scrollbar_width_hover_f32())
        .max(1.0);
        view.set_content_metrics(content_width_px, char_w);
        let max_chars = (content_width_px / char_w.max(1.0)).floor().max(1.0) as usize;
        view.set_wrap_max_chars(max_chars);
        view.refresh_nowrap_extent();
        let view = self.view.read(cx);
        let font_size = px(crate::ui::style::effective_editor_font_size(scale));
        let layout_key = prepaint_layout_key(view, &bounds, font_size);
        let cached_prepaint = view.prepaint_cache_get(layout_key);
        if cached_prepaint.is_some() {
            // Layout key matches the settled width — keep it settled.
            view.note_resize_settled(frame_width);
        } else if resize_serve_stale {
            if let Some(stale) = view.prepaint_cache_last() {
                view.set_hit_test_prepaint(view.scroll_line(), std::sync::Arc::clone(&stale));
                view.mark_prepaint_finished();
                return stale;
            }
            // Nothing stale to serve (first layout ever) — lay out now.
            view.note_resize_settled(frame_width);
        }
        if let Some(cached) = cached_prepaint.as_ref() {
            match view.prepaint_rebuild_mode() {
                PrepaintRebuildMode::None => {
                    view.set_hit_test_prepaint(view.scroll_line(), Arc::clone(cached));
                    view.mark_prepaint_finished();
                    return Arc::clone(cached);
                }
                PrepaintRebuildMode::Partial | PrepaintRebuildMode::Full => {}
            }
        }
        let last_prepaint = view.prepaint_cache_last();
        let reuse_cached_lines =
            if matches!(view.prepaint_rebuild_mode(), PrepaintRebuildMode::Partial)
                && view.ghost_text_for_paint().is_none()
                && !view.ghost_in_flight()
            {
                cached_prepaint.as_ref().or(last_prepaint.as_ref())
            } else {
                None
            };

        let font = typography::editor_font(&window.text_style().font(), window.text_system());
        let gutter_fg = theme_token("editor.gutter.fg");
        let line_digits = view.buffer.virtual_line_count().to_string().len();
        let blank_gutter_len = line_digits + 1;
        let blank_gutter = window.text_system().shape_line(
            " ".repeat(blank_gutter_len).into(),
            font_size,
            &[TextRun {
                len: blank_gutter_len,
                font: font.clone(),
                color: gutter_fg,
                background_color: None,
                underline: None,
                strikethrough: None,
            }],
            None,
        );

        let max_chars = view.wrap_max_chars().max(1);
        let plan = view.prepaint_segment_plan(max_chars, view.cached_char_w());
        let fast_path = view.file_scale().uses_fast_rendering();
        let font_bits = f32::from(font_size).to_bits();
        let line_cache = view.line_shape_cache();
        line_cache.invalidate_dirty_lines(view.buffer.dirty_lines());

        let mut lines = Vec::new();
        let mut dirty_cleared = Vec::new();
        for seg in plan {
            let line_index = seg.line_index;
            let start = seg.start;
            let end = seg.end;
            let origin = seg.paint_origin_x;
            let line_dirty = view.buffer.dirty_lines().is_dirty(line_index);
            if !line_dirty {
                if let Some(cached) = reuse_cached_lines {
                    if let Some(pl) = cached.line_segments.get(&line_index).and_then(|segments| {
                        segments
                            .iter()
                            .find(|p| p.segment_char_offset == start)
                            .cloned()
                    }) {
                        // Stale empty placeholder after paste: reshape from rope.
                        if pl.segment_char_count > 0
                            || view.buffer.line_display_len(line_index) == 0
                        {
                            lines.push(pl.with_origin(origin));
                            continue;
                        }
                    }
                }
            }
            let display_line = if view.buffer.is_hex_mode() {
                line_index + view.buffer.hex_window_start_line()
            } else {
                line_index
            };
            let gutter_text = format!("{:>width$}", display_line + 1, width = line_digits);
            let gutter_run = TextRun {
                len: gutter_text.len(),
                font: font.clone(),
                color: gutter_fg,
                background_color: None,
                underline: None,
                strikethrough: None,
            };

            let line_len = view.buffer.line_display_len(line_index);
            // O(1) per-line stamps (plan Kate §3.1) — hoisted above the wrap
            // segment loop so multi-segment lines compute them once.
            // Phase K0 0.2: both stamp reads measured together; healthy
            // frames must land in histogram bucket 0 (sub-32ns).
            let stamps_started = Instant::now();
            let text_stamp = view.buffer.line_text_stamp(line_index);
            let hl_stamp = view.line_highlight_stamp(line_index);
            crate::perf_counters::record_stamp_query_ns(
                u64::try_from(stamps_started.elapsed().as_nanos()).unwrap_or(u64::MAX),
            );
            let is_first_seg = start == 0;
            let _is_last_seg = end >= line_len;
            let segment_char_offset = start;
            let seg_char_count = end.saturating_sub(start);
            let segment = view.segment_display_arc(line_index, start, end);
            let cache_key = super::line_shape_cache::line_shape_key(
                line_index,
                line_len,
                segment_char_offset,
                segment.len(),
                font_bits,
                view.show_whitespace,
                fast_path,
                hl_stamp,
                max_chars,
                text_stamp,
            );
            if !line_dirty {
                if let Some((cached, validity)) = line_cache.get_entry(cache_key) {
                    if validity == super::line_shape_cache::LineValidity::ALL {
                        let (ghost, ghost_col_in_seg) = live_ghost_shape(
                            view,
                            line_index,
                            segment_char_offset,
                            seg_char_count,
                            window,
                            &font,
                            font_size,
                        );
                        lines.push(PrepaintLine {
                            line_index,
                            segment_char_offset,
                            segment_char_count: seg_char_count,
                            gutter: cached.gutter,
                            content: cached.content,
                            ghost,
                            ghost_col_in_seg,
                            indent_level: cached.indent_level,
                            paint_origin_x: origin,
                            is_ghost_extra_row: false,
                        });
                        continue;
                    }
                    if validity.text_valid {
                        crate::perf_counters::count_shape_miss();
                        let empty_line = segment.is_empty();
                        let shape_line: gpui::SharedString = if empty_line {
                            " ".into()
                        } else {
                            segment.to_string().into()
                        };
                        let fallback_run = gpui::TextRun {
                            len: shape_line.len().max(1),
                            font: font.clone(),
                            color: theme_token("editor.fg"),
                            background_color: None,
                            underline: None,
                            strikethrough: None,
                        };
                        let runs = normalize_text_runs(
                            shape_line.as_ref(),
                            view.line_runs(
                                line_index,
                                shape_line.as_ref(),
                                segment_char_offset,
                                font.clone(),
                                empty_line,
                            ),
                            fallback_run,
                        );
                        let content = window.text_system().shape_line(
                            shape_line.clone(),
                            font_size,
                            &runs,
                            None,
                        );
                        let ghost_pair = shape_ghost_for_line(
                            view,
                            line_index,
                            segment_char_offset,
                            seg_char_count,
                            window,
                            &font,
                            font_size,
                        );
                        let ghost = ghost_pair.as_ref().map(|(g, _)| g.clone());
                        let ghost_col_in_seg = ghost_pair.map(|(_, c)| c);
                        line_cache.insert(
                            cache_key,
                            line_index,
                            super::line_shape_cache::CachedLineShape {
                                gutter: cached.gutter.clone(),
                                content: content.clone(),
                                ghost: ghost.clone(),
                                indent_level: cached.indent_level,
                            },
                        );
                        lines.push(PrepaintLine {
                            line_index,
                            segment_char_offset,
                            segment_char_count: seg_char_count,
                            gutter: cached.gutter,
                            content,
                            ghost,
                            ghost_col_in_seg,
                            indent_level: cached.indent_level,
                            paint_origin_x: origin,
                            is_ghost_extra_row: false,
                        });
                        continue;
                    }
                }
            }
            crate::perf_counters::count_shape_miss();

            let gutter_line = if is_first_seg {
                window.text_system().shape_line(
                    gutter_text.clone().into(),
                    font_size,
                    std::slice::from_ref(&gutter_run),
                    None,
                )
            } else {
                blank_gutter.clone()
            };
            let empty_line = segment.is_empty();
            let shape_line: gpui::SharedString = if empty_line {
                " ".into()
            } else {
                segment.to_string().into()
            };
            let fallback_run = gpui::TextRun {
                len: shape_line.len().max(1),
                font: font.clone(),
                color: theme_token("editor.fg"),
                background_color: None,
                underline: None,
                strikethrough: None,
            };
            let runs = normalize_text_runs(
                shape_line.as_ref(),
                view.line_runs(
                    line_index,
                    shape_line.as_ref(),
                    segment_char_offset,
                    font.clone(),
                    empty_line,
                ),
                fallback_run,
            );
            let this_seg_offset = segment_char_offset;
            let content =
                window
                    .text_system()
                    .shape_line(shape_line.clone(), font_size, &runs, None);

            let ghost_pair = shape_ghost_for_line(
                view,
                line_index,
                this_seg_offset,
                seg_char_count,
                window,
                &font,
                font_size,
            );
            let ghost = ghost_pair.as_ref().map(|(g, _)| g.clone());
            let ghost_col_in_seg = ghost_pair.map(|(_, c)| c);

            let indent_level = if is_first_seg {
                view.indent_level(line_index)
            } else {
                0
            };
            line_cache.insert(
                cache_key,
                line_index,
                super::line_shape_cache::CachedLineShape {
                    gutter: gutter_line.clone(),
                    content: content.clone(),
                    ghost: ghost.clone(),
                    indent_level,
                },
            );
            lines.push(PrepaintLine {
                line_index,
                segment_char_offset: this_seg_offset,
                segment_char_count: seg_char_count,
                gutter: gutter_line,
                content,
                ghost,
                ghost_col_in_seg,
                indent_level,
                paint_origin_x: origin,
                is_ghost_extra_row: false,
            });
            if line_dirty && dirty_cleared.last().copied() != Some(line_index) {
                dirty_cleared.push(line_index);
            }
        }

        insert_ghost_extra_rows(&mut lines, view, &blank_gutter, &font, font_size, window);

        let mut line_segments = std::collections::HashMap::new();
        for pl in &lines {
            line_segments
                .entry(pl.line_index)
                .or_insert_with(Vec::new)
                .push(pl.clone());
        }

        let state = Arc::new(PrepaintState {
            lines,
            line_segments,
        });

        let prepaint_ms = prepaint_started.elapsed().as_millis();
        crate::perf_counters::record_prepaint_ms(prepaint_ms as usize);
        if prepaint_ms >= 16 {
            photonix_logging::px_debug!(
                target: "perf",
                op = "editor.prepaint",
                phase = "ok",
                prepaint_ms,
                paint_ms = crate::perf_counters::paint_ms(),
                segments = state.lines.len(),
                buffer_lines = view.buffer.line_count(),
                file_scale = ?view.file_scale(),
                cache = "miss",
                "slow editor prepaint"
            );
        }

        view.prepaint_cache_set(layout_key, Arc::clone(&state));
        view.set_hit_test_prepaint(view.scroll_line(), Arc::clone(&state));
        view.mark_prepaint_finished();
        self.view.update(cx, |v, _| {
            for line in &dirty_cleared {
                v.clear_dirty_line(*line);
            }
            v.clear_layout_shift_after_rebuild();
        });
        state
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&gpui::InspectorElementId>,
        bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        if let Some(ms) = self.view.read(cx).take_prepaint_to_paint_ms() {
            crate::perf_counters::record_prepaint_to_paint_ms(ms);
        }
        let paint_started = std::time::Instant::now();
        let focus = self.view.read(cx).focus_handle(cx).clone();
        window.handle_input(
            &focus,
            ElementInputHandler::new(bounds, self.view.clone()),
            cx,
        );

        self.view.read(cx).set_editor_bounds(bounds);
        self.view.read(cx).set_scrollbar_bounds(Bounds {
            origin: point(
                bounds.right() - px(scrollbar_width_hover_f32()),
                bounds.top(),
            ),
            size: gpui::size(px(scrollbar_width_hover_f32()), bounds.size.height),
        });
        let minimap_w = self.view.read(cx).minimap_width_px();
        let minimap_bounds = Bounds {
            origin: point(
                bounds.right() - px(minimap_w) - px(scrollbar_width_hover_f32()),
                bounds.top(),
            ),
            size: gpui::size(px(minimap_w), bounds.size.height),
        };
        self.view.read(cx).set_minimap_bounds(minimap_bounds);

        let show_guides = self.view.read(cx).show_indent_guides;
        let guide_color = theme_token("chrome.border");
        let (line_h, cursor_line_idx, gutter_w, search_match_lines) = {
            let view = self.view.read(cx);
            let head = view.buffer.primary_selection().head();
            let (cursor_line_idx, _) = view.buffer.offset_to_line_col(head);
            (
                line_height_for_scale(view.font_scale()),
                cursor_line_idx,
                view.gutter_width_px(),
                view.search_match_lines.clone(),
            )
        };
        let current_line_bg = theme_token("list.hover").opacity(0.35);
        let search_match_line_bg = theme_token("search.match").opacity(0.28);
        let search_match_indicator = theme_token("search.match");
        let gutter_bg = theme_token("editor.gutter");
        let (ai_lines, modified_lines, bookmark_lines) = {
            let view = self.view.read(cx);
            (
                view.ai_change_lines.clone(),
                view.modified_lines.clone(),
                view.bookmark_lines.clone(),
            )
        };
        window.with_content_mask(Some(gpui::ContentMask { bounds }), |window| {
            window.paint_quad(gpui::fill(
                Bounds {
                    origin: bounds.origin,
                    size: gpui::size(px(gutter_w), bounds.size.height),
                },
                gutter_bg,
            ));
            window.paint_quad(gpui::fill(
                Bounds {
                    origin: point(bounds.left() + px(gutter_w), bounds.top()),
                    size: gpui::size(px(1.), bounds.size.height),
                },
                guide_color,
            ));

            let highlight_w = bounds.size.width - px(minimap_w) - px(scrollbar_width_hover_f32());
            for (idx, line) in prepaint.lines.iter().enumerate() {
                let y = bounds.top() + px((idx as f32) * line_h);
                if y >= bounds.bottom() {
                    break;
                }
                let is_search_match = search_match_lines
                    .as_ref()
                    .map_or(false, |range| range.contains(&line.line_index));
                if is_search_match && !line.is_ghost_extra_row {
                    window.paint_quad(gpui::fill(
                        Bounds {
                            origin: point(bounds.left(), y),
                            size: gpui::size(highlight_w, px(line_h)),
                        },
                        search_match_line_bg,
                    ));
                    window.paint_quad(gpui::fill(
                        Bounds {
                            origin: point(bounds.left(), y),
                            size: gpui::size(px(4.), px(line_h)),
                        },
                        search_match_indicator,
                    ));
                } else if line.line_index == cursor_line_idx && !line.is_ghost_extra_row {
                    window.paint_quad(gpui::fill(
                        Bounds {
                            origin: point(bounds.left(), y),
                            size: gpui::size(highlight_w, px(line_h)),
                        },
                        current_line_bg,
                    ));
                }
                if let Some(kind) = gutter_mark_kind(
                    ai_lines.contains(&line.line_index),
                    modified_lines.contains(&line.line_index),
                    bookmark_lines.contains(&line.line_index),
                ) {
                    paint_gutter_mark(window, bounds.left(), y, line_h, kind);
                }
                let gutter_x = bounds.left() + px(gutter_w)
                    - line.gutter.width
                    - px(super::view::GUTTER_RIGHT_PAD);
                line.gutter
                    .paint(point(gutter_x, y), px(line_h), window, cx)
                    .ok();
            }

            for (idx, line) in prepaint.lines.iter().enumerate() {
                let y = bounds.top() + px((idx as f32) * line_h);
                if y >= bounds.bottom() {
                    break;
                }
                if show_guides && line.indent_level > 0 {
                    for level in 1..=line.indent_level {
                        let x = bounds.left() + px(gutter_w + CONTENT_LEFT_PAD + (level as f32 * 16.0));
                        let guide_bounds = Bounds {
                            origin: point(x, y),
                            size: gpui::size(px(1.), px(line_h)),
                        };
                        window.paint_quad(gpui::fill(guide_bounds, guide_color));
                    }
                }
                let content_x = content_paint_origin(bounds, gutter_w, line.paint_origin_x);
                line.content
                    .paint_background(point(content_x, y), px(line_h), window, cx)
                    .ok();
            }

            // Word occurrences highlight overlay (same symbol / keyword as cursor / selection)
            paint_word_occurrences_overlay(
                window,
                prepaint,
                self.view.read(cx),
                bounds,
                line_h,
                gutter_w,
            );

            // Under glyphs so selection never occludes characters.
            paint_selection_overlay(
                window,
                prepaint,
                self.view.read(cx),
                bounds,
                line_h,
                gutter_w,
            );

            for (idx, line) in prepaint.lines.iter().enumerate() {
                let y = bounds.top() + px((idx as f32) * line_h);
                if y >= bounds.bottom() {
                    break;
                }
                let content_x = content_paint_origin(bounds, gutter_w, line.paint_origin_x);
                line.content
                    .paint(point(content_x, y), px(line_h), window, cx)
                    .ok();
                if let Some(ghost) = &line.ghost {
                    let ghost_x = if let Some(col_in_seg) = line.ghost_col_in_seg {
                        let byte_in_seg = self.view.read(cx).buffer.with_rope(|rope| {
                            let line_start = rope.line_to_char(line.line_index);
                            let seg_start_char = line_start + line.segment_char_offset;
                            let abs_char = seg_start_char + col_in_seg;
                            rope.char_to_byte(abs_char)
                                .saturating_sub(rope.char_to_byte(seg_start_char))
                        });
                        content_x + line.content.x_for_index(byte_in_seg)
                    } else {
                        content_x + line.content.width
                    };
                    ghost.paint(point(ghost_x, y), px(line_h), window, cx).ok();
                }
            }

            if self.view.read(cx).focus_handle(cx).is_focused(window) {
                let view = self.view.read(cx);
                let head = view.buffer.primary_selection().head();
                let (cursor_line, cursor_col) = view.buffer.offset_to_line_col(head);
                // Prefer last visual segment when caret sits on a wrap boundary.
                let local_idx = (0..prepaint.lines.len()).rev().find(|&i| {
                    let pl = &prepaint.lines[i];
                    !pl.is_ghost_extra_row && pl.line_index == cursor_line && cursor_col >= pl.segment_char_offset && {
                        let seg_len = pl.segment_char_count;
                        cursor_col <= pl.segment_char_offset + seg_len || seg_len == 0
                    }
                });
                if let Some(local_idx) = local_idx {
                    let pl = &prepaint.lines[local_idx];
                    let y = bounds.top() + px(local_idx as f32 * line_h);
                    let col_in_seg = cursor_col.saturating_sub(pl.segment_char_offset);
                    let byte_in_seg = view.buffer.with_rope(|rope| {
                        let line_start = if cursor_line < rope.len_lines() {
                            rope.line_to_char(cursor_line)
                        } else {
                            rope.len_chars()
                        };
                        let seg_start_char = line_start + pl.segment_char_offset;
                        rope.char_to_byte(seg_start_char + col_in_seg)
                            .saturating_sub(rope.char_to_byte(seg_start_char))
                    });
                    const POSITION_CACHE_CHAR_LIMIT: usize =
                        super::position_cache::POSITION_CACHE_CHAR_LIMIT;
                    let seg_char_len = pl.segment_char_count;
                    let caret_x = if seg_char_len == 1 && pl.content.text == " " {
                        px(super::position_cache::PositionCache::monospace_x(
                            col_in_seg,
                            f32::from(pl.content.width),
                        ))
                    } else if seg_char_len < POSITION_CACHE_CHAR_LIMIT {
                        let mut hasher = std::collections::hash_map::DefaultHasher::new();
                        pl.content.text.hash(&mut hasher);
                        let seg_hash = hasher.finish();
                        if let Some(cached_x) =
                            view.caret_position_cache_get(cursor_line, cursor_col, seg_hash)
                        {
                            px(cached_x)
                        } else {
                            let x = pl.content.x_for_index(byte_in_seg);
                            view.caret_position_cache_set(
                                cursor_line,
                                cursor_col,
                                seg_hash,
                                f32::from(x),
                            );
                            x
                        }
                    } else {
                        pl.content.x_for_index(byte_in_seg)
                    };
                    let x = content_paint_origin(bounds, gutter_w, pl.paint_origin_x) + caret_x;
                    if view.caret_should_paint() {
                        crate::caret::paint_caret(window, point(x, y), px(line_h));
                    }
                    if view.ghost_in_flight() {
                        paint_ghost_wait_spinner(
                            window,
                            point(x, y),
                            line_h,
                            view.ghost_spinner_frame(),
                        );
                    }
                }
            }
        });

        let view = self.view.read(cx);
        if !view.effective_word_wrap() {
            let h_max = view.h_scroll_max();
            let content = content_area_bounds(bounds, gutter_w, minimap_w);
            let track_left = content.origin.x;
            let track_width = content.size.width;
            let h_thumb = h_scrollbar_thumb_metrics(view.scroll_x(), h_max, f32::from(track_width));
            if h_thumb.scrollable {
                let bar_h = px(scrollbar_width_hover_f32());
                let h_bounds = Bounds {
                    origin: point(track_left, bounds.bottom() - bar_h),
                    size: gpui::size(track_width, bar_h),
                };
                view.set_h_scrollbar_bounds(Some(h_bounds));
                paint_scrollbar_thumb_horizontal(
                    window,
                    track_left,
                    bounds.bottom(),
                    h_thumb,
                    view.h_scrollbar_hovered(),
                );
            } else {
                view.set_h_scrollbar_bounds(None);
            }
        } else {
            view.set_h_scrollbar_bounds(None);
        }

        // Chrome last: long wrapped/nowrap glyphs can ignore the content mask.
        // An opaque lane on top is what actually keeps the bird's-eye visible.
        let (buffer_lines, viewport_lines, scroll_offset) = view.vertical_scroll_metrics();
        let max_scroll = buffer_lines.saturating_sub(viewport_lines);
        let viewport_px = f32::from(bounds.size.height);
        let scrollable = max_scroll > 0;
        let thumb_height = if scrollable {
            (viewport_px * (viewport_lines as f32 / buffer_lines as f32)).max(scrollbar_min_thumb())
        } else {
            viewport_px
        };
        let thumb_travel = (viewport_px - thumb_height).max(0.0);
        let scroll_frac = if max_scroll > 0 {
            scroll_offset as f32 / max_scroll as f32
        } else {
            0.0
        };
        paint_scrollbar_thumb(
            window,
            bounds.right(),
            bounds.top(),
            ScrollbarThumb {
                thumb_top: px(thumb_travel * scroll_frac),
                thumb_height: px(thumb_height),
                scrollable,
            },
            view.scrollbar_hovered(),
        );
        if minimap_w > 0.0 {
            view.ensure_minimap_ready();
            let bars = view.minimap_bars();
            paint_minimap(
                window,
                minimap_bounds,
                &bars,
                view.scroll_line(),
                view.virtual_line_count().max(1),
                view.viewport_lines().max(1),
                view.search_match_lines.clone(),
            );
        }

        // Persistent degraded-encoding warning bar (plan Kate §5.7): a file
        // that was force-read-only because decoding had errors must keep the
        // reason on screen — not just a transient status message.
        if view.buffer.meta().decode_degraded {
            paint_bad_encoding_bar(window, bounds, line_h, gutter_w, cx);
        }

        let paint_ms = paint_started.elapsed().as_millis();
        crate::perf_counters::record_paint_ms(paint_ms as usize);
        if paint_ms >= 16 {
            photonix_logging::px_debug!(
                target: "perf",
                op = "editor.paint",
                phase = "ok",
                paint_ms,
                prepaint_ms = crate::perf_counters::prepaint_ms(),
                segments = prepaint.lines.len(),
                "slow editor paint"
            );
        }
    }
}

fn cached_x_for_index(
    view: &super::view::EditorView,
    line: usize,
    col: usize,
    seg_hash: u64,
    shaped: &gpui::ShapedLine,
    byte_ix: usize,
) -> gpui::Pixels {
    if col < super::position_cache::POSITION_CACHE_CHAR_LIMIT {
        if let Some(x) = view.caret_position_cache_get(line, col, seg_hash) {
            return px(x);
        }
        let x = shaped.x_for_index(byte_ix);
        view.caret_position_cache_set(line, col, seg_hash, f32::from(x));
        x
    } else {
        shaped.x_for_index(byte_ix)
    }
}

fn paint_bad_encoding_bar(
    window: &mut Window,
    bounds: Bounds<Pixels>,
    line_h: f32,
    gutter_w: f32,
    cx: &mut App,
) {
    let font = typography::editor_font(&window.text_style().font(), window.text_system());
    let font_size = px(crate::ui::style::effective_editor_font_size(1.0));
    let text = photonix_i18n::t("status.bad_encoding");
    let run = TextRun {
        len: text.len(),
        font: font.clone(),
        color: theme_token("chrome.bg"),
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    let shaped = window
        .text_system()
        .shape_line(text.clone().into(), font_size, &[run], None);
    let bar_h = px(2.0 + line_h);
    let bar_bounds = Bounds {
        origin: bounds.origin,
        size: gpui::size(bounds.size.width, bar_h),
    };
    window.paint_quad(fill(bar_bounds, theme_token("sem.warn")));
    window.paint_quad(gpui::fill(
        Bounds {
            origin: point(bar_bounds.left(), bar_bounds.bottom() - px(1.)),
            size: gpui::size(bar_bounds.size.width, px(1.)),
        },
        theme_token("chrome.border"),
    ));
    let text_x = bounds.left() + px(gutter_w + super::view::CONTENT_LEFT_PAD);
    let text_y = bounds.top() + px(1.0);
    let _ = shaped.paint(point(text_x, text_y), px(line_h), window, cx);
}

fn paint_selection_overlay(
    window: &mut Window,
    prepaint: &PrepaintState,
    view: &super::view::EditorView,
    bounds: Bounds<Pixels>,
    line_h: f32,
    gutter_w: f32,
) {
    let sel = view.buffer.primary_selection().range();
    if sel.start >= sel.end {
        return;
    }
    // Selection paints under glyphs; keep alpha for extra contrast safety.
    let selection_bg = theme_token("editor.selection").opacity(0.45);
    let content_x_base = bounds.left() + px(gutter_w + CONTENT_LEFT_PAD);

    // Single rope guard for the whole overlay pass (plan Kate §4.4).
    view.buffer.with_rope(|rope| {
        for (idx, line) in prepaint.lines.iter().enumerate() {
            let line_start = if line.line_index < rope.len_lines() {
                rope.line_to_char(line.line_index)
            } else {
                rope.len_chars()
            };
            let seg_start = line_start + line.segment_char_offset;
            let seg_char_count = line.segment_char_count;
            let seg_end = seg_start + seg_char_count;
            let overlap_start = sel.start.max(seg_start);
            let overlap_end = sel.end.min(seg_end);
            if overlap_start >= overlap_end {
                continue;
            }
            let byte = |ch: usize| -> usize { rope.char_to_byte(ch.min(rope.len_chars())) };
            let rel_start = overlap_start - seg_start;
            let rel_end = overlap_end - seg_start;
            let byte_start = byte(overlap_start) - byte(seg_start);
            let byte_end = byte(overlap_end) - byte(seg_start);
            let seg_hash = {
                use std::hash::{Hash, Hasher};
                let mut hasher = std::collections::hash_map::DefaultHasher::new();
                line.content.text.hash(&mut hasher);
                hasher.finish()
            };
            let x0 = cached_x_for_index(
                view,
                line.line_index,
                rel_start,
                seg_hash,
                &line.content,
                byte_start,
            );
            let x1 = cached_x_for_index(
                view,
                line.line_index,
                rel_end,
                seg_hash,
                &line.content,
                byte_end,
            );
            let y = bounds.top() + px(idx as f32 * line_h);
            window.paint_quad(gpui::fill(
                Bounds {
                    origin: point(content_x_base + px(line.paint_origin_x) + x0, y),
                    size: gpui::size((x1 - x0).max(px(1.)), px(line_h)),
                },
                selection_bg,
            ));
        }
    });
}

fn paint_word_occurrences_overlay(
    window: &mut Window,
    prepaint: &PrepaintState,
    view: &super::view::EditorView,
    bounds: Bounds<Pixels>,
    line_h: f32,
    gutter_w: f32,
) {
    let Some(target) = view.active_word_occurrence_target() else {
        return;
    };
    if target.is_empty() {
        return;
    }

    let word_bg = theme_token("editor.word_highlight").opacity(0.70);
    let content_x_base = bounds.left() + px(gutter_w + CONTENT_LEFT_PAD);

    let mut line_matches_cache: std::collections::HashMap<usize, Vec<Range<usize>>> =
        std::collections::HashMap::new();

    view.buffer.with_rope(|rope| {
        for (idx, line) in prepaint.lines.iter().enumerate() {
            if line.is_ghost_extra_row {
                continue;
            }
            let line_start = if line.line_index < rope.len_lines() {
                rope.line_to_char(line.line_index)
            } else {
                rope.len_chars()
            };
            let seg_start = line_start + line.segment_char_offset;
            let seg_char_count = line.segment_char_count;
            let seg_end = seg_start + seg_char_count;

            let occurrences = line_matches_cache.entry(line.line_index).or_insert_with(|| {
                let line_text = view.buffer.line_cow(line.line_index);
                super::view::find_word_occurrences_in_line(&line_text, &target)
            });

            if occurrences.is_empty() {
                continue;
            }

            let byte = |ch: usize| -> usize { rope.char_to_byte(ch.min(rope.len_chars())) };
            let seg_hash = {
                use std::hash::{Hash, Hasher};
                let mut hasher = std::collections::hash_map::DefaultHasher::new();
                line.content.text.hash(&mut hasher);
                hasher.finish()
            };

            for occ in occurrences {
                let match_start = line_start + occ.start;
                let match_end = line_start + occ.end;
                let overlap_start = match_start.max(seg_start);
                let overlap_end = match_end.min(seg_end);
                if overlap_start >= overlap_end {
                    continue;
                }

                let rel_start = overlap_start - seg_start;
                let rel_end = overlap_end - seg_start;
                let byte_start = byte(overlap_start) - byte(seg_start);
                let byte_end = byte(overlap_end) - byte(seg_start);

                let x0 = cached_x_for_index(
                    view,
                    line.line_index,
                    rel_start,
                    seg_hash,
                    &line.content,
                    byte_start,
                );
                let x1 = cached_x_for_index(
                    view,
                    line.line_index,
                    rel_end,
                    seg_hash,
                    &line.content,
                    byte_end,
                );

                let y = bounds.top() + px(idx as f32 * line_h);
                window.paint_quad(gpui::fill(
                    Bounds {
                        origin: point(content_x_base + px(line.paint_origin_x) + x0, y),
                        size: gpui::size((x1 - x0).max(px(1.)), px(line_h)),
                    },
                    word_bg,
                ));
            }
        }
    });
}

fn paint_minimap(
    window: &mut Window,
    bounds: Bounds<Pixels>,
    bars: &[MinimapBar],
    scroll_line: usize,
    line_count: usize,
    viewport_lines: usize,
    search_match_lines: Option<std::ops::RangeInclusive<usize>>,
) {
    if f32::from(bounds.size.width) <= 0.0 {
        return;
    }
    window.paint_quad(fill(bounds, theme_token("sidebar.bg")));
    window.paint_quad(gpui::fill(
        Bounds {
            origin: bounds.origin,
            size: gpui::size(px(1.), bounds.size.height),
        },
        theme_token("chrome.border"),
    ));
    if bars.is_empty() {
        return;
    }
    let bar_count = bars.len().max(1);
    let row_height = f32::from(bounds.size.height) / bar_count as f32;
    let lane_left = bounds.left() + px(3.);
    let bar_color = theme_token("chrome.muted").opacity(0.85);
    for (idx, bar) in bars.iter().enumerate() {
        let width_px = minimap_bar_width_px(bar.width_frac).max(2.0);
        let y = bounds.top() + px(row_height * idx as f32);
        let bar_h = (row_height - 1.0).max(1.0);
        window.paint_quad(fill(
            Bounds {
                origin: point(lane_left, y),
                size: gpui::size(px(width_px), px(bar_h)),
            },
            bar_color,
        ));
    }
    if line_count > 0 {
        let bucket_size = if bars.len() < line_count {
            line_count.div_ceil(minimap_bar_count(line_count))
        } else {
            1
        };
        let view_start = scroll_line;
        let view_end = scroll_line + viewport_lines;
        let start_bar = view_start / bucket_size.max(1);
        let end_bar = view_end.div_ceil(bucket_size.max(1)).min(bar_count);
        let indicator_top = bounds.top() + px(row_height * start_bar as f32);
        let indicator_height = px(row_height * (end_bar.saturating_sub(start_bar).max(1) as f32));
        let indicator_color = theme_token("editor.selection").opacity(0.25);
        window.paint_quad(fill(
            Bounds {
                origin: point(bounds.left() + px(1.), indicator_top),
                size: gpui::size(bounds.size.width - px(2.), indicator_height),
            },
            indicator_color,
        ));
        if let Some(range) = search_match_lines {
            let match_color = theme_token("search.match");
            for line in range {
                let bar_idx = line / bucket_size.max(1);
                if bar_idx < bar_count {
                    let y = bounds.top() + px(row_height * bar_idx as f32);
                    let bar_h = row_height.max(2.0);
                    window.paint_quad(fill(
                        Bounds {
                            origin: point(lane_left, y),
                            size: gpui::size(bounds.size.width - px(4.), px(bar_h)),
                        },
                        match_color,
                    ));
                }
            }
        }
    }
}

#[cfg(test)]
mod gutter_mark_tests {
    use super::{gutter_mark_kind, GutterMarkKind};

    #[test]
    fn gutter_marks_prefer_ai_then_modified_then_bookmark() {
        assert_eq!(gutter_mark_kind(true, true, true), Some(GutterMarkKind::Ai));
        assert_eq!(
            gutter_mark_kind(false, true, true),
            Some(GutterMarkKind::Modified)
        );
        assert_eq!(
            gutter_mark_kind(false, false, true),
            Some(GutterMarkKind::Bookmark)
        );
        assert_eq!(gutter_mark_kind(false, false, false), None);
    }
}
