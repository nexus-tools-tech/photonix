//! Context menu and selection utilities for Markdown preview (Markdown 2.0).
//! Full document `shape_doc` deleted per plan §7.2 Phase B & §13.

use std::ops::Range;
use gpui::{Pixels, Point};

#[derive(Clone, Debug)]
pub struct PreviewContextMenu {
    pub position: Point<Pixels>,
    pub selected_text: String,
}

/// Safely slice a string by byte range without panicking on mid-character boundaries.
pub fn safe_slice(text: &str, mut start: usize, mut end: usize) -> &str {
    start = start.min(text.len());
    end = end.min(text.len()).max(start);
    while start > 0 && !text.is_char_boundary(start) {
        start -= 1;
    }
    while end < text.len() && !text.is_char_boundary(end) {
        end += 1;
    }
    if start >= end {
        ""
    } else {
        &text[start..end]
    }
}

/// Expand `idx` to the surrounding word (whitespace/punctuation-delimited).
/// Used by the right-click menu when there is no active selection.
pub fn word_range_at(text: &str, mut idx: usize) -> Range<usize> {
    idx = idx.min(text.len());
    while idx > 0 && !text.is_char_boundary(idx) {
        idx -= 1;
    }
    let bytes = text.as_bytes();
    let is_word = |b: u8| {
        !b.is_ascii_whitespace()
            && !matches!(
                b,
                b'|' | b'`'
                    | b'*'
                    | b'_'
                    | b'['
                    | b']'
                    | b'('
                    | b')'
                    | b'{'
                    | b'}'
                    | b','
                    | b'.'
                    | b';'
                    | b':'
                    | b'"'
                    | b'\''
                    | b'!'
                    | b'?'
                    | b'<'
                    | b'>'
                    | b'='
                    | b'-'
                    | b'#'
            )
    };
    let mut start = idx;
    while start > 0 && is_word(bytes[start - 1]) {
        start -= 1;
    }
    let mut end = idx;
    while end < bytes.len() && is_word(bytes[end]) {
        end += 1;
    }
    while start > 0 && !text.is_char_boundary(start) {
        start -= 1;
    }
    while end < text.len() && !text.is_char_boundary(end) {
        end += 1;
    }
    if start >= end {
        idx..idx
    } else {
        start..end
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_word_range_at_basic() {
        let text = "Hello markdown world";
        assert_eq!(&text[word_range_at(text, 2)], "Hello");
        assert_eq!(&text[word_range_at(text, 6)], "markdown");
        assert_eq!(&text[word_range_at(text, 15)], "world");
    }

    #[test]
    fn test_word_range_at_whitespace_or_punctuation() {
        let text = "Hello (world)!";
        let r = word_range_at(text, 6);
        assert_eq!(r.start, r.end); // whitespace or paren
        assert_eq!(&text[word_range_at(text, 7)], "world");
    }

    #[test]
    fn test_safe_slice() {
        let text = "你好，世界";
        assert_eq!(safe_slice(text, 0, 6), "你好");
        // mid-boundary start or end doesn't panic
        assert_eq!(safe_slice(text, 1, 5), "你好");
    }

    #[test]
    fn test_selection_context_menu_priority() {
        let full_text = "The quick brown fox jumps over the lazy dog";
        // Case 1: active user selection (e.g. "brown fox")
        let active_selection = Some(10..19);
        let click_idx = 14; // clicked on "fox"
        let (start, end) = if let Some(sel) = &active_selection {
            let (a, b) = (sel.start.min(sel.end), sel.start.max(sel.end));
            if a < b {
                (a, b)
            } else {
                let range = word_range_at(full_text, click_idx);
                (range.start, range.end)
            }
        } else {
            let range = word_range_at(full_text, click_idx);
            (range.start, range.end)
        };
        assert_eq!(safe_slice(full_text, start, end), "brown fox");

        // Case 2: no selection, right-click on "jumps"
        let no_selection: Option<Range<usize>> = None;
        let click_idx2 = 22;
        let (start2, end2) = if let Some(sel) = &no_selection {
            let (a, b) = (sel.start.min(sel.end), sel.start.max(sel.end));
            if a < b {
                (a, b)
            } else {
                let range = word_range_at(full_text, click_idx2);
                (range.start, range.end)
            }
        } else {
            let range = word_range_at(full_text, click_idx2);
            (range.start, range.end)
        };
        assert_eq!(safe_slice(full_text, start2, end2), "jumps");
    }

    #[test]
    fn test_preview_selection_quote_generation() {
        let full_text = "# Markdown Title\n\nThis is a test paragraph in preview.";
        let sel = 18..42;
        let selected_text = safe_slice(full_text, sel.start, sel.end);
        let quote = crate::chat_panel::ChatSelectionQuote::from_selection("test.md", selected_text, 2, 2);
        assert!(quote.is_some());
        let q = quote.unwrap();
        assert_eq!(q.text, "This is a test paragraph");
        assert_eq!(q.file_label, "test.md");
        assert_eq!(q.start_line, 2);
        assert_eq!(q.end_line, 2);
    }
}
