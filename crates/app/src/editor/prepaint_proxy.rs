//! CPU-bound viewport prepaint proxy (no GPUI `shape_line`) for benches and SLA smoke.

use photonix_core::Buffer;

const DEFAULT_OVERSCAN: usize = 2;

/// Word-wrap segment boundaries matching `EditorView::fill_wrap_ranges`.
pub fn wrap_ranges_for_line(
    buf: &Buffer,
    line_index: usize,
    max_chars: usize,
    word_wrap: bool,
) -> Vec<(usize, usize)> {
    let line_len = buf.line_len_chars(line_index);
    if !word_wrap || line_len == 0 {
        return vec![(0, line_len)];
    }
    let text = buf.line_cow(line_index);
    // 2.0 = the historical two-column model; this CPU proxy mirrors the
    // segmentation cost, not the measured-advance geometry.
    crate::editor::layout::wrap_ranges_for_text(text.as_ref(), max_chars, 2.0).into_vec()
}

/// Simulates one editor prepaint pass over the visible viewport (line meta + wrap segments).
pub fn viewport_prepaint_cpu_work(
    buf: &Buffer,
    scroll_line: usize,
    viewport_lines: usize,
    max_chars: usize,
    word_wrap: bool,
) -> usize {
    viewport_prepaint_cpu_work_with_overscan(
        buf,
        scroll_line,
        viewport_lines,
        DEFAULT_OVERSCAN,
        max_chars,
        word_wrap,
    )
}

pub fn viewport_prepaint_cpu_work_with_overscan(
    buf: &Buffer,
    scroll_line: usize,
    viewport_lines: usize,
    overscan: usize,
    max_chars: usize,
    word_wrap: bool,
) -> usize {
    let end = (scroll_line + viewport_lines + overscan).min(buf.line_count());
    let mut checksum = 0usize;
    for line_index in scroll_line..end {
        checksum += buf.line_len_chars(line_index);
        checksum += buf.line_start_utf16(line_index);
        for &(start, end_col) in &wrap_ranges_for_line(buf, line_index, max_chars, word_wrap) {
            let head = buf.line_col_to_offset(line_index, start);
            checksum += head;
            let (row, col) = buf.offset_to_line_col(head);
            checksum += row.wrapping_add(col);
            let tail =
                buf.line_col_to_offset(line_index, end_col.min(buf.line_len_chars(line_index)));
            checksum += buf
                .char_to_byte(tail)
                .saturating_sub(buf.char_to_byte(head));
        }
    }
    checksum
}

/// Simulates one keystroke hot path: insert + coordinate + line meta + UTF-16 (bench proxy).
pub fn keystroke_cpu_work(buf: &mut Buffer) -> usize {
    use photonix_core::{Edit, EditText, Selection, Transaction, TransactionKind};
    let offset = buf.line_col_to_offset(50_000.min(buf.line_count().saturating_sub(1)), 5);
    buf.selections_mut().set_primary(Selection::cursor(offset));
    let head = buf.primary_selection().head();
    let tx = Transaction {
        kind: TransactionKind::User,
        label: Some("input".into()),
        edits: vec![Edit {
            range: (head..head),
            new_text: EditText::from_text("!"),
        }],
    };
    let _ = buf.apply(tx);
    let (line, col) = buf.offset_to_line_col(head);
    let mut sum = line.wrapping_add(col);
    sum += buf.line_len_chars(line);
    sum += buf.utf16_offset_for_char(head);
    let _ = buf.delete();
    sum
}

/// Cold-shape CPU proxy for one line (plan Kate Phase K0 0.1
/// `shape_cold_line_1kb`): everything the real miss path pays except the GPUI
/// glyph raster — line materialization, wrap segmentation, cache-key stamping,
/// and a highlight-span boundary walk over a dense synthetic decoration set.
pub fn shape_cold_line_cpu_work(
    buf: &Buffer,
    line_index: usize,
    max_chars: usize,
    word_wrap: bool,
    span_edges: &[usize],
) -> usize {
    let line_len = buf.line_len_chars(line_index);
    let text = buf.line_cow(line_index);
    let mut checksum = text.len();
    // Wrap segmentation (same shape as fill_wrap_ranges).
    let ranges = wrap_ranges_for_line(buf, line_index, max_chars, word_wrap);
    checksum += ranges.len();
    // Per-segment slice + stamp/key materialization (line_shape_key inputs).
    let text_stamp = buf.line_text_stamp(line_index);
    for &(start, end) in &ranges {
        let segment = buf.slice_chars(buf.line_start_char(line_index) + start, end - start);
        checksum += segment.len();
        checksum ^= crate::editor::line_shape_cache::line_shape_key(
            line_index,
            line_len,
            start,
            end - start,
            0x3f80_0000, // font bits proxy
            false,
            false,
            text_stamp,
            max_chars,
            text_stamp,
        ) as usize;
    }
    // Highlight boundary walk (rich_style_boundaries core): edges ascending,
    // count transitions inside the line window.
    let base = buf.line_start_char(line_index);
    let mut prev_in = false;
    for &edge in span_edges {
        let inside = edge >= base && edge < base + line_len;
        if inside != prev_in {
            checksum += 1;
            prev_in = inside;
        }
    }
    checksum
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wrap_ranges_single_line_no_wrap() {
        let buf = Buffer::from_text("hello");
        assert_eq!(wrap_ranges_for_line(&buf, 0, 80, false), vec![(0, 5)]);
    }

    #[test]
    fn wrap_ranges_splits_long_line() {
        let buf = Buffer::from_text(&"a".repeat(200));
        let ranges = wrap_ranges_for_line(&buf, 0, 80, true);
        assert_eq!(ranges.len(), 3);
        assert_eq!(ranges[0], (0, 80));
        assert_eq!(ranges[2], (160, 200));
    }

    #[test]
    fn viewport_work_nonempty_on_large_buffer() {
        let buf = Buffer::generate_lines(10_000);
        let sum = viewport_prepaint_cpu_work(&buf, 5000, 28, 120, true);
        assert!(sum > 0);
    }
}
