//! Modern High-Fidelity GPUI Markdown Renderer (Markdown 2.0).
//!
//! Fully aligned with txt editor metrics (14px font size, 18px line height, editor font),
//! clean neutral black/gray palette with sole blue accent, elegant SEMIBOLD bold text,
//! and complete word wrapping across prose and table cells.

use gpui::{div, prelude::*, px, Div, FontWeight};
use photonix_i18n::t;

use super::ast::{InlineSpan, MarkdownBlock};
use super::parser::{parse_inlines, parse_markdown_blocks};
use super::style::MarkdownStyle;

/// Render raw Markdown string using the specified style.
pub fn render_markdown(md: &str, style: &MarkdownStyle) -> Div {
    let blocks = parse_markdown_blocks(md);
    render_markdown_blocks(&blocks, style, true)
}

/// Cached compact preview for chat bubbles — keyed by content hash + cache slot.
pub fn render_markdown_cached(
    md: &str,
    cache_key: u64,
    cache: &mut (u64, Vec<MarkdownBlock>),
    style: &MarkdownStyle,
) -> Div {
    if cache.0 != cache_key {
        cache.0 = cache_key;
        cache.1 = parse_markdown_blocks(md);
    }
    render_markdown_blocks(&cache.1, style, false)
}

/// Render pre-parsed Markdown blocks.
pub fn render_markdown_blocks(
    blocks: &[MarkdownBlock],
    style: &MarkdownStyle,
    padded: bool,
) -> Div {
    let truncated = blocks.len() > 1024;
    let visible = if truncated { &blocks[..1024] } else { blocks };

    div()
        .w_full()
        .min_w_0()
        .max_w_full()
        .overflow_hidden()
        .flex()
        .flex_col()
        .font_family(crate::design::typography::editor_font_family())
        .when(padded, |el| {
            el.px(px(style.container_pad_x))
                .py(px(style.container_pad_y))
        })
        .children(visible.iter().map(|b| render_block(b, style)))
        .when(truncated, |el| {
            el.child(
                div()
                    .pt_2()
                    .text_xs()
                    .text_color(style.fg_muted)
                    .child(photonix_i18n::t("markdown.truncated")),
            )
        })
}

fn render_block(block: &MarkdownBlock, style: &MarkdownStyle) -> Div {
    match block {
        MarkdownBlock::Heading { level, inlines, .. } => render_heading(*level, inlines, style),
        MarkdownBlock::Paragraph { inlines, .. } => render_paragraph(inlines, style),
        MarkdownBlock::CodeBlock { lang, code, .. } => render_code_block(lang, code, style),
        MarkdownBlock::ListItem { inlines, .. } => render_list_item(inlines, style),
        MarkdownBlock::OrderedItem { num, inlines, .. } => render_ordered_item(*num, inlines, style),
        MarkdownBlock::Blockquote { inlines, .. } => render_blockquote(inlines, style),
        MarkdownBlock::HorizontalRule { .. } => render_horizontal_rule(style),
        MarkdownBlock::Table { rows, row_inlines, .. } => render_table(rows, row_inlines.as_slice(), style),
    }
}

/// Render headings: elegant SEMIBOLD weight (no harsh black chunks),
/// H1 with signature subtle bottom divider.
fn render_heading(level: u8, inlines: &[InlineSpan], style: &MarkdownStyle) -> Div {
    let font_size = style.heading_size(level);

    if level == 1 {
        // H1 with bottom divider line
        div()
            .w_full()
            .min_w_0()
            .max_w_full()
            .mt(px(style.h1_margin_top))
            .mb(px(style.h1_margin_bottom))
            .flex()
            .flex_col()
            .child(
                div()
                    .w_full()
                    .min_w_0()
                    .text_size(font_size)
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(style.heading_fg)
                    .line_height(px(style.base_line_height * 1.35))
                    .pb(px(style.h1_border_padding_bottom))
                    .child(render_inline_spans(inlines, style)),
            )
            .child(
                // 1px subtle divider
                div().w_full().h(px(1.0)).bg(style.h1_border_color),
            )
    } else {
        let (mt, mb) = match level {
            2 => (style.h2_margin_top, style.h2_margin_bottom),
            3 => (style.h3_margin_top, style.h3_margin_bottom),
            _ => (style.h3_margin_top * 0.8, style.h3_margin_bottom * 0.8),
        };

        div()
            .w_full()
            .min_w_0()
            .max_w_full()
            .mt(px(mt))
            .mb(px(mb))
            .text_size(font_size)
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(style.heading_fg)
            .line_height(px(style.base_line_height * 1.3))
            .child(render_inline_spans(inlines, style))
    }
}

