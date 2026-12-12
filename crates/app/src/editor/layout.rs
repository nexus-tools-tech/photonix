//! Editor layout math: soft wrap, display columns, and caret-following scroll.
//!
//! Kept free of GPUI so wrap / scroll behavior can be unit-tested without a
//! window. `EditorView` is the only caller of the stateful pieces.

use smallvec::SmallVec;

pub const TAB_STOP_COLS: usize = 8;

/// Display columns for one scalar. Tabs are 1 here; callers that care about
/// tab stops should use [`char_advance_cols`].
pub fn char_display_cols(c: char) -> usize {
    if is_east_asian_wide(c) {
        2
    } else if c.is_control() && c != '\t' {
        0
    } else {
        1
    }
}

/// Columns consumed at `visual_col`, including tab stops.
pub fn char_advance_cols(c: char, visual_col: usize) -> usize {
    char_advance_cols_measured(c, visual_col, 2.0).round() as usize
}

/// Columns consumed at `visual_col` with the wide-glyph advance **measured
/// from the active font**: `wide_cols = wide_glyph_px / ascii_px`. The editor
/// font (JetBrains Mono et al.) carries no CJK glyphs, so wide text falls back
/// to a system font whose advance is ≈1 em ≈ 1.67 ASCII advances — not the 2.0
/// a two-column model assumes. Wrapping on the measured advance keeps the
/// painted row flush with the right margin.
pub fn char_advance_cols_measured(c: char, visual_col: usize, wide_cols: f32) -> f32 {
    if c == '\t' {
        let next = ((visual_col / TAB_STOP_COLS) + 1) * TAB_STOP_COLS;
        (next - visual_col).max(1) as f32
    } else if is_east_asian_wide(c) {
        wide_cols.max(1.0)
    } else {
        char_display_cols(c).max(1) as f32
    }
}

/// East-Asian wide / fullwidth (and common emoji blocks). Used so CJK lines
/// wrap and clip on the real glyph width, not ASCII cell count.
pub fn is_wide_char(c: char) -> bool {
    is_east_asian_wide(c)
}

fn is_east_asian_wide(c: char) -> bool {
    let u = c as u32;
    matches!(
        u,
        0x1100..=0x115F
            | 0x2329..=0x232A
            | 0x2E80..=0x303E
            | 0x3040..=0xA4CF
            | 0xAC00..=0xD7A3
            | 0xF900..=0xFAFF
            | 0xFE10..=0xFE19
            | 0xFE30..=0xFE6F
            | 0xFF00..=0xFF60
            | 0xFFE0..=0xFFE6
            | 0x1AFF0..=0x1B122
            | 0x1F300..=0x1F64F
            | 0x1F900..=0x1F9FF
            | 0x20000..=0x3FFFD
    )
}

/// Soft-wrap `[start, end)` char ranges so each visual row fits `max_cols`
/// display columns, charging wide glyphs their **measured** `wide_cols`
/// advance (see [`char_advance_cols_measured`]). Empty text yields `(0, 0)`.
pub fn wrap_ranges_for_text(
    text: &str,
    max_cols: usize,
    wide_cols: f32,
) -> SmallVec<[(usize, usize); 4]> {
    let mut tmp = Vec::new();
    wrap_ranges_for_text_into(text, max_cols, wide_cols, &mut tmp);
    tmp.into_iter().collect()
}

fn is_word_break_boundary(prev: char, next: char) -> bool {
    // Never break immediately before closing punctuation, semicolons, commas, or member access
    if matches!(next, ';' | ',' | ')' | ']' | '}' | ':' | '.') {
        return false;
    }
    if prev.is_whitespace() && !next.is_whitespace() {
        return true;
    }
    if prev == ',' || prev == ';' {
        return true;
    }
    if prev == ')' || prev == ']' || prev == '}' {
        return true;
    }
    if (prev == '=' || prev == '+' || prev == '-' || prev == '*' || prev == '/' || prev == '&' || prev == '|')
        && next != '='
        && !prev.is_ascii_digit()
        && !next.is_ascii_digit()
    {
        return true;
    }
    if is_east_asian_wide(prev) || is_east_asian_wide(next) {
        let not_start = matches!(
            next,
            '，' | '。' | '、' | '！' | '？' | '：' | '；' | '）' | '》' | '】' | '”' | '’' | '…'
        );
        let not_end = matches!(prev, '（' | '《' | '【' | '“' | '‘');
        if !not_start && !not_end {
            return true;
        }
    }
    false
}

