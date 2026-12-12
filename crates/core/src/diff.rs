//! Multi-region text diff producing minimal edit sets (avoids full-text inverse).
//!
//! Used by replace_all / LSP format / AI apply to convert a full-text replacement
//! into a sequence of small `Edit`s so undo history stores only the changed regions
//! rather than the entire original text (debt H cleanup, per §3.6 三纪律 #1).

use crate::buffer::Buffer;
use crate::edit_text::EditText;
use crate::transaction::{Edit, Transaction, TransactionKind};

/// Maximum chars per diff region before splitting into a new edit.
const DIFF_REGION_MAX_CHARS: usize = 64 * 1024;

/// Produce a minimal set of `Edit`s transforming `old` into `new`.
///
/// Uses a Myers-like line-diff on newline-split sequences, collapsing unchanged
/// runs into gaps. Each changed region becomes one `Edit`. For very large
/// changed regions, the new text is stored as `EditText::Chunk` (rope-backed),
/// keeping undo memory bounded by the *changed* size, not the full document.
pub fn diff_text_to_edits(old: &str, new: &str) -> Vec<Edit> {
    if old == new {
        return Vec::new();
    }
    // Fast path: if old is empty, single insertion.
    if old.is_empty() {
        return vec![Edit {
            range: 0..0,
            new_text: EditText::from_text(new),
        }];
    }
    // Fast path: if new is empty, single deletion.
    if new.is_empty() {
        return vec![Edit {
            range: 0..old.len(),
            new_text: EditText::empty(),
        }];
    }

    let old_lines: Vec<&str> = old.split('\n').collect();
    let new_lines: Vec<&str> = new.split('\n').collect();

    // Line-level diff using LCS table
    let mut old_source = SliceLineSource::new(old_lines.clone());
    let edits = line_level_edits(old_lines.len(), &new_lines, &mut old_source);

    // Convert line-level edits to char-offset edits
    line_edits_to_char_edits(&edits, &old_lines, old)
}

/// On-demand old-line access for line-level diff (avoids collecting all lines upfront).
trait OldLineSource {
    fn old_line(&mut self, index: usize) -> &str;
}

struct BufferLineCache<'a> {
    buffer: &'a Buffer,
    slots: Vec<Option<std::sync::Arc<str>>>,
}

impl<'a> BufferLineCache<'a> {
    fn new(buffer: &'a Buffer, count: usize) -> Self {
        Self {
            buffer,
            slots: vec![None; count],
        }
    }
}

impl OldLineSource for BufferLineCache<'_> {
    fn old_line(&mut self, index: usize) -> &str {
        if self.slots[index].is_none() {
            self.slots[index] = Some(self.buffer.line_cow(index));
        }
        self.slots[index].as_deref().unwrap()
    }
}

struct SliceLineSource<'a> {
    lines: Vec<&'a str>,
}

impl<'a> SliceLineSource<'a> {
    fn new(lines: Vec<&'a str>) -> Self {
        Self { lines }
    }
}

impl OldLineSource for SliceLineSource<'_> {
    fn old_line(&mut self, index: usize) -> &str {
        self.lines[index]
    }
}

/// LCS-based line diff producing (old_line_range, new_text) pairs.
fn line_level_edits(
    old_line_count: usize,
    new_lines: &[&str],
    old_lines: &mut impl OldLineSource,
) -> Vec<(usize, usize, String)> {
    let m = old_line_count;
    let n = new_lines.len();

    // Build LCS table (compressed for memory)
    let mut lcs = vec![vec![0u32; n + 1]; m + 1];
    for i in (0..m).rev() {
        for j in (0..n).rev() {
            if old_lines.old_line(i) == new_lines[j] {
                lcs[i][j] = lcs[i + 1][j + 1] + 1;
            } else {
                lcs[i][j] = lcs[i + 1][j].max(lcs[i][j + 1]);
            }
        }
    }

    // Walk the table to extract diffs
    let mut i = 0;
    let mut j = 0;
    let mut result = Vec::new();

    while i < m && j < n {
        if old_lines.old_line(i) == new_lines[j] {
            i += 1;
            j += 1;
        } else if lcs[i + 1][j] >= lcs[i][j + 1] {
            // Deletion from old: start collecting a change region
            let old_start = i;
            while i < m
                && j < n
                && old_lines.old_line(i) != new_lines[j]
                && lcs[i + 1][j] >= lcs[i][j + 1]
            {
                i += 1;
            }
            let new_start = j;
            while j < n && (i >= m || old_lines.old_line(i) != new_lines[j]) {
                j += 1;
            }
            let new_text = new_lines[new_start..j].join("\n");
            result.push((old_start, i, new_text));
        } else {
            // Insertion in new
            let new_start = j;
            while j < n
                && (i >= m || old_lines.old_line(i) != new_lines[j])
                && lcs[i][j + 1] >= lcs[i + 1][j]
            {
                j += 1;
            }
            let old_start = i;
            while i < m
                && (j >= n || old_lines.old_line(i) != new_lines[j])
                && lcs[i + 1][j] < lcs[i][j + 1]
            {
                i += 1;
            }
            let new_text = new_lines[new_start..j].join("\n");
            result.push((old_start, i, new_text));
        }
    }

    // Handle trailing differences
    if i < m || j < n {
        let old_start = i;
        let new_text = if j < n {
            new_lines[j..].join("\n")
        } else {
            String::new()
        };
        result.push((old_start, m, new_text));
    }

    // Merge adjacent regions with large new texts split
    result
}

