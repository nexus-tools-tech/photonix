//! Buffer-backed search without full-document materialization on large files.

use std::ops::Range;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};

use photonix_core::Buffer;
use photonix_search::{
    count_matches_limited, find_matches_limited, find_next_match, FindMatch, FileMatchGroup,
    LineMatch, MatchSource, SearchMode, SearchOptions, SearchSession,
};

/// Huge-file search: literal only, capped matches (plan §3.5).
pub const HUGE_FILE_MAX_MATCHES: usize = 10_000;
/// Count cap (plan Kate §5.5 / F3 split): Huge files keep **counting** up to
/// this bound so the user sees the real hit volume; only presentation
/// (retained matches) stops at [`HUGE_FILE_MAX_MATCHES`].
pub const HUGE_FILE_COUNT_CAP: usize = 100_000;

pub fn max_matches_for_scale(huge: bool, requested: usize) -> usize {
    if huge {
        requested.min(HUGE_FILE_MAX_MATCHES)
    } else {
        requested
    }
}

/// Scan cap for scale: Huge counts up to 100k, others keep their normal cap.
pub fn count_cap_for_scale(huge: bool, requested: usize) -> usize {
    if huge {
        requested.min(HUGE_FILE_COUNT_CAP)
    } else {
        requested
    }
}

/// Full materialization allowed only below this byte size (LSP didOpen / export overrides).
pub const FULL_TEXT_CAP: usize = 4 * 1024 * 1024;

/// Max chars sent to AI rewrite (empty selection uses viewport window, hard-capped).
pub const AI_REWRITE_MAX_CHARS: usize = FULL_TEXT_CAP / 4;

/// Max bytes to materialize for a single regex search window (never the whole buffer).
const REGEX_WINDOW_BYTES: usize = 256 * 1024;

/// Above this size, find/count/replace runs off the UI thread.
pub const ASYNC_SEARCH_BYTE_THRESHOLD: usize = 512 * 1024;

/// Files above [`FULL_TEXT_CAP`] use empty `didOpen` + chunked `didChange` (see `lsp_panel::sync_document_from_buffer`).
pub const LSP_CHUNKED_SYNC_THRESHOLD: usize = FULL_TEXT_CAP;

pub fn should_search_async(buffer: &Buffer) -> bool {
    buffer.byte_len() >= ASYNC_SEARCH_BYTE_THRESHOLD
}

fn regex_window_overlap(opts: &SearchOptions) -> usize {
    let query_tail = opts.query.len().saturating_mul(4).max(4096);
    if opts.regex_dot_matches_newline {
        query_tail.max(REGEX_WINDOW_BYTES.saturating_sub(1))
    } else {
        query_tail.min(REGEX_WINDOW_BYTES / 2)
    }
}

pub fn find_next_in_buffer(
    buffer: &Buffer,
    opts: &SearchOptions,
    cursor_byte: usize,
    byte_range: Option<Range<usize>>,
) -> Option<FindMatch> {
    let total = buffer.byte_len();
    let range = byte_range.unwrap_or(0..total);
    let is_multiline = opts.query.contains('\n') || opts.query.contains('\r');
    if opts.mode != SearchMode::Regex && !is_multiline {
        return find_next_literal_line_scan(buffer, opts, cursor_byte, &range);
    }
    find_next_regex_windowed(buffer, opts, cursor_byte, &range)
}

fn find_next_regex_windowed(
    buffer: &Buffer,
    opts: &SearchOptions,
    cursor_byte: usize,
    range: &Range<usize>,
) -> Option<FindMatch> {
    let span = range.end.saturating_sub(range.start);
    if span <= REGEX_WINDOW_BYTES {
        let text = slice_bytes_via_chunks(buffer, range.clone());
        let local_cursor = cursor_byte.saturating_sub(range.start).min(text.len());
        return find_next_match(&text, opts, local_cursor, Some(0..text.len())).map(|m| FindMatch {
            start: m.start + range.start,
            end: m.end + range.start,
        });
    }
    let overlap = regex_window_overlap(opts);
    let cursor = cursor_byte.clamp(range.start, range.end);
    if let Some(m) = find_first_regex_match_in_span(
        buffer,
        opts,
        range,
        cursor,
        cursor,
        range.end,
        overlap,
    ) {
        return Some(m);
    }
    if opts.wrap_around {
        return find_first_regex_match_in_span(
            buffer,
            opts,
            range,
            range.start,
            range.start,
            cursor,
            overlap,
        );
    }
    None
}

