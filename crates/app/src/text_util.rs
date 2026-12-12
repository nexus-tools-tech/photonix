//! UTF-8 safe string helpers for GPUI / DirectWrite text shaping.

use gpui::{App, ClipboardItem, TextRun};

/// Normalize Windows / mixed clipboard newlines to `\n`.
pub fn normalize_clipboard_newlines(text: String) -> String {
    if text.contains('\r') {
        text.replace("\r\n", "\n").replace('\r', "\n")
    } else {
        text
    }
}

/// Read text from GPUI's clipboard, falling back to the OS clipboard.
pub fn read_clipboard_text(cx: &App) -> Option<String> {
    let gpui_text = cx.read_from_clipboard().and_then(|item| item.text());
    let text = match gpui_text {
        Some(text) if !text.is_empty() => text,
        _ => {
            let mut clip = match arboard::Clipboard::new() {
                Ok(c) => c,
                Err(err) => {
                    photonix_logging::px_warn!(
                        target: "editor",
                        op = "editor.clipboard",
                        phase = "fail",
                        error = %err,
                        reason = "clipboard_open",
                        "clipboard read failed"
                    );
                    return None;
                }
            };
            match clip.get_text() {
                Ok(t) => t,
                Err(err) => {
                    photonix_logging::px_warn!(
                        target: "editor",
                        op = "editor.clipboard",
                        phase = "fail",
                        error = %err,
                        reason = "clipboard_read",
                        "clipboard read failed"
                    );
                    return None;
                }
            }
        }
    };
    let text = normalize_clipboard_newlines(text);
    if text.is_empty() {
        None
    } else {
        Some(text)
    }
}

pub fn write_clipboard_text(cx: &mut App, text: String) {
    if text.is_empty() {
        return;
    }
    cx.write_to_clipboard(ClipboardItem::new_string(text));
}

/// Truncate to at most `max_chars` Unicode scalars, appending an ellipsis when shortened.
pub fn truncate_chars(s: &str, max_chars: usize) -> String {
    if s.chars().count() <= max_chars {
        return s.to_string();
    }
    let truncated: String = s.chars().take(max_chars).collect();
    format!("{truncated}…")
}

/// Ensure `TextRun` byte lengths cover `text` exactly and only end on char boundaries.
pub fn normalize_text_runs(text: &str, runs: Vec<TextRun>, fallback: TextRun) -> Vec<TextRun> {
    let expected = text.len().max(1);
    let mut offset = 0usize;
    let mut valid = !runs.is_empty();
    for run in &runs {
        if run.len == 0 {
            valid = false;
            break;
        }
        offset += run.len;
        if !text.is_char_boundary(offset.min(text.len())) {
            valid = false;
            break;
        }
    }
    if valid && offset == expected {
        return runs;
    }
    vec![TextRun {
        len: expected,
        font: fallback.font,
        color: fallback.color,
        background_color: fallback.background_color,
        underline: fallback.underline,
        strikethrough: fallback.strikethrough,
    }]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn truncate_chars_cjk() {
        let s = "AI小说软件排行.md";
        let out = truncate_chars(s, 3);
        assert_eq!(out, "AI小…");
    }

    #[test]
    fn clipboard_newlines_normalize_crlf_and_cr() {
        assert_eq!(normalize_clipboard_newlines("a\r\nb\rc".into()), "a\nb\nc");
        assert_eq!(normalize_clipboard_newlines("plain".into()), "plain");
    }
}
