//! Structured Markdown Abstract Syntax Tree (AST).
//!
//! Provides both block-level and inline-level representations, ensuring full
//! compatibility with existing preview caches while enabling rich formatting
//! (bold, inline code, headings with subtitles, formatted tables, lists).

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum InlineSpan {
    Text(String),
    Bold(String),
    Italic(String),
    InlineCode(String),
    Link { label: String, url: String },
}

impl InlineSpan {
    pub fn plain_text(&self) -> &str {
        match self {
            Self::Text(s) | Self::Bold(s) | Self::Italic(s) | Self::InlineCode(s) => s.as_str(),
            Self::Link { label, .. } => label.as_str(),
        }
    }
}

/// Block-level Markdown representation.
/// Carries pre-parsed inline spans and source byte ranges (plan §7.3 Phase C)
/// so rendering never runs regex/split parsing on the UI thread.
#[derive(Clone, Debug, PartialEq)]
pub enum MarkdownBlock {
    Heading {
        level: u8,
        text: String,
        inlines: Vec<InlineSpan>,
        range: std::ops::Range<usize>,
    },
    Paragraph {
        text: String,
        inlines: Vec<InlineSpan>,
        range: std::ops::Range<usize>,
    },
    CodeBlock {
        lang: String,
        code: String,
        range: std::ops::Range<usize>,
    },
    ListItem {
        text: String,
        inlines: Vec<InlineSpan>,
        range: std::ops::Range<usize>,
    },
    OrderedItem {
        num: usize,
        text: String,
        inlines: Vec<InlineSpan>,
        range: std::ops::Range<usize>,
    },
    Blockquote {
        text: String,
        inlines: Vec<InlineSpan>,
        range: std::ops::Range<usize>,
    },
    HorizontalRule {
        range: std::ops::Range<usize>,
    },
    Table {
        rows: Vec<Vec<String>>,
        row_inlines: Vec<Vec<Vec<Vec<InlineSpan>>>>,
        range: std::ops::Range<usize>,
    },
}

impl MarkdownBlock {
    pub fn range(&self) -> std::ops::Range<usize> {
        match self {
            Self::Heading { range, .. }
            | Self::Paragraph { range, .. }
            | Self::CodeBlock { range, .. }
            | Self::ListItem { range, .. }
            | Self::OrderedItem { range, .. }
            | Self::Blockquote { range, .. }
            | Self::HorizontalRule { range }
            | Self::Table { range, .. } => range.clone(),
        }
    }

    pub fn text(&self) -> &str {
        match self {
            Self::Heading { text, .. }
            | Self::Paragraph { text, .. }
            | Self::ListItem { text, .. }
            | Self::OrderedItem { text, .. }
            | Self::Blockquote { text, .. } => text.as_str(),
            Self::CodeBlock { code, .. } => code.as_str(),
            Self::HorizontalRule { .. } | Self::Table { .. } => "",
        }
    }

    pub fn inlines(&self) -> &[InlineSpan] {
        match self {
            Self::Heading { inlines, .. }
            | Self::Paragraph { inlines, .. }
            | Self::ListItem { inlines, .. }
            | Self::OrderedItem { inlines, .. }
            | Self::Blockquote { inlines, .. } => inlines.as_slice(),
            Self::CodeBlock { .. } | Self::HorizontalRule { .. } | Self::Table { .. } => &[],
        }
    }

    /// Estimated line count for viewport layout before measurement (plan §7.2).
    pub fn estimated_line_count(&self) -> usize {
        match self {
            Self::Heading { .. } => 1,
            Self::Paragraph { text, .. } => {
                let explicit = text.split('\n').count();
                let wrap_est = (text.len() / 80).max(1);
                explicit.max(wrap_est)
            }
            Self::CodeBlock { code, .. } => code.lines().count().max(1),
            Self::ListItem { text, .. } => text.split('\n').count().max(1),
            Self::OrderedItem { text, .. } => text.split('\n').count().max(1),
            Self::Blockquote { text, .. } => text.split('\n').count().max(1),
            Self::HorizontalRule { .. } => 1,
            Self::Table { rows, .. } => rows.len().max(1),
        }
    }
}

/// Display-line model used for selectable previews or text layout calculations.
#[derive(Clone, Debug, PartialEq)]
pub enum PreviewLineKind {
    Heading(u8),
    Paragraph,
    Code,
    ListItem,
    OrderedItem(usize),
    Blockquote,
    TableHeader,
    TableCell,
    Rule,
    Spacer,
}

#[derive(Clone, Debug)]
pub struct PreviewLine {
    pub text: String,
    pub kind: PreviewLineKind,
}
