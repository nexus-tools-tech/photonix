//! Tab ghost completion helpers: cache, overlay layout.

use std::collections::{HashSet, VecDeque};

const CACHE_CAP: usize = 32;
const REJECT_CAP: usize = 64;

#[derive(Clone, Debug)]
struct GhostCacheEntry {
    key: u64,
    text: String,
}

#[derive(Default)]
pub struct GhostSession {
    last_accepted: Option<String>,
    cache: VecDeque<GhostCacheEntry>,
    rejected_keys: HashSet<u64>,
    reject_order: VecDeque<u64>,
}

impl GhostSession {
    pub fn note_accept(&mut self, text: &str) {
        let t = text.trim();
        if !t.is_empty() {
            self.last_accepted = Some(t.to_string());
        }
    }

    pub fn is_echo_of_last_accept(&self, text: &str) -> bool {
        let Some(prev) = &self.last_accepted else {
            return false;
        };
        if prev.chars().count() < 6 {
            return false;
        }
        text.trim() == prev.trim()
    }

    pub fn record_reject(&mut self, key: u64) {
        if self.rejected_keys.insert(key) {
            self.reject_order.push_back(key);
            while self.reject_order.len() > REJECT_CAP {
                if let Some(old) = self.reject_order.pop_front() {
                    self.rejected_keys.remove(&old);
                }
            }
        }
    }

    pub fn is_rejected(&self, key: u64) -> bool {
        self.rejected_keys.contains(&key)
    }

    pub fn cache_lookup(&self, key: u64) -> Option<&str> {
        if self.is_rejected(key) {
            return None;
        }
        self.cache
            .iter()
            .find(|e| e.key == key)
            .map(|e| e.text.as_str())
    }

    pub fn cache_store(&mut self, key: u64, text: String) {
        if self.is_rejected(key) {
            return;
        }
        if let Some(slot) = self.cache.iter_mut().find(|e| e.key == key) {
            slot.text = text;
            return;
        }
        self.cache.push_back(GhostCacheEntry { key, text });
        while self.cache.len() > CACHE_CAP {
            self.cache.pop_front();
        }
    }
}

/// Busts the editor prepaint frame cache when overlay text/anchor changes.
/// Hashes overlay metadata only (not used in logs).
pub fn ghost_paint_stamp(
    ghost_text: Option<&str>,
    anchor: Option<(usize, usize)>,
    in_flight: bool,
) -> u64 {
    use std::collections::hash_map::DefaultHasher;
    use std::hash::{Hash, Hasher};
    let mut h = DefaultHasher::new();
    in_flight.hash(&mut h);
    anchor.hash(&mut h);
    ghost_text.unwrap_or("").hash(&mut h);
    h.finish()
}

pub fn ghost_cache_key(
    prefix: &str,
    suffix: &str,
    style_hash: u64,
    block: &str,
    instruction: &str,
) -> u64 {
    use std::collections::hash_map::DefaultHasher;
    use std::hash::{Hash, Hasher};
    let mut h = DefaultHasher::new();
    prefix
        .chars()
        .rev()
        .take(120)
        .collect::<String>()
        .hash(&mut h);
    suffix.chars().take(120).collect::<String>().hash(&mut h);
    style_hash.hash(&mut h);
    block.hash(&mut h);
    instruction.trim().hash(&mut h);
    h.finish()
}

pub fn style_hash(style: &str) -> u64 {
    use std::collections::hash_map::DefaultHasher;
    use std::hash::{Hash, Hasher};
    let mut h = DefaultHasher::new();
    style.hash(&mut h);
    h.finish()
}

fn char_slice(chars: &[char], start: usize, end: usize) -> String {
    let start = start.min(chars.len());
    let end = end.min(chars.len());
    if start >= end {
        String::new()
    } else {
        chars[start..end].iter().collect()
    }
}