pub fn wrap_ranges_for_text_into(
    text: &str,
    max_cols: usize,
    wide_cols: f32,
    out: &mut Vec<(usize, usize)>,
) {
    let max_cols = max_cols.max(1) as f32;
    let wide_cols = wide_cols.max(1.0);
    if text.is_empty() {
        out.push((0, 0));
        return;
    }

    let chars: Vec<char> = text.chars().collect();
    let total_len = chars.len();
    let mut start = 0usize;
    let mut idx = 0usize;
    let mut col = 0f32;
    let mut tab_col = 0usize;
    let mut has_non_ws = false;
    let mut last_break: Option<usize> = None;

    while idx < total_len {
        let ch = chars[idx];
        let w = if ch == '\t' {
            let next = ((tab_col / TAB_STOP_COLS) + 1) * TAB_STOP_COLS;
            (next - tab_col).max(1) as f32
        } else {
            char_advance_cols_measured(ch, tab_col, wide_cols)
        };

        if col > 0.0 && col + w > max_cols {
            if let Some(bp) = last_break {
                if bp > start && bp < idx {
                    out.push((start, bp));
                    start = bp;
                    idx = bp;
                    col = 0.0;
                    tab_col = 0;
                    has_non_ws = false;
                    last_break = None;
                    continue;
                }
            }
            out.push((start, idx));
            start = idx;
            col = 0.0;
            tab_col = 0;
            has_non_ws = false;
            last_break = None;
        }

        let w = if ch == '\t' {
            let next = ((tab_col / TAB_STOP_COLS) + 1) * TAB_STOP_COLS;
            (next - tab_col).max(1) as f32
        } else {
            char_advance_cols_measured(ch, tab_col, wide_cols)
        };
        col += w;
        tab_col += char_advance_cols(ch, tab_col);
        if !ch.is_whitespace() {
            has_non_ws = true;
        }
        idx += 1;

        if has_non_ws && idx < total_len {
            let prev = ch;
            let next = chars[idx];
            if is_word_break_boundary(prev, next) {
                last_break = Some(idx);
            }
        }
    }
    out.push((start, total_len));
}

/// Wrap a char-index slice of `text` and offset the ranges by `start`.
pub fn wrap_ranges_for_text_slice(
    text: &str,
    start: usize,
    end: usize,
    max_cols: usize,
    wide_cols: f32,
    out: &mut Vec<(usize, usize)>,
) {
    let end = end.max(start);
    let slice: String = text
        .chars()
        .skip(start)
        .take(end.saturating_sub(start))
        .collect();
    let mut tmp = Vec::new();
    wrap_ranges_for_text_into(&slice, max_cols, wide_cols, &mut tmp);
    for (s, e) in tmp {
        out.push((s + start, e + start));
    }
}

/// Bounded window into a pathological line so wrap/shape stay O(viewport).
pub fn pathological_wrap_window(
    line_len: usize,
    max_chars: usize,
    wrap_row: usize,
    viewport_lines: usize,
    overscan: usize,
) -> (usize, usize) {
    let max_chars = max_chars.max(1);
    let window_rows = viewport_lines.max(1).saturating_add(overscan);
    let start = wrap_row.saturating_mul(max_chars).min(line_len);
    let end = start
        .saturating_add(max_chars.saturating_mul(window_rows))
        .min(line_len);
    (start, end.max(start))
}

/// Keep `caret_x` inside `[scroll_x, scroll_x + content_w)`. Does **not**
/// center the caret — left text stays put until the caret would leave the
/// content area.
pub fn reveal_scroll_x(caret_x: f32, content_w: f32, caret_w: f32, scroll_x: f32) -> f32 {
    if content_w <= 1.0 {
        return scroll_x.max(0.0);
    }
    let caret_w = caret_w.max(1.0);
    let mut sx = scroll_x.max(0.0);
    if caret_x < sx {
        sx = caret_x.max(0.0);
    } else if caret_x + caret_w > sx + content_w {
        sx = (caret_x + caret_w - content_w).max(0.0);
    }
    sx
}

/// How far a wrap-off view can pan: line width minus the content area.
pub fn h_scroll_max(content_width_px: f32, max_line_width_px: f32) -> f32 {
    (max_line_width_px - content_width_px).max(0.0)
}

