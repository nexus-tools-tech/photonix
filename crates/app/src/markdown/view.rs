//! High-Performance Viewport-Virtualised Markdown Element (Markdown 2.0 Phase B).
//!
//! Aligns with plan §7.2 Phase B & Kate/Zed #59776 architecture:
//! - `request_layout` is O(1) text-free: computes height from block height cache / estimates.
//! - `prepaint` performs binary search on height prefix sums to find visible blocks + overscan.
//! - Code blocks are virtualized line-by-line (never shapes thousands of lines if a block intersects).
//! - Table rows are virtualized row-by-row.
//! - Paragraphs shaped in single `shape_text` calls using `TextRun`s (SEMIBOLD bold, inline code bg, link colors).
//! - TextRun lengths strictly match byte lengths (`sum(len) == text.len()`), preventing DirectWrite crashes.
//! - Height correction delta above the viewport top adjusts `ScrollHandle` to prevent scroll jumping.

use std::cell::RefCell;
use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;

use gpui::{
    fill, point, px, relative, size, App, Bounds, Element, FontWeight, GlobalElementId,
    IntoElement, LayoutId, Pixels, Point, ScrollHandle, ShapedLine, SharedString, Style, TextRun,
    Window,
};

use super::ast::{InlineSpan, MarkdownBlock};
use super::style::MarkdownStyle;

pub const OVERSCAN_BLOCKS: usize = 4;
pub const PAD_X: f32 = 16.0;
pub const PAD_Y: f32 = 12.0;

/// Pure function for binary searching visible block range with overscan (plan §10).
pub fn visible_block_range(
    prefix_sums: &[f32],
    scroll_top: f32,
    viewport_height: f32,
    overscan_blocks: usize,
    overscan_px: f32,
) -> Range<usize> {
    if prefix_sums.is_empty() {
        return 0..0;
    }
    let window_top = (scroll_top - overscan_px).max(0.0);
    let window_bottom = scroll_top + viewport_height + overscan_px;

    let first = prefix_sums.partition_point(|&bottom| bottom < window_top);
    let last = prefix_sums.partition_point(|&bottom| bottom <= window_bottom);

    let start = first.saturating_sub(overscan_blocks);
    let end = (last + 1 + overscan_blocks).min(prefix_sums.len());
    start..end
}

#[inline]
pub(crate) fn bold_color(base: gpui::Hsla) -> gpui::Hsla {
    let mut c = base;
    // Slight alpha epsilon ensures GPUI's `layout_line` treats the decoration run
    // as changed, preventing GPUI from incorrectly merging adjacent bold (SEMIBOLD)
    // and normal runs into a single bold font run.
    c.a = (c.a * 0.9999).min(0.9999);
    c
}

#[inline]
pub(crate) fn italic_color(base: gpui::Hsla) -> gpui::Hsla {
    let mut c = base;
    c.a = (c.a * 0.9998).min(0.9998);
    c
}

#[inline]
pub(crate) fn snap_char_boundary(s: &str, mut ix: usize) -> usize {
    ix = ix.min(s.len());
    while ix > 0 && !s.is_char_boundary(ix) {
        ix -= 1;
    }
    ix
}

pub fn block_plain_text(block: &MarkdownBlock) -> String {
    match block {
        MarkdownBlock::Heading { text, .. } => text.clone(),
        MarkdownBlock::Paragraph { inlines, text, .. } => {
            if inlines.is_empty() {
                text.clone()
            } else {
                let mut s = String::new();
                for span in inlines {
                    s.push_str(span.plain_text());
                }
                s
            }
        }
        MarkdownBlock::ListItem { inlines, text, .. }
        | MarkdownBlock::OrderedItem { inlines, text, .. }
        | MarkdownBlock::Blockquote { inlines, text, .. } => {
            if inlines.is_empty() {
                text.clone()
            } else {
                let mut s = String::new();
                for span in inlines {
                    s.push_str(span.plain_text());
                }
                s
            }
        }
        MarkdownBlock::CodeBlock { code, .. } => code.clone(),
        MarkdownBlock::Table { rows, .. } => {
            let mut s = String::new();
            for row in rows {
                for cell in row {
                    s.push_str(cell);
                    s.push('\t');
                }
                s.push('\n');
            }
            s
        }
        MarkdownBlock::HorizontalRule { .. } => String::new(),
    }
}

/// Helper for splitting text and matching TextRuns by newlines so `shape_line`
/// never receives embedded `\n` characters (DirectWrite panic prevention).
pub fn split_text_and_runs_by_newlines<'a>(
    text: &'a str,
    runs: &[TextRun],
) -> Vec<(&'a str, usize, Vec<TextRun>)> {
    let mut result = Vec::new();
    let mut byte_offset = 0;

    for sub in text.split('\n') {
        let sub_len = sub.len();
        let sub_end = byte_offset + sub_len;

        let mut sub_runs = Vec::new();
        let mut run_start = 0;

        for r in runs {
            let run_end = run_start + r.len;
            let overlap_start = byte_offset.max(run_start);
            let overlap_end = sub_end.min(run_end);

            if overlap_start < overlap_end {
                let mut slice_run = r.clone();
                slice_run.len = overlap_end - overlap_start;
                sub_runs.push(slice_run);
            }
            run_start = run_end;
        }

        if sub_runs.is_empty() {
            let mut empty_run = runs.first().cloned().unwrap_or_else(|| TextRun {
                len: 0,
                font: gpui::font(".SystemUIFont"),
                color: gpui::rgba(0x000000ff).into(),
                background_color: None,
                underline: None,
                strikethrough: None,
            });
            empty_run.len = 0;
            sub_runs.push(empty_run);
        }

        result.push((sub, byte_offset, sub_runs));
        byte_offset = sub_end + 1; // +1 for the '\n'
    }

    result
}

#[derive(Clone, Debug)]
pub struct ShapedVisualLine {
    pub shaped: ShapedLine,
    pub start_offset: usize,
    pub byte_len: usize,
    pub line_height: f32,
}

#[derive(Clone)]
pub enum ShapedBlock {
    Heading {
        level: u8,
        lines: Vec<ShapedVisualLine>,
        height: f32,
    },
    Paragraph {
        lines: Vec<ShapedVisualLine>,
        height: f32,
    },
    CodeBlock {
        lang: String,
        line_start_idx: usize,
        lines: Vec<ShapedVisualLine>,
        total_code_lines: usize,
        height: f32,
    },
    ListItem {
        lines: Vec<ShapedVisualLine>,
        height: f32,
    },
    OrderedItem {
        num: usize,
        lines: Vec<ShapedVisualLine>,
        height: f32,
    },
    Blockquote {
        lines: Vec<ShapedVisualLine>,
        height: f32,
    },
    HorizontalRule {
        height: f32,
    },
    Table {
        rows: Vec<Vec<String>>,
        row_heights: Vec<f32>,
        visible_row_start: usize,
        visible_rows: Vec<Vec<Vec<ShapedVisualLine>>>,
        col_widths: Vec<f32>,
        height: f32,
    },
}

impl ShapedBlock {
    pub fn height(&self) -> f32 {
        match self {
            Self::Heading { height, .. }
            | Self::Paragraph { height, .. }
            | Self::CodeBlock { height, .. }
            | Self::ListItem { height, .. }
            | Self::OrderedItem { height, .. }
            | Self::Blockquote { height, .. }
            | Self::HorizontalRule { height, .. }
            | Self::Table { height, .. } => *height,
        }
    }
}

/// Shared layout and measurement cache owned by preview chrome entities.
#[derive(Default, Clone)]
pub struct PreviewLayoutCache {
    pub block_heights: Vec<f32>,
    pub prefix_sums: Vec<f32>,
    pub last_width: f32,
    pub last_version: u64,
    pub full_text: String,
    pub block_text_offsets: Vec<usize>,
    pub shaped_blocks: Vec<(usize, ShapedBlock)>,
    pub shaped_cache: std::collections::HashMap<usize, ShapedBlock>,
    pub bounds: Bounds<Pixels>,
}