/// Wrapped layout for ghost text:
/// Splits ghost text into an optional inline segment on the anchor line (if space allows)
/// and virtual continuation rows rendered below the anchor line.
///
/// Both the inline anchor overlay and continuation rows wrap to respect `max_cols` and `indent_chars`,
/// ensuring ghost completions (whether single-paragraph or multi-line) wrap by default
/// and remain visible within editor boundaries.
pub fn layout_wrapped_ghost(
    ghost_text: Option<&str>,
    anchor: Option<(usize, usize)>,
    anchor_col_in_row: usize,
    max_cols: usize,
    indent_chars: usize,
    wide_cols: f32,
) -> (Option<(usize, String)>, Vec<String>) {
    let Some(text) = ghost_text else {
        return (None, Vec::new());
    };
    if text.is_empty() {
        return (None, Vec::new());
    }
    let Some((_anchor_line, anchor_col)) = anchor else {
        return (None, Vec::new());
    };

    let max_cols = max_cols.max(1);
    let extra_cols = max_cols.saturating_sub(indent_chars).max(10);
    let wide_cols = wide_cols.max(1.0);

    let (first_logical, remaining_str) = match text.find('\n') {
        Some(idx) => {
            let first = &text[..idx];
            let first = first.strip_suffix('\r').unwrap_or(first);
            let rem = &text[idx + 1..];
            (first, Some(rem))
        }
        None => (text, None),
    };

    let mut anchor_overlay: Option<(usize, String)> = None;
    let mut extra_rows: Vec<String> = Vec::new();

    if !first_logical.is_empty() {
        let first_avail = max_cols.saturating_sub(anchor_col_in_row);
        if first_avail >= 2 {
            let ranges = super::layout::wrap_ranges_for_text(first_logical, first_avail, wide_cols);
            let chars: Vec<char> = first_logical.chars().collect();
            if !ranges.is_empty() {
                let first_chunk = char_slice(&chars, ranges[0].0, ranges[0].1);
                if !first_chunk.is_empty() {
                    anchor_overlay = Some((anchor_col, first_chunk));
                }
                if ranges[0].1 < chars.len() {
                    let rest = char_slice(&chars, ranges[0].1, chars.len());
                    let rest_ranges =
                        super::layout::wrap_ranges_for_text(&rest, extra_cols, wide_cols);
                    let rest_chars: Vec<char> = rest.chars().collect();
                    for &(s, e) in &rest_ranges {
                        let chunk = char_slice(&rest_chars, s, e);
                        if !chunk.is_empty() {
                            extra_rows.push(chunk);
                        }
                    }
                }
            }
        } else {
            let rest_ranges =
                super::layout::wrap_ranges_for_text(first_logical, extra_cols, wide_cols);
            let chars: Vec<char> = first_logical.chars().collect();
            for &(s, e) in &rest_ranges {
                let chunk = char_slice(&chars, s, e);
                if !chunk.is_empty() {
                    extra_rows.push(chunk);
                }
            }
        }
    }

    if let Some(rem) = remaining_str {
        let raw_lines: Vec<&str> = rem.split('\n').collect();
        let total_lines = raw_lines.len();
        for (i, raw_line) in raw_lines.into_iter().enumerate() {
            let line = raw_line.strip_suffix('\r').unwrap_or(raw_line);
            if line.is_empty() {
                if i + 1 == total_lines {
                    continue;
                }
                extra_rows.push(String::new());
            } else {
                let ranges = super::layout::wrap_ranges_for_text(line, extra_cols, wide_cols);
                let chars: Vec<char> = line.chars().collect();
                for &(s, e) in &ranges {
                    let chunk = char_slice(&chars, s, e);
                    extra_rows.push(chunk);
                }
            }
        }
    }

    (anchor_overlay, extra_rows)
}

/// First-line ghost overlay at the anchor line only: `(start_col, text)`.
#[allow(dead_code)]
pub fn ghost_overlay_at_anchor(
    ghost_text: Option<&str>,
    anchor: Option<(usize, usize)>,
    line_index: usize,
) -> Option<(usize, String)> {
    let (anchor_line, anchor_col) = anchor?;
    if line_index != anchor_line {
        return None;
    }
    let (overlay, _) = layout_wrapped_ghost(ghost_text, anchor, anchor_col, usize::MAX, 0, 2.0);
    overlay
}

