//! Open / save with encoding (L0).

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;

use photonix_core::{
    decode_with_encoding, detect_with_confidence,
    encoding_from_label, encoding_label, encoding_probe_sample, format_hex_dump_window,
    is_probably_binary, Buffer, BufferMeta, Encoding, EncodingConfidence, Eol, StreamDecoder,
    HEX_VIEW_MAX_BYTES,
};

/// First screen attach threshold (plan §3.2).
pub const FIRST_SCREEN_BYTES: usize = 64 * 1024;
const ENCODING_PROBE_BYTES: usize = 64 * 1024;
/// x64 2GB warning threshold (N++ Buffer.cpp).
const WARN_FILE_BYTE_THRESHOLD: u64 = 2 * 1024 * 1024 * 1024;

/// Pure policy helper (unit-tested with simulated pointer width).
pub fn should_refuse_huge_file(len: u64, pointer_width_bits: u32) -> bool {
    pointer_width_bits == 32 && len >= WARN_FILE_BYTE_THRESHOLD
}

/// Refuse opening files >= 2GB on 32-bit targets (plan §4.4).
pub fn refuse_huge_file_on_32bit(len: u64) -> bool {
    should_refuse_huge_file(len, usize::BITS)
}
/// N++ empirical block size: 128KB + 4-byte UTF-8 carry.
const LOAD_CHUNK_BYTES: usize = 128 * 1024 + 4;
/// Report progress at most every N bytes to avoid UI churn.
const PROGRESS_STEP_BYTES: u64 = 512 * 1024;

fn emit_load_progress(
    progress_tx: Option<&Sender<LoadFileProgress>>,
    event_tx: Option<&Sender<LoadChannelEvent>>,
    bytes_read: u64,
    bytes_total: u64,
) {
    let progress = LoadFileProgress {
        bytes_read,
        bytes_total,
    };
    if let Some(tx) = progress_tx {
        let _ = tx.send(progress);
    }
    if let Some(tx) = event_tx {
        let _ = tx.send(LoadChannelEvent::Progress(progress));
    }
}

fn emit_first_screen(
    first_screen_tx: Option<&Sender<Buffer>>,
    event_tx: Option<&Sender<LoadChannelEvent>>,
    buffer: &Buffer,
) {
    let snap = buffer.snapshot_prefix_bytes(FIRST_SCREEN_BYTES);
    if let Some(tx) = first_screen_tx {
        let _ = tx.send(snap.fork_for_view());
    }
    if let Some(tx) = event_tx {
        let _ = tx.send(LoadChannelEvent::FirstScreen(snap));
    }
}

/// Replay preview-window edits onto the fully loaded buffer (plan §3.2 attach).
pub fn merge_load_preview_transactions(
    full: Buffer,
    transactions: &[photonix_core::Transaction],
) -> Buffer {
    if transactions.is_empty() {
        return full;
    }
    let mut out = full;
    for tx in transactions {
        if let Err(err) = out.apply(tx.clone()) {
        photonix_logging::px_warn!(
            target: "preview",
            op = "file.load",
            phase = "degrade",
            ?err,
            "load preview transaction replay failed"
        );
        }
    }
    out
}

/// Legacy diff merge for tests �?prefer [`merge_load_preview_transactions`].
pub fn merge_load_preview_edits(full: Buffer, baseline: &Buffer, edited: &Buffer) -> Buffer {
    let edited_lines: Vec<String> = (0..edited.line_count())
        .map(|line| edited.line_cow(line).to_string())
        .collect();
    let tx = photonix_core::diff_buffer_lines_to_transaction_refs(
        baseline,
        edited_lines.iter().map(String::as_str),
        "load_preview",
    );
    if tx.edits.is_empty() {
        return full;
    }
    let mut out = full;
    if let Err(err) = out.apply(tx) {
        photonix_logging::px_warn!(
            target: "preview",
            op = "file.load",
            phase = "degrade",
            ?err,
            "load preview merge failed"
        );
    }
    out
}

fn format_encoding_label(enc: Encoding, confidence: EncodingConfidence) -> String {
    let base = encoding_label(enc);
    match confidence {
        EncodingConfidence::Certain => base.to_string(),
        EncodingConfidence::Likely => format!("{base} (~)"),
        EncodingConfidence::Uncertain => format!("{base} (?)"),
        EncodingConfidence::Garbled => format!("{base} (!)"),
    }
}
use photonix_syntax::{for_path as custom_lang_for_path, language_for_path};

#[derive(Debug, Clone)]
pub struct FileLoadUiState {
    pub path: PathBuf,
    pub bytes_read: u64,
    pub bytes_total: u64,
}

impl FileLoadUiState {
    pub fn percent(&self) -> u8 {
        if self.bytes_total == 0 {
            100
        } else {
            ((self.bytes_read.saturating_mul(100)) / self.bytes_total).min(100) as u8
        }
    }

    pub fn display_name(&self) -> String {
        self.path
            .file_name()
            .and_then(|n| n.to_str())
            .map(str::to_string)
            .unwrap_or_else(|| "file".into())
    }
}

#[derive(Debug, Clone, Copy)]
pub struct LoadFileProgress {
    pub bytes_read: u64,
    pub bytes_total: u64,
}

/// Unified load progress events (first screen + progress + done) for blocking wait without CPU spin.
#[derive(Debug)]
pub enum LoadChannelEvent {
    FirstScreen(Buffer),
    Progress(LoadFileProgress),
    Done(Result<Buffer, String>),
}