/// Assemble a byte window via rope chunk iteration (no full-buffer materialization).
fn slice_bytes_via_chunks(buffer: &Buffer, range: Range<usize>) -> String {
    let total = buffer.byte_len();
    let start = range.start.min(total);
    let end = range.end.min(total);
    if start >= end {
        return String::new();
    }
    let mut out = String::with_capacity(end - start);
    let mut byte_pos = 0usize;
    buffer.for_each_chunk(|chunk| {
        let chunk_start = byte_pos;
        let chunk_end = byte_pos + chunk.len();
        if chunk_end > start && chunk_start < end {
            let local_start = start.saturating_sub(chunk_start);
            let local_end = (end - chunk_start).min(chunk.len());
            if local_start < local_end {
                out.push_str(&chunk[local_start..local_end]);
            }
        }
        byte_pos = chunk_end;
    });
    out
}

/// Slide `REGEX_WINDOW_BYTES` chunks across `[scan_start, scan_end)` for the first match
/// at or after `min_match_byte` (document byte offsets).
fn find_first_regex_match_in_span(
    buffer: &Buffer,
    opts: &SearchOptions,
    range: &Range<usize>,
    min_match_byte: usize,
    scan_start: usize,
    scan_end: usize,
    overlap: usize,
) -> Option<FindMatch> {
    let scan_start = scan_start.max(range.start);
    let scan_end = scan_end.min(range.end);
    if scan_start >= scan_end {
        return None;
    }
    let mut start = scan_start;
    while start < scan_end {
        let end = (start + REGEX_WINDOW_BYTES).min(scan_end);
        if end <= start {
            break;
        }
        let text = slice_bytes_via_chunks(buffer, start..end);
        let local_min = if min_match_byte <= start {
            0
        } else if min_match_byte < end {
            min_match_byte - start
        } else {
            text.len()
        };
        if local_min < text.len() {
            if let Some(m) = find_next_match(&text, opts, local_min, Some(0..text.len())) {
                let abs_start = m.start + start;
                let abs_end = m.end + start;
                if abs_start >= min_match_byte
                    && abs_start >= range.start
                    && abs_end <= range.end
                {
                    return Some(FindMatch {
                        start: abs_start,
                        end: abs_end,
                    });
                }
            }
        }
        if end >= scan_end {
            break;
        }
        let next = end.saturating_sub(overlap);
        start = if next <= start { end } else { next };
    }
    None
}

fn find_next_literal_line_scan(
    buffer: &Buffer,
    opts: &SearchOptions,
    cursor_byte: usize,
    range: &Range<usize>,
) -> Option<FindMatch> {
    if opts.query.is_empty() {
        return None;
    }
    let cursor_char = buffer.byte_to_char(cursor_byte);
    let (start_line, _) = buffer.offset_to_line_col(cursor_char);
    let line_count = buffer.line_count();
    let wrap = opts.wrap_around;

    if opts.backward {
        for line in (0..=start_line).rev() {
            let min_byte = if line == start_line {
                cursor_byte
            } else {
                0
            };
            if let Some(m) = find_in_line_from(buffer, line, opts, range, min_byte, true) {
                return Some(m);
            }
        }
        if wrap {
            for line in (start_line + 1..line_count).rev() {
                if let Some(m) = find_in_line_from(buffer, line, opts, range, 0, true) {
                    return Some(m);
                }
            }
        }
        None
    } else {
        for line in start_line..line_count {
            let min_byte = if line == start_line {
                cursor_byte
            } else {
                0
            };
            if let Some(m) = find_in_line_from(buffer, line, opts, range, min_byte, false) {
                return Some(m);
            }
        }
        if wrap {
            for line in 0..start_line {
                if let Some(m) = find_in_line_from(buffer, line, opts, range, 0, false) {
                    return Some(m);
                }
            }
        }
        None
    }
}

