//! Line and text transform commands (undo as single Transaction).

use std::ops::Range;

use crate::buffer::Buffer;
use crate::diff::diff_buffer_lines_to_transaction_refs;
use crate::edit_text::EditText;
use crate::transaction::{Edit, Transaction, TransactionKind};

pub fn sort_lines_from_buffer(buf: &Buffer, descending: bool) -> Transaction {
    const MAX_LINES_WHOLE_SORT: usize = 50_000;
    let line_count = buf.line_count();
    if line_count > MAX_LINES_WHOLE_SORT {
        return Transaction {
            kind: TransactionKind::Transform,
            label: Some("sort lines (refused: too many lines)".into()),
            edits: Vec::new(),
        };
    }
    let mut indices: Vec<usize> = (0..line_count).collect();
    if descending {
        indices.sort_by_key(|&b| std::cmp::Reverse(buf.line_cow(b)));
    } else {
        indices.sort_by_key(|&a| buf.line_cow(a));
    }
    let new_lines: Vec<std::sync::Arc<str>> = indices.iter().map(|&i| buf.line_cow(i)).collect();
    diff_buffer_lines_to_transaction_refs(buf, new_lines.iter().map(|s| s.as_ref()), "sort lines")
}

pub fn trim_lines_from_buffer(buf: &Buffer) -> Transaction {
    let mut edits = Vec::new();
    for line in 0..buf.line_count() {
        let text = buf.line_cow(line);
        let trimmed = text.trim_end();
        if trimmed != text.as_ref() {
            push_line_edit(buf, line, &text, trimmed, &mut edits);
        }
    }
    edits.sort_by_key(|b| std::cmp::Reverse(b.range.start));
    Transaction {
        kind: TransactionKind::Transform,
        label: Some("trim trailing".into()),
        edits,
    }
}

pub fn dedupe_lines_from_buffer(buf: &Buffer) -> Transaction {
    let mut seen = std::collections::HashSet::new();
    let mut edits = Vec::new();
    for line in 0..buf.line_count() {
        let text = buf.line_cow(line);
        if !seen.insert(text.to_string()) {
            let start = buf.line_start_char(line);
            let end = if line + 1 < buf.line_count() {
                buf.line_start_char(line + 1)
            } else {
                buf.len()
            };
            edits.push(Edit {
                range: start..end,
                new_text: EditText::empty(),
            });
        }
    }
    edits.sort_by_key(|b| std::cmp::Reverse(b.range.start));
    Transaction {
        kind: TransactionKind::Transform,
        label: Some("dedupe lines".into()),
        edits,
    }
}

pub fn normalize_eol_from_buffer(buf: &Buffer, crlf: bool) -> Transaction {
    let mut edits = Vec::new();
    if crlf {
        collect_crlf_edits(buf, &mut edits);
    } else {
        collect_lf_edits(buf, &mut edits);
    }
    edits.sort_by_key(|b| std::cmp::Reverse(b.range.start));
    Transaction {
        kind: TransactionKind::Transform,
        label: Some(if crlf {
            "normalize eol (CRLF)".into()
        } else {
            "normalize eol".into()
        }),
        edits,
    }
}