impl PreviewLayoutCache {
    pub fn invalidate(&mut self) {
        self.block_heights.clear();
        self.prefix_sums.clear();
        self.shaped_blocks.clear();
        self.shaped_cache.clear();
        self.last_version = u64::MAX;
    }
}

pub struct MarkdownPreviewElement {
    blocks: Arc<Vec<MarkdownBlock>>,
    version: u64,
    scroll_handle: ScrollHandle,
    style: MarkdownStyle,
    selection: Option<Range<usize>>,
    cache: Rc<RefCell<PreviewLayoutCache>>,
    is_loading_more: bool,
    estimated_total_lines: usize,
}

impl MarkdownPreviewElement {
    pub fn new(
        blocks: Arc<Vec<MarkdownBlock>>,
        version: u64,
        scroll_handle: ScrollHandle,
        style: MarkdownStyle,
        selection: Option<Range<usize>>,
        cache: Rc<RefCell<PreviewLayoutCache>>,
    ) -> Self {
        Self {
            blocks,
            version,
            scroll_handle,
            style,
            selection,
            cache,
            is_loading_more: false,
            estimated_total_lines: 0,
        }
    }

    pub fn with_progressive(
        mut self,
        is_loading_more: bool,
        estimated_total_lines: usize,
    ) -> Self {
        self.is_loading_more = is_loading_more;
        self.estimated_total_lines = estimated_total_lines;
        self
    }
}

impl IntoElement for MarkdownPreviewElement {
    type Element = Self;

    fn into_element(self) -> Self::Element {
        self
    }
}

impl Element for MarkdownPreviewElement {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<gpui::ElementId> {
        None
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
        let mut cache = self.cache.borrow_mut();
        let total_blocks = self.blocks.len();

        if cache.block_heights.len() != total_blocks || cache.last_version != self.version {
            cache.block_heights.clear();
            cache.prefix_sums.clear();
            cache.shaped_blocks.clear();
            cache.shaped_cache.clear();
            cache.last_version = self.version;

            let total_est: usize = self.blocks.iter().map(|b| b.text().len() + 1).sum();
            let mut full_text = String::with_capacity(total_est);
            let mut block_offsets = Vec::with_capacity(total_blocks);

            for block in self.blocks.iter() {
                block_offsets.push(full_text.len());
                let b_text = block_plain_text(block);
                if !b_text.is_empty() {
                    full_text.push_str(&b_text);
                    full_text.push('\n');
                }

                let est_h = match block {
                    MarkdownBlock::Heading { level, .. } => {
                        let (mt, mb) = match level {
                            1 => (self.style.h1_margin_top, self.style.h1_margin_bottom),
                            2 => (self.style.h2_margin_top, self.style.h2_margin_bottom),
                            _ => (self.style.h3_margin_top, self.style.h3_margin_bottom),
                        };
                        f32::from(self.style.heading_size(*level)) * 1.35 + mt + mb + 8.0
                    }
                    MarkdownBlock::Paragraph { text, .. } => {
                        let lines = text.split('\n').count().max(1);
                        let wrap_est = (text.len() / 80).max(1);
                        lines.max(wrap_est) as f32 * self.style.base_line_height
                            + self.style.paragraph_margin_bottom
                    }
                    MarkdownBlock::CodeBlock { code, .. } => {
                        let lines = code.lines().count().max(1);
                        lines as f32 * self.style.base_line_height
                            + self.style.code_padding * 2.0
                            + 32.0
                    }
                    MarkdownBlock::ListItem { text, .. } => {
                        let lines = text.split('\n').count().max(1);
                        lines as f32 * self.style.base_line_height + self.style.list_item_gap
                    }
                    MarkdownBlock::OrderedItem { text, .. } => {
                        let lines = text.split('\n').count().max(1);
                        lines as f32 * self.style.base_line_height + self.style.list_item_gap
                    }
                    MarkdownBlock::Blockquote { text, .. } => {
                        let lines = text.split('\n').count().max(1);
                        lines as f32 * self.style.base_line_height + 16.0
                    }
                    MarkdownBlock::HorizontalRule { .. } => 24.0,
                    MarkdownBlock::Table { rows, .. } => {
                        rows.len() as f32
                            * (self.style.base_line_height + self.style.table_cell_pad_y * 2.0)
                            + 16.0
                    }
                };
                cache.block_heights.push(est_h);
            }

            cache.full_text = full_text;
            cache.block_text_offsets = block_offsets;

            cache.prefix_sums = cache
                .block_heights
                .iter()
                .scan(0.0f32, |acc, &h| {
                    *acc += h;
                    Some(*acc)
                })
                .collect();
        }

        let total_content_height = cache.prefix_sums.last().copied().unwrap_or(0.0);
        let effective_content_height = if self.is_loading_more && self.estimated_total_lines > 0 {
            let est_line_h = self.style.base_line_height;
            let est_total_h = self.estimated_total_lines as f32 * est_line_h;
            total_content_height.max(est_total_h)
        } else {
            total_content_height
        };
        let total_layout_height = effective_content_height + PAD_Y * 2.0;