fn find_in_line_from(
    buffer: &Buffer,
    line: usize,
    opts: &SearchOptions,
    range: &Range<usize>,
    min_abs_byte: usize,
    backward: bool,
) -> Option<FindMatch> {
    let line_start = buffer.char_to_byte(buffer.line_start_char(line));
    let line_text = buffer.line_cow(line);
    let line_end = line_start + line_text.len();
    if line_end <= range.start || line_start >= range.end {
        return None;
    }
    if backward {
        let mut best = None;
        let mut local = 0usize;
        loop {
            let Some(m) = find_next_match(
                line_text.as_ref(),
                opts,
                local,
                Some(local..line_text.len()),
            ) else {
                break;
            };
            if m.end == 0 {
                break;
            }
            let abs_start = line_start + m.start;
            let abs_end = line_start + m.end;
            if abs_end <= range.start || abs_start >= range.end {
                break;
            }
            if abs_end <= min_abs_byte {
                best = Some(FindMatch {
                    start: abs_start,
                    end: abs_end,
                });
            }
            if m.end >= line_text.len() || m.end <= local {
                break;
            }
            local = m.end;
        }
        return best;
    }
    let mut local = min_abs_byte.saturating_sub(line_start).min(line_text.len());
    loop {
        let Some(m) = find_next_match(
            line_text.as_ref(),
            opts,
            local,
            Some(local..line_text.len()),
        ) else {
            break;
        };
        if m.end == 0 {
            break;
        }
        let abs_start = line_start + m.start;
        let abs_end = line_start + m.end;
        if abs_end <= range.start || abs_start >= range.end {
            return None;
        }
        if abs_start >= min_abs_byte {
            return Some(FindMatch {
                start: abs_start,
                end: abs_end,
            });
        }
        if m.end >= line_text.len() || m.end <= local {
            break;
        }
        local = m.end;
    }
    None
}

pub fn count_matches_in_buffer(
    buffer: &Buffer,
    opts: &SearchOptions,
    byte_range: Option<Range<usize>>,
    max: usize,
) -> (usize, bool) {
    let total = buffer.byte_len();
    let range = byte_range.unwrap_or(0..total);
    if range.start >= range.end {
        return (0, false);
    }
    let is_multiline = opts.query.contains('\n') || opts.query.contains('\r');
    if opts.mode != SearchMode::Regex && !is_multiline {
        return count_literal_line_scan(buffer, opts, &range, max);
    }
    let span = range.end.saturating_sub(range.start);
    if span <= REGEX_WINDOW_BYTES {
        let text = slice_bytes_via_chunks(buffer, range);
        return count_matches_limited(&text, opts, Some(0..text.len()), max);
    }
    count_regex_windowed(buffer, opts, &range, max)
}

pub fn find_matches_in_buffer(
    buffer: &Buffer,
    opts: &SearchOptions,
    byte_range: Option<Range<usize>>,
    max: usize,
) -> (Vec<FindMatch>, bool) {
    let total = buffer.byte_len();
    let range = byte_range.unwrap_or(0..total);
    if range.start >= range.end {
        return (Vec::new(), false);
    }
    let is_multiline = opts.query.contains('\n') || opts.query.contains('\r');
    if opts.mode != SearchMode::Regex && !is_multiline {
        return collect_literal_matches_line_scan(buffer, opts, &range, max);
    }
    let span = range.end.saturating_sub(range.start);
    if span <= REGEX_WINDOW_BYTES {
        let text = slice_bytes_via_chunks(buffer, range);
        return find_matches_limited(&text, opts, Some(0..text.len()), max);
    }
    collect_regex_matches_windowed(buffer, opts, &range, max)
}

fn collect_literal_matches_line_scan(
    buffer: &Buffer,
    opts: &SearchOptions,
    range: &Range<usize>,
    max: usize,
) -> (Vec<FindMatch>, bool) {
    let mut out = Vec::new();
    for line in 0..buffer.line_count() {
        if push_line_matches(buffer, line, opts, range, &mut out, max) {
            return (out, true);
        }
    }
    (out, false)
}

fn push_line_matches(
    buffer: &Buffer,
    line: usize,
    opts: &SearchOptions,
    range: &Range<usize>,
    out: &mut Vec<FindMatch>,
    max: usize,
) -> bool {
    let line_start = buffer.char_to_byte(buffer.line_start_char(line));
    let line_text = buffer.line_cow(line);
    let line_end = line_start + line_text.len();
    if line_end <= range.start || line_start >= range.end {
        return false;
    }
    let mut local = 0usize;
    loop {
        let Some(m) = find_next_match(
            line_text.as_ref(),
            opts,
            local,
            Some(local..line_text.len()),
        ) else {
            break;
        };
        if m.end == 0 {
            break;
        }
        let abs_start = line_start + m.start;
        let abs_end = line_start + m.end;
        if abs_end > range.start && abs_start < range.end {
            out.push(FindMatch {
                start: abs_start,
                end: abs_end,
            });
            if out.len() >= max {
                return true;
            }
        }
        if m.end >= line_text.len() || m.end <= local {
            break;
        }
        local = m.end;
    }
    false
}

