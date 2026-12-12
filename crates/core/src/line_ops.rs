//! Line-oriented edit transactions.

use crate::buffer::Buffer;
use crate::edit_text::EditText;
use crate::transaction::{Edit, Transaction, TransactionKind};

fn line_block_end(buf: &Buffer, last_line: usize) -> usize {
    if last_line + 1 < buf.line_count() {
        buf.line_start_char(last_line + 1)
    } else {
        buf.len()
    }
}

fn line_block_has_trailing_nl(buf: &Buffer, last_line: usize) -> bool {
    last_line + 1 < buf.line_count()
}

fn join_lines(lines: &[impl AsRef<str>], trailing_nl: bool) -> String {
    let mut out = lines
        .first()
        .map(|l| l.as_ref().to_string())
        .unwrap_or_default();
    for line in lines.iter().skip(1) {
        out.push('\n');
        out.push_str(line.as_ref());
    }
    if trailing_nl {
        out.push('\n');
    }
    out
}

fn line_block_tx(
    buf: &Buffer,
    first_line: usize,
    last_line: usize,
    new_block: String,
    label: &str,
) -> Transaction {
    let start = buf.line_start_char(first_line);
    let end = line_block_end(buf, last_line);
    Transaction {
        kind: TransactionKind::Transform,
        label: Some(label.into()),
        edits: vec![Edit {
            range: start..end,
            new_text: EditText::from_text(&new_block),
        }],
    }
}

pub fn move_line_up_on_buffer(buf: &Buffer, line_index: usize) -> Option<Transaction> {
    if line_index == 0 || line_index >= buf.line_count() {
        return None;
    }
    let trailing = line_block_has_trailing_nl(buf, line_index);
    let line_a = buf.line_cow(line_index - 1);
    let line_b = buf.line_cow(line_index);
    Some(line_block_tx(
        buf,
        line_index - 1,
        line_index,
        join_lines(&[line_b, line_a], trailing),
        "move line up",
    ))
}

pub fn move_line_down_on_buffer(buf: &Buffer, line_index: usize) -> Option<Transaction> {
    if line_index + 1 >= buf.line_count() {
        return None;
    }
    let trailing = line_block_has_trailing_nl(buf, line_index + 1);
    let line_a = buf.line_cow(line_index);
    let line_b = buf.line_cow(line_index + 1);
    Some(line_block_tx(
        buf,
        line_index,
        line_index + 1,
        join_lines(&[line_b, line_a], trailing),
        "move line down",
    ))
}

pub fn merge_lines_on_buffer(buf: &Buffer, line_index: usize) -> Option<Transaction> {
    if line_index + 1 >= buf.line_count() {
        return None;
    }
    let trailing = line_block_has_trailing_nl(buf, line_index + 1);
    let line_a = buf.line_cow(line_index);
    let line_b = buf.line_cow(line_index + 1);
    let merged = format!("{} {}", line_a, line_b);
    Some(line_block_tx(
        buf,
        line_index,
        line_index + 1,
        if trailing {
            format!("{merged}\n")
        } else {
            merged
        },
        "merge lines",
    ))
}

/// Insert a newline at `line_index`/`col` (caret column, not a whole-line rewrite).
///
/// Replacing the entire line with `left + '\n' + right` made `Buffer::apply`
/// park the caret at the *end* of the replacement (`start + new_text.len()`),
/// so Enter at column 0 jumped onto the *following* line instead of staying
/// on the original text that just moved down.
pub fn split_line_on_buffer(buf: &Buffer, line_index: usize, col: usize) -> Option<Transaction> {
    if line_index >= buf.line_count() {
        return None;
    }
    let split_at = buf.line_col_to_offset(line_index, col);
    Some(newline_replace_tx(split_at..split_at))
}