/// Where to insert virtual ghost continuation rows in prepaint `lines`.
pub(crate) fn ghost_extra_insert_index(
    lines: &[(usize, bool)],
    anchor_line: usize,
    scroll_line: usize,
) -> usize {
    if let Some(idx) = lines
        .iter()
        .rposition(|(line_index, is_extra)| *line_index == anchor_line && !is_extra)
    {
        return idx + 1;
    }
    let target_visual = anchor_line.saturating_sub(scroll_line);
    let mut visual = 0usize;
    for (i, (line_index, is_extra)) in lines.iter().enumerate() {
        if *is_extra {
            continue;
        }
        if visual == target_visual || *line_index == anchor_line {
            return i + 1;
        }
        visual += 1;
    }
    lines.len()
}

/// Extra ghost lines rendered as virtual rows below the anchor (not on buffer lines).
#[allow(dead_code)]
pub fn ghost_extra_lines(ghost_text: Option<&str>) -> Vec<String> {
    let (_, extra) = layout_wrapped_ghost(ghost_text, Some((0, 0)), 0, usize::MAX, 0, 2.0);
    extra
}

/// Character offset where Tab should insert. Prefer the overlay anchor so a
/// drifted caret (or leftover InlineInput focus restored at a click) still
/// accepts at the grey suggestion, not wherever the caret last landed.
pub fn ghost_accept_char_offset(
    anchor: Option<(usize, usize)>,
    caret: usize,
    line_col_to_offset: impl Fn(usize, usize) -> usize,
) -> usize {
    match anchor {
        Some((line, col)) => line_col_to_offset(line, col),
        None => caret,
    }
}