fn count_literal_line_scan(
    buffer: &Buffer,
    opts: &SearchOptions,
    range: &Range<usize>,
    max: usize,
) -> (usize, bool) {
    let mut count = 0usize;
    for line in 0..buffer.line_count() {
        let line_start = buffer.char_to_byte(buffer.line_start_char(line));
        let line_text = buffer.line_cow(line);
        let line_end = line_start + line_text.len();
        if line_end <= range.start || line_start >= range.end {
            continue;
        }
        let mut local = 0usize;
        loop {
            let Some(m) = find_next_match(
                line_text.as_ref(),
                opts,
                local,
                Some(local..line_text.len()),
            ) else {
                break;
            };
            if m.end == 0 {
                break;
            }
            let abs_start = line_start + m.start;
            let abs_end = line_start + m.end;
            if abs_end > range.start && abs_start < range.end {
                count += 1;
                if count >= max {
                    return (count, true);
                }
            }
            if m.end >= line_text.len() || m.end <= local {
                break;
            }
            local = m.end;
        }
    }
    (count, false)
}

fn count_regex_windowed(
    buffer: &Buffer,
    opts: &SearchOptions,
    range: &Range<usize>,
    max: usize,
) -> (usize, bool) {
    let (matches, truncated) = collect_regex_matches_windowed(buffer, opts, range, max);
    (matches.len(), truncated)
}

fn collect_regex_matches_windowed(
    buffer: &Buffer,
    opts: &SearchOptions,
    range: &Range<usize>,
    max: usize,
) -> (Vec<FindMatch>, bool) {
    let mut out = Vec::new();
    let mut start = range.start;
    let mut last_match_end = 0usize;
    while start < range.end {
        let end = (start + REGEX_WINDOW_BYTES).min(range.end);
        let text = slice_bytes_via_chunks(buffer, start..end);
        let (mut chunk, truncated) =
            find_matches_limited(&text, opts, Some(0..text.len()), max - out.len());
        for m in chunk.drain(..) {
            let abs_start = m.start + start;
            let abs_end = m.end + start;
            if abs_start < last_match_end {
                continue;
            }
            last_match_end = abs_end;
            out.push(FindMatch {
                start: abs_start,
                end: abs_end,
            });
        }
        if truncated || out.len() >= max {
            return (out, true);
        }
        if end >= range.end {
            break;
        }
        let overlap = regex_window_overlap(opts);
        let next = end.saturating_sub(overlap);
        start = if next <= start { end } else { next };
    }
    (out, false)
}

/// Force literal-only search on huge files unless the user overrides (plan §3.5).
pub fn search_options_for_scale(
    opts: &photonix_search::SearchOptions,
    huge: bool,
) -> photonix_search::SearchOptions {
    search_options_for_gate(opts, huge, false)
}

pub fn search_options_for_gate(
    opts: &photonix_search::SearchOptions,
    huge: bool,
    allow_regex: bool,
) -> photonix_search::SearchOptions {
    if !huge || allow_regex {
        return opts.clone();
    }
    let mut opts = opts.clone();
    opts.mode = photonix_search::SearchMode::Normal;
    opts.regex_dot_matches_newline = false;
    opts
}

/// Apply large-file search policy from the editor gate matrix.
pub fn scaled_search_options_for_editor(
    editor: &super::view::EditorView,
    options: &photonix_search::SearchOptions,
) -> photonix_search::SearchOptions {
    let gate = editor.gate_ctx();
    let huge = editor.file_scale() == crate::editor::FileScale::Huge;
    search_options_for_gate(options, huge, gate.allows_regex_search())
}

/// Iterate line text for outline/subtitle without full-buffer materialization.
pub fn for_each_line_chunk(
    buffer: &Buffer,
    start_line: usize,
    end_line: usize,
    mut append: impl FnMut(&str),
) {
    for line in start_line..end_line {
        if line > start_line {
            append("\n");
        }
        append(buffer.line_cow(line).as_ref());
    }
}

/// Bounded prefix text without `materialize_text` (agent peek / export snippets).
pub fn bounded_buffer_prefix(buffer: &Buffer, max_chars: usize) -> String {
    let take = max_chars.min(buffer.len());
    buffer.slice_chars(0, take)
}

/// Agent / tool disk read cap — never load full rope for closed files.
pub const AGENT_DISK_READ_CAP: usize = 8192;

/// Read at most `max_bytes` from a file on disk (UTF-8 lossy). Does not build a `Buffer`.
pub fn read_disk_file_capped(path: &std::path::Path, max_bytes: usize) -> std::io::Result<String> {
    use std::io::Read;
    let mut file = std::fs::File::open(path)?;
    let mut buf = vec![0u8; max_bytes];
    let n = file.read(&mut buf)?;
    buf.truncate(n);
    Ok(String::from_utf8_lossy(&buf).into_owned())
}

/// Open-tab document backed by a buffer (no full-text materialization).
pub struct OpenBufferDoc<'a> {
    pub tab_index: usize,
    pub title: String,
    pub path: Option<PathBuf>,
    pub buffer: &'a Buffer,
    pub dirty: bool,
}