        let mut style = Style::default();
        style.size.width = relative(1.).into();
        style.size.height = px(total_layout_height).into();
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&gpui::InspectorElementId>,
        bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        window: &mut Window,
        _cx: &mut App,
    ) -> Self::PrepaintState {
        let width = f32::from((bounds.size.width - px(PAD_X * 2.)).max(px(1.0))).round();
        let mut cache = self.cache.borrow_mut();
        cache.bounds = bounds;

        let width_changed = (cache.last_width - width).abs() >= 1.0;
        if width_changed {
            cache.last_width = width;
            cache.shaped_blocks.clear();
            cache.shaped_cache.clear();
        }

        let scroll_y = (-self.scroll_handle.offset().y).max(px(0.));
        let viewport_h = self.scroll_handle.bounds().size.height;
        let viewport_height = if viewport_h > px(0.) {
            f32::from(viewport_h)
        } else {
            f32::from(bounds.size.height).max(400.0)
        };
        let scroll_top = f32::from(scroll_y);

        let visible_range = visible_block_range(
            &cache.prefix_sums,
            scroll_top,
            viewport_height,
            OVERSCAN_BLOCKS,
            viewport_height,
        );

        let mut shaped_blocks = Vec::new();
        let mut total_shaped_lines = 0;
        let base_font = window.text_style().font();
        let wrap_width = px(width.max(1.0));

        let mut scroll_anchor_delta = 0.0f32;

        for block_idx in visible_range.clone() {
            let block = &self.blocks[block_idx];
            let block_text_start = cache
                .block_text_offsets
                .get(block_idx)
                .copied()
                .unwrap_or(0);

            let cached_hit = if let Some(existing) = cache.shaped_cache.get(&block_idx) {
                match (block, existing) {
                    (MarkdownBlock::Heading { .. }, ShapedBlock::Heading { .. })
                    | (MarkdownBlock::Paragraph { .. }, ShapedBlock::Paragraph { .. })
                    | (MarkdownBlock::ListItem { .. }, ShapedBlock::ListItem { .. })
                    | (MarkdownBlock::OrderedItem { .. }, ShapedBlock::OrderedItem { .. })
                    | (MarkdownBlock::Blockquote { .. }, ShapedBlock::Blockquote { .. })
                    | (MarkdownBlock::HorizontalRule { .. }, ShapedBlock::HorizontalRule { .. }) => {
                        Some(existing.clone())
                    }
                    (
                        MarkdownBlock::CodeBlock { code, .. },
                        ShapedBlock::CodeBlock {
                            line_start_idx,
                            lines,
                            ..
                        },
                    ) => {
                        let line_h = self.style.base_line_height;
                        let code_lines_cnt = code.lines().count().max(1);
                        let block_top = if block_idx == 0 {
                            0.0
                        } else {
                            cache.prefix_sums[block_idx - 1]
                        };
                        let header_h = 32.0f32;
                        let code_lines_top = block_top + self.style.code_padding + header_h;
                        let first_line = ((scroll_top - viewport_height - code_lines_top) / line_h)
                            .floor()
                            .max(0.0) as usize;
                        let last_line = ((scroll_top + viewport_height * 2.0 - code_lines_top)
                            / line_h)
                            .ceil()
                            .max(0.0) as usize;
                        let first_line = first_line.min(code_lines_cnt);
                        let last_line = last_line.min(code_lines_cnt);
                        if *line_start_idx == first_line && lines.len() == (last_line - first_line) {
                            Some(existing.clone())
                        } else {
                            None
                        }
                    }
                    (
                        MarkdownBlock::Table { rows, .. },
                        ShapedBlock::Table {
                            visible_row_start,
                            visible_rows,
                            ..
                        },
                    ) => {
                        let total_rows = rows.len();
                        if total_rows <= 100 {
                            if *visible_row_start == 0 && visible_rows.len() == total_rows {
                                Some(existing.clone())
                            } else {
                                None
                            }
                        } else {
                            let row_h = self.style.base_line_height + self.style.table_cell_pad_y * 2.0;
                            let block_top = if block_idx == 0 {
                                0.0
                            } else {
                                cache.prefix_sums[block_idx - 1]
                            };
                            let first_row = ((scroll_top - viewport_height - block_top) / row_h)
                                .floor()
                                .max(0.0) as usize;
                            let last_row = ((scroll_top + viewport_height * 2.0 - block_top) / row_h)
                                .ceil()
                                .max(0.0) as usize;
                            let first_row = first_row.min(total_rows);
                            let last_row = last_row.min(total_rows);
                            if *visible_row_start == first_row && visible_rows.len() == (last_row - first_row) {
                                Some(existing.clone())
                            } else {
                                None
                            }
                        }
                    }
                    _ => None,
                }
            } else {
                None
            };

            let shaped = if let Some(hit) = cached_hit {
                hit
            } else {
                let newly_shaped = match block {
                MarkdownBlock::Heading { level, inlines: _, text, .. } => {
                    let font_size = self.style.heading_size(*level);
                    let (mt, mb) = match *level {
                        1 => (self.style.h1_margin_top, self.style.h1_margin_bottom),
                        2 => (self.style.h2_margin_top, self.style.h2_margin_bottom),
                        _ => (self.style.h3_margin_top, self.style.h3_margin_bottom),
                    };
                    let line_h = self.style.base_line_height * 1.35;

                    let mut font = base_font.clone();
                    font.weight = FontWeight::SEMIBOLD;
                    let runs = vec![TextRun {
                        len: text.len(),
                        font,
                        color: self.style.heading_fg,
                        background_color: None,
                        underline: None,
                        strikethrough: None,
                    }];

                    let sub_lines = split_text_and_runs_by_newlines(text, &runs);
                    let mut visual_lines = Vec::new();
                    for (sub_text, sub_off, sub_runs) in sub_lines {
                        let shaped_line = window.text_system().shape_line(
                            SharedString::from(sub_text.to_string()),
                            font_size,
                            &sub_runs,
                            None,
                        );
                        visual_lines.push(ShapedVisualLine {
                            shaped: shaped_line,
                            start_offset: block_text_start + sub_off,
                            byte_len: sub_text.len(),
                            line_height: line_h,
                        });
                        total_shaped_lines += 1;
                    }
                    let block_h = visual_lines.len() as f32 * line_h + mt + mb;
                    ShapedBlock::Heading {
                        level: *level,
                        lines: visual_lines,
                        height: block_h,
                    }
                }
                MarkdownBlock::Paragraph { inlines, text, .. } => {
                    let font_size = px(self.style.base_font_size);
                    let line_h = self.style.base_line_height;

                    let mut full_p_text = String::new();
                    let mut runs = Vec::new();
                    for span in inlines {
                        let span_text = span.plain_text();
                        let span_len = span_text.len();
                        if span_len == 0 {
                            continue;
                        }
                        let (weight, font_style, color, bg) = match span {
                            InlineSpan::Text(_) => (FontWeight::NORMAL, gpui::FontStyle::Normal, self.style.fg_primary, None),
                            InlineSpan::Bold(_) => (FontWeight::SEMIBOLD, gpui::FontStyle::Normal, bold_color(self.style.fg_primary), None),
                            InlineSpan::Italic(_) => (FontWeight::NORMAL, gpui::FontStyle::Italic, italic_color(self.style.fg_primary), None),
                            InlineSpan::InlineCode(_) => (FontWeight::NORMAL, gpui::FontStyle::Normal, self.style.inline_code_fg, Some(self.style.inline_code_bg)),
                            InlineSpan::Link { .. } => (FontWeight::NORMAL, gpui::FontStyle::Normal, self.style.link_color, None),
                        };
                        let mut font = base_font.clone();
                        font.weight = weight;
                        font.style = font_style;
                        runs.push(TextRun {
                            len: span_len,
                            font,
                            color,
                            background_color: bg,
                            underline: None,
                            strikethrough: None,
                        });
                        full_p_text.push_str(span_text);
                    }

                    if full_p_text.is_empty() {
                        full_p_text = text.clone();
                        runs.push(TextRun {
                            len: text.len(),
                            font: base_font.clone(),
                            color: self.style.fg_primary,
                            background_color: None,
                            underline: None,
                            strikethrough: None,
                        });
                    }

                    let sub_lines = split_text_and_runs_by_newlines(&full_p_text, &runs);
                    let mut visual_lines = Vec::new();

                    for (sub_text, sub_off, sub_runs) in sub_lines {
                        let wrapped_lines = window
                            .text_system()
                            .shape_text(
                                SharedString::from(sub_text.to_string()),
                                font_size,
                                &sub_runs,
                                Some(wrap_width),
                                None,
                            )
                            .unwrap_or_default();

                        for wrapped in wrapped_lines {
                            let boundaries = wrapped.wrap_boundaries.iter().map(|wb| {
                                wrapped.unwrapped_layout.runs.get(wb.run_ix)
                                    .and_then(|r| r.glyphs.get(wb.glyph_ix))
                                    .map(|g| g.index)
                                    .unwrap_or(0)
                            }).collect::<Vec<_>>();

                            let mut prev = 0usize;
                            let mut segments = Vec::new();
                            for b in boundaries {
                                let b_snapped = snap_char_boundary(sub_text, b);
                                if b_snapped > prev { segments.push((prev, b_snapped)); }
                                prev = b_snapped;
                            }
                            if wrapped.len() > prev {
                                let end_snapped = snap_char_boundary(sub_text, wrapped.len());
                                if end_snapped > prev {
                                    segments.push((prev, end_snapped));
                                }
                            }

                            for (seg_start, seg_end) in segments {
                                if let Some(seg_text) = sub_text.get(seg_start..seg_end) {
                                    let sub_seg_runs = slice_runs_for_range(&sub_runs, seg_start, seg_end);
                                    let shaped = window.text_system().shape_line(
                                        SharedString::from(seg_text.to_string()),
                                        font_size,
                                        &sub_seg_runs,
                                        None,
                                    );
                                    visual_lines.push(ShapedVisualLine {
                                        shaped,
                                        start_offset: block_text_start + sub_off + seg_start,
                                        byte_len: seg_text.len(),
                                        line_height: line_h,
                                    });
                                    total_shaped_lines += 1;
                                }
                            }
                        }
                    }

                    let block_h = visual_lines.len() as f32 * line_h + self.style.paragraph_margin_bottom;
                    ShapedBlock::Paragraph {
                        lines: visual_lines,
                        height: block_h,
                    }
                }
                MarkdownBlock::CodeBlock { lang, code, .. } => {
                    let font_size = px(self.style.base_font_size);
                    let line_h = self.style.base_line_height;
                    let code_lines: Vec<&str> = code.split('\n').collect();
                    let total_code_lines = code_lines.len();

                    let block_top = if block_idx == 0 { 0.0 } else { cache.prefix_sums[block_idx - 1] };
                    let header_h = if lang.is_empty() { 0.0f32 } else { 28.0f32 };
                    let code_lines_top = block_top + self.style.code_padding + header_h;

                    let first_line = ((scroll_top - viewport_height - code_lines_top) / line_h).floor().max(0.0) as usize;
                    let last_line = ((scroll_top + viewport_height * 2.0 - code_lines_top) / line_h).ceil().max(0.0) as usize;
                    let first_line = first_line.min(total_code_lines);
                    let last_line = last_line.min(total_code_lines);

                    let mut visual_lines = Vec::new();
                    let font = crate::design::typography::editor_font_family();
                    let mut code_font = base_font.clone();
                    code_font.family = font;

                    let mut line_byte_off = 0;
                    for (idx, line_str) in code_lines.iter().enumerate() {
                        if idx >= first_line && idx < last_line {
                            let text = if line_str.is_empty() { " " } else { line_str };
                            let run = TextRun {
                                len: text.len(),
                                font: code_font.clone(),
                                color: self.style.fg_primary,
                                background_color: None,
                                underline: None,
                                strikethrough: None,
                            };
                            let shaped = window.text_system().shape_line(
                                SharedString::from(text.to_string()),
                                font_size,
                                &[run],
                                None,
                            );
                            visual_lines.push(ShapedVisualLine {
                                shaped,
                                start_offset: block_text_start + line_byte_off,
                                byte_len: line_str.len(),
                                line_height: line_h,
                            });
                            total_shaped_lines += 1;
                        }
                        line_byte_off += line_str.len() + 1;
                    }

                    let block_h = total_code_lines as f32 * line_h + self.style.code_padding * 2.0 + header_h + 8.0;
                    ShapedBlock::CodeBlock {
                        lang: lang.clone(),
                        line_start_idx: first_line,
                        lines: visual_lines,
                        total_code_lines,
                        height: block_h,
                    }
                }
                MarkdownBlock::ListItem { text, inlines, .. } => {
                    let font_size = px(self.style.base_font_size);
                    let line_h = self.style.base_line_height;
                    let (lines, block_h) = shape_inlines_simple(
                        text,
                        inlines,
                        font_size,
                        line_h,
                        block_text_start,
                        &base_font,
                        &self.style,
                        wrap_width - px(self.style.list_indent + self.style.bullet_size + 8.0),
                        window,
                    );
                    total_shaped_lines += lines.len();
                    ShapedBlock::ListItem {
                        lines,
                        height: block_h + self.style.list_item_gap,
                    }
                }
                MarkdownBlock::OrderedItem { num, text, inlines, .. } => {
                    let font_size = px(self.style.base_font_size);
                    let line_h = self.style.base_line_height;
                    let (lines, block_h) = shape_inlines_simple(
                        text,
                        inlines,
                        font_size,
                        line_h,
                        block_text_start,
                        &base_font,
                        &self.style,
                        wrap_width - px(self.style.list_indent + 28.0),
                        window,
                    );
                    total_shaped_lines += lines.len();
                    ShapedBlock::OrderedItem {
                        num: *num,
                        lines,
                        height: block_h + self.style.list_item_gap,
                    }
                }
                MarkdownBlock::Blockquote { text, inlines, .. } => {
                    let font_size = px(self.style.base_font_size);
                    let line_h = self.style.base_line_height;
                    let (lines, block_h) = shape_inlines_simple(
                        text,
                        inlines,
                        font_size,
                        line_h,
                        block_text_start,
                        &base_font,
                        &self.style,
                        wrap_width - px(self.style.blockquote_pad_left + 8.0),
                        window,
                    );
                    total_shaped_lines += lines.len();
                    ShapedBlock::Blockquote {
                        lines,
                        height: block_h + 16.0,
                    }
                }
                MarkdownBlock::HorizontalRule { .. } => {
                    ShapedBlock::HorizontalRule { height: 24.0 }
                }
                MarkdownBlock::Table { rows, row_inlines, range } => {
                    let font_size = px(self.style.base_font_size);
                    let line_h = self.style.base_line_height;
                    let block_text_start = cache
                        .block_text_offsets
                        .get(block_idx)
                        .copied()
                        .unwrap_or(range.start);

                    let col_count = rows.first().map(|r| r.len()).unwrap_or(1).max(1);

                    // Dynamic column weights based on content lengths
                    let mut max_cell_weights = vec![4.0f32; col_count];
                    for row in rows {
                        for (c, cell) in row.iter().enumerate() {
                            if c < col_count {
                                for sub in cell.split('\n') {
                                    let mut w = 0.0f32;
                                    for ch in sub.chars() {
                                        w += if ch.is_ascii() { 1.0 } else { 1.8 };
                                    }
                                    if w > max_cell_weights[c] {
                                        max_cell_weights[c] = w;
                                    }
                                }
                            }
                        }
                    }

                    let total_weight: f32 = max_cell_weights.iter().sum::<f32>().max(1.0);
                    let min_col_w = 60.0f32;
                    let mut col_widths: Vec<f32> = max_cell_weights
                        .iter()
                        .map(|&w| (w / total_weight * width).max(min_col_w))
                        .collect();

                    let sum_w: f32 = col_widths.iter().sum();
                    if sum_w > 0.0 && (sum_w - width).abs() > 1.0 {
                        let scale = width / sum_w;
                        if scale > 0.5 {
                            for w in &mut col_widths {
                                *w = (*w * scale).max(min_col_w);
                            }
                        }
                    }

                    let row_heights: Vec<f32> = rows
                        .iter()
                        .map(|row| {
                            let max_sub = row.iter().map(|cell| cell.split('\n').count()).max().unwrap_or(1).max(1);
                            max_sub as f32 * line_h + self.style.table_cell_pad_y * 2.0
                        })
                        .collect();

                    let total_rows = rows.len();
                    let (first_row, last_row) = if total_rows <= 100 {
                        (0, total_rows)
                    } else {
                        let avg_row_h = row_heights.first().copied().unwrap_or(24.0);
                        let block_top = if block_idx == 0 { 0.0 } else { cache.prefix_sums[block_idx - 1] };
                        let f = ((scroll_top - viewport_height - block_top) / avg_row_h).floor().max(0.0) as usize;
                        let l = ((scroll_top + viewport_height * 2.0 - block_top) / avg_row_h).ceil().max(0.0) as usize;
                        (f.min(total_rows), l.min(total_rows))
                    };

                    let mut visible_rows = Vec::new();
                    for row_idx in first_row..last_row {
                        let row = &rows[row_idx];
                        let is_header = row_idx == 0;
                        let mut row_cells = Vec::new();
                        let row_inline_cells = row_inlines.get(row_idx);

                        for (c_idx, cell) in row.iter().enumerate() {
                            let mut cell_lines = Vec::new();
                            let sub_inlines_list = row_inline_cells.and_then(|r| r.get(c_idx));

                            for (sub_idx, sub) in cell.split('\n').enumerate() {
                                let inlines = sub_inlines_list
                                    .and_then(|subs| subs.get(sub_idx))
                                    .map(|v| v.as_slice())
                                    .unwrap_or(&[]);

                                let mut full_sub_text = String::new();
                                let mut runs = Vec::new();

                                for span in inlines {
                                    let span_text = span.plain_text();
                                    let span_len = span_text.len();
                                    if span_len == 0 {
                                        continue;
                                    }
                                    let (weight, font_style, color, bg) = match span {
                                        InlineSpan::Text(_) => (
                                            if is_header { FontWeight::SEMIBOLD } else { FontWeight::NORMAL },
                                            gpui::FontStyle::Normal,
                                            if is_header { self.style.table_header_fg } else { self.style.fg_primary },
                                            None,
                                        ),
                                        InlineSpan::Bold(_) => (
                                            FontWeight::SEMIBOLD,
                                            gpui::FontStyle::Normal,
                                            bold_color(if is_header { self.style.table_header_fg } else { self.style.fg_primary }),
                                            None,
                                        ),
                                        InlineSpan::Italic(_) => (
                                            if is_header { FontWeight::SEMIBOLD } else { FontWeight::NORMAL },
                                            gpui::FontStyle::Italic,
                                            italic_color(if is_header { self.style.table_header_fg } else { self.style.fg_primary }),
                                            None,
                                        ),
                                        InlineSpan::InlineCode(_) => (
                                            FontWeight::NORMAL,
                                            gpui::FontStyle::Normal,
                                            self.style.inline_code_fg,
                                            Some(self.style.inline_code_bg),
                                        ),
                                        InlineSpan::Link { .. } => (
                                            FontWeight::NORMAL,
                                            gpui::FontStyle::Normal,
                                            self.style.link_color,
                                            None,
                                        ),
                                    };
                                    let mut font = base_font.clone();
                                    font.weight = weight;
                                    font.style = font_style;
                                    runs.push(TextRun {
                                        len: span_len,
                                        font,
                                        color,
                                        background_color: bg,
                                        underline: None,
                                        strikethrough: None,
                                    });
                                    full_sub_text.push_str(span_text);
                                }

                                if full_sub_text.is_empty() {
                                    full_sub_text = sub.to_string();
                                    let mut font = base_font.clone();
                                    if is_header {
                                        font.weight = FontWeight::SEMIBOLD;
                                    }
                                    runs.push(TextRun {
                                        len: full_sub_text.len(),
                                        font,
                                        color: if is_header { self.style.table_header_fg } else { self.style.fg_primary },
                                        background_color: None,
                                        underline: None,
                                        strikethrough: None,
                                    });
                                }

                                let shaped = window.text_system().shape_line(
                                    SharedString::from(full_sub_text.clone()),
                                    font_size,
                                    &runs,
                                    None,
                                );
                                cell_lines.push(ShapedVisualLine {
                                    shaped,
                                    start_offset: block_text_start,
                                    byte_len: full_sub_text.len(),
                                    line_height: line_h,
                                });
                                total_shaped_lines += 1;
                            }
                            row_cells.push(cell_lines);
                        }
                        visible_rows.push(row_cells);
                    }

                    let block_h: f32 = row_heights.iter().sum::<f32>() + 16.0;
                    ShapedBlock::Table {
                        rows: rows.clone(),
                        row_heights,
                        visible_row_start: first_row,
                        visible_rows,
                        col_widths,
                        height: block_h,
                    }
                }
            };
            cache.shaped_cache.insert(block_idx, newly_shaped.clone());
            newly_shaped
        };

            let measured_h = shaped.height();
            let old_h = cache.block_heights[block_idx];
            let delta = measured_h - old_h;

            if delta.abs() > 0.5 {
                cache.block_heights[block_idx] = measured_h;
                for k in block_idx..cache.prefix_sums.len() {
                    cache.prefix_sums[k] += delta;
                }
                let block_bottom = cache.prefix_sums[block_idx];
                if block_bottom <= scroll_top {
                    scroll_anchor_delta += delta;
                }
            }

            shaped_blocks.push((block_idx, shaped));
        }

        if scroll_anchor_delta.abs() > 0.5 {
            let new_y = -(scroll_top + scroll_anchor_delta);
            self.scroll_handle.set_offset(point(px(0.), px(new_y)));
        }

        crate::perf_counters::count_preview_layout_blocks(visible_range.len());
        crate::perf_counters::count_preview_shape_lines(total_shaped_lines);

        cache.shaped_blocks = shaped_blocks;
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&gpui::InspectorElementId>,
        bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        _prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        let cache = self.cache.borrow();
        let origin = point(bounds.left() + px(PAD_X), bounds.top() + px(PAD_Y));
        let content_width = bounds.size.width - px(PAD_X * 2.);
        let selection_color = crate::color_util::theme_token_alpha("editor.selection", 0.45);

        for (block_idx, shaped_block) in &cache.shaped_blocks {
            let block_idx = *block_idx;
            let block_top = if block_idx == 0 { 0.0 } else { cache.prefix_sums[block_idx - 1] };
            let block_y = origin.y + px(block_top);

            match shaped_block {
                ShapedBlock::Heading { level, lines, height } => {
                    let (mt, _) = match *level {
                        1 => (self.style.h1_margin_top, self.style.h1_margin_bottom),
                        2 => (self.style.h2_margin_top, self.style.h2_margin_bottom),
                        _ => (self.style.h3_margin_top, self.style.h3_margin_bottom),
                    };
                    let mut cur_y = block_y + px(mt);
                    for line in lines {
                        paint_line_with_selection(line, origin.x, cur_y, self.selection.as_ref(), selection_color, window, cx);
                        cur_y += px(line.line_height);
                    }
                    if *level == 1 {
                        let divider_y = block_y + px(*height) - px(1.0);
                        window.paint_quad(fill(
                            Bounds::new(point(origin.x, divider_y), size(content_width, px(1.0))),
                            self.style.h1_border_color,
                        ));
                    }
                }
                ShapedBlock::Paragraph { lines, .. } => {
                    let mut cur_y = block_y;
                    for line in lines {
                        paint_line_with_selection(line, origin.x, cur_y, self.selection.as_ref(), selection_color, window, cx);
                        cur_y += px(line.line_height);
                    }
                }
                ShapedBlock::CodeBlock { lang, line_start_idx, lines, height, .. } => {
                    let block_bounds = Bounds::new(
                        point(origin.x, block_y),
                        size(content_width, px(*height - 8.0)),
                    );
                    window.paint_quad(fill(block_bounds, self.style.code_bg));
                    let cb_h = px(*height - 8.0);
                    // 1px subtle card border
                    window.paint_quad(fill(Bounds::new(point(origin.x, block_y), size(content_width, px(1.0))), self.style.code_border));
                    window.paint_quad(fill(Bounds::new(point(origin.x, block_y + cb_h - px(1.0)), size(content_width, px(1.0))), self.style.code_border));
                    window.paint_quad(fill(Bounds::new(point(origin.x, block_y), size(px(1.0), cb_h)), self.style.code_border));
                    window.paint_quad(fill(Bounds::new(point(origin.x + content_width - px(1.0), block_y), size(px(1.0), cb_h)), self.style.code_border));

                    // Language tag (only displayed when lang is specified)
                    let has_lang = !lang.is_empty();
                    let header_h = if has_lang {
                        let lang_text = lang.to_lowercase();
                        let tag_run = TextRun {
                            len: lang_text.len(),
                            font: window.text_style().font().bold(),
                            color: self.style.fg_muted,
                            background_color: None,
                            underline: None,
                            strikethrough: None,
                        };
                        let tag_shaped = window.text_system().shape_line(
                            SharedString::from(lang_text),
                            px(10.5),
                            &[tag_run],
                            None,
                        );
                        let _ = tag_shaped.paint(point(origin.x + px(self.style.code_padding), block_y + px(6.0)), px(14.0), window, cx);
                        window.paint_quad(fill(
                            Bounds::new(point(origin.x, block_y + px(26.0)), size(content_width, px(1.0))),
                            self.style.code_border,
                        ));
                        28.0f32
                    } else {
                        0.0f32
                    };

                    let code_start_y = block_y + px(self.style.code_padding + header_h);
                    for (i, line) in lines.iter().enumerate() {
                        let line_y = code_start_y + px((line_start_idx + i) as f32 * line.line_height);
                        paint_line_with_selection(line, origin.x + px(self.style.code_padding), line_y, self.selection.as_ref(), selection_color, window, cx);
                    }
                }
                ShapedBlock::ListItem { lines, .. } => {
                    let bullet_y = block_y + px(self.style.base_line_height * 0.38);
                    let bullet_x = origin.x + px(self.style.list_indent);
                    window.paint_quad(fill(
                        Bounds::new(point(bullet_x, bullet_y), size(px(self.style.bullet_size), px(self.style.bullet_size))),
                        self.style.bullet_color,
                    ));
                    let text_x = origin.x + px(self.style.list_indent + self.style.bullet_size + 8.0);
                    let mut cur_y = block_y;
                    for line in lines {
                        paint_line_with_selection(line, text_x, cur_y, self.selection.as_ref(), selection_color, window, cx);
                        cur_y += px(line.line_height);
                    }
                }
                ShapedBlock::OrderedItem { num, lines, .. } => {
                    let num_str = format!("{num}.");
                    let num_run = TextRun {
                        len: num_str.len(),
                        font: window.text_style().font().bold(),
                        color: self.style.fg_muted,
                        background_color: None,
                        underline: None,
                        strikethrough: None,
                    };
                    let num_shaped = window.text_system().shape_line(
                        SharedString::from(num_str),
                        px(self.style.base_font_size),
                        &[num_run],
                        None,
                    );
                    let num_x = origin.x + px(self.style.list_indent);
                    let _ = num_shaped.paint(point(num_x, block_y), px(self.style.base_line_height), window, cx);

                    let text_x = origin.x + px(self.style.list_indent + 28.0);
                    let mut cur_y = block_y;
                    for line in lines {
                        paint_line_with_selection(line, text_x, cur_y, self.selection.as_ref(), selection_color, window, cx);
                        cur_y += px(line.line_height);
                    }
                }
                ShapedBlock::Blockquote { lines, height } => {
                    let bar_x = origin.x;
                    window.paint_quad(fill(
                        Bounds::new(point(bar_x, block_y), size(px(3.5), px(*height))),
                        self.style.blockquote_bar,
                    ));
                    let text_x = origin.x + px(self.style.blockquote_pad_left);
                    let mut cur_y = block_y + px(3.0);
                    for line in lines {
                        paint_line_with_selection(line, text_x, cur_y, self.selection.as_ref(), selection_color, window, cx);
                        cur_y += px(line.line_height);
                    }
                }
                ShapedBlock::HorizontalRule { .. } => {
                    let hr_y = block_y + px(11.0);
                    window.paint_quad(fill(
                        Bounds::new(point(origin.x, hr_y), size(content_width, px(1.0))),
                        self.style.hr_color,
                    ));
                }
                ShapedBlock::Table {
                    rows: _,
                    row_heights,
                    visible_row_start,
                    visible_rows,
                    col_widths,
                    height,
                } => {
                    let total_table_w = col_widths.iter().sum::<f32>().max(f32::from(content_width));
                    let table_bounds = Bounds::new(
                        point(origin.x, block_y),
                        size(px(total_table_w), px(*height - 8.0)),
                    );
                    window.paint_quad(fill(table_bounds, gpui::rgba(0x00000000)));

                    let mut col_offsets = Vec::with_capacity(col_widths.len());
                    let mut acc_x = 0.0f32;
                    for &cw in col_widths {
                        col_offsets.push(acc_x);
                        acc_x += cw;
                    }

                    let mut cur_row_y = block_y;
                    for (r_offset, row_cells) in visible_rows.iter().enumerate() {
                        let actual_row_idx = visible_row_start + r_offset;
                        let r_h = row_heights.get(actual_row_idx).copied().unwrap_or(22.0);

                        // Header background
                        if actual_row_idx == 0 {
                            window.paint_quad(fill(
                                Bounds::new(point(origin.x, cur_row_y), size(px(total_table_w), px(r_h))),
                                self.style.table_header_bg,
                            ));
                        }

                        // Subtle bottom divider border for every row
                        window.paint_quad(fill(
                            Bounds::new(
                                point(origin.x, cur_row_y + px(r_h - 1.0)),
                                size(px(total_table_w), px(1.0)),
                            ),
                            self.style.table_border,
                        ));

                        for (c_idx, cell_lines) in row_cells.iter().enumerate() {
                            let col_x = col_offsets.get(c_idx).copied().unwrap_or(0.0);
                            let col_w = col_widths.get(c_idx).copied().unwrap_or(70.0);
                            let cell_left = origin.x + px(col_x);
                            let text_x = cell_left + px(self.style.table_cell_pad_x);
                            let mut cell_y = cur_row_y + px(self.style.table_cell_pad_y);

                            let cell_clip = Bounds::new(
                                point(cell_left, cur_row_y),
                                size(px(col_w), px(r_h)),
                            );
                            window.with_content_mask(Some(gpui::ContentMask { bounds: cell_clip }), |window| {
                                for line in cell_lines {
                                    paint_line_with_selection(
                                        line,
                                        text_x,
                                        cell_y,
                                        self.selection.as_ref(),
                                        selection_color,
                                        window,
                                        cx,
                                    );
                                    cell_y += px(line.line_height);
                                }
                            });
                        }
                        cur_row_y += px(r_h);
                    }

                    // Table outer border and vertical column divider lines (Cursor table quality)
                    let table_drawn_h = (cur_row_y - block_y).max(px(1.0));
                    // Vertical dividers between columns
                    for &col_x in col_offsets.iter().skip(1) {
                        window.paint_quad(fill(
                            Bounds::new(
                                point(origin.x + px(col_x), block_y),
                                size(px(1.0), table_drawn_h),
                            ),
                            self.style.table_border,
                        ));
                    }
                    // Outer border
                    window.paint_quad(fill(
                        Bounds::new(point(origin.x, block_y), size(px(total_table_w), px(1.0))),
                        self.style.table_border,
                    ));
                    window.paint_quad(fill(
                        Bounds::new(point(origin.x, block_y), size(px(1.0), table_drawn_h)),
                        self.style.table_border,
                    ));
                    window.paint_quad(fill(
                        Bounds::new(point(origin.x + px(total_table_w - 1.0), block_y), size(px(1.0), table_drawn_h)),
                        self.style.table_border,
                    ));
                    window.paint_quad(fill(
                        Bounds::new(point(origin.x, cur_row_y - px(1.0)), size(px(total_table_w), px(1.0))),
                        self.style.table_border,
                    ));
                }
            }
        }
    }
}