/// Scan buffer in rope chunks; `\r`/`\n` are ASCII so chunk boundaries only need
/// a one-byte carry for `\r` at end-of-chunk paired with `\n` at start-of-next.
fn collect_lf_edits(buf: &Buffer, edits: &mut Vec<Edit>) {
    let mut char_idx = 0usize;
    let mut pending_lone_cr = false;
    buf.for_each_chunk(|chunk| {
        let bytes = chunk.as_bytes();
        let mut i = 0;
        if pending_lone_cr {
            pending_lone_cr = false;
            if i < bytes.len() && bytes[i] == b'\n' {
                edits.push(Edit {
                    range: char_idx - 1..char_idx,
                    new_text: EditText::empty(),
                });
                i += 1;
                char_idx += 1;
            } else {
                edits.push(Edit {
                    range: char_idx - 1..char_idx,
                    new_text: EditText::from_text("\n"),
                });
            }
        }
        while i < bytes.len() {
            if bytes[i] == b'\r' {
                if i + 1 < bytes.len() {
                    if bytes[i + 1] == b'\n' {
                        edits.push(Edit {
                            range: char_idx..char_idx + 1,
                            new_text: EditText::empty(),
                        });
                        i += 2;
                        char_idx += 2;
                    } else {
                        edits.push(Edit {
                            range: char_idx..char_idx + 1,
                            new_text: EditText::from_text("\n"),
                        });
                        i += 1;
                        char_idx += 1;
                    }
                } else {
                    pending_lone_cr = true;
                    i += 1;
                    char_idx += 1;
                }
            } else {
                let c = chunk[i..].chars().next().unwrap();
                i += c.len_utf8();
                char_idx += 1;
            }
        }
    });
    if pending_lone_cr {
        edits.push(Edit {
            range: char_idx - 1..char_idx,
            new_text: EditText::from_text("\n"),
        });
    }
}

fn collect_crlf_edits(buf: &Buffer, edits: &mut Vec<Edit>) {
    let mut char_idx = 0usize;
    let mut prev_was_cr = false;
    buf.for_each_chunk(|chunk| {
        let bytes = chunk.as_bytes();
        let mut i = 0;
        while i < bytes.len() {
            let b = bytes[i];
            if b == b'\r' {
                prev_was_cr = true;
                i += 1;
                char_idx += 1;
            } else if b == b'\n' {
                if !prev_was_cr {
                    edits.push(Edit {
                        range: char_idx..char_idx,
                        new_text: EditText::from_text("\r"),
                    });
                }
                prev_was_cr = false;
                i += 1;
                char_idx += 1;
            } else {
                prev_was_cr = false;
                let c = chunk[i..].chars().next().unwrap();
                i += c.len_utf8();
                char_idx += 1;
            }
        }
    });
}

pub fn tabs_to_spaces_from_buffer(buf: &Buffer, tab_size: usize) -> Transaction {
    let spaces = " ".repeat(tab_size);
    let mut edits = Vec::new();
    for line in 0..buf.line_count() {
        let text = buf.line_cow(line);
        if !text.contains('\t') {
            continue;
        }
        let replaced = text.replace('\t', &spaces);
        push_line_edit(buf, line, &text, &replaced, &mut edits);
    }
    edits.sort_by_key(|b| std::cmp::Reverse(b.range.start));
    Transaction {
        kind: TransactionKind::Transform,
        label: Some("tabs to spaces".into()),
        edits,
    }
}

pub fn spaces_to_tabs_from_buffer(buf: &Buffer, tab_size: usize) -> Transaction {
    let spaces = " ".repeat(tab_size);
    let mut edits = Vec::new();
    for line in 0..buf.line_count() {
        let text = buf.line_cow(line);
        if !text.contains(&spaces) {
            continue;
        }
        let replaced = text.replace(&spaces, "\t");
        push_line_edit(buf, line, &text, &replaced, &mut edits);
    }
    edits.sort_by_key(|b| std::cmp::Reverse(b.range.start));
    Transaction {
        kind: TransactionKind::Transform,
        label: Some("spaces to tabs".into()),
        edits,
    }
}

fn push_line_edit(buf: &Buffer, line: usize, old: &str, new: &str, edits: &mut Vec<Edit>) {
    if old == new {
        return;
    }
    let start = buf.line_start_char(line);
    let end = start + old.chars().count();
    edits.push(Edit {
        range: start..end,
        new_text: EditText::from_text(new),
    });
}

pub fn transform_case_from_buffer(
    buf: &Buffer,
    range: Range<usize>,
    mode: CaseMode,
) -> Transaction {
    let start = range.start.min(buf.len());
    let end = range.end.min(buf.len());
    if start >= end {
        return Transaction {
            kind: TransactionKind::Transform,
            label: Some("case transform".into()),
            edits: vec![],
        };
    }
    let slice = buf.slice_chars(start, end - start);
    let replaced = match mode {
        CaseMode::Upper => slice.to_uppercase(),
        CaseMode::Lower => slice.to_lowercase(),
        CaseMode::Title => to_title_case(&slice),
    };
    Transaction {
        kind: TransactionKind::Transform,
        label: Some("case transform".into()),
        edits: vec![Edit {
            range: start..end,
            new_text: EditText::from_text(&replaced),
        }],
    }
}