/// Replace every selection (or caret) with a single `\n`.
///
/// Returns the transaction plus post-apply caret offsets, one per original
/// selection, already adjusted for earlier newline replacements in the same
/// batch. `Buffer::apply` only keeps the last edit's caret.
pub fn split_at_selections(buf: &Buffer) -> Option<(Transaction, Vec<usize>)> {
    let original: Vec<std::ops::Range<usize>> =
        buf.selections().all().iter().map(|s| s.range()).collect();
    if original.is_empty() {
        return None;
    }
    let mut unique = original.clone();
    unique.sort_by_key(|r| (r.start, r.end));
    unique.dedup();
    let edits: Vec<Edit> = unique
        .iter()
        .cloned()
        .map(|range| Edit {
            range,
            new_text: EditText::from_text("\n"),
        })
        .collect();
    let cursors: Vec<usize> = original
        .iter()
        .map(|target| caret_after_newline_replaces(target, &unique))
        .collect();
    Some((
        Transaction {
            kind: TransactionKind::Transform,
            label: Some("split line".into()),
            edits,
        },
        cursors,
    ))
}

fn newline_replace_tx(range: std::ops::Range<usize>) -> Transaction {
    Transaction {
        kind: TransactionKind::Transform,
        label: Some("split line".into()),
        edits: vec![Edit {
            range,
            new_text: EditText::from_text("\n"),
        }],
    }
}

/// Final caret (just after the inserted `\n`) for `target` after every range
/// in `ordered` (document order, unique) is replaced with one newline.
fn caret_after_newline_replaces(
    target: &std::ops::Range<usize>,
    ordered: &[std::ops::Range<usize>],
) -> usize {
    let mut shift = 0isize;
    for r in ordered {
        if r.start < target.start || (r.start == target.start && r.end < target.end) {
            shift += 1 - (r.end as isize - r.start as isize);
            continue;
        }
        if r.start == target.start && r.end == target.end {
            let start = (target.start as isize + shift).max(0) as usize;
            return start + 1;
        }
        break;
    }
    ((target.start as isize + shift).max(0) as usize).saturating_add(1)
}

pub fn delete_lines_on_buffer(buf: &Buffer, mut line_indices: Vec<usize>) -> Option<Transaction> {
    if line_indices.is_empty() {
        return None;
    }
    line_indices.sort_unstable();
    line_indices.dedup();
    let delete: std::collections::HashSet<usize> = line_indices.into_iter().collect();
    let kept: Vec<std::sync::Arc<str>> = (0..buf.line_count())
        .filter(|i| !delete.contains(i))
        .map(|i| buf.line_cow(i))
        .collect();
    let trailing =
        !buf.is_empty() && line_block_has_trailing_nl(buf, buf.line_count().saturating_sub(1));
    let new_text = if kept.is_empty() {
        String::new()
    } else {
        join_lines(&kept, trailing && kept.len() < buf.line_count())
    };
    Some(Transaction {
        kind: TransactionKind::Transform,
        label: Some("delete lines".into()),
        edits: vec![Edit {
            range: 0..buf.len(),
            new_text: EditText::from_text(&new_text),
        }],
    })
}

pub fn duplicate_line_on_buffer(buf: &Buffer, line_index: usize) -> Option<Transaction> {
    if line_index >= buf.line_count() {
        return None;
    }
    let line = buf.line_cow(line_index);
    let insert_at = line_block_end(buf, line_index);
    let insert_text = if insert_at < buf.len() {
        format!("{line}\n")
    } else if buf.is_empty() {
        line.to_string()
    } else {
        format!("\n{line}")
    };
    Some(Transaction {
        kind: TransactionKind::Transform,
        label: Some("duplicate line".into()),
        edits: vec![Edit {
            range: insert_at..insert_at,
            new_text: EditText::from_text(&insert_text),
        }],
    })
}

pub fn delete_empty_lines_on_buffer(buf: &Buffer) -> Transaction {
    let kept: Vec<std::sync::Arc<str>> = (0..buf.line_count())
        .filter(|&i| !buf.line_cow(i).trim().is_empty())
        .map(|i| buf.line_cow(i))
        .collect();
    let new_text = if kept.is_empty() {
        String::new()
    } else {
        kept.iter()
            .map(|l| l.as_ref())
            .collect::<Vec<_>>()
            .join("\n")
    };
    Transaction {
        kind: TransactionKind::Transform,
        label: Some("delete empty lines".into()),
        edits: vec![Edit {
            range: 0..buf.len(),
            new_text: EditText::from_text(&new_text),
        }],
    }
}