pub struct LoadFileOptions<'a> {
    pub cancel: Option<&'a AtomicBool>,
    pub progress_tx: Option<&'a Sender<LoadFileProgress>>,
    /// Independent 64KB prefix snapshot (must not share the loading rope).
    pub first_screen_tx: Option<&'a Sender<Buffer>>,
    /// Multiplexed progress/first-screen channel for event-driven wait loops.
    pub event_tx: Option<&'a Sender<LoadChannelEvent>>,
    /// x64 only: allow opening files >= 2GB (after UI confirmation).
    pub allow_huge: bool,
    /// Optional peak RSS sampler (invoked during chunked read loop).
    pub peak_tracker: Option<&'a mut crate::process_mem::RssPeakTracker>,
}

impl<'a> LoadFileOptions<'a> {
    pub fn new() -> Self {
        Self {
            cancel: None,
            progress_tx: None,
            first_screen_tx: None,
            event_tx: None,
            allow_huge: false,
            peak_tracker: None,
        }
    }
}

fn sample_load_peak(tracker: &mut Option<&mut crate::process_mem::RssPeakTracker>) {
    if let Some(t) = tracker {
        t.sample();
    }
}

pub fn load_file(path: &Path) -> anyhow::Result<Buffer> {
    load_file_with_options(path, LoadFileOptions::new())
}

fn log_file_load_ok(path: &Path, buffer: &Buffer, started: std::time::Instant) {
    photonix_logging::px_info!(
        target: "fs",
        op = "file.load",
        phase = "ok",
        path = %path.display(),
        bytes = buffer.byte_len(),
        lines = buffer.line_count(),
        encoding = %buffer.meta().encoding,
        hex_mode = buffer.is_hex_mode(),
        decode_degraded = buffer.meta().decode_degraded,
        elapsed_ms = started.elapsed().as_millis(),
        "file loaded"
    );
    if buffer.meta().decode_degraded {
        photonix_logging::px_warn!(
            target: "fs",
            op = "file.load",
            phase = "degrade",
            path = %path.display(),
            reason = "decode_degraded",
            "file loaded with decode errors"
        );
    }
}

pub fn load_file_with_options(path: &Path, options: LoadFileOptions<'_>) -> anyhow::Result<Buffer> {
    let started = std::time::Instant::now();
    let meta = metadata_with_timeout(path)?;
    if refuse_huge_file_on_32bit(meta.len()) {
        anyhow::bail!("files >= 2GB are not supported on 32-bit builds");
    }
    if meta.len() >= WARN_FILE_BYTE_THRESHOLD {
        if !options.allow_huge {
            anyhow::bail!(
                "files >= 2GB require explicit allow_huge in LoadFileOptions (confirm in UI first)"
            );
        }
        photonix_logging::px_warn!(
            target: "fs",
            op = "file.open",
            phase = "degrade",
            bytes = meta.len(),
            path = %path.display(),
            reason = "huge_file",
            "opening large file"
        );
    }
    if meta.len() > ENCODING_PROBE_BYTES as u64 {
    }
    if meta.len() > ENCODING_PROBE_BYTES as u64 {
        return load_file_chunked(path, meta.len(), options, started);
    }
    let bytes = std::fs::read(path)?;
    if let Some(c) = options.cancel {
        if c.load(Ordering::Relaxed) {
            anyhow::bail!("load cancelled");
        }
    }
    emit_load_progress(
        options.progress_tx,
        options.event_tx,
        bytes.len() as u64,
        meta.len(),
    );
    load_bytes(path, &bytes).map(|buf| {
        log_file_load_ok(path, &buf, started);
        buf
    })
}

pub fn load_file_async(path: PathBuf) -> impl std::future::Future<Output = anyhow::Result<Buffer>> {
    async move {
        crate::async_util::run_blocking(move || load_file(&path)).await
    }
}

fn load_bytes(path: &Path, bytes: &[u8]) -> anyhow::Result<Buffer> {
    if is_probably_binary(bytes) {
        return Ok(build_hex_buffer(path, Some(bytes), bytes.len() as u64));
    }
    let probe = encoding_probe_sample(&bytes[..bytes.len().min(ENCODING_PROBE_BYTES)]);
    let detection = detect_with_confidence(probe);
    if bytes.len() <= ENCODING_PROBE_BYTES
        && matches!(
            detection.encoding,
            photonix_core::Encoding::Utf8 | photonix_core::Encoding::Utf8Bom
        )
    {
        let eol = if bytes.windows(2).any(|w| w == b"\r\n") {
            Eol::CrLf
        } else {
            Eol::Lf
        };
        let line_count = bytes.iter().filter(|&b| *b == b'\n').count().max(1);
        let language = language_for_scale(path, line_count, bytes.len());
        let custom_language = custom_language_for_scale(path, line_count, bytes.len());
        let readonly = std::fs::metadata(path)
            .map(|m| m.permissions().readonly())
            .unwrap_or(false);
        let meta = BufferMeta {
            path: Some(path.to_path_buf()),
            encoding: format_encoding_label(detection.encoding, detection.confidence),
            eol,
            language,
            readonly,
            decode_degraded: false,
            custom_language,
        };
        if let Ok(buf) = Buffer::from_utf8(bytes) {
            return Ok(buf.with_meta(meta));
        }
    }
    let (text, enc) = decode_with_encoding(bytes, detection.encoding)?;
    Ok(build_buffer(path, text, enc, detection.confidence))
}