pub fn sort_lines(text: &str, descending: bool) -> Transaction {
    sort_lines_from_buffer(&Buffer::from_text(text), descending)
}

pub fn trim_lines(text: &str) -> Transaction {
    trim_lines_from_buffer(&Buffer::from_text(text))
}

pub fn dedupe_lines(text: &str) -> Transaction {
    dedupe_lines_from_buffer(&Buffer::from_text(text))
}

pub fn normalize_eol(text: &str, crlf: bool) -> Transaction {
    normalize_eol_from_buffer(&Buffer::from_text(text), crlf)
}

pub fn tabs_to_spaces(text: &str, tab_size: usize) -> Transaction {
    tabs_to_spaces_from_buffer(&Buffer::from_text(text), tab_size)
}

pub fn spaces_to_tabs(text: &str, tab_size: usize) -> Transaction {
    spaces_to_tabs_from_buffer(&Buffer::from_text(text), tab_size)
}

pub fn transform_case(text: &str, range: Range<usize>, mode: CaseMode) -> Transaction {
    transform_case_from_buffer(&Buffer::from_text(text), range, mode)
}

#[derive(Debug, Clone, Copy)]
pub enum CaseMode {
    Upper,
    Lower,
    Title,
}

fn to_title_case(s: &str) -> String {
    s.split_whitespace()
        .map(|w| {
            let mut chars = w.chars();
            match chars.next() {
                None => String::new(),
                Some(c) => c.to_uppercase().collect::<String>() + chars.as_str(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

pub fn to_uppercase_range(text: &str, range: Range<usize>) -> Transaction {
    transform_case(text, range, CaseMode::Upper)
}

pub fn to_lowercase_range(text: &str, range: Range<usize>) -> Transaction {
    transform_case(text, range, CaseMode::Lower)
}

pub fn to_titlecase_range(text: &str, range: Range<usize>) -> Transaction {
    transform_case(text, range, CaseMode::Title)
}

#[cfg(test)]
mod tests {
    use super::{
        dedupe_lines, normalize_eol, tabs_to_spaces_from_buffer, transform_case,
        transform_case_from_buffer, Buffer, CaseMode,
    };

    fn apply_tx(text: &str, tx: crate::transaction::Transaction) -> String {
        let mut buf = Buffer::from_text(text);
        buf.apply(tx).unwrap();
        buf.text()
    }

    #[test]
    fn dedupe() {
        let tx = dedupe_lines("x\nx\ny");
        assert_eq!(apply_tx("x\nx\ny", tx), "x\ny");
    }

    #[test]
    fn normalize_lf() {
        let tx = normalize_eol("a\r\nb", false);
        assert_eq!(apply_tx("a\r\nb", tx), "a\nb");
    }

    #[test]
    fn case_lower() {
        let tx = transform_case("Hello", 0..5, CaseMode::Lower);
        assert!(tx.edits[0].new_text.as_str().contains("hello"));
    }

    #[test]
    fn case_lower_local_edit() {
        let buf = Buffer::from_text("Hello world");
        let tx = transform_case_from_buffer(&buf, 0..5, CaseMode::Lower);
        assert_eq!(tx.edits[0].range, 0..5);
        assert_eq!(tx.edits[0].new_text.as_str(), "hello");
    }

    #[test]
    fn normalize_crlf_joins_with_cr() {
        let tx = normalize_eol("a\nb", true);
        assert_eq!(apply_tx("a\nb", tx), "a\r\nb");
    }

    #[test]
    fn tabs_to_spaces_per_line() {
        let buf = Buffer::from_text("a\tb\nc");
        let tx = tabs_to_spaces_from_buffer(&buf, 4);
        assert!(!tx.edits.is_empty());
        assert_eq!(tx.edits[0].new_text.as_str(), "a    b");
    }
}
