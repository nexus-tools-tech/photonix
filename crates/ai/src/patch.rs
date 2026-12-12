//! Unified diff / inline preview helpers for AI rewrites.

use std::ops::Range;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiffKind {
    Delete,
    Insert,
    Equal,
}

#[derive(Debug, Clone)]
pub struct DiffHunk {
    pub kind: DiffKind,
    pub start: usize,
    pub end: usize,
    pub text: String,
}

#[derive(Debug, Clone)]
pub struct InlinePreview {
    pub range: Range<usize>,
    pub original: String,
    pub replacement: String,
    pub hunks: Vec<DiffHunk>,
}

pub fn build_inline_preview(
    full_text: &str,
    range: Range<usize>,
    replacement: &str,
) -> InlinePreview {
    let start_byte = char_offset_to_byte(full_text, range.start);
    let end_byte = char_offset_to_byte(full_text, range.end);
    let original = full_text[start_byte..end_byte].to_string();
    let hunks = diff_chars(&original, replacement, range.start);
    InlinePreview {
        range: range.clone(),
        original,
        replacement: replacement.to_string(),
        hunks,
    }
}

/// In-editor rewrite confirmation: strike the whole original span (buffer-absolute
/// offsets) and keep the replacement for the overlay below the selection.
pub fn build_rewrite_preview(
    range: Range<usize>,
    original: &str,
    replacement: &str,
) -> InlinePreview {
    InlinePreview {
        range: range.clone(),
        original: original.to_string(),
        replacement: replacement.to_string(),
        hunks: vec![DiffHunk {
            kind: DiffKind::Delete,
            start: range.start,
            end: range.end,
            text: original.to_string(),
        }],
    }
}

/// Build a unified-diff style text block for logging or export.
pub fn unified_diff(original: &str, replacement: &str, label: &str) -> String {
    let mut out = format!("--- {label}\n+++ {label}\n");
    let old_lines: Vec<&str> = original.lines().collect();
    let new_lines: Vec<&str> = replacement.lines().collect();
    let mut i = 0usize;
    let mut j = 0usize;
    while i < old_lines.len() || j < new_lines.len() {
        if i < old_lines.len() && j < new_lines.len() && old_lines[i] == new_lines[j] {
            out.push(' ');
            out.push_str(old_lines[i]);
            out.push('\n');
            i += 1;
            j += 1;
        } else if j >= new_lines.len()
            || (i < old_lines.len() && !old_lines[i..].contains(&new_lines[j]))
        {
            out.push('-');
            out.push_str(old_lines[i]);
            out.push('\n');
            i += 1;
        } else {
            out.push('+');
            out.push_str(new_lines[j]);
            out.push('\n');
            j += 1;
        }
    }
    out
}

pub fn char_in_preview_delete(preview: &InlinePreview, char_offset: usize) -> bool {
    preview
        .hunks
        .iter()
        .any(|h| h.kind == DiffKind::Delete && char_offset >= h.start && char_offset < h.end)
}

pub fn char_in_preview_insert(preview: &InlinePreview, char_offset: usize) -> bool {
    preview
        .hunks
        .iter()
        .any(|h| h.kind == DiffKind::Insert && char_offset >= h.start && char_offset < h.end)
}