fn load_file_chunked(
    path: &Path,
    file_len: u64,
    options: LoadFileOptions<'_>,
    started: std::time::Instant,
) -> anyhow::Result<Buffer> {
    let cancel = options.cancel;
    let progress_tx = options.progress_tx;
    let first_screen_tx = options.first_screen_tx;
    let event_tx = options.event_tx;
    let mut peak_tracker = options.peak_tracker;
    let mut last_report = 0u64;
    let mut first_screen_sent = false;
    let mut report_progress = |bytes_read: u64| {
        if bytes_read.saturating_sub(last_report) >= PROGRESS_STEP_BYTES || bytes_read >= file_len {
            emit_load_progress(progress_tx, event_tx, bytes_read, file_len);
            last_report = bytes_read;
        }
    };
    let mut file = std::fs::File::open(path)?;
    let mut probe = vec![0u8; ENCODING_PROBE_BYTES];
    let probe_len = file.read(&mut probe)?;
    probe.truncate(probe_len);
    if let Some(c) = cancel {
        if c.load(Ordering::Relaxed) {
            anyhow::bail!("load cancelled");
        }
    }
    if is_probably_binary(&probe) {
        report_progress(file_len);
        return Ok(build_hex_buffer(path, None, file_len));
    }
    let detection = detect_with_confidence(encoding_probe_sample(&probe));
    let enc = detection.encoding;
    let mut decoder = StreamDecoder::new(enc);
    let mut buffer = Buffer::from_text("");
    buffer.meta_mut().path = Some(path.to_path_buf());
    buffer.begin_bulk_update();
    let reserve_hint = rope_load_reserve_hint(file_len);
    tracing::debug!(
        target: "perf",
        bytes = file_len,
        reserve_hint,
        "chunked load reserve hint"
    );
    let mut append_batch = String::new();
    append_batch.reserve(reserve_hint.min(LOAD_CHUNK_BYTES * 4));
    let flush_batch = |buffer: &mut Buffer, batch: &mut String| {
        if !batch.is_empty() {
            buffer.append_str(batch);
            batch.clear();
        }
    };
    let maybe_send_first_screen = |buffer: &Buffer,
                                       bytes_read: u64,
                                       first_screen_sent: &mut bool| {
        if !*first_screen_sent && bytes_read >= FIRST_SCREEN_BYTES as u64 {
            emit_first_screen(first_screen_tx, event_tx, buffer);
            *first_screen_sent = true;
        }
    };
    let mut bytes_read = probe_len as u64;
    let eof_after_probe = bytes_read >= file_len;
    let head = decoder.feed(&probe, eof_after_probe)?;
    append_batch.push_str(&head);
    flush_batch(&mut buffer, &mut append_batch);
    sample_load_peak(&mut peak_tracker);
    report_progress(bytes_read);
    maybe_send_first_screen(&buffer, bytes_read, &mut first_screen_sent);
    if !eof_after_probe {
        let mut chunk = vec![0u8; LOAD_CHUNK_BYTES];
        loop {
            if let Some(c) = cancel {
                if c.load(Ordering::Relaxed) {
                    anyhow::bail!("load cancelled");
                }
            }
            let n = file.read(&mut chunk)?;
            if n == 0 {
                break;
            }
            bytes_read += n as u64;
            let eof = bytes_read >= file_len;
            // Feed never fails on content errors �?bad bytes become U+FFFD
            // and flip the buffer read-only after load (plan Kate §5.7).
            let part = decoder.feed(&chunk[..n], eof).unwrap_or_default();
            append_batch.push_str(&part);
            if append_batch.len() >= LOAD_CHUNK_BYTES {
                flush_batch(&mut buffer, &mut append_batch);
                maybe_send_first_screen(&buffer, bytes_read, &mut first_screen_sent);
                sample_load_peak(&mut peak_tracker);
            }
            report_progress(bytes_read);
        }
    }
    if let Some(tail) = decoder.feed(&[], true).ok().filter(|s| !s.is_empty()) {
        append_batch.push_str(&tail);
    }
    flush_batch(&mut buffer, &mut append_batch);
    sample_load_peak(&mut peak_tracker);
    buffer.end_bulk_update();
    let buffer = apply_long_line_policy(
        build_buffer_from_loaded(path, buffer, enc, detection.confidence)
            .mark_readonly_if(decoder.had_errors()),
    );
    log_file_load_ok(path, &buffer, started);
    Ok(buffer)
}

/// N++ `fileSize + min(1MB, size/6)` �?logged for allocator diagnostics; ropey has no reserve API.
fn rope_load_reserve_hint(file_len: u64) -> usize {
    let base = file_len as usize;
    let extra = (base / 6).min(1024 * 1024);
    base.saturating_add(extra)
}

fn metadata_with_timeout(path: &Path) -> anyhow::Result<std::fs::Metadata> {
    let path = path.to_path_buf();
    let (tx, rx) = std::sync::mpsc::channel();
    let path_for_err = path.clone();
    std::thread::spawn(move || {
        let _ = tx.send(std::fs::metadata(&path));
    });
    match rx.recv_timeout(std::time::Duration::from_secs(5)) {
        Ok(Ok(meta)) => Ok(meta),
        Ok(Err(e)) => Err(e.into()),
        Err(_) => anyhow::bail!(
            "metadata timeout (network drive?) for {}",
            path_for_err.display()
        ),
    }
}

