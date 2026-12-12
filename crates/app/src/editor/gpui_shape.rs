//! Real GPUI `shape_line` viewport work for SLA acceptance (not CPU proxy).

use gpui::{px, SharedString, TextRun, Window};
use photonix_core::Buffer;

use crate::color_util::theme_token;
use crate::design::typography;

pub fn viewport_shape_line_work(
    window: &mut Window,
    buf: &Buffer,
    scroll_line: usize,
    viewport_lines: usize,
) -> usize {
    viewport_shape_line_work_with_overscan(window, buf, scroll_line, viewport_lines, 2)
}

pub fn viewport_shape_line_work_with_overscan(
    window: &mut Window,
    buf: &Buffer,
    scroll_line: usize,
    viewport_lines: usize,
    overscan: usize,
) -> usize {
    let font_size = px(crate::ui::style::effective_editor_font_size(1.0));
    let font = typography::editor_font(&window.text_style().font(), window.text_system());
    let fg = theme_token("editor.fg");
    let end = (scroll_line + viewport_lines + overscan).min(buf.line_count());
    let mut checksum = 0usize;
    for line_index in scroll_line..end {
        let line = buf.line_cow(line_index);
        let text: SharedString = if line.is_empty() {
            " ".into()
        } else {
            line.to_string().into()
        };
        let len = text.len().max(1);
        let run = TextRun {
            len,
            font: font.clone(),
            color: fg,
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        let shaped = window
            .text_system()
            .shape_line(text, font_size, &[run], None);
        checksum = checksum.wrapping_add(shaped.len());
        crate::perf_counters::count_shape_miss();
    }
    checksum
}