/// Convert line-level edits (old_line_start, old_line_end, new_text) to char-offset Edits.
fn line_edits_to_char_edits(
    line_edits: &[(usize, usize, String)],
    old_lines: &[&str],
    old: &str,
) -> Vec<Edit> {
    let mut line_starts: Vec<usize> = Vec::with_capacity(old_lines.len() + 1);
    let mut char_pos = 0;
    for (i, line) in old_lines.iter().enumerate() {
        line_starts.push(char_pos);
        char_pos += line.chars().count();
        if i < old_lines.len() - 1 {
            char_pos += 1; // '\n'
        }
    }
    line_starts.push(old.chars().count());
    let old_ends_with_nl = old.ends_with('\n');

    let mut edits = Vec::new();
    for &(old_line_start, old_line_end, ref new_text) in line_edits {
        let char_start = line_starts
            .get(old_line_start)
            .copied()
            .unwrap_or(old.chars().count());
        let char_end = line_starts
            .get(old_line_end)
            .copied()
            .unwrap_or(old.chars().count());
        let new_text = finalize_line_new_text(
            new_text,
            old_line_start,
            old_line_end,
            old_lines.len(),
            old_ends_with_nl,
        );
        push_region_edits(&mut edits, char_start, char_end, &new_text);
    }

    edits.sort_by_key(|b| std::cmp::Reverse(b.range.start));
    edits
}

fn finalize_line_new_text(
    new_text: &str,
    old_start: usize,
    old_end: usize,
    old_line_count: usize,
    old_ends_with_nl: bool,
) -> String {
    if old_start == old_end {
        if old_start >= old_line_count {
            if !new_text.is_empty() && !old_ends_with_nl {
                return format!("\n{new_text}");
            }
            return new_text.to_string();
        }
        if !new_text.is_empty() && !new_text.ends_with('\n') {
            return format!("{new_text}\n");
        }
        return new_text.to_string();
    }
    if old_end < old_line_count && !new_text.is_empty() && !new_text.ends_with('\n') {
        return format!("{new_text}\n");
    }
    new_text.to_string()
}

fn push_region_edits(edits: &mut Vec<Edit>, char_start: usize, char_end: usize, new_text: &str) {
    if char_start >= char_end && new_text.is_empty() {
        return;
    }
    if new_text.len() > DIFF_REGION_MAX_CHARS {
        let mut offset_in_new = 0;
        let mut chunk_start = char_start;
        let bytes = new_text.as_bytes();
        let mut seg_start = 0;
        while seg_start < bytes.len() {
            let mut seg_end = (seg_start + DIFF_REGION_MAX_CHARS).min(bytes.len());
            while seg_end < bytes.len() && !new_text.is_char_boundary(seg_end) {
                seg_end += 1;
            }
            let segment = &new_text[seg_start..seg_end];
            let seg_len = segment.chars().count();
            edits.push(Edit {
                range: if offset_in_new == 0 {
                    chunk_start..char_end
                } else {
                    chunk_start..chunk_start
                },
                new_text: EditText::from_text(segment),
            });
            chunk_start += seg_len;
            offset_in_new += seg_len;
            seg_start = seg_end;
        }
    } else {
        edits.push(Edit {
            range: char_start..char_end,
            new_text: EditText::from_text(new_text),
        });
    }
}

/// Build a Transaction from old/new text diff, with the given label.
pub fn diff_text_to_transaction(old: &str, new: &str, label: &str) -> Transaction {
    let edits = diff_text_to_edits(old, new);
    Transaction {
        kind: TransactionKind::User,
        label: Some(label.into()),
        edits,
    }
}

/// Diff buffer contents against `new_text` without materializing the full rope as `String`.
pub fn diff_buffer_to_transaction(buffer: &Buffer, new_text: &str, label: &str) -> Transaction {
    let new_lines: Vec<String> = if new_text.is_empty() {
        Vec::new()
    } else {
        new_text.split('\n').map(str::to_string).collect()
    };
    diff_buffer_lines_to_transaction(buffer, &new_lines, label)
}

/// Diff buffer against a line sequence without joining lines into one `String`.
pub fn diff_buffer_lines_to_transaction(
    buffer: &Buffer,
    new_lines: &[String],
    label: &str,
) -> Transaction {
    diff_buffer_lines_to_transaction_refs(buffer, new_lines.iter().map(String::as_str), label)
}