fn detect_eol_from_chunks(buffer: &Buffer) -> Eol {
    let mut eol = Eol::Lf;
    let mut done = false;
    buffer.for_each_chunk(|chunk| {
        if done {
            return;
        }
        if chunk.contains("\r\n") {
            eol = Eol::CrLf;
            done = true;
        } else if chunk.contains('\n') {
            eol = Eol::Lf;
            done = true;
        }
    });
    eol
}

fn file_scale_for_buffer(line_count: usize, byte_len: usize) -> crate::editor::FileScale {
    photonix_settings::with_user_settings(|s| {
        crate::editor::FileScale::from_buffer_with_thresholds(
            line_count,
            byte_len,
            s.editor.large_file_line_threshold,
            s.editor.large_file_mb_threshold as usize * 1024 * 1024,
            s.editor.huge_file_line_threshold,
        )
    })
}

fn custom_language_for_scale(path: &Path, line_count: usize, byte_len: usize) -> Option<String> {
    if file_scale_for_buffer(line_count, byte_len) == crate::editor::FileScale::Huge {
        return None;
    }
    custom_lang_for_path(path).map(|d| d.name)
}

fn language_for_scale(path: &Path, line_count: usize, byte_len: usize) -> photonix_core::LanguageHint {
    let mut language = language_for_path(path);
    if file_scale_for_buffer(line_count, byte_len) == crate::editor::FileScale::Huge {
        language = photonix_core::LanguageHint::Plain;
    }
    language
}

fn build_buffer_from_loaded(
    path: &Path,
    buffer: Buffer,
    enc: Encoding,
    confidence: EncodingConfidence,
) -> Buffer {
    let eol = detect_eol_from_chunks(&buffer);
    let language = language_for_scale(path, buffer.line_count(), buffer.byte_len());
    let custom_language =
        custom_language_for_scale(path, buffer.line_count(), buffer.byte_len());
    let readonly = std::fs::metadata(path)
        .map(|m| m.permissions().readonly())
        .unwrap_or(false);
    let meta = BufferMeta {
        path: Some(path.to_path_buf()),
        encoding: format_encoding_label(enc, confidence),
        eol,
        language,
        readonly,
        decode_degraded: false,
        custom_language,
    };
    buffer.with_meta(meta)
}

pub fn load_file_with_encoding(path: &Path, enc: Encoding) -> anyhow::Result<Buffer> {
    let meta = metadata_with_timeout(path)?;
    if meta.len() > ENCODING_PROBE_BYTES as u64 {
        return load_file_chunked_with_encoding(path, meta.len(), enc, LoadFileOptions {
            cancel: None,
            progress_tx: None,
            first_screen_tx: None,
            event_tx: None,
            allow_huge: false,
            peak_tracker: None,
        });
    }
    let bytes = std::fs::read(path)?;
    if !matches!(enc, Encoding::Utf16Le | Encoding::Utf16Be) && is_probably_binary(&bytes) {
        return Ok(build_hex_buffer(path, Some(&bytes), bytes.len() as u64));
    }
    let (text, enc) = decode_with_encoding(&bytes, enc)?;
    Ok(build_buffer(path, text, enc, EncodingConfidence::Certain))
}

fn load_file_chunked_with_encoding(
    path: &Path,
    file_len: u64,
    enc: Encoding,
    options: LoadFileOptions<'_>,
) -> anyhow::Result<Buffer> {
    let cancel = options.cancel;
    let progress_tx = options.progress_tx;
    let first_screen_tx = options.first_screen_tx;
    let event_tx = options.event_tx;
    let mut peak_tracker = options.peak_tracker;
    let mut last_report = 0u64;
    let mut first_screen_sent = false;
    let mut report_progress = |bytes_read: u64| {
        if bytes_read.saturating_sub(last_report) >= PROGRESS_STEP_BYTES || bytes_read >= file_len {
            emit_load_progress(progress_tx, event_tx, bytes_read, file_len);
            last_report = bytes_read;
        }
    };
    let mut file = std::fs::File::open(path)?;
    let mut probe = vec![0u8; ENCODING_PROBE_BYTES];
    let probe_len = file.read(&mut probe)?;
    probe.truncate(probe_len);
    if let Some(c) = cancel {
        if c.load(Ordering::Relaxed) {
            anyhow::bail!("load cancelled");
        }
    }
    if !matches!(enc, Encoding::Utf16Le | Encoding::Utf16Be) && is_probably_binary(&probe) {
        report_progress(file_len);
        return Ok(build_hex_buffer(path, None, file_len));
    }
    let mut decoder = StreamDecoder::new(enc);
    let mut buffer = Buffer::from_text("");
    buffer.meta_mut().path = Some(path.to_path_buf());
    buffer.begin_bulk_update();
    let mut append_batch = String::new();
    let flush = |b: &mut Buffer, batch: &mut String| {
        if !batch.is_empty() {
            b.append_str(batch);
            batch.clear();
        }
    };
    let maybe_send_first_screen = |buffer: &Buffer,
                                   bytes_read: u64,
                                   first_screen_sent: &mut bool| {
        if !*first_screen_sent && bytes_read >= FIRST_SCREEN_BYTES as u64 {
            emit_first_screen(first_screen_tx, event_tx, buffer);
            *first_screen_sent = true;
        }
    };
    let mut bytes_read = probe_len as u64;
    let eof_after_probe = bytes_read >= file_len;
    let head = decoder.feed(&probe, eof_after_probe)?;
    append_batch.push_str(&head);
    flush(&mut buffer, &mut append_batch);
    report_progress(bytes_read);
    maybe_send_first_screen(&buffer, bytes_read, &mut first_screen_sent);
    if !eof_after_probe {
        let mut chunk = vec![0u8; LOAD_CHUNK_BYTES];
        loop {
            if let Some(c) = cancel {
                if c.load(Ordering::Relaxed) {
                    anyhow::bail!("load cancelled");
                }
            }
            let n = file.read(&mut chunk)?;
            if n == 0 {
                break;
            }
            bytes_read += n as u64;
            let eof = bytes_read >= file_len;
            // Lossy feed + read-only flip (plan Kate §5.7).
            let part = decoder.feed(&chunk[..n], eof).unwrap_or_default();
            append_batch.push_str(&part);
            if append_batch.len() >= LOAD_CHUNK_BYTES {
                flush(&mut buffer, &mut append_batch);
                maybe_send_first_screen(&buffer, bytes_read, &mut first_screen_sent);
                sample_load_peak(&mut peak_tracker);
            }
            report_progress(bytes_read);
        }
    }
    if let Some(tail) = decoder.feed(&[], true).ok().filter(|s| !s.is_empty()) {
        append_batch.push_str(&tail);
    }
    flush(&mut buffer, &mut append_batch);
    sample_load_peak(&mut peak_tracker);
    buffer.end_bulk_update();
    let buffer = apply_long_line_policy(
        build_buffer_from_loaded(path, buffer, enc, EncodingConfidence::Certain)
            .mark_readonly_if(decoder.had_errors()),
    );
    Ok(buffer)
}