/// Advance `delta` visual rows from `(line, seg)`. `seg_count(line)` ≥ 1.
pub fn visual_pos_plus(
    line: usize,
    seg: usize,
    delta: usize,
    line_count: usize,
    mut seg_count: impl FnMut(usize) -> usize,
) -> (usize, usize) {
    if line_count == 0 {
        return (0, 0);
    }
    let mut line = line.min(line_count - 1);
    let mut seg = seg;
    let mut left = delta;
    while left > 0 {
        let n = seg_count(line).max(1);
        if seg >= n {
            seg = n.saturating_sub(1);
        }
        let remaining_on_line = n.saturating_sub(seg + 1);
        if remaining_on_line >= left {
            return (line, seg + left);
        }
        left -= remaining_on_line + 1;
        if line + 1 >= line_count {
            return (line, n.saturating_sub(1));
        }
        line += 1;
        seg = 0;
    }
    (line, seg)
}

/// Cheap wrap-row estimate from character length (used for the vertical thumb).
pub fn estimated_wrap_row_count(line_len: usize, max_cols: usize) -> usize {
    if line_len == 0 {
        1
    } else {
        line_len.div_ceil(max_cols.max(1)).max(1)
    }
}

/// Last wrap segment whose start is `<= col` (caret on a wrap boundary sits
/// on the later row, matching paint).
pub fn segment_index_for_col(ranges: &[(usize, usize)], col: usize) -> usize {
    if ranges.is_empty() {
        return 0;
    }
    let mut idx = 0usize;
    for (i, &(start, end)) in ranges.iter().enumerate() {
        if col >= start && (col < end || (col == end && i + 1 == ranges.len()) || end == start) {
            idx = i;
        }
        if col >= start && col <= end {
            idx = i;
        }
    }
    idx.min(ranges.len().saturating_sub(1))
}

/// Walk `delta` visual rows backward from `(line, seg)` using per-line
/// segment counts. `seg_count(line)` must return at least 1.
pub fn visual_pos_minus(
    line: usize,
    seg: usize,
    delta: usize,
    mut seg_count: impl FnMut(usize) -> usize,
) -> (usize, usize) {
    let mut line = line;
    let mut seg = seg;
    let mut left = delta;
    while left > 0 {
        if seg >= left {
            return (line, seg - left);
        }
        left -= seg + 1;
        if line == 0 {
            return (0, 0);
        }
        line -= 1;
        let n = seg_count(line).max(1);
        seg = n.saturating_sub(1);
    }
    (line, seg)
}

/// Visual rows from `(from_line, from_seg)` to `(to_line, to_seg)`, inclusive
/// of the destination row and exclusive of the origin row. `None` if the
/// destination is above the origin.
pub fn visual_distance(
    from_line: usize,
    from_seg: usize,
    to_line: usize,
    to_seg: usize,
    mut seg_count: impl FnMut(usize) -> usize,
) -> Option<usize> {
    if to_line < from_line || (to_line == from_line && to_seg < from_seg) {
        return None;
    }
    if to_line == from_line {
        return Some(to_seg - from_seg);
    }
    let mut dist = seg_count(from_line).max(1).saturating_sub(from_seg + 1);
    for line in (from_line + 1)..to_line {
        dist = dist.saturating_add(seg_count(line).max(1));
    }
    Some(dist.saturating_add(to_seg + 1))
}