/// Indent (chars) for extra ghost rows — match anchor line leading whitespace.
pub fn ghost_extra_indent(line_prefix: &str) -> usize {
    line_prefix
        .chars()
        .take_while(|c| *c == ' ' || *c == '\t')
        .count()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paint_stamp_changes_when_overlay_arrives() {
        let empty = ghost_paint_stamp(None, Some((25, 29)), false);
        let filled = ghost_paint_stamp(Some("续写一句"), Some((25, 29)), false);
        assert_ne!(empty, filled);
        let in_flight = ghost_paint_stamp(None, Some((25, 29)), true);
        assert_ne!(empty, in_flight);
    }

    #[test]
    fn empty_first_line_has_no_inline_but_has_extra_rows() {
        assert!(ghost_overlay_at_anchor(Some("\n下一句"), Some((0, 0)), 0).is_none());
        assert_eq!(
            ghost_extra_lines(Some("\n下一句")),
            vec!["下一句".to_string()]
        );
    }

    #[test]
    fn overlay_only_on_anchor_line() {
        let o = ghost_overlay_at_anchor(Some("aa\nbb"), Some((2, 3)), 2);
        assert_eq!(o, Some((3, "aa".into())));
        assert!(ghost_overlay_at_anchor(Some("aa\nbb"), Some((2, 3)), 3).is_none());
        // EOF: anchor on last buffer line still gets first ghost line only.
        assert!(ghost_overlay_at_anchor(Some("only\nextra"), Some((0, 1)), 1).is_none());
    }

    #[test]
    fn extra_lines_skip_first() {
        assert_eq!(
            ghost_extra_lines(Some("line1\nline2\nline3")),
            vec!["line2".to_string(), "line3".to_string()]
        );
    }

    #[test]
    fn reject_blocks_cache_lookup() {
        let mut session = GhostSession::default();
        session.cache_store(42, "cached".into());
        assert_eq!(session.cache_lookup(42), Some("cached"));
        session.record_reject(42);
        assert!(session.cache_lookup(42).is_none());
    }

    #[test]
    fn extra_insert_index_finds_anchor_or_visual_row() {
        let lines = vec![(0, false), (1, false), (2, false)];
        assert_eq!(ghost_extra_insert_index(&lines, 1, 0), 2);
        let scrolled = vec![(10, false), (11, false)];
        assert_eq!(ghost_extra_insert_index(&scrolled, 5, 5), 1);
        let eof = vec![(99, false)];
        assert_eq!(ghost_extra_insert_index(&eof, 99, 90), 1);
        assert_eq!(ghost_extra_insert_index(&[], 0, 0), 0);
    }

    #[test]
    fn last_accept_is_not_replayed_from_cache() {
        let mut session = GhostSession::default();
        session.cache_store(1, "救援正在进行。".into());
        session.note_accept("救援正在进行。");
        assert!(session.is_echo_of_last_accept("救援正在进行。"));
        assert!(!session.is_echo_of_last_accept("下一步转移群众。"));
        assert_eq!(session.cache_lookup(1), Some("救援正在进行。"));
    }

    #[test]
    fn cache_key_changes_with_block_kind() {
        let a = ghost_cache_key("前文。", "", 0, "EmptyGap", "");
        let b = ghost_cache_key("前文。", "", 0, "ParagraphEnd", "");
        let c = ghost_cache_key("前文。", "", 0, "EmptyGap", "写三句");
        assert_ne!(a, b);
        assert_ne!(a, c);
    }

    #[test]
    fn accept_offset_uses_anchor_not_caret() {
        let to_off = |line: usize, col: usize| line * 10 + col;
        assert_eq!(ghost_accept_char_offset(Some((2, 3)), 99, to_off), 23);
        assert_eq!(ghost_accept_char_offset(None, 7, to_off), 7);
    }

    #[test]
    fn wrapped_ghost_wraps_long_single_paragraph_by_default() {
        // Long single paragraph without newlines wraps across anchor line and extra rows
        let text = "一二三四五六七八九十一二三四五六七八九十一二三四五六七八九十"; // 30 Chinese chars
        // With max_cols = 20, wide_cols = 2.0 -> 10 Chinese chars per row
        let (anchor_overlay, extra) = layout_wrapped_ghost(Some(text), Some((5, 0)), 0, 20, 0, 2.0);
        assert_eq!(anchor_overlay, Some((0, "一二三四五六七八九十".into())));
        assert_eq!(extra.len(), 2);
        assert_eq!(extra[0], "一二三四五六七八九十");
        assert_eq!(extra[1], "一二三四五六七八九十");
    }

    #[test]
    fn wrapped_ghost_handles_leading_newline_for_ai_rewrite() {
        // Leading newline (like present_rewrite_preview for AiRewrite): no anchor overlay, all rows in extra
        let text = "\n第一行改写内容比较长\n第二行改写内容";
        let (anchor_overlay, extra) = layout_wrapped_ghost(Some(text), Some((10, 0)), 0, 80, 0, 2.0);
        assert!(anchor_overlay.is_none());
        assert_eq!(extra.len(), 2);
        assert_eq!(extra[0], "第一行改写内容比较长");
        assert_eq!(extra[1], "第二行改写内容");
    }

    #[test]
    fn wrapped_ghost_respects_anchor_col_offset() {
        // If anchor_col_in_row is 10 and max_cols is 20, only 10 cols (5 Chinese chars) fit on anchor line
        let text = "一二三四五六七八九十";
        let (anchor_overlay, extra) = layout_wrapped_ghost(Some(text), Some((3, 5)), 10, 20, 0, 2.0);
        assert_eq!(anchor_overlay, Some((5, "一二三四五".into())));
        assert_eq!(extra, vec!["六七八九十".to_string()]);
    }

    #[test]
    fn wrapped_ghost_wraps_entire_text_when_anchor_at_right_edge() {
        // If cursor is at or past right margin (remaining cols < 2), entire text wraps to extra rows
        let text = "一二三四五";
        let (anchor_overlay, extra) = layout_wrapped_ghost(Some(text), Some((3, 20)), 20, 20, 0, 2.0);
        assert!(anchor_overlay.is_none());
        assert_eq!(extra, vec!["一二三四五".to_string()]);
    }
}