/// Search all open tabs via per-buffer slice/line-scan APIs (main thread only).
///
/// Two-level caps (plan Kate §5.5): `keep_matches` bounds what is retained
/// for highlighting; `count_matches` bounds how far we keep counting. When
/// the true total exceeds `keep_matches`, the summary carries the real count
/// plus a truncation flag instead of silently stopping early.
pub fn search_open_buffers(
    docs: &[OpenBufferDoc<'_>],
    opts: &SearchOptions,
    session_id: u64,
    cancel: &AtomicBool,
    keep_matches: usize,
    count_matches: usize,
) -> SearchSession {
    let mut session = SearchSession::new(session_id, opts.query.clone(), opts.mode);
    let mut total_counted = 0usize;
    for doc in docs {
        if cancel.load(Ordering::Relaxed) {
            break;
        }
        session.summary.files_searched += 1;
        let (all, truncated) =
            find_all_line_matches_in_buffer(doc.buffer, opts, count_matches);
        if all.is_empty() {
            continue;
        }
        total_counted += all.len();
        let kept = if all.len() > keep_matches {
            all.into_iter().take(keep_matches).collect()
        } else {
            all
        };
        let display_name = doc
            .path
            .as_ref()
            .map(|p| p.display().to_string())
            .unwrap_or_else(|| doc.title.clone());
        session.groups.push(FileMatchGroup {
            source: MatchSource::OpenTab(doc.tab_index),
            display_name,
            matches: kept,
        });
        if truncated || total_counted >= count_matches {
            session.summary.truncated = true;
            break;
        }
    }
    session.summary.match_count = total_counted;
    session.recompute_summary();
    // recompute_summary may recount from kept groups — preserve the real total.
    session.summary.match_count = session
        .summary
        .match_count
        .max(total_counted);
    session
}

/// Line-oriented matches from a buffer without full-text materialization.
pub fn find_all_line_matches_in_buffer(
    buffer: &Buffer,
    opts: &SearchOptions,
    max: usize,
) -> (Vec<LineMatch>, bool) {
    let (finds, truncated) = find_matches_in_buffer(buffer, opts, None, max);
    let mut out = Vec::with_capacity(finds.len());
    for m in finds {
        let start_char = buffer.byte_to_char(m.start);
        let (line, col) = buffer.offset_to_line_col(start_char);
        let line_text = buffer.line_cow(line).to_string();
        let col_byte = m.start.saturating_sub(buffer.char_to_byte(buffer.line_start_char(line)));
        out.push(LineMatch {
            line,
            column: col,
            line_text,
            highlight_ranges: vec![col_byte..col_byte + m.end.saturating_sub(m.start)],
        });
    }
    (out, truncated)
}

/// Materialize buffer text only when under cap (for LSP didOpen — cold path #1).
pub fn materialize_if_small(buffer: &Buffer) -> Option<String> {
    materialize_for_lsp(buffer, false)
}

/// Bounded char range for AI rewrite — never the whole buffer on empty selection.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AiRewriteRangeError {
    Empty,
    OverCap,
}

pub fn ai_rewrite_char_range(
    buffer: &Buffer,
    sel: &photonix_core::Selection,
    visible_lines: Range<usize>,
) -> Result<Range<usize>, AiRewriteRangeError> {
    let mut range = if sel.is_empty() {
        let head = sel.head();
        let (line, _) = buffer.offset_to_line_col(head);
        let start_line = visible_lines.start.min(line);
        let end_line = visible_lines
            .end
            .max(line.saturating_add(1))
            .min(buffer.line_count());
        let start = buffer.line_start_char(start_line);
        let end = if end_line >= buffer.line_count() {
            buffer.len()
        } else {
            buffer.line_start_char(end_line)
        };
        start..end
    } else {
        sel.range()
    };
    let len = range.end.saturating_sub(range.start);
    if len == 0 {
        return Err(AiRewriteRangeError::Empty);
    }
    if !sel.is_empty() {
        let byte_range = buffer.char_range_to_byte_range(range.clone());
        let byte_len = byte_range.end.saturating_sub(byte_range.start);
        if len > AI_REWRITE_MAX_CHARS || byte_len > FULL_TEXT_CAP {
            return Err(AiRewriteRangeError::OverCap);
        }
        return Ok(range);
    }
    if len > AI_REWRITE_MAX_CHARS {
        let head = sel.head().clamp(range.start, range.end.saturating_sub(1));
        let half = AI_REWRITE_MAX_CHARS / 2;
        range.start = head.saturating_sub(half);
        range.end = (range.start + AI_REWRITE_MAX_CHARS).min(buffer.len());
    }
    let byte_range = buffer.char_range_to_byte_range(range.clone());
    if byte_range.end.saturating_sub(byte_range.start) > FULL_TEXT_CAP {
        return Err(AiRewriteRangeError::OverCap);
    }
    Ok(range)
}