/// Pathological long-line policy (plan Kate §5.1): when protection is on and
/// the document contains an over-cap line, open read-only so saving cannot
/// rewrite minified content wholesale. Runs once per load on a worker thread.
fn apply_long_line_policy(mut b: Buffer) -> Buffer {
    let (cap, protect) = photonix_settings::with_user_settings(|s| {
        (s.editor.max_line_length, s.editor.protect_over_long_lines)
    });
    if cap == 0 || !protect {
        return b;
    }
    for line in 0..b.line_count() {
        if b.line_len_chars(line) > cap {
            b.meta_mut().readonly = true;
            photonix_logging::px_warn!(
                target: "fs",
                op = "file.load",
                phase = "degrade",
                line,
                cap,
                reason = "over_long_line",
                "document opened read-only"
            );
            break;
        }
    }
    b
}

fn build_hex_buffer(path: &Path, bytes: Option<&[u8]>, source_len: u64) -> Buffer {
    const IN_MEMORY_HEX_RAW_CAP: u64 = 64 * 1024;
    let window_lines = photonix_core::HEX_VIEWPORT_WINDOW_LINES;
    let window_bytes = window_lines * 16;
    let mut meta = BufferMeta {
        path: Some(path.to_path_buf()),
        encoding: "HEX".into(),
        eol: Eol::Lf,
        language: photonix_core::LanguageHint::Plain,
        readonly: true,
        decode_degraded: false,
        custom_language: None,
    };
    if source_len > HEX_VIEW_MAX_BYTES as u64 {
        meta.encoding = format!("HEX (streaming {source_len}B)");
    } else if let Some(b) = bytes {
        meta.encoding = format!("HEX ({}B/{source_len}B)", b.len());
    } else {
        meta.encoding = format!("HEX (streaming {source_len}B)");
    }

    let initial = match bytes {
        Some(raw) => raw[..raw.len().min(window_bytes)].to_vec(),
        None => photonix_core::read_hex_bytes_from_path(path, 0, window_bytes).unwrap_or_default(),
    };
    let text = format_hex_dump_window(&initial, 0, window_lines);
    let mut buf = Buffer::from_text(&text).with_meta(meta);

    if let Some(raw) = bytes {
        if source_len <= IN_MEMORY_HEX_RAW_CAP && raw.len() as u64 == source_len {
            buf.set_hex_raw(raw.into());
        } else {
            buf.set_hex_streaming_source(source_len);
        }
    } else {
        buf.set_hex_streaming_source(source_len);
    }
    buf
}

fn build_buffer(
    path: &Path,
    text: String,
    enc: Encoding,
    confidence: EncodingConfidence,
) -> Buffer {
    let eol = if text.contains("\r\n") {
        Eol::CrLf
    } else {
        Eol::Lf
    };
    let line_count = text.lines().count().max(1);
    let byte_len = text.len();
    let language = language_for_scale(path, line_count, byte_len);
    let custom_language = custom_language_for_scale(path, line_count, byte_len);
    let readonly = std::fs::metadata(path)
        .map(|m| m.permissions().readonly())
        .unwrap_or(false);
    let meta = BufferMeta {
        path: Some(path.to_path_buf()),
        encoding: format_encoding_label(enc, confidence),
        eol,
        language,
        readonly,
        decode_degraded: false,
        custom_language,
    };
    Buffer::from_text(&text).with_meta(meta)
}

pub fn reload_with_encoding(path: &Path, enc: Encoding) -> anyhow::Result<Buffer> {
    load_file_with_encoding(path, enc)
}

pub fn save_file(buffer: &Buffer) -> anyhow::Result<()> {
    let path = buffer
        .meta()
        .path
        .clone()
        .ok_or_else(|| anyhow::anyhow!("no path"))?;
    save_file_as(buffer, &path)
}