fn diff_chars(original: &str, replacement: &str, range_start: usize) -> Vec<DiffHunk> {
    let old: Vec<char> = original.chars().collect();
    let new: Vec<char> = replacement.chars().collect();
    let n = old.len();
    let m = new.len();
    let mut dp = vec![vec![0usize; m + 1]; n + 1];
    for i in (0..n).rev() {
        for j in (0..m).rev() {
            dp[i][j] = if old[i] == new[j] {
                dp[i + 1][j + 1] + 1
            } else {
                dp[i + 1][j + 1].max(dp[i][j + 1]).max(dp[i + 1][j])
            };
        }
    }
    let mut hunks = Vec::new();
    let mut i = 0usize;
    let mut j = 0usize;
    while i < n || j < m {
        if i < n && j < m && old[i] == new[j] {
            i += 1;
            j += 1;
        } else if j < m && (i >= n || dp[i][j + 1] >= dp[i + 1][j]) {
            let start = range_start + j;
            let mut text = String::new();
            while j < m && (i >= n || old.get(i) != new.get(j)) {
                text.push(new[j]);
                j += 1;
            }
            hunks.push(DiffHunk {
                kind: DiffKind::Insert,
                start,
                end: range_start + j,
                text,
            });
        } else if i < n {
            let start = range_start + i;
            let mut text = String::new();
            while i < n && (j >= m || old.get(i) != new.get(j)) {
                text.push(old[i]);
                i += 1;
            }
            hunks.push(DiffHunk {
                kind: DiffKind::Delete,
                start,
                end: range_start + i,
                text,
            });
        }
    }
    if hunks.is_empty() && original != replacement {
        hunks.push(DiffHunk {
            kind: DiffKind::Delete,
            start: range_start,
            end: range_start + original.chars().count(),
            text: original.to_string(),
        });
        hunks.push(DiffHunk {
            kind: DiffKind::Insert,
            start: range_start,
            end: range_start + replacement.chars().count(),
            text: replacement.to_string(),
        });
    }
    hunks
}

fn char_offset_to_byte(text: &str, char_offset: usize) -> usize {
    text.char_indices()
        .nth(char_offset)
        .map(|(i, _)| i)
        .unwrap_or(text.len())
}

/// Strip markdown code fences (``` or ```lang at start, ``` at end) if wrapped by LLM.
pub fn strip_markdown_fences(s: &str) -> String {
    let trimmed = s.trim();
    if trimmed.starts_with("```") {
        if let Some(first_newline) = trimmed.find('\n') {
            let rest = &trimmed[first_newline + 1..];
            if let Some(last_fence) = rest.rfind("```") {
                return rest[..last_fence].trim_end_matches(['\r', '\n']).to_string();
            }
        }
    }
    s.to_string()
}

/// Strip line number prefixes like `12: ` or `12 | ` (often copied from `read` tool output).
pub fn strip_line_number_prefixes(s: &str) -> String {
    let mut lines = Vec::new();
    let mut stripped_any = false;
    for line in s.lines() {
        let trimmed_start = line.trim_start();
        let digits = trimmed_start.chars().take_while(|c| c.is_ascii_digit()).count();
        if digits > 0 {
            let after_digits = &trimmed_start[digits..];
            if after_digits.starts_with(": ")
                || after_digits.starts_with(':')
                || after_digits.starts_with("| ")
                || after_digits.starts_with('|')
            {
                let rest = after_digits.trim_start_matches(|c: char| c == ':' || c == '|' || c == ' ');
                lines.push(rest);
                stripped_any = true;
                continue;
            }
        }
        lines.push(line);
    }
    if stripped_any {
        lines.join("\n")
    } else {
        s.to_string()
    }
}

