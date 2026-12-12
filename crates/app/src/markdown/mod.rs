//! Unified Markdown Module for Photonix.
//!
//! Provides a unified styling manager, robust AST parser, and high-fidelity
//! GPUI renderer for both the central editor preview and LLM chat bubbles.

pub mod ast;
pub mod parser;
pub mod render;
pub mod style;
pub mod view;

pub use ast::{InlineSpan, MarkdownBlock, PreviewLine, PreviewLineKind};
pub use parser::{
    blocks_to_lines, parse_inlines, parse_markdown_blocks, parse_markdown_blocks_with_cancel,
};
pub use render::{
    render_markdown, render_markdown_blocks, render_markdown_cached,
};
pub use style::{MarkdownStyle, MarkdownStyleVariant};
pub use view::{
    offset_at_point, visible_block_range, MarkdownPreviewElement, PreviewLayoutCache,
};

/// Instant first-screen preview slice threshold (~50 - 100 lines, 8KB) for sub-millisecond initial paint.
pub const PREVIEW_INSTANT_FIRST_SCREEN_CHARS: usize = 8_192;

/// First-screen instant preview slice threshold (compatibility alias).
pub const PREVIEW_FIRST_SCREEN_SLICE_CHARS: usize = PREVIEW_INSTANT_FIRST_SCREEN_CHARS;

/// Absolute safety upper bound for automatic markdown parsing (5,000,000 chars, ~120,000 lines).
/// Files exceeding this still provide a "Force Enable" button for user control.
pub const PREVIEW_PARSE_MAX_CHARS: usize = 5_000_000;

/// Unified snippet prefix cap.
pub const PREVIEW_SNIPPET_PREFIX_CHARS: usize = 32_768;
