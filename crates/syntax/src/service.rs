//! Background highlight requests with version tagging.

use std::sync::mpsc;

use photonix_core::LanguageHint;

use crate::highlighter::HighlightSpan;
use crate::worker::HighlightWorker;

/// Syntax language identifier (Markdown + Tree-sitter L1).
pub type LanguageId = LanguageHint;

/// Spawn highlight work on the persistent background worker.
pub fn spawn_highlight(
    text: String,
    language: LanguageId,
    version: u64,
    generation: u64,
    custom_keywords: Option<Vec<String>>,
) -> mpsc::Receiver<(u64, u64, Vec<HighlightSpan>)> {
    HighlightWorker::global().request(text, language, version, generation, custom_keywords)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn background_highlight_returns_version() {
        let rx = spawn_highlight("# Title\n".into(), LanguageHint::Markdown, 42, 1, None);
        let (generation, version, spans) = rx.recv().unwrap();
        assert_eq!(generation, 1);
        assert_eq!(version, 42);
        assert!(!spans.is_empty());
    }

    #[test]
    fn plaintext_returns_spans_for_code_like_text() {
        let rx = spawn_highlight(
            "class Foo {\n  return 1;\n}".into(),
            LanguageHint::Plain,
            1,
            1,
            None,
        );
        let (_, _, spans) = rx.recv().unwrap();
        assert!(!spans.is_empty());
    }
}
