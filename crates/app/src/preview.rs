//! GPUI-rendered Markdown preview panel (P1-C01 / Markdown 2.0).
//!
//! Powered by the unified Markdown system in `crate::markdown`:
//! - Single source of truth for styling (MarkdownStyleManager)
//! - Robust block & inline AST parser
//! - High-fidelity modern renderer matching benchmark screenshot 2

use gpui::Div;

#[allow(unused_imports)]
pub use crate::markdown::{
    blocks_to_lines, parse_markdown_blocks, parse_markdown_blocks_with_cancel, MarkdownBlock,
    MarkdownStyle, PreviewLine, PreviewLineKind,
};

/// Cached compact preview for chat bubbles — styled via MarkdownStyle::chat_compact().
pub fn markdown_preview_compact_cached(
    md: &str,
    cache_key: u64,
    cache: &mut (u64, Vec<MarkdownBlock>),
) -> Div {
    let style = MarkdownStyle::chat_compact();
    crate::markdown::render_markdown_cached(md, cache_key, cache, &style)
}

/// Render pre-parsed blocks (legacy / test utility).
#[allow(dead_code)]
pub fn render_markdown_blocks(blocks: &[MarkdownBlock], padded: bool) -> Div {
    let style = MarkdownStyle::sidebar();
    crate::markdown::render_markdown_blocks(blocks, &style, padded)
}

/// Full-page central editor preview rendering matching benchmark screenshot 2.
#[allow(dead_code)]
pub fn render_markdown_editor(md: &str) -> Div {
    let style = MarkdownStyle::editor_default();
    crate::markdown::render_markdown(md, &style)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_table_block() {
        let md = "| A | B |\n|---|---|\n| 1 | 2 |";
        let blocks = parse_markdown_blocks(md);
        assert!(matches!(&blocks[0], MarkdownBlock::Table { rows, .. } if rows.len() == 2));
    }

    #[test]
    fn prose_with_pipe_is_not_a_table() {
        let md = "Hello | world\n\nUse A | B as examples.";
        let blocks = parse_markdown_blocks(md);
        assert!(
            blocks.iter().all(|b| !matches!(b, MarkdownBlock::Table { .. })),
            "unexpected table: {blocks:?}"
        );
    }

    #[test]
    fn root_render_path_never_invokes_markdown_parser_or_editor() {
        // Plan §10 static assertion: RootView::render must never invoke
        // render_markdown_editor, parse_markdown_blocks, or document_text.
        let root_rs = include_str!("root.rs");
        let render_start = root_rs
            .find("impl Render for RootView")
            .expect("RootView Render impl not found");
        let render_body = &root_rs[render_start..];

        assert!(
            !render_body.contains("render_markdown_editor"),
            "RootView::render must not invoke render_markdown_editor; use isolated cached preview entity"
        );
        assert!(
            !render_body.contains("parse_markdown_blocks"),
            "RootView::render must not invoke parse_markdown_blocks; parse must run only in idle scheduler"
        );
        assert!(
            !render_body.contains("document_text("),
            "RootView::render must not invoke document_text on preview path"
        );
        assert!(
            render_body.contains("cached_flex_fill(&self.center_preview)"),
            "RootView::render must embed center_preview with cached_flex_fill"
        );
    }
}