/// LSP `didOpen` text for buffers ≤ [`FULL_TEXT_CAP`]. Larger files use chunked sync in `lsp_panel`.
pub fn materialize_for_lsp(buffer: &Buffer, force: bool) -> Option<String> {
    let cap = if force {
        LSP_CHUNKED_SYNC_THRESHOLD
    } else {
        FULL_TEXT_CAP
    };
    if buffer.byte_len() <= cap {
        crate::perf_counters::count_materialization();
        Some(buffer.materialize_text())
    } else {
        tracing::debug!(
            target: "perf",
            bytes = buffer.byte_len(),
            cap,
            force,
            "skipped full buffer materialization for LSP — use chunked sync"
        );
        None
    }
}

/// Whether LSP can sync this buffer (small-file materialize or chunked incremental).
pub fn lsp_sync_supported(buffer: &Buffer) -> bool {
    buffer.byte_len() <= photonix_core::MAX_BULK_INVERSE_BYTES
}

/// Split buffer text into LSP `didChange` chunks (≤ `LSP_SYNC_TEXT_CAP_BYTES` each).
pub fn lsp_sync_text_chunks(buffer: &Buffer) -> Vec<String> {
    use photonix_lsp::LSP_SYNC_TEXT_CAP_BYTES;
    let total = buffer.len();
    if total == 0 {
        return Vec::new();
    }
    let mut chunks = Vec::new();
    let mut synced = 0usize;
    while synced < total {
        let mut char_count = 0usize;
        let mut byte_count = 0usize;
        while synced + char_count < total {
            let start_byte = buffer.char_to_byte(synced + char_count);
            let end_byte = buffer.char_to_byte(synced + char_count + 1);
            let piece = end_byte.saturating_sub(start_byte);
            if byte_count + piece > LSP_SYNC_TEXT_CAP_BYTES && char_count > 0 {
                break;
            }
            byte_count += piece;
            char_count += 1;
        }
        if char_count == 0 {
            char_count = 1;
        }
        chunks.push(buffer.slice_chars(synced, char_count));
        synced += char_count;
    }
    chunks
}

/// Count literal matches without materializing the full buffer.
pub fn count_literal_in_buffer(buffer: &Buffer, needle: &str) -> usize {
    if needle.is_empty() {
        return 0;
    }
    let opts = SearchOptions {
        query: needle.to_string(),
        mode: SearchMode::Normal,
        ..SearchOptions::default()
    };
    let count = count_matches_in_buffer(buffer, &opts, None, usize::MAX).0;
    if count > 0 {
        return count;
    }
    if needle.contains('\n') {
        let alt = if needle.contains("\r\n") {
            needle.replace("\r\n", "\n")
        } else {
            needle.replace('\n', "\r\n")
        };
        let alt_opts = SearchOptions {
            query: alt,
            mode: SearchMode::Normal,
            ..SearchOptions::default()
        };
        return count_matches_in_buffer(buffer, &alt_opts, None, usize::MAX).0;
    }
    0
}

/// Build a replace-all transaction without materializing the buffer (off UI thread).
pub fn replace_all_transaction(
    buffer: &Buffer,
    opts: &SearchOptions,
    byte_range: std::ops::Range<usize>,
    max_matches: usize,
    label: &str,
) -> Option<photonix_core::Transaction> {
    search_replace_transaction_with_options(buffer, opts, byte_range, max_matches, label)
        .map(|(tx, _)| tx)
}

/// Build a replace transaction from buffer search hits (supports cross-line regex).
pub fn search_replace_transaction_with_options(
    buffer: &Buffer,
    opts: &SearchOptions,
    byte_range: std::ops::Range<usize>,
    max_matches: usize,
    label: &str,
) -> Option<(photonix_core::Transaction, usize)> {
    if opts.query.is_empty() {
        return None;
    }
    let replacement = opts.replacement.as_deref().unwrap_or("");
    let (matches, _) = find_matches_in_buffer(buffer, opts, Some(byte_range), max_matches);
    if matches.is_empty() {
        return None;
    }
    let count = matches.len();
    let mut edits = Vec::with_capacity(count);
    for m in matches.into_iter().rev() {
        let match_text = buffer.slice_bytes(m.start..m.end);
        let new_text = if opts.mode == SearchMode::Regex {
            photonix_search::replace_one_at(
                &match_text,
                opts,
                replacement,
                0,
                Some(0..match_text.len()),
            )
            .map(|(s, _)| s)
            .unwrap_or_else(|| replacement.to_string())
        } else {
            replacement.to_string()
        };
        let start_char = buffer.byte_to_char(m.start);
        let end_char = buffer.byte_to_char(m.end);
        edits.push(photonix_core::Edit {
            range: start_char..end_char,
            new_text: photonix_core::EditText::from_text(&new_text),
        });
    }
    Some((
        photonix_core::Transaction {
            kind: photonix_core::TransactionKind::User,
            label: Some(label.into()),
            edits,
        },
        count,
    ))
}