/// Render standard paragraph strictly aligned with txt editor line height & size.
fn render_paragraph(inlines: &[InlineSpan], style: &MarkdownStyle) -> Div {
    div()
        .w_full()
        .min_w_0()
        .max_w_full()
        .mb(px(style.paragraph_margin_bottom))
        .text_size(px(style.base_font_size))
        .line_height(px(style.base_line_height))
        .text_color(style.fg_primary)
        .child(render_inline_spans(inlines, style))
}

/// Render unordered list item with delicate micro dot.
fn render_list_item(inlines: &[InlineSpan], style: &MarkdownStyle) -> Div {
    div()
        .w_full()
        .min_w_0()
        .max_w_full()
        .pl(px(style.list_indent))
        .mb(px(style.list_item_gap))
        .flex()
        .flex_row()
        .items_start()
        .gap_2()
        .child(
            // Micro bullet dot vertically centered with text baseline
            div()
                .mt(px(style.base_line_height * 0.38))
                .w(px(style.bullet_size))
                .h(px(style.bullet_size))
                .rounded_full()
                .bg(style.bullet_color)
                .flex_shrink_0(),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .max_w_full()
                .text_size(px(style.base_font_size))
                .line_height(px(style.base_line_height))
                .text_color(style.fg_primary)
                .child(render_inline_spans(inlines, style)),
        )
}

/// Render ordered list item with clean numerical counter.
fn render_ordered_item(num: usize, inlines: &[InlineSpan], style: &MarkdownStyle) -> Div {
    div()
        .w_full()
        .min_w_0()
        .max_w_full()
        .pl(px(style.list_indent))
        .mb(px(style.list_item_gap))
        .flex()
        .flex_row()
        .items_start()
        .gap_2()
        .child(
            div()
                .w(px(20.0))
                .flex_shrink_0()
                .text_size(px(style.base_font_size))
                .line_height(px(style.base_line_height))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(style.fg_muted)
                .child(format!("{num}.")),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .max_w_full()
                .text_size(px(style.base_font_size))
                .line_height(px(style.base_line_height))
                .text_color(style.fg_primary)
                .child(render_inline_spans(inlines, style)),
        )
}

/// Render modern table:
/// - Header has light gray background (`table_header_bg`).
/// - All other rows have NO background!
/// - Default multi-line wrapping in all cells.
fn render_table(
    rows: &[Vec<String>],
    row_inlines: &[Vec<Vec<Vec<InlineSpan>>>],
    style: &MarkdownStyle,
) -> Div {
    if rows.is_empty() {
        return div();
    }

    div()
        .w_full()
        .max_w_full()
        .min_w_0()
        .my_2()
        .border_1()
        .border_color(style.table_border)
        .rounded(px(style.table_radius))
        .overflow_hidden()
        .children(rows.iter().enumerate().map(|(row_idx, row)| {
            let is_header = row_idx == 0;
            // Only header has light gray background; all other rows have NO background!
            let bg_color = if is_header {
                style.table_header_bg
            } else {
                gpui::rgba(0x00000000).into()
            };

            div()
                .flex()
                .flex_row()
                .w_full()
                .min_w_0()
                .bg(bg_color)
                .when(row_idx > 0, |el| {
                    el.border_t_1().border_color(style.table_border)
                })
                .children(row.iter().enumerate().map(|(col_idx, cell_text)| {
                    // Split on newlines to guarantee clean multi-line display without overlap
                    let lines: Vec<&str> = cell_text.split('\n').collect();

                    div()
                        .flex_1()
                        .min_w(px(70.0))
                        .max_w_full()
                        .px(px(style.table_cell_pad_x))
                        .py(px(style.table_cell_pad_y))
                        .text_size(px(style.base_font_size))
                        .line_height(px(style.base_line_height))
                        .flex()
                        .flex_col()
                        .gap_1()
                        .when(is_header, |el| {
                            el.font_weight(FontWeight::SEMIBOLD)
                                .text_color(style.table_header_fg)
                        })
                        .when(!is_header, |el| el.text_color(style.fg_primary))
                        .children(lines.into_iter().enumerate().map(|(line_idx, sub_line)| {
                            let cell_inlines = row_inlines
                                .get(row_idx)
                                .and_then(|r| r.get(col_idx))
                                .and_then(|c| c.get(line_idx));
                            if let Some(inlines) = cell_inlines {
                                div()
                                    .w_full()
                                    .min_w_0()
                                    .child(render_inline_spans(inlines, style))
                            } else {
                                let fallback = parse_inlines(sub_line);
                                div()
                                    .w_full()
                                    .min_w_0()
                                    .child(render_inline_spans(&fallback, style))
                            }
                        }))
                }))
        }))
}