pub fn diff_buffer_lines_to_transaction_refs<'a>(
    buffer: &Buffer,
    new_lines: impl IntoIterator<Item = &'a str>,
    label: &str,
) -> Transaction {
    let new_lines: Vec<&str> = new_lines.into_iter().collect();
    let old_line_count = buffer.line_count();
    let mut line_cache = BufferLineCache::new(buffer, old_line_count);
    let line_edits = line_level_edits(old_line_count, &new_lines, &mut line_cache);
    let old_ends_with_nl = buffer_ends_with_newline(buffer);
    let edits =
        buffer_line_edits_to_char_edits(buffer, &line_edits, old_line_count, old_ends_with_nl);
    Transaction {
        kind: TransactionKind::User,
        label: Some(label.into()),
        edits,
    }
}

fn buffer_ends_with_newline(buffer: &Buffer) -> bool {
    if buffer.is_empty() {
        return false;
    }
    let last = buffer.line_count().saturating_sub(1);
    if last > 0 && buffer.line_len_chars(last) == 0 {
        return true;
    }
    let start = buffer.line_start_char(last);
    buffer.len() > start + buffer.line_len_chars(last)
}

/// Convert line-level edits to char-offset `Edit`s using buffer line starts (no full-text scan).
fn buffer_line_edits_to_char_edits(
    buffer: &Buffer,
    line_edits: &[(usize, usize, String)],
    old_line_count: usize,
    old_ends_with_nl: bool,
) -> Vec<Edit> {
    let mut edits = Vec::new();
    for &(old_line_start, old_line_end, ref new_text) in line_edits {
        let char_start = if old_line_start < old_line_count {
            buffer.line_start_char(old_line_start)
        } else {
            buffer.len()
        };
        let char_end = if old_line_end < old_line_count {
            buffer.line_start_char(old_line_end)
        } else {
            buffer.len()
        };
        let new_text = finalize_line_new_text(
            new_text,
            old_line_start,
            old_line_end,
            old_line_count,
            old_ends_with_nl,
        );
        push_region_edits(&mut edits, char_start, char_end, &new_text);
    }
    edits.sort_by_key(|b| std::cmp::Reverse(b.range.start));
    edits
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identical_text_produces_no_edits() {
        let edits = diff_text_to_edits("hello\nworld", "hello\nworld");
        assert!(edits.is_empty());
    }

    #[test]
    fn single_line_change() {
        let edits = diff_text_to_edits("hello\nworld\nfoo", "hello\nearth\nfoo");
        assert_eq!(edits.len(), 1);
        assert_eq!(
            apply_edits("hello\nworld\nfoo", &edits),
            "hello\nearth\nfoo"
        );
    }

    #[test]
    fn append_line() {
        let edits = diff_text_to_edits("a\nb", "a\nb\nc");
        assert!(!edits.is_empty());
        let applied = apply_edits("a\nb", &edits);
        assert_eq!(applied, "a\nb\nc");
    }

    #[test]
    fn delete_line() {
        let edits = diff_text_to_edits("a\nb\nc", "a\nc");
        let applied = apply_edits("a\nb\nc", &edits);
        assert_eq!(applied, "a\nc");
    }

    #[test]
    fn full_replacement() {
        let edits = diff_text_to_edits("old text here", "new text here");
        let applied = apply_edits("old text here", &edits);
        assert_eq!(applied, "new text here");
    }

    #[test]
    fn buffer_diff_single_line_change() {
        let buf = crate::Buffer::from_text("hello\nworld\nfoo");
        let tx = super::diff_buffer_to_transaction(&buf, "hello\nearth\nfoo", "test");
        assert!(!tx.edits.is_empty());
    }

    fn apply_edits(text: &str, edits: &[Edit]) -> String {
        let mut s = text.to_string();
        for edit in edits {
            let start = edit.range.start.min(s.len());
            let end = edit.range.end.min(s.len()).max(start);
            let new_text = edit.new_text.as_str();
            s.replace_range(start..end, &new_text);
        }
        s
    }

    #[test]
    fn large_line_count_uses_line_level_edits_not_whole_buffer() {
        // Keep the input modest: the LCS diff is O(lines²) and this test also
        // runs in debug builds / CI where 50k lines would take minutes.
        let lines: String = (0..5_001)
            .map(|i| format!("line{i}"))
            .collect::<Vec<_>>()
            .join("\n");
        let buf = crate::Buffer::from_text(&lines);
        let new_lines: String = (0..5_001)
            .map(|i| {
                if i == 2_500 {
                    "changed".to_string()
                } else {
                    format!("line{i}")
                }
            })
            .collect::<Vec<_>>()
            .join("\n");
        let tx = diff_buffer_to_transaction(&buf, &new_lines, "large");
        assert!(!tx.edits.is_empty());
        assert!(
            tx.edits.len() < 10,
            "single-line change must not whole-buffer replace, got {} edits",
            tx.edits.len()
        );
        assert_ne!(tx.edits[0].range, 0..buf.len());
    }
}