/// Build a replace transaction from literal search hits (no full-text materialization).
pub fn search_replace_transaction(
    buffer: &Buffer,
    old: &str,
    new: &str,
    replace_all: bool,
    label: &str,
) -> Option<(photonix_core::Transaction, usize)> {
    if old.is_empty() {
        return None;
    }
    let opts = SearchOptions {
        query: old.to_string(),
        mode: SearchMode::Normal,
        replacement: Some(new.to_string()),
        ..SearchOptions::default()
    };
    let max = if replace_all { usize::MAX } else { 1 };
    if let Some(pair) = search_replace_transaction_with_options(
        buffer,
        &opts,
        0..buffer.byte_len(),
        max,
        label,
    ) {
        return Some(pair);
    }
    if old.contains('\n') || old.contains('\r') {
        let lf_old = old.replace("\r\n", "\n").replace('\r', "\n");
        let lf_new = new.replace("\r\n", "\n").replace('\r', "\n");
        let crlf_old = lf_old.replace('\n', "\r\n");
        let crlf_new = lf_new.replace('\n', "\r\n");
        for (q, r) in [(crlf_old, crlf_new), (lf_old, lf_new)] {
            if q == old {
                continue;
            }
            let alt_opts = SearchOptions {
                query: q,
                mode: SearchMode::Normal,
                replacement: Some(r),
                ..SearchOptions::default()
            };
            if let Some(pair) = search_replace_transaction_with_options(
                buffer,
                &alt_opts,
                0..buffer.byte_len(),
                max,
                label,
            ) {
                return Some(pair);
            }
        }
    }
    None
}

/// Build replace-all transaction + inverse/LSP prep on a worker thread.
pub struct ReplaceAllPrepared {
    pub tx: photonix_core::Transaction,
    pub prepared: photonix_core::PreparedTransaction,
}

pub fn prepare_replace_all(
    buffer: &Buffer,
    opts: &SearchOptions,
    byte_range: std::ops::Range<usize>,
    max_matches: usize,
    label: &str,
) -> Option<ReplaceAllPrepared> {
    let tx = replace_all_transaction(buffer, opts, byte_range, max_matches, label)?;
    let prepared = buffer.prepare_transaction(&tx);
    Some(ReplaceAllPrepared { tx, prepared })
}

#[cfg(test)]
mod tests {
    use super::*;
    use photonix_core::{Buffer, Selection};

    #[test]
    fn ai_rewrite_empty_selection_uses_visible_window_not_whole_buffer() {
        let mut text = String::new();
        for i in 0..10_000 {
            text.push_str(&format!("line {i}\n"));
        }
        let buf = Buffer::from_text(&text);
        let sel = photonix_core::Selection::cursor(buf.len() / 2);
        let range = ai_rewrite_char_range(&buf, &sel, 100..120).expect("range");
        assert!(range.end - range.start < buf.len() / 2);
        assert!(range.end - range.start <= AI_REWRITE_MAX_CHARS);
    }

    #[test]
    fn lsp_sync_text_chunks_respects_byte_cap() {
        use photonix_lsp::LSP_SYNC_TEXT_CAP_BYTES;
        let body = "x".repeat(LSP_SYNC_TEXT_CAP_BYTES + 4096);
        let buf = Buffer::from_text(&body);
        let chunks = lsp_sync_text_chunks(&buf);
        assert!(chunks.len() >= 2);
        let rebuilt: String = chunks.concat();
        assert_eq!(rebuilt, body);
        for chunk in &chunks {
            assert!(chunk.len() <= LSP_SYNC_TEXT_CAP_BYTES + 4);
        }
    }

    #[test]
    fn lsp_sync_supported_rejects_over_bulk_cap() {
        let body = "x".repeat(photonix_core::MAX_BULK_INVERSE_BYTES + 1);
        let buf = Buffer::from_text(&body);
        assert!(!lsp_sync_supported(&buf));
    }