/// Render code block card with monospace font and language tag.
fn render_code_block(lang: &str, code: &str, style: &MarkdownStyle) -> Div {
    let display_lang = if lang.is_empty() {
        t("preview.code")
    } else {
        lang.to_string()
    };

    div()
        .w_full()
        .min_w_0()
        .max_w_full()
        .my_2()
        .p(px(style.code_padding))
        .rounded(px(style.code_radius))
        .bg(style.code_bg)
        .border_1()
        .border_color(style.code_border)
        .child(
            // Header tag with language name
            div()
                .flex()
                .flex_row()
                .justify_between()
                .items_center()
                .mb_1()
                .child(
                    div()
                        .text_xs()
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(style.fg_muted)
                        .child(display_lang),
                ),
        )
        .child(
            // Code text strictly wrapped per line
            div()
                .w_full()
                .min_w_0()
                .overflow_x_hidden()
                .text_size(px(style.base_font_size))
                .line_height(px(style.base_line_height))
                .font_family(crate::design::typography::editor_font_family())
                .text_color(style.fg_primary)
                .children(code.split('\n').map(|line| {
                    div()
                        .w_full()
                        .min_w_0()
                        .whitespace_normal()
                        .child(if line.is_empty() { " ".to_string() } else { line.to_string() })
                })),
        )
}

/// Render blockquote with clean accent border bar.
fn render_blockquote(inlines: &[InlineSpan], style: &MarkdownStyle) -> Div {
    div()
        .w_full()
        .min_w_0()
        .max_w_full()
        .my_2()
        .pl(px(style.blockquote_pad_left))
        .border_l_3()
        .border_color(style.blockquote_bar)
        .text_size(px(style.base_font_size))
        .line_height(px(style.base_line_height))
        .text_color(style.fg_muted)
        .child(render_inline_spans(inlines, style))
}

/// Render horizontal rule divider.
fn render_horizontal_rule(style: &MarkdownStyle) -> Div {
    div()
        .w_full()
        .my_3()
        .h(px(1.0))
        .bg(style.hr_color)
}

/// Render inline spans with strict auto-wrapping (`whitespace_normal`),
/// SEMIBOLD bold (never harsh black/thick), and inline code capsules.
fn render_inline_spans(spans: &[InlineSpan], style: &MarkdownStyle) -> Div {
    // Fast path: if there is only 1 plain text span, render directly for native DirectWrite wrapping.
    if spans.len() == 1 {
        if let InlineSpan::Text(s) = &spans[0] {
            return div()
                .w_full()
                .min_w_0()
                .whitespace_normal()
                .line_height(px(style.base_line_height))
                .child(s.clone());
        }
    }

    // Rich path: render text spans, semibold spans, and inline code capsules.
    div()
        .w_full()
        .min_w_0()
        .max_w_full()
        .flex()
        .flex_row()
        .flex_wrap()
        .items_baseline()
        .line_height(px(style.base_line_height))
        .children(spans.iter().map(|span| match span {
            InlineSpan::Text(s) => div()
                .min_w_0()
                .max_w_full()
                .whitespace_normal()
                .line_height(px(style.base_line_height))
                .child(s.clone()),
            // SEMIBOLD instead of heavy BOLD to avoid overly dark/thick chunks
            InlineSpan::Bold(s) => div()
                .min_w_0()
                .max_w_full()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(style.fg_primary)
                .whitespace_normal()
                .line_height(px(style.base_line_height))
                .child(s.clone()),
            InlineSpan::Italic(s) => div()
                .min_w_0()
                .max_w_full()
                .whitespace_normal()
                .line_height(px(style.base_line_height))
                .child(s.clone()),
            InlineSpan::InlineCode(code) => div()
                .mx(px(2.0))
                .px(px(style.inline_code_pad_x))
                .py(px(style.inline_code_pad_y))
                .rounded(px(style.inline_code_radius))
                .bg(style.inline_code_bg)
                .text_color(style.inline_code_fg)
                .text_size(px(style.base_font_size * 0.92))
                .line_height(px(style.base_line_height))
                .font_family(crate::design::typography::editor_font_family())
                .max_w_full()
                .child(code.clone()),
            InlineSpan::Link { label, .. } => div()
                .min_w_0()
                .max_w_full()
                .text_color(style.link_color)
                .whitespace_normal()
                .line_height(px(style.base_line_height))
                .child(label.clone()),
        }))
}