pub fn save_file_as(buffer: &Buffer, path: &Path) -> anyhow::Result<()> {
    if buffer.meta().encoding == "HEX" {
        anyhow::bail!("cannot save hex view buffer");
    }
    if let Some(ext) = path.extension().and_then(|s| s.to_str()) {
        let lower = ext.to_ascii_lowercase();
        if lower == "pdf"
            || matches!(
                lower.as_str(),
                "png" | "jpg" | "jpeg" | "jpe" | "gif" | "webp" | "bmp" | "dib" | "ico"
                    | "tiff" | "tif" | "svg" | "svgz" | "psd" | "jxl" | "cr2" | "cr3"
                    | "nef" | "nrw" | "arw" | "dng" | "raf" | "raw" | "rw2" | "pef"
                    | "orf" | "hdr" | "exr" | "tga" | "qoi" | "pnm" | "ppm" | "pgm" | "pbm"
            )
        {
            anyhow::bail!("cannot save text buffer to binary document format: .{}", ext);
        }
    }
    let enc = encoding_from_meta_label(&buffer.meta().encoding);
    save_encoded_chunks(buffer, path, enc)
}

pub fn save_file_async(buffer: Buffer, path: PathBuf) -> impl std::future::Future<Output = anyhow::Result<()>> {
    async move {
        crate::async_util::run_blocking(move || save_file_as(&buffer, &path)).await
    }
}

fn save_encoded_chunks(buffer: &Buffer, path: &Path, enc: Encoding) -> anyhow::Result<()> {
    let tmp = path.with_extension("photonix.tmp");
    let mut file = std::fs::File::create(&tmp)?;
    let mut write_err: Option<std::io::Error> = None;
    let mut first_chunk = true;
    buffer.for_each_chunk(|chunk| {
        if write_err.is_some() {
            return;
        }
        let bytes = if first_chunk {
            first_chunk = false;
            photonix_core::encode(chunk, enc)
        } else {
            photonix_core::encode_without_bom(chunk, enc)
        };
        if let Err(e) = file.write_all(&bytes) {
            write_err = Some(e);
        }
    });
    if let Some(e) = write_err {
        return Err(e.into());
    }
    file.sync_all()?;
    std::fs::rename(tmp, path)?;
    photonix_logging::px_info!(
        target: "fs",
        op = "file.save",
        phase = "ok",
        path = %path.display(),
        bytes = buffer.byte_len(),
        encoding = ?enc,
        "file saved"
    );
    Ok(())
}

/// Map a settings `default_encoding` value to the canonical buffer meta label.
pub fn encoding_meta_label_from_setting(setting_value: &str) -> String {
    encoding_from_label(setting_value)
        .map(encoding_label)
        .map(str::to_string)
        .unwrap_or_else(|| {
            if setting_value.eq_ignore_ascii_case("utf-8") {
                "UTF-8".into()
            } else {
                setting_value.to_uppercase()
            }
        })
}

pub fn new_empty_buffer() -> Buffer {
    let mut buffer = Buffer::from_text("");
    photonix_settings::with_user_settings(|s| {
        buffer.meta_mut().encoding =
            encoding_meta_label_from_setting(&s.editor.default_encoding);
        buffer.meta_mut().eol = match s.editor.default_eol.to_ascii_lowercase().as_str() {
            "crlf" => photonix_core::Eol::CrLf,
            _ => photonix_core::Eol::Lf,
        };
    });
    buffer
}

/// Streaming 64-bit FNV-1a content fingerprint (plan Kate §5.5).
/// Touch / mtime-only changes yield an identical fingerprint and are
/// silently ignored instead of prompting a reload. Runs on blocking threads.
pub fn file_fingerprint(path: &Path) -> Option<u64> {
    use std::io::Read;
    let mut f = std::fs::File::open(path).ok()?;
    let mut buf = vec![0u8; 256 * 1024];
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    loop {
        let n = f.read(&mut buf).ok()?;
        if n == 0 {
            break;
        }
        for chunk in buf[..n].chunks_exact(8) {
            let mut word = u64::from_le_bytes(chunk.try_into().expect("8 bytes"));
            word = word.wrapping_mul(0x100_0000_01b3);
            hash = (hash ^ word).wrapping_mul(0x100_0000_01b3);
        }
        for &b in &buf[n - n % 8..n] {
            hash ^= b as u64;
            hash = hash.wrapping_mul(0x100_0000_01b3);
        }
    }
    Some(hash)
}