/// Extract joined text for the given line indices (0-based).
pub fn extract_lines_from_buffer(buf: &Buffer, line_indices: &[usize]) -> String {
    line_indices
        .iter()
        .filter_map(|i| {
            if *i < buf.line_count() {
                Some(buf.line_cow(*i).to_string())
            } else {
                None
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

// Legacy &str helpers for tests and gradual migration.
pub fn move_line_up(text: &str, line_index: usize) -> Option<Transaction> {
    move_line_up_on_buffer(&Buffer::from_text(text), line_index)
}

pub fn move_line_down(text: &str, line_index: usize) -> Option<Transaction> {
    move_line_down_on_buffer(&Buffer::from_text(text), line_index)
}

pub fn merge_lines(text: &str, line_index: usize) -> Option<Transaction> {
    merge_lines_on_buffer(&Buffer::from_text(text), line_index)
}

pub fn split_line(text: &str, line_index: usize, col: usize) -> Option<Transaction> {
    split_line_on_buffer(&Buffer::from_text(text), line_index, col)
}

pub fn delete_lines(text: &str, line_indices: Vec<usize>) -> Option<Transaction> {
    delete_lines_on_buffer(&Buffer::from_text(text), line_indices)
}

pub fn duplicate_line(text: &str, line_index: usize) -> Option<Transaction> {
    duplicate_line_on_buffer(&Buffer::from_text(text), line_index)
}

pub fn delete_empty_lines(text: &str) -> Transaction {
    delete_empty_lines_on_buffer(&Buffer::from_text(text))
}

pub fn extract_lines(text: &str, line_indices: &[usize]) -> String {
    extract_lines_from_buffer(&Buffer::from_text(text), line_indices)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn split_line_mid() {
        let mut buf = Buffer::from_text("alpha\nbeta");
        buf.selections_mut()
            .set_primary(crate::selection::Selection::cursor(3));
        let tx = split_line_on_buffer(&buf, 0, 3).unwrap();
        assert_eq!(tx.edits[0].new_text.as_str(), "\n");
        assert_eq!(tx.edits[0].range.start, 3);
        buf.apply(tx).unwrap();
        assert_eq!(buf.line_cow(0).as_ref(), "alp");
        assert_eq!(buf.line_cow(1).as_ref(), "ha");
        let (line, col) = buf.offset_to_line_col(buf.primary_selection().head());
        assert_eq!((line, col), (1, 0));
    }

    #[test]
    fn enter_at_column_zero_twice_keeps_caret_on_moved_text() {
        let mut buf = Buffer::from_text("aaa\nquestion\nscript\n");
        let at = buf.line_col_to_offset(1, 0);
        buf.selections_mut()
            .set_primary(crate::selection::Selection::cursor(at));
        for _ in 0..2 {
            let (line, col) = buf.offset_to_line_col(buf.primary_selection().head());
            let tx = split_line_on_buffer(&buf, line, col).unwrap();
            buf.apply(tx).unwrap();
        }
        assert_eq!(buf.line_cow(1).as_ref(), "");
        assert_eq!(buf.line_cow(2).as_ref(), "");
        assert_eq!(buf.line_cow(3).as_ref(), "question");
        assert_eq!(buf.line_cow(4).as_ref(), "script");
        let (line, col) = buf.offset_to_line_col(buf.primary_selection().head());
        assert_eq!(
            (line, col),
            (3, 0),
            "caret must stay at the start of the original line"
        );
        for i in 0..buf.line_count() {
            assert_eq!(
                buf.line_len_chars(i),
                buf.line_cow(i).chars().count(),
                "line {i} meta drifted from rope after col-0 enters"
            );
        }
    }

    #[test]
    fn enter_at_line_end_lands_on_new_empty_line() {
        let mut buf = Buffer::from_text("hello\nworld\n");
        let at = buf.line_col_to_offset(0, buf.line_len_chars(0));
        buf.selections_mut()
            .set_primary(crate::selection::Selection::cursor(at));
        let (line, col) = buf.offset_to_line_col(at);
        let tx = split_line_on_buffer(&buf, line, col).unwrap();
        buf.apply(tx).unwrap();
        assert_eq!(buf.line_cow(0).as_ref(), "hello");
        assert_eq!(buf.line_cow(1).as_ref(), "");
        assert_eq!(buf.line_cow(2).as_ref(), "world");
        let (line, col) = buf.offset_to_line_col(buf.primary_selection().head());
        assert_eq!((line, col), (1, 0));
    }

    #[test]
    fn enter_replaces_selection_and_keeps_caret_after_newline() {
        let mut buf = Buffer::from_text("aaa\nquestion\nscript\n");
        let start = buf.line_col_to_offset(1, 0);
        let end = buf.line_col_to_offset(1, buf.line_len_chars(1));
        buf.selections_mut()
            .set_primary(crate::selection::Selection::new(start, end));
        let (tx, cursors) = split_at_selections(&buf).unwrap();
        buf.apply(tx).unwrap();
        buf.selections_mut().replace_all(
            cursors
                .into_iter()
                .map(crate::selection::Selection::cursor)
                .collect(),
        );
        assert_eq!(buf.line_cow(1).as_ref(), "");
        assert_eq!(buf.line_cow(3).as_ref(), "script");
        let (line, col) = buf.offset_to_line_col(buf.primary_selection().head());
        assert_eq!((line, col), (2, 0));
    }

    #[test]
    fn split_at_selections_column_zero_twice_matches_view_enter() {
        let mut buf = Buffer::from_text("aaa\nquestion\nscript\n");
        let at = buf.line_col_to_offset(1, 0);
        buf.selections_mut()
            .set_primary(crate::selection::Selection::cursor(at));
        for _ in 0..2 {
            let (tx, cursors) = split_at_selections(&buf).unwrap();
            buf.apply(tx).unwrap();
            buf.selections_mut().replace_all(
                cursors
                    .into_iter()
                    .map(crate::selection::Selection::cursor)
                    .collect(),
            );
        }
        assert_eq!(buf.line_cow(3).as_ref(), "question");
        let (line, col) = buf.offset_to_line_col(buf.primary_selection().head());
        assert_eq!((line, col), (3, 0));
    }

    #[test]
    fn enter_at_two_carets_inserts_two_newlines() {
        let mut buf = Buffer::from_text("one\ntwo\nthree\n");
        let a = buf.line_col_to_offset(0, 0);
        let b = buf.line_col_to_offset(1, 0);
        buf.selections_mut()
            .set_primary(crate::selection::Selection::cursor(a));
        buf.selections_mut().add_cursor(b);
        let (tx, cursors) = split_at_selections(&buf).unwrap();
        buf.apply(tx).unwrap();
        buf.selections_mut().replace_all(
            cursors
                .into_iter()
                .map(crate::selection::Selection::cursor)
                .collect(),
        );
        assert_eq!(buf.line_cow(0).as_ref(), "");
        assert_eq!(buf.line_cow(1).as_ref(), "one");
        assert_eq!(buf.line_cow(2).as_ref(), "");
        assert_eq!(buf.line_cow(3).as_ref(), "two");
        let heads: Vec<(usize, usize)> = buf
            .selections()
            .all()
            .iter()
            .map(|s| buf.offset_to_line_col(s.head()))
            .collect();
        assert_eq!(heads, vec![(1, 0), (3, 0)]);
    }

    #[test]
    fn delete_lines_bookmarks() {
        let tx = delete_lines_on_buffer(&Buffer::from_text("a\nb\nc"), vec![1]).unwrap();
        assert_eq!(tx.edits[0].new_text.as_str(), "a\nc");
    }

    #[test]
    fn move_line_up_local_edit() {
        let buf = Buffer::from_text("a\nb\nc");
        let tx = move_line_up_on_buffer(&buf, 1).unwrap();
        assert!(tx.edits[0].range.len() < buf.len());
        assert_eq!(tx.edits[0].new_text.as_str(), "b\na\n");
    }
}