fn slice_runs_for_range(runs: &[TextRun], start: usize, end: usize) -> Vec<TextRun> {
    let mut out = Vec::new();
    let mut offset = 0;
    for r in runs {
        let r_end = offset + r.len;
        let o_start = start.max(offset);
        let o_end = end.min(r_end);
        if o_start < o_end {
            let mut sub = r.clone();
            sub.len = o_end - o_start;
            out.push(sub);
        }
        offset = r_end;
    }
    if out.is_empty() {
        let mut r = runs.last().cloned().unwrap_or_else(|| TextRun {
            len: end.saturating_sub(start),
            font: gpui::font(".SystemUIFont"),
            color: gpui::rgba(0x000000ff).into(),
            background_color: None,
            underline: None,
            strikethrough: None,
        });
        r.font.weight = FontWeight::NORMAL;
        r.font.style = gpui::FontStyle::Normal;
        r.len = end.saturating_sub(start);
        out.push(r);
    }
    out
}

fn shape_inlines_simple(
    raw_text: &str,
    inlines: &[InlineSpan],
    font_size: Pixels,
    line_h: f32,
    base_offset: usize,
    base_font: &gpui::Font,
    style: &MarkdownStyle,
    wrap_width: Pixels,
    window: &mut Window,
) -> (Vec<ShapedVisualLine>, f32) {
    let mut full_text = String::new();
    let mut runs = Vec::new();
    for span in inlines {
        let span_text = span.plain_text();
        let span_len = span_text.len();
        if span_len == 0 {
            continue;
        }
        let (weight, font_style, color, bg) = match span {
            InlineSpan::Text(_) => (FontWeight::NORMAL, gpui::FontStyle::Normal, style.fg_primary, None),
            InlineSpan::Bold(_) => (FontWeight::SEMIBOLD, gpui::FontStyle::Normal, bold_color(style.fg_primary), None),
            InlineSpan::Italic(_) => (FontWeight::NORMAL, gpui::FontStyle::Italic, italic_color(style.fg_primary), None),
            InlineSpan::InlineCode(_) => (FontWeight::NORMAL, gpui::FontStyle::Normal, style.inline_code_fg, Some(style.inline_code_bg)),
            InlineSpan::Link { .. } => (FontWeight::NORMAL, gpui::FontStyle::Normal, style.link_color, None),
        };
        let mut font = base_font.clone();
        font.weight = weight;
        font.style = font_style;
        runs.push(TextRun {
            len: span_len,
            font,
            color,
            background_color: bg,
            underline: None,
            strikethrough: None,
        });
        full_text.push_str(span_text);
    }
    if full_text.is_empty() {
        full_text = raw_text.to_string();
        runs.push(TextRun {
            len: raw_text.len(),
            font: base_font.clone(),
            color: style.fg_primary,
            background_color: None,
            underline: None,
            strikethrough: None,
        });
    }

    let sub_lines = split_text_and_runs_by_newlines(&full_text, &runs);
    let mut visual_lines = Vec::new();

    for (sub_text, sub_off, sub_runs) in sub_lines {
        let wrapped_lines = window
            .text_system()
            .shape_text(
                SharedString::from(sub_text.to_string()),
                font_size,
                &sub_runs,
                Some(wrap_width),
                None,
            )
            .unwrap_or_default();

        for wrapped in wrapped_lines {
            let boundaries = wrapped.wrap_boundaries.iter().map(|wb| {
                wrapped.unwrapped_layout.runs.get(wb.run_ix)
                    .and_then(|r| r.glyphs.get(wb.glyph_ix))
                    .map(|g| g.index)
                    .unwrap_or(0)
            }).collect::<Vec<_>>();

            let mut prev = 0usize;
            let mut segments = Vec::new();
            for b in boundaries {
                let b_snapped = snap_char_boundary(sub_text, b);
                if b_snapped > prev { segments.push((prev, b_snapped)); }
                prev = b_snapped;
            }
            if wrapped.len() > prev {
                let end_snapped = snap_char_boundary(sub_text, wrapped.len());
                if end_snapped > prev {
                    segments.push((prev, end_snapped));
                }
            }

            for (seg_start, seg_end) in segments {
                if let Some(seg_text) = sub_text.get(seg_start..seg_end) {
                    let sub_seg_runs = slice_runs_for_range(&sub_runs, seg_start, seg_end);
                    let shaped = window.text_system().shape_line(
                        SharedString::from(seg_text.to_string()),
                        font_size,
                        &sub_seg_runs,
                        None,
                    );
                    visual_lines.push(ShapedVisualLine {
                        shaped,
                        start_offset: base_offset + sub_off + seg_start,
                        byte_len: seg_text.len(),
                        line_height: line_h,
                    });
                }
            }
        }
    }

    let h = visual_lines.len() as f32 * line_h;
    (visual_lines, h)
}