    #[test]
    fn materialize_for_lsp_force_still_capped_at_4mb() {
        let body = "x".repeat(FULL_TEXT_CAP + 1024);
        let buf = Buffer::from_text(&body);
        assert!(materialize_for_lsp(&buf, true).is_none());
        let small = Buffer::from_text("hello");
        assert!(materialize_for_lsp(&small, true).is_some());
    }

    #[test]
    fn ai_rewrite_over_cap_returns_error() {
        let body = "x".repeat(FULL_TEXT_CAP + 64);
        let buf = Buffer::from_text(&body);
        let sel = Selection::new(0, buf.len());
        assert_eq!(
            ai_rewrite_char_range(&buf, &sel, 0..1),
            Err(AiRewriteRangeError::OverCap)
        );
    }

    #[test]
    fn find_next_line_scan_ascii() {
        let buf = Buffer::from_text("abc\nxyz\nabc");
        let opts = SearchOptions {
            query: "xyz".into(),
            ..Default::default()
        };
        let m = find_next_in_buffer(&buf, &opts, 0, None).unwrap();
        assert_eq!(buf.slice_bytes(m.start..m.end), "xyz");
    }

    #[test]
    fn find_next_same_line_after_cursor() {
        let buf = Buffer::from_text("foo bar foo");
        let opts = SearchOptions {
            query: "foo".into(),
            ..Default::default()
        };
        let mid = buf.char_to_byte(4);
        let m = find_next_in_buffer(&buf, &opts, mid, None).unwrap();
        assert_eq!(buf.slice_bytes(m.start..m.end), "foo");
        assert!(m.start > mid);
    }

    #[test]
    fn find_all_literal_multiple_per_line() {
        let buf = Buffer::from_text("aa aa aa\n");
        let opts = SearchOptions {
            query: "aa".into(),
            ..Default::default()
        };
        let (hits, _) = find_matches_in_buffer(&buf, &opts, None, 10);
        assert_eq!(hits.len(), 3);
    }

    #[test]
    fn regex_find_beyond_single_window() {
        let mut buf = Buffer::from_text(&"a".repeat(300 * 1024));
        buf.append_str("UNIQUE_MATCH");
        let opts = SearchOptions {
            query: "UNIQUE".into(),
            mode: SearchMode::Regex,
            ..Default::default()
        };
        let m = find_next_in_buffer(&buf, &opts, 0, None).expect("cross-window regex match");
        assert_eq!(buf.slice_bytes(m.start..m.end), "UNIQUE");
    }

    #[test]
    fn huge_gate_forces_literal_mode() {
        let opts = SearchOptions {
            query: ".*".into(),
            mode: SearchMode::Regex,
            ..Default::default()
        };
        let gated = search_options_for_scale(&opts, true);
        assert_eq!(gated.mode, SearchMode::Normal);
        let allowed = search_options_for_gate(&opts, true, true);
        assert_eq!(allowed.mode, SearchMode::Regex);
    }

    #[test]
    fn multiline_literal_find_and_replace() {
        let text = "Line 1\nLine 2\nLine 3";
        let mut buf = Buffer::from_text(text);
        let opts = SearchOptions {
            query: "Line 1\nLine 2".into(),
            mode: SearchMode::Normal,
            ..Default::default()
        };
        let (hits, _) = find_matches_in_buffer(&buf, &opts, None, 10);
        assert_eq!(hits.len(), 1);

        let (tx, count) = search_replace_transaction(
            &buf,
            "Line 1\nLine 2",
            "Replaced 1-2",
            false,
            "replace multiline",
        )
        .expect("transaction generated");
        assert_eq!(count, 1);
        buf.apply(tx).unwrap();
        assert_eq!(buf.materialize_text(), "Replaced 1-2\nLine 3");
    }

    #[test]
    fn crlf_lf_tolerance_in_search_and_replace() {
        let crlf_text = "Hello World\r\nSecond Line\r\nThird Line";
        let mut buf = Buffer::from_text(crlf_text);

        // Needle has \n, buffer has \r\n
        let count = count_literal_in_buffer(&buf, "Hello World\nSecond Line");
        assert_eq!(count, 1);

        let (tx, count) = search_replace_transaction(
            &buf,
            "Hello World\nSecond Line",
            "New Line 1\nNew Line 2",
            false,
            "replace cross line",
        )
        .expect("crlf tolerance match");
        assert_eq!(count, 1);
        buf.apply(tx).unwrap();
        assert_eq!(buf.materialize_text(), "New Line 1\r\nNew Line 2\r\nThird Line");
    }
}
