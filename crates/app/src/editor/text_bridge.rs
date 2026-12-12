//! Buffer text materialization helpers — avoid full `text()` on hot paths.

use std::ops::Range;

use photonix_core::Buffer;

/// Join visible lines without materializing the whole buffer.
pub fn lines_text(buffer: &Buffer, range: Range<usize>) -> String {
    let end = range.end.min(buffer.line_count());
    let start = range.start.min(end);
    let mut out = String::new();
    for (i, line) in (start..end).enumerate() {
        if i > 0 {
            out.push('\n');
        }
        out.push_str(buffer.line_cow(line).as_ref());
    }
    out
}

/// LSP `didOpen` / initial sync — only when under cap.
pub fn materialize_for_lsp(buffer: &Buffer) -> Option<String> {
    crate::editor::buffer_search::materialize_for_lsp(buffer, false)
}

/// Export / save-as paths that intentionally need full text (capped at 4MB).
pub const EXPORT_MATERIALIZE_CAP: usize = 4 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ExportTooLarge {
    pub bytes: usize,
    pub cap: usize,
}

pub fn materialize_for_export(buffer: &Buffer) -> Result<String, ExportTooLarge> {
    let bytes = buffer.byte_len();
    if bytes > EXPORT_MATERIALIZE_CAP {
        return Err(ExportTooLarge {
            bytes,
            cap: EXPORT_MATERIALIZE_CAP,
        });
    }
    tracing::debug!(
        target: "perf",
        bytes,
        "export materializing full buffer"
    );
    crate::perf_counters::count_materialization();
    Ok(buffer.materialize_text())
}

/// Collect rope chunks into one string (test helper only).
#[deprecated(note = "use materialize_if_small or buffer_search slice APIs")]
#[allow(dead_code)]
#[cfg(test)]
pub fn chunks_to_string(buffer: &Buffer) -> String {
    const WARN_BYTES: usize = 4 * 1024 * 1024;
    let bytes = buffer.byte_len();
    if bytes > WARN_BYTES {
        tracing::debug!(
            target: "perf",
            bytes,
            "chunks_to_string on large buffer — prefer buffer_search or slice APIs"
        );
    }
    crate::perf_counters::count_materialization();
    buffer.materialize_text()
}

/// First `max_chars` Unicode scalars without scanning the whole buffer when possible.
pub fn prefix_chars(buffer: &Buffer, max_chars: usize) -> String {
    if max_chars == 0 {
        return String::new();
    }
    buffer.slice_chars(0, max_chars.min(buffer.len()))
}

/// Byte range for editor selection when searching within a selection.
pub fn selection_byte_range(
    buffer: &Buffer,
    selection: Range<usize>,
    in_selection: bool,
) -> Option<Range<usize>> {
    if !in_selection || selection.start >= selection.end {
        return None;
    }
    Some(buffer.char_range_to_byte_range(selection))
}