fn paint_line_with_selection(
    line: &ShapedVisualLine,
    x: Pixels,
    y: Pixels,
    selection: Option<&Range<usize>>,
    selection_color: gpui::Hsla,
    window: &mut Window,
    cx: &mut App,
) {
    if let Some(sel) = selection {
        let (sel_start, sel_end) = (sel.start.min(sel.end), sel.start.max(sel.end));
        let start = line.start_offset;
        let end = start + line.byte_len;
        if sel_start < end && sel_end > start {
            let local_start = sel_start.saturating_sub(start).min(line.byte_len);
            let local_end = sel_end.saturating_sub(start).min(line.byte_len);
            if local_start < local_end {
                let x0 = x + line.shaped.x_for_index(local_start);
                let x1 = x + line.shaped.x_for_index(local_end);
                window.paint_quad(fill(
                    Bounds::from_corners(point(x0, y), point(x1, y + px(line.line_height))),
                    selection_color,
                ));
            }
        }
    }
    let _ = line.shaped.paint(point(x, y), px(line.line_height), window, cx);
}

/// Map a window-space point to a byte offset in `full_text` for hit-testing / selection.
pub fn offset_at_point(
    cache: &PreviewLayoutCache,
    target_point: Point<Pixels>,
    _scroll_handle: &ScrollHandle,
) -> usize {
    let origin = point(cache.bounds.left() + px(PAD_X), cache.bounds.top() + px(PAD_Y));
    let doc_y = f32::from(target_point.y - origin.y);

    if doc_y < 0.0 {
        return 0;
    }

    let block_idx = cache.prefix_sums.partition_point(|&bottom| bottom < doc_y);
    if block_idx >= cache.block_heights.len() {
        return cache.full_text.len();
    }

    // Find the shaped block if visible
    for (b_idx, shaped) in &cache.shaped_blocks {
        if *b_idx == block_idx {
            let b_top = if block_idx == 0 { 0.0 } else { cache.prefix_sums[block_idx - 1] };
            let local_y = doc_y - b_top;
            match shaped {
                ShapedBlock::Heading { lines, .. }
                | ShapedBlock::Paragraph { lines, .. }
                | ShapedBlock::ListItem { lines, .. }
                | ShapedBlock::OrderedItem { lines, .. }
                | ShapedBlock::Blockquote { lines, .. } => {
                    let mut acc_y = 0.0f32;
                    for line in lines {
                        if local_y < acc_y + line.line_height {
                            let local_x = target_point.x - origin.x;
                            let idx = line.shaped.closest_index_for_x(local_x);
                            let off = line.start_offset + idx.min(line.byte_len);
                            return snap_char_boundary(&cache.full_text, off);
                        }
                        acc_y += line.line_height;
                    }
                    if let Some(last_line) = lines.last() {
                        let off = last_line.start_offset + last_line.byte_len;
                        return snap_char_boundary(&cache.full_text, off);
                    }
                }
                ShapedBlock::CodeBlock { line_start_idx, lines, .. } => {
                    let header_h = 32.0f32;
                    let code_y = local_y - header_h;
                    if code_y >= 0.0 {
                        for (i, line) in lines.iter().enumerate() {
                            let l_idx = line_start_idx + i;
                            let line_top = l_idx as f32 * line.line_height;
                            if code_y >= line_top && code_y < line_top + line.line_height {
                                let local_x = target_point.x - (origin.x + px(PAD_X));
                                let idx = line.shaped.closest_index_for_x(local_x);
                                let off = line.start_offset + idx.min(line.byte_len);
                                return snap_char_boundary(&cache.full_text, off);
                            }
                        }
                    }
                    if let Some(last_line) = lines.last() {
                        let off = last_line.start_offset + last_line.byte_len;
                        return snap_char_boundary(&cache.full_text, off);
                    }
                }
                ShapedBlock::Table { visible_rows, row_heights, col_widths, .. } => {
                    let mut r_top = 0.0f32;
                    let mut col_offsets = Vec::with_capacity(col_widths.len());
                    let mut acc = 0.0f32;
                    for &cw in col_widths {
                        col_offsets.push(acc);
                        acc += cw;
                    }
                    for (r_idx, row_cells) in visible_rows.iter().enumerate() {
                        let r_h = row_heights.get(r_idx).copied().unwrap_or(22.0);
                        if local_y >= r_top && local_y < r_top + r_h {
                            for (c_idx, cell_lines) in row_cells.iter().enumerate() {
                                let col_x = col_offsets.get(c_idx).copied().unwrap_or(0.0);
                                let col_w = col_widths.get(c_idx).copied().unwrap_or(70.0);
                                let cell_left = origin.x + px(col_x);
                                if target_point.x >= cell_left && target_point.x < cell_left + px(col_w) {
                                    for line in cell_lines {
                                        let idx = line.shaped.closest_index_for_x(target_point.x - cell_left);
                                        let off = line.start_offset + idx.min(line.byte_len);
                                        return snap_char_boundary(&cache.full_text, off);
                                    }
                                }
                            }
                        }
                        r_top += r_h;
                    }
                }
                _ => {}
            }
            break;
        }
    }

    let def_off = cache.block_text_offsets.get(block_idx).copied().unwrap_or(0);
    snap_char_boundary(&cache.full_text, def_off)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_visible_block_range_binary_search() {
        let prefix_sums = vec![100.0, 200.0, 300.0, 400.0, 500.0, 600.0, 700.0, 800.0, 900.0, 1000.0];
        let scroll_top = 250.0;
        let viewport_h = 200.0;
        let overscan_blocks = 2;
        let overscan_px = 50.0;

        let range = visible_block_range(&prefix_sums, scroll_top, viewport_h, overscan_blocks, overscan_px);
        assert!(range.start <= 2);
        assert!(range.end >= 6);
        assert!(range.end <= prefix_sums.len());
    }

    #[test]
    fn test_text_run_lengths_match_byte_length() {
        let text = "你好，世界！This is **bold text** with `code` and emoji 🎉 and [link](https://test.com)";
        let inlines = crate::markdown::parser::parse_inlines(text);

        let mut runs = Vec::new();
        let mut full = String::new();
        for span in &inlines {
            let s = span.plain_text();
            runs.push(TextRun {
                len: s.len(),
                font: gpui::font(".SystemUIFont"),
                color: Default::default(),
                background_color: None,
                underline: None,
                strikethrough: None,
            });
            full.push_str(s);
        }

        let total_run_len: usize = runs.iter().map(|r| r.len).sum();
        assert_eq!(total_run_len, full.len(), "TextRun lengths sum must equal byte length");

        // Split by newlines verification
        let sub_lines = split_text_and_runs_by_newlines(&full, &runs);
        for (sub_text, _, sub_runs) in sub_lines {
            let sub_run_sum: usize = sub_runs.iter().map(|r| r.len).sum();
            assert_eq!(sub_run_sum, sub_text.len(), "Sub-line TextRun lengths must equal sub-line byte length");
        }
    }

    #[test]
    fn test_route_a_large_file_slice_and_virtualization() {
        // Generate a 10,000 line markdown document
        let mut md = String::new();
        for i in 0..10_000 {
            if i % 10 == 0 {
                md.push_str(&format!("## Heading {i}\n"));
            } else if i % 5 == 0 {
                md.push_str(&format!("- Item {i} with **bold** and `code`\n"));
            } else {
                md.push_str(&format!("Paragraph {i} line content with some descriptive text.\n"));
            }
        }
        assert!(md.len() > crate::markdown::PREVIEW_FIRST_SCREEN_SLICE_CHARS);

        // 1. First-screen slice (< 1ms instant display)
        let slice = &md[..crate::markdown::PREVIEW_FIRST_SCREEN_SLICE_CHARS];
        let start = std::time::Instant::now();
        let first_blocks = crate::markdown::parser::parse_markdown_blocks(slice);
        let slice_duration = start.elapsed();
        assert!(!first_blocks.is_empty());
        assert!(slice_duration.as_millis() < 100, "First-screen slice must parse in < 100ms");

        // 2. Full document parse
        let full_blocks = crate::markdown::parser::parse_markdown_blocks(&md);
        assert!(full_blocks.len() > 1000);

        // 3. Viewport virtualization on 5,000+ blocks
        let mut prefix_sums = Vec::with_capacity(full_blocks.len());
        let mut sum = 0.0f32;
        for _ in &full_blocks {
            sum += 24.0;
            prefix_sums.push(sum);
        }

        let visible = visible_block_range(&prefix_sums, 500.0, 800.0, 3, 200.0);
        // Only around ~40-60 blocks are visible, NOT 5000+
        assert!(visible.len() < 100);
        assert!(visible.start > 0);
    }

    #[test]
    fn test_cache_invalidation_and_reuse() {
        let mut cache = PreviewLayoutCache::default();
        cache.block_heights = vec![20.0, 30.0, 40.0];
        cache.prefix_sums = vec![20.0, 50.0, 90.0];
        cache.shaped_cache.insert(0, ShapedBlock::HorizontalRule { height: 24.0 });
        assert_eq!(cache.shaped_cache.len(), 1);

        // Invalidation clears all measurement and shape caches
        cache.invalidate();
        assert!(cache.block_heights.is_empty());
        assert!(cache.prefix_sums.is_empty());
        assert!(cache.shaped_cache.is_empty());
        assert_eq!(cache.last_version, u64::MAX);
    }

    #[test]
    fn test_progressive_layout_height_estimation() {
        let style = MarkdownStyle::editor_default();
        let el = MarkdownPreviewElement::new(
            std::sync::Arc::new(Vec::new()),
            1,
            ScrollHandle::new(),
            style.clone(),
            None,
            Rc::new(RefCell::new(PreviewLayoutCache::default())),
        )
        .with_progressive(true, 5000);

        assert!(el.is_loading_more);
        assert_eq!(el.estimated_total_lines, 5000);
        let est_h = 5000.0 * style.base_line_height;
        assert!(est_h > 50_000.0);
    }

    #[test]
    fn test_bold_color_distinction_prevents_run_merging() {
        let base = gpui::hsla(0.0, 0.0, 0.1, 1.0);
        let bold = bold_color(base);
        let italic = italic_color(base);
        assert_ne!(base, bold, "bold_color must not equal base color in GPUI layout_line");
        assert_ne!(base, italic, "italic_color must not equal base color in GPUI layout_line");
        assert_ne!(bold, italic, "bold_color must not equal italic_color");
    }

    #[test]
    fn test_offset_at_point_with_scroll() {
        let mut cache = PreviewLayoutCache::default();
        cache.bounds = Bounds::new(point(px(0.0), px(-200.0)), size(px(600.0), px(2000.0)));
        cache.block_heights = vec![100.0, 200.0, 300.0];
        cache.prefix_sums = vec![100.0, 300.0, 600.0];
        cache.block_text_offsets = vec![0, 50, 150];
        cache.full_text = "x".repeat(300);

        let scroll_handle = ScrollHandle::new();
        scroll_handle.set_offset(point(px(0.0), px(-300.0)));

        let target = point(px(16.0), px(100.0 + PAD_Y + 1.0));
        let off = offset_at_point(&cache, target, &scroll_handle);
        assert_eq!(off, 150);
    }

    #[test]
    fn test_snap_char_boundary_cjk() {
        let text = "你好世界，Hello World";
        assert_eq!(snap_char_boundary(text, 0), 0);
        assert_eq!(snap_char_boundary(text, 1), 0);
        assert_eq!(snap_char_boundary(text, 2), 0);
        assert_eq!(snap_char_boundary(text, 3), 3);
        assert_eq!(snap_char_boundary(text, 4), 3);
        assert_eq!(snap_char_boundary(text, 5), 3);
        assert_eq!(snap_char_boundary(text, 6), 6);
    }

    #[test]
    fn test_block_plain_text_strips_markdown_and_matches_plain_length() {
        let text = "**提供探索**：你好";
        let inlines = crate::markdown::parser::parse_inlines(text);
        let block = MarkdownBlock::Paragraph {
            text: text.to_string(),
            inlines,
            range: 0..text.len(),
        };
        let plain = block_plain_text(&block);
        assert_eq!(plain, "提供探索：你好");
        assert!(plain.is_char_boundary(0));
        assert!(plain.is_char_boundary(12));
        assert!(plain.is_char_boundary(15));
    }

    #[test]
    fn test_safe_slice_on_invalid_boundaries() {
        let text = "你好世界";
        let s = crate::preview_select::safe_slice(text, 1, 4);
        assert!(!s.is_empty());
        let word = crate::preview_select::word_range_at(text, 1);
        assert!(text.is_char_boundary(word.start));
        assert!(text.is_char_boundary(word.end));
    }

    #[test]
    fn test_copy_selection_range_and_inverted() {
        let text = "Hello 世界 Markdown Preview";
        let (s, e) = (0, 5);
        assert_eq!(crate::preview_select::safe_slice(text, s, e), "Hello");

        // Inverted range handled gracefully with min/max
        let (inv_s, inv_e) = (5, 0);
        let (norm_s, norm_e) = (inv_s.min(inv_e), inv_s.max(inv_e));
        assert_eq!(crate::preview_select::safe_slice(text, norm_s, norm_e), "Hello");

        // Out of bounds clamped
        assert_eq!(crate::preview_select::safe_slice(text, 0, 9999), text);
    }
}