fn encoding_from_meta_label(label: &str) -> Encoding {
    let base = label.split('(').next().unwrap_or(label).trim();
    encoding_from_label(base).unwrap_or(Encoding::Utf8)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use std::sync::atomic::AtomicBool;
    use tempfile::NamedTempFile;

    #[test]
    fn new_empty_buffer_applies_default_encoding_and_eol() {
        photonix_settings::update_user_settings(|s| {
            s.editor.default_encoding = "gbk".into();
            s.editor.default_eol = "crlf".into();
        });
        let buf = new_empty_buffer();
        assert_eq!(buf.meta().encoding, "GBK");
        assert_eq!(buf.meta().eol, photonix_core::Eol::CrLf);
    }

    #[test]
    fn new_empty_buffer_utf16le_meta_label_is_canonical() {
        photonix_settings::update_user_settings(|s| {
            s.editor.default_encoding = "utf-16le".into();
        });
        let buf = new_empty_buffer();
        assert_eq!(buf.meta().encoding, "UTF-16 LE");
        assert!(encoding_from_meta_label(&buf.meta().encoding) == Encoding::Utf16Le);
    }

    #[test]
    fn chunked_load_sends_first_screen_after_probe() {
        let text = "x".repeat(FIRST_SCREEN_BYTES + 1024);
        let mut file = NamedTempFile::new().unwrap();
        file.write_all(text.as_bytes()).unwrap();
        file.flush().unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        let buf = load_file_with_options(
            file.path(),
            LoadFileOptions {
                cancel: None,
                progress_tx: None,
                first_screen_tx: Some(&tx),
                event_tx: None,
                allow_huge: false,
                peak_tracker: None,
            },
        )
        .unwrap();
        let preview = rx.recv().expect("first screen preview");
        assert!(preview.byte_len() > 0, "preview buffer must contain decoded text");
        assert!(
            preview.byte_len() < buf.byte_len(),
            "first-screen snapshot must be independent of the loading rope"
        );
    }

    #[test]
    fn chunked_load_preserves_utf8_across_boundary() {
        let text = "x".repeat(300_000) + "🌍" + &"y".repeat(300_000);
        let mut file = NamedTempFile::new().unwrap();
        file.write_all(text.as_bytes()).unwrap();
        file.flush().unwrap();
        let buf = load_file(file.path()).unwrap();
        let loaded = buf.materialize_text();
        assert_eq!(loaded, text);
    }

    #[test]
    fn chunked_load_handles_utf8_split_at_probe_boundary() {
        // Force chunked path (>64KB) with a 4-byte UTF-8 char straddling the probe edge.
        let prefix = "a".repeat(ENCODING_PROBE_BYTES - 1);
        let suffix = "🌍".to_string() + &"b".repeat(10_000);
        let text = format!("{prefix}{suffix}");
        let mut file = NamedTempFile::new().unwrap();
        file.write_all(text.as_bytes()).unwrap();
        file.flush().unwrap();
        assert!(file.as_file().metadata().unwrap().len() > ENCODING_PROBE_BYTES as u64);
        let buf = load_file(file.path()).unwrap();
        let loaded = buf.materialize_text();
        assert_eq!(loaded, text);
    }

    #[test]
    fn load_reports_progress_and_honours_cancel() {
        let mut file = NamedTempFile::new().unwrap();
        file.write_all(&vec![b'a'; ENCODING_PROBE_BYTES + 1024])
            .unwrap();
        file.flush().unwrap();
        let cancel = AtomicBool::new(true);
        let err = load_file_with_options(
            file.path(),
            LoadFileOptions {
                cancel: Some(&cancel),
                progress_tx: None,
                first_screen_tx: None,
                event_tx: None,
                allow_huge: false,
                peak_tracker: None,
            },
        )
        .unwrap_err();
        assert!(err.to_string().contains("cancelled"));
    }

    #[test]
    fn merge_load_preview_transactions_replays_edits() {
        let baseline = Buffer::from_text("line0\nline1\nline2\n");
        let len = baseline.len();
        let tx = photonix_core::Transaction {
            kind: photonix_core::TransactionKind::User,
            label: Some("preview".into()),
            edits: vec![photonix_core::Edit {
                range: (len..len),
                new_text: photonix_core::EditText::from_text("edited\n"),
            }],
        };
        let full = Buffer::from_text("line0\nline1\nline2\nline3\nline4\n");
        let merged = merge_load_preview_transactions(full, &[tx]);
        let text = merged.materialize_text();
        assert!(
            text.starts_with("line0\nline1\nline2\nedited\n"),
            "merged text: {text:?}"
        );
        assert!(text.contains("line3\n") && text.contains("line4\n"));
    }

    #[test]
    fn merge_load_preview_replays_first_screen_edits() {
        let baseline = Buffer::from_text("line0\nline1\nline2\n");
        let mut edited = Buffer::from_text("line0\nline1\nline2\n");
        edited
            .selections_mut()
            .set_primary(photonix_core::Selection::cursor(baseline.len()));
        edited.insert("edited\n").unwrap();
        let full = Buffer::from_text("line0\nline1\nline2\nline3\nline4\n");
        let merged = merge_load_preview_edits(full, &baseline, &edited);
        let text = merged.materialize_text();
        assert!(
            text.starts_with("line0\nline1\nline2\nedited\n"),
            "merged text: {text:?}"
        );
        assert!(text.contains("line3\n") && text.contains("line4\n"));
    }

    /// Edits captured on the loading tab must merge even when the active editor shows another doc.
    #[test]
    fn load_preview_merge_uses_stored_doc_not_active_editor() {
        let baseline = Buffer::from_text("alpha\nbeta\n");
        let mut edited = Buffer::from_text("alpha\nbeta\n");
        let offset = edited.line_col_to_offset(0, 0);
        edited.selections_mut().set_primary(photonix_core::Selection::cursor(offset));
        edited.insert("X").unwrap();
        // Simulates another tab's buffer �?must not be used for merge.
        let _active_editor = Buffer::from_text("other-tab-content\n");
        let full = Buffer::from_text("alpha\nbeta\ngamma\n");
        let merged = merge_load_preview_edits(full, &baseline, &edited);
        let text = merged.materialize_text();
        assert!(
            text.starts_with("Xalpha\nbeta\n"),
            "per-doc preview must replay stored edits: {text:?}"
        );
        assert!(text.contains("gamma\n"));
    }

    #[test]
    fn hex_view_uses_plain_language_no_custom() {
        use photonix_core::LanguageHint;
        let mut file = NamedTempFile::with_suffix(".rs").unwrap();
        file.write_all(&[0u8, 1, 2, 3, 4, 5]).unwrap();
        file.flush().unwrap();
        let buf = load_file(file.path()).expect("load binary as hex");
        assert_eq!(buf.meta().language, LanguageHint::Plain);
        assert!(buf.meta().custom_language.is_none());
    }

    #[test]
    fn refuse_huge_file_policy_32bit_only() {
        assert!(!should_refuse_huge_file(
            WARN_FILE_BYTE_THRESHOLD,
            64
        ));
        assert!(should_refuse_huge_file(
            WARN_FILE_BYTE_THRESHOLD,
            32
        ));
        assert!(!should_refuse_huge_file(
            WARN_FILE_BYTE_THRESHOLD - 1,
            32
        ));
    }

    #[test]
    fn huge_file_requires_allow_huge_on_x64() {
        #[cfg(not(target_pointer_width = "32"))]
        {
            let file = NamedTempFile::new().unwrap();
            // Sparse file not available everywhere �?skip if we cannot simulate.
            let _ = file.as_file().set_len(WARN_FILE_BYTE_THRESHOLD);
            if file.as_file().metadata().unwrap().len() < WARN_FILE_BYTE_THRESHOLD {
                return;
            }
            let err = load_file_with_options(file.path(), LoadFileOptions::new()).unwrap_err();
            assert!(
                err.to_string().contains("allow_huge"),
                "expected allow_huge error, got {err}"
            );
            let ok = load_file_with_options(
                file.path(),
                LoadFileOptions {
                    allow_huge: true,
                    ..LoadFileOptions::new()
                },
            );
            // May fail for other reasons on sparse files; allow_huge gate must pass first check.
            if let Err(e) = &ok {
                assert!(
                    !e.to_string().contains("allow_huge"),
                    "allow_huge=true should pass gate: {e}"
                );
            }
        }
    }

    #[test]
    fn load_real_kuaishou_order_file_if_present() {
        let path = std::path::Path::new(
            r"C:\Users\Administrator\Desktop\快手订单信息\订单信息01.txt",
        );
        if !path.exists() {
            return;
        }
        let started = std::time::Instant::now();
        let buf = load_file(path).expect("load 订单信息01.txt");
        let load_ms = started.elapsed().as_millis();
        assert!(buf.line_count() > 100_000, "lines={}", buf.line_count());
        // Simulate GPUI selected_text_range hot path after open.
        let started = std::time::Instant::now();
        for _ in 0..100 {
            let sel = buf.primary_selection().range();
            let _ = buf.utf16_offset_for_char(sel.start);
            let _ = buf.utf16_offset_for_char(sel.end);
        }
        let utf16_ms = started.elapsed().as_millis();
        eprintln!(
            "kuaishou load_ms={load_ms} lines={} utf16_100x_ms={utf16_ms} enc={}",
            buf.line_count(),
            buf.meta().encoding
        );
        // Strict SLA ceiling only under the dedicated gate: in a full
        // `cargo test` run this IO-bound smoke competes with the 100MB/500MB
        // proxy tests for disk bandwidth on the same machine, which pushed a
        // healthy ~5s load to 22-105s and made the suite flaky (plan 三期 U5
        // finding, 2026-08-26). Functional sanity (line count + hot path)
        // still runs every time.
        if std::env::var("PHOTONIX_KUAISHOU_SLA").is_ok() {
            assert!(load_ms < 15_000, "load too slow: {load_ms}ms");
        } else {
            assert!(load_ms < 120_000, "load pathically slow: {load_ms}ms");
        }
        assert!(utf16_ms < 200, "utf16 hot path too slow: {utf16_ms}ms");
    }

    #[test]
    fn test_load_and_save_utf16_le_file() {
        use std::io::Write;
        let mut tmp = NamedTempFile::new().unwrap();
        let sample_text = "《War in the East 2》\r\nHello World! 这是一个测试文本。\r\n";
        let encoded = photonix_core::encode(sample_text, Encoding::Utf16Le);
        tmp.write_all(&encoded).unwrap();
        tmp.flush().unwrap();

        let buf = load_file(tmp.path()).expect("load utf16le file");
        assert_ne!(buf.meta().encoding, "HEX", "File should not be opened in HEX mode");
        assert_eq!(buf.meta().encoding, "UTF-16 LE");
        assert_eq!(buf.materialize_text(), sample_text);

        // Test saving back
        save_file(&buf).expect("save utf16le buffer");
        let reloaded = std::fs::read(tmp.path()).unwrap();
        assert!(reloaded.starts_with(&[0xFF, 0xFE]));
        // Make sure BOM appears only once
        let bom_count = reloaded.windows(2).filter(|w| *w == [0xFF, 0xFE]).count();
        assert_eq!(bom_count, 1, "BOM should appear exactly once");

        // Also test real D:/commit_log.txt if it exists
        let commit_log_path = std::path::Path::new("D:/commit_log.txt");
        if commit_log_path.exists() {
            let log_buf = load_file(commit_log_path).expect("load D:/commit_log.txt");
            assert_ne!(log_buf.meta().encoding, "HEX", "commit_log.txt must not open as HEX");
            assert_eq!(log_buf.meta().encoding, "UTF-16 LE");
            assert!(log_buf.materialize_text().contains("War in the East 2"));
        }
    }

    #[test]
    fn test_save_file_as_rejects_binary_extensions() {
        let buf = Buffer::from_text("some random content");
        let pdf_path = std::env::temp_dir().join("unsafe_save.pdf");
        let png_path = std::env::temp_dir().join("unsafe_save.png");
        assert!(save_file_as(&buf, &pdf_path).is_err());
        assert!(save_file_as(&buf, &png_path).is_err());
    }
}