/// Horizontal shaping window for wrap-off long lines: left-aligned with
/// `scroll_x`, never centered on the caret.
pub fn nowrap_shape_window(line_len: usize, max_chars: usize, start_col: usize) -> (usize, usize) {
    let max_chars = max_chars.max(1);
    if line_len <= max_chars {
        return (0, line_len);
    }
    let start = start_col.min(line_len.saturating_sub(1));
    let end = (start + max_chars).min(line_len);
    let start = end.saturating_sub(max_chars);
    (start, end.max(start + 1).min(line_len))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wrap_off_is_a_single_range() {
        // Callers skip wrap_ranges_for_text when wrap is off; the helper still
        // splits when asked — this documents the on-path.
        let ranges = wrap_ranges_for_text("abcdef", 80, 2.0);
        assert_eq!(ranges.as_slice(), &[(0, 6)]);
    }

    #[test]
    fn wrap_splits_ascii_on_max_cols() {
        let ranges = wrap_ranges_for_text("abcdefghij", 4, 2.0);
        assert_eq!(ranges.as_slice(), &[(0, 4), (4, 8), (8, 10)]);
    }

    #[test]
    fn wrap_does_not_split_short_line() {
        let ranges = wrap_ranges_for_text("hello", 80, 2.0);
        assert_eq!(ranges.as_slice(), &[(0, 5)]);
    }

    #[test]
    fn cjk_wraps_on_display_width() {
        let text = "你好世界"; // 4 glyphs × 2 cols = 8
        let ranges = wrap_ranges_for_text(text, 4, 2.0);
        assert_eq!(ranges.len(), 2);
        assert_eq!(ranges[0], (0, 2));
        assert_eq!(ranges[1], (2, 4));
    }

    #[test]
    fn cjk_fits_when_cols_allow() {
        let text = "你好"; // 4 cols
        let ranges = wrap_ranges_for_text(text, 4, 2.0);
        assert_eq!(ranges.as_slice(), &[(0, 2)]);
    }

    #[test]
    fn measured_wide_advance_fits_more_glyphs_per_row() {
        // Regression: the wrap model charged every CJK glyph 2 ASCII advances
        // while the fallback font paints ≈1.67, so CJK-dense rows ended well
        // short of the right margin (typed lines showed a wide blank gutter).
        // With the measured advance the same budget packs more glyphs.
        let text = "哈哈哈哈哈哈哈哈"; // 8 glyphs
        let strict = wrap_ranges_for_text(text, 8, 2.0);
        assert_eq!(strict.as_slice(), &[(0, 4), (4, 8)]);
        let measured = wrap_ranges_for_text(text, 8, 1.5);
        // 5 glyphs = 7.5 measured cols fit; 6 would overflow.
        assert_eq!(measured.as_slice(), &[(0, 5), (5, 8)]);
    }

    #[test]
    fn mixed_line_wraps_on_measured_width() {
        // 6 ASCII (6 cols) + 2 CJK (3 measured cols) = 9 ≤ 9 stays one row
        // under a 1.5× measured advance, but wraps under the 2× model.
        let text = "abcdef你好";
        assert_eq!(wrap_ranges_for_text(text, 9, 1.5).len(), 1);
        assert_eq!(wrap_ranges_for_text(text, 9, 2.0).len(), 2);
    }

    #[test]
    fn advance_measured_is_clamped_sane() {
        // Degenerate measurements must never widen the row budget.
        assert_eq!(char_advance_cols_measured('汉', 0, 0.0), 1.0);
        assert_eq!(char_advance_cols_measured('a', 0, 0.0), 1.0);
        // Tab keeps integer 8-col stops regardless of the wide advance.
        assert_eq!(char_advance_cols_measured('\t', 3, 1.5), 5.0);
    }

    #[test]
    fn reveal_keeps_scroll_when_caret_in_view() {
        // Typing in the middle of a long line: caret at col 40, content 80
        // cols, line already wider than the view. Scroll stays 0 so left
        // text does not march left.
        let char_w = 8.0;
        let caret_x = 40.0 * char_w;
        let content_w = 80.0 * char_w;
        assert_eq!(reveal_scroll_x(caret_x, content_w, 2.0, 0.0), 0.0);
        // Growing past the viewport still does not move scroll if caret is
        // in the left half.
        assert_eq!(reveal_scroll_x(caret_x, content_w, 2.0, 0.0), 0.0);
    }

    #[test]
    fn reveal_scrolls_only_when_caret_exits() {
        let content_w = 80.0 * 8.0;
        let caret_x = 90.0 * 8.0;
        let sx = reveal_scroll_x(caret_x, content_w, 2.0, 0.0);
        assert!(sx > 0.0);
        assert!((sx + content_w - (caret_x + 2.0)).abs() < 0.01 || sx + content_w >= caret_x);
    }

    #[test]
    fn reveal_scrolls_left_when_caret_behind() {
        let sx = reveal_scroll_x(10.0, 100.0, 2.0, 50.0);
        assert_eq!(sx, 10.0);
    }

    #[test]
    fn insert_in_middle_does_not_shift_prefix() {
        // Typing in the middle of a long line must not march the prefix left
        // until the caret itself would leave the content area.
        let char_w = 8.0;
        let content_w = 80.0 * char_w;
        let mut sx = 0.0;
        for n in 0..40 {
            let caret_x = (30 + n) as f32 * char_w;
            sx = reveal_scroll_x(caret_x, content_w, 2.0, sx);
            assert_eq!(sx, 0.0, "inserted {n}");
        }
        let caret_x = 90.0 * char_w;
        let next = reveal_scroll_x(caret_x, content_w, 2.0, sx);
        assert!(next > 0.0);
    }

    #[test]
    fn wrap_long_line_is_not_a_cursor_window() {
        // Regression: HEAD used a single caret-centered slice once the line
        // exceeded the viewport, so wrapping never appeared and "111" slid left.
        let text = "a".repeat(200);
        let ranges = wrap_ranges_for_text(&text, 80, 2.0);
        assert_eq!(ranges.len(), 3);
        assert_eq!(ranges[0], (0, 80));
        assert_eq!(ranges[1], (80, 160));
        assert_eq!(ranges[2], (160, 200));
    }

    #[test]
    fn nowrap_window_is_left_aligned_not_centered() {
        // Regression: the old cursor-centered window used start = col - half,
        // which made "111" and the prefix jump left while typing in the middle.
        let (start, end) = nowrap_shape_window(200, 80, 0);
        assert_eq!((start, end), (0, 80));
        let (start, end) = nowrap_shape_window(200, 80, 40);
        assert_eq!(start, 40);
        assert_eq!(end - start, 80);
    }

    #[test]
    fn segment_index_picks_containing_range() {
        let ranges = [(0, 10), (10, 20), (20, 25)];
        assert_eq!(segment_index_for_col(&ranges, 0), 0);
        assert_eq!(segment_index_for_col(&ranges, 10), 1);
        assert_eq!(segment_index_for_col(&ranges, 24), 2);
        assert_eq!(segment_index_for_col(&ranges, 25), 2);
    }

    #[test]
    fn visual_minus_crosses_lines() {
        let count = |line: usize| if line == 0 { 3 } else { 2 };
        assert_eq!(visual_pos_minus(1, 0, 1, count), (0, 2));
        assert_eq!(visual_pos_minus(1, 1, 4, count), (0, 0));
    }

    #[test]
    fn visual_plus_is_inverse_of_minus() {
        let count = |line: usize| if line == 0 { 3 } else { 2 };
        assert_eq!(visual_pos_plus(0, 2, 1, 2, count), (1, 0));
        assert_eq!(visual_pos_plus(0, 0, 4, 2, count), (1, 1));
        assert_eq!(visual_pos_plus(1, 1, 10, 2, count), (1, 1));
        let (line, seg) = visual_pos_plus(0, 0, 4, 2, count);
        assert_eq!(visual_pos_minus(line, seg, 4, count), (0, 0));
    }

    #[test]
    fn h_scroll_max_is_overflow_only() {
        assert_eq!(h_scroll_max(100.0, 80.0), 0.0);
        assert_eq!(h_scroll_max(100.0, 250.0), 150.0);
        assert_eq!(h_scroll_max(0.0, 50.0), 50.0);
    }

    #[test]
    fn estimated_wrap_rows_match_ceil_div() {
        assert_eq!(estimated_wrap_row_count(0, 80), 1);
        assert_eq!(estimated_wrap_row_count(80, 80), 1);
        assert_eq!(estimated_wrap_row_count(81, 80), 2);
        assert_eq!(estimated_wrap_row_count(200, 80), 3);
    }

    #[test]
    fn visual_distance_counts_wrap_rows() {
        let count = |line: usize| match line {
            0 => 3,
            1 => 2,
            _ => 1,
        };
        assert_eq!(visual_distance(0, 0, 0, 2, count), Some(2));
        assert_eq!(visual_distance(0, 2, 1, 0, count), Some(1));
        assert_eq!(visual_distance(0, 0, 1, 1, count), Some(4));
        assert_eq!(visual_distance(1, 0, 0, 0, count), None);
    }

    #[test]
    fn pathological_window_is_viewport_sized() {
        let (start, end) = pathological_wrap_window(100_000, 80, 2, 20, 4);
        assert_eq!(start, 160);
        assert_eq!(end - start, 80 * 24);
    }

    #[test]
    fn word_wrap_breaks_at_word_boundary_instead_of_mid_word() {
        let text = "let result = get_analysis_config();";
        // text is 35 chars: "let result = " (13 chars) + "get_analysis_config();" (22 chars)
        // With max_cols = 25:
        // A naive wrap would split mid-word at col 25 ("let result = get_analysi")
        // Word wrap detects word boundary at index 13 and keeps the identifier intact!
        let ranges = wrap_ranges_for_text(text, 25, 2.0);
        assert_eq!(ranges.len(), 2);
        assert_eq!(ranges[0], (0, 13)); // "let result = "
        assert_eq!(ranges[1], (13, 35)); // "get_analysis_config();"
    }

    #[test]
    fn word_wrap_does_not_orphan_semicolon_or_closing_delimiter() {
        let text = "const [activeExecutionTask, setActiveExecutionTask] = useState<ActiveTaskContext | null>(null);";
        for width in 40..=100 {
            let ranges = wrap_ranges_for_text(text, width, 2.0);
            for &(s, e) in &ranges {
                let segment = &text[s..e];
                assert_ne!(
                    segment.trim(),
                    ";",
                    "semicolon was orphaned on its own line at width {}",
                    width
                );
            }
        }
    }
}