/// Attempt to find a unique, robust match in `content` for `old_string`, normalizing:
/// 1. Direct literal matching (and CRLF <-> LF variations)
/// 2. Stripping markdown fences
/// 3. Stripping line number prefixes
/// 4. Trimming surrounding whitespace / blank lines
/// 5. Finding unique trimmed match inside content
/// 6. Line-by-line trimmed matching (OpenCode LineTrimmedReplacer)
/// Returns (normalized_old, normalized_new, match_count) if found.
pub fn normalize_edit_strings(
    content: &str,
    old_string: &str,
    new_string: &str,
) -> Option<(String, String, usize)> {
    // 1. Direct match check
    let direct_count = content.matches(old_string).count();
    if direct_count > 0 {
        return Some((old_string.to_string(), new_string.to_string(), direct_count));
    }

    // Helper: test CRLF/LF variations of a candidate pair
    let test_crlf_lf = |cand_old: &str, cand_new: &str| -> Option<(String, String, usize)> {
        let c = content.matches(cand_old).count();
        if c > 0 {
            return Some((cand_old.to_string(), cand_new.to_string(), c));
        }
        if cand_old.contains('\n') {
            let alt_old = if cand_old.contains("\r\n") {
                cand_old.replace("\r\n", "\n")
            } else {
                cand_old.replace('\n', "\r\n")
            };
            let alt_count = content.matches(&alt_old).count();
            if alt_count > 0 {
                let alt_new = if cand_old.contains("\r\n") {
                    cand_new.replace("\r\n", "\n")
                } else {
                    cand_new.replace('\n', "\r\n")
                };
                return Some((alt_old, alt_new, alt_count));
            }
        }
        None
    };

    if let Some(res) = test_crlf_lf(old_string, new_string) {
        return Some(res);
    }

    // 2. Try stripping markdown fences
    let fenced_old = strip_markdown_fences(old_string);
    let fenced_new = strip_markdown_fences(new_string);
    if fenced_old != old_string {
        if let Some(res) = test_crlf_lf(&fenced_old, &fenced_new) {
            return Some(res);
        }
    }

    // 3. Try stripping line number prefixes
    let num_stripped_old = strip_line_number_prefixes(&fenced_old);
    let num_stripped_new = strip_line_number_prefixes(&fenced_new);
    if num_stripped_old != fenced_old {
        if let Some(res) = test_crlf_lf(&num_stripped_old, &num_stripped_new) {
            return Some(res);
        }
    }

    // 4. Try trimming surrounding blank lines / whitespace
    let trimmed_old = num_stripped_old.trim();
    if !trimmed_old.is_empty() {
        if let Some(res) = test_crlf_lf(trimmed_old, num_stripped_new.trim()) {
            return Some(res);
        }
    }

    // 5. Try finding unique trimmed match inside content (matching actual line content in file)
    let content_lf = if content.contains("\r\n") {
        content.replace("\r\n", "\n")
    } else {
        content.to_string()
    };
    let query_lf = if num_stripped_old.contains("\r\n") {
        num_stripped_old.replace("\r\n", "\n")
    } else {
        num_stripped_old.clone()
    };
    let query_trimmed = query_lf.trim();
    if !query_trimmed.is_empty() && content_lf.matches(query_trimmed).count() == 1 {
        if let Some(idx) = content_lf.find(query_trimmed) {
            let matched_span = &content_lf[idx..idx + query_trimmed.len()];
            let target_old = if content.contains("\r\n") {
                matched_span.replace('\n', "\r\n")
            } else {
                matched_span.to_string()
            };
            let target_new = if content.contains("\r\n") {
                num_stripped_new.replace("\r\n", "\n").replace('\n', "\r\n")
            } else {
                num_stripped_new.replace("\r\n", "\n")
            };
            let count = content.matches(&target_old).count();
            if count > 0 {
                return Some((target_old, target_new, count));
            }
        }
    }

    // 6. Try line-by-line trimmed matching (matching blocks with whitespace differences, like OpenCode LineTrimmedReplacer)
    let content_lines: Vec<&str> = content_lf.lines().collect();
    let mut query_lines: Vec<&str> = query_lf.lines().collect();
    while query_lines.last().is_some_and(|l| l.trim().is_empty()) {
        query_lines.pop();
    }
    while query_lines.first().is_some_and(|l| l.trim().is_empty()) {
        query_lines.remove(0);
    }
    if !query_lines.is_empty() && content_lines.len() >= query_lines.len() {
        let mut matches = Vec::new();
        for i in 0..=(content_lines.len() - query_lines.len()) {
            let mut line_match = true;
            for j in 0..query_lines.len() {
                if content_lines[i + j].trim() != query_lines[j].trim() {
                    line_match = false;
                    break;
                }
            }
            if line_match {
                matches.push(i);
            }
        }
        if matches.len() == 1 {
            let start_line = matches[0];
            let end_line = start_line + query_lines.len();
            let mut char_pos = 0;
            let mut start_idx = 0;
            let mut end_idx = 0;
            for (idx, line) in content_lines.iter().enumerate() {
                if idx == start_line {
                    start_idx = char_pos;
                }
                char_pos += line.len();
                if idx + 1 == end_line {
                    end_idx = char_pos;
                    break;
                }
                char_pos += 1;
            }
            if end_idx > start_idx {
                let matched_span = &content_lf[start_idx..end_idx];
                let target_old = if content.contains("\r\n") {
                    matched_span.replace('\n', "\r\n")
                } else {
                    matched_span.to_string()
                };
                let target_new = if content.contains("\r\n") {
                    num_stripped_new.replace("\r\n", "\n").replace('\n', "\r\n")
                } else {
                    num_stripped_new.replace("\r\n", "\n")
                };
                let count = content.matches(&target_old).count();
                if count > 0 {
                    return Some((target_old, target_new, count));
                }
            }
        }
    }

    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preview_spans_selection() {
        let text = "hello world";
        let preview = build_inline_preview(text, 0..5, "hi");
        assert_eq!(preview.original, "hello");
        assert_eq!(preview.replacement, "hi");
        assert!(char_in_preview_delete(&preview, 2));
        assert!(!char_in_preview_delete(&preview, 6));
        assert!(char_in_preview_insert(&preview, 1));
    }

    #[test]
    fn unified_diff_marks_changes() {
        let diff = unified_diff("a\nb\n", "a\nc\n", "test");
        assert!(diff.contains("-b"));
        assert!(diff.contains("+c"));
    }

    #[test]
    fn partial_char_diff() {
        let preview = build_inline_preview("abcdef", 0..6, "abZZef");
        assert!(char_in_preview_delete(&preview, 2));
        assert!(char_in_preview_insert(&preview, 2));
    }

    #[test]
    fn rewrite_preview_uses_absolute_range() {
        let preview = build_rewrite_preview(1000..1010, "abcdefghij", "XY");
        assert!(char_in_preview_delete(&preview, 1005));
        assert!(!char_in_preview_delete(&preview, 10));
        assert!(!char_in_preview_insert(&preview, 1005));
        assert_eq!(preview.replacement, "XY");
        assert_eq!(preview.range, 1000..1010);
    }

    #[test]
    fn normalize_edit_strips_fences_and_line_numbers() {
        let content = "line one\nline two\nline three\n";

        // Wrapped in fences
        let (ro, rn, c) = normalize_edit_strings(content, "```\nline two\n```", "```\nline TWO\n```")
            .expect("should match fenced");
        assert_eq!(ro, "line two");
        assert_eq!(rn, "line TWO");
        assert_eq!(c, 1);

        // Prefixed with line numbers
        let (ro2, rn2, c2) = normalize_edit_strings(content, "2: line two", "2: line TWO")
            .expect("should match line numbered");
        assert_eq!(ro2, "line two");
        assert_eq!(rn2, "line TWO");
        assert_eq!(c2, 1);

        // Windows CRLF content with LF query
        let content_crlf = "line one\r\nline two\r\nline three\r\n";
        let (ro3, rn3, c3) = normalize_edit_strings(content_crlf, "line two\nline three", "line 2\nline 3")
            .expect("should match crlf");
        assert_eq!(ro3, "line two\r\nline three");
        assert_eq!(rn3, "line 2\r\nline 3");
        assert_eq!(c3, 1);
    }

    #[test]
    fn normalize_edit_matches_line_trimmed() {
        let content = "line one    \n    line two   \nline three\n";
        let (ro, rn, c) = normalize_edit_strings(content, "line two", "line TWO")
            .expect("should match line trimmed");
        assert!(ro.contains("line two"));
        assert_eq!(rn, "line TWO");
        assert_eq!(c, 1);
    }
}
