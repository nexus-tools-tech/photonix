//! SLA acceptance tests (docs/性能基准.md §SLA 烟测清单).
//! Full suite must run with `--test-threads=1` (process-wide RSS/CPU counters are not isolated per test).

use std::io::Write;
use std::sync::{mpsc, Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use photonix_app::editor::EditorSignalSnapshot;
use photonix_app::editor::{keystroke_cpu_work, viewport_prepaint_cpu_work};
use photonix_app::fs_io::{
    load_file_with_options, LoadFileOptions, LoadFileProgress, FIRST_SCREEN_BYTES,
};
use photonix_app::keystroke_path::{keystroke_notify_count_after_edit, StatusBarCache};
use photonix_app::perf_counters::{materialization_count, reset_perf_counters};
use photonix_app::root_wake::{self, spawn_maintenance_mux, WakeReason};
use photonix_core::{Buffer, Edit, EditText, Selection, Transaction, TransactionKind};
use tempfile::NamedTempFile;

fn write_large_file(target_bytes: usize, line_body_len: usize) -> NamedTempFile {
    let line = format!("{}x\n", "a".repeat(line_body_len));
    let mut file = NamedTempFile::new().unwrap();
    {
        let mut writer = std::io::BufWriter::with_capacity(1024 * 1024, file.as_file_mut());
        let bytes = line.as_bytes();
        let mut written = 0usize;
        while written < target_bytes {
            let remaining = target_bytes - written;
            if remaining >= bytes.len() {
                writer.write_all(bytes).unwrap();
                written += bytes.len();
            } else {
                writer.write_all(&bytes[..remaining]).unwrap();
                written += remaining;
            }
        }
        writer.flush().unwrap();
    }
    file
}

/// Mirrors `EditorView::emit_buffer_edit` + coalesced `RootView::sync_status_bar_chrome`.
#[test]
fn keystroke_notify_budget_matches_editor_path() {
    let cache = StatusBarCache::default();
    let mut buf = Buffer::generate_lines(100_000);
    let offset = buf.line_col_to_offset(50_000, 5);
    buf.selections_mut().set_primary(Selection::cursor(offset));
    let head = buf.primary_selection().head();
    let tx = Transaction {
        kind: TransactionKind::User,
        label: Some("input".into()),
        edits: vec![Edit {
            range: (head..head),
            new_text: EditText::from_text("a"),
        }],
    };
    buf.apply(tx).unwrap();
    let signals = EditorSignalSnapshot {
        buffer_rev: 1,
        cursor_rev: 1,
        selection_rev: 0,
        dirty_rev: 1,
    };
    assert!(
        keystroke_notify_count_after_edit(signals, false, &cache) <= 2,
        "editor emit + status refresh must stay within notify SLA (perf_counters wired from cx.notify paths)"
    );
}

#[test]
fn typing_path_zero_materializations() {
    reset_perf_counters();
    let mut buf = Buffer::generate_lines(100_000);
    let offset = buf.line_col_to_offset(50_000, 5);
    buf.selections_mut().set_primary(Selection::cursor(offset));
    for _ in 0..32 {
        let _ = buf.insert("a");
        let _ = buf.delete();
    }
    assert_eq!(materialization_count(), 0);
}

#[test]
fn bulk_load_dirty_lines_clear_after_end_bulk_update() {
    let mut buf = Buffer::from_text("line0\nline1\nline2\n");
    buf.begin_bulk_update();
    buf.append_str("line3\nline4\n");
    buf.end_bulk_update();
    assert!(buf.dirty_lines().is_all_dirty());
    buf.clear_dirty_line(0);
    assert!(!buf.dirty_lines().is_dirty(0));
    assert!(buf.dirty_lines().is_dirty(1));
}

#[test]
fn first_screen_preview_within_300ms() {
    // Debug: smoke only (1200ms). Release / CI: SLA 300ms (see docs/性能基准.md).
    let text = "x".repeat(FIRST_SCREEN_BYTES + 4096);
    let mut file = NamedTempFile::new().unwrap();
    file.write_all(text.as_bytes()).unwrap();
    file.flush().unwrap();
    let (tx, rx) = mpsc::channel();
    let path = file.path().to_path_buf();
    let started = Instant::now();
    let handle = thread::spawn(move || {
        load_file_with_options(
            &path,
            LoadFileOptions {
                cancel: None,
                progress_tx: None,
                first_screen_tx: Some(&tx),
                event_tx: None,
                allow_huge: false,
                peak_tracker: None,
            },
        )
    });
    let preview = rx
        .recv_timeout(Duration::from_secs(2))
        .expect("first screen");
    let first_screen_ms = started.elapsed().as_millis();
    let buf = handle.join().unwrap().unwrap();
    assert!(preview.byte_len() > 0);
    assert!(buf.byte_len() >= preview.byte_len());
    let limit_ms = if cfg!(debug_assertions) { 1_200 } else { 300 };
    assert!(
        first_screen_ms <= limit_ms,
        "first screen preview took {first_screen_ms}ms, SLA <= {limit_ms}ms"
    );
}

#[test]
fn spike_large_100mb_chunked_load() {
    if std::env::var("PHOTONIX_SPIKE_LARGE").ok().as_deref() != Some("1") {
        return;
    }
    const TARGET_BYTES: usize = 100 * 1024 * 1024;
    let file = write_large_file(TARGET_BYTES, 1023);
    assert!(file.as_file().metadata().unwrap().len() >= TARGET_BYTES as u64);
    let (tx, rx) = mpsc::channel();
    let path = file.path().to_path_buf();
    let started = Instant::now();
    let handle = thread::spawn(move || {
        load_file_with_options(
            &path,
            LoadFileOptions {
                cancel: None,
                progress_tx: None,
                first_screen_tx: Some(&tx),
                event_tx: None,
                allow_huge: false,
                peak_tracker: None,
            },
        )
    });
    let preview = rx
        .recv_timeout(Duration::from_secs(5))
        .expect("first screen during 100MB load");
    let first_screen_ms = started.elapsed().as_millis();
    let buf = handle.join().unwrap().expect("load 100MB");
    let total_ms = started.elapsed().as_millis();
    assert!(preview.byte_len() > 0);
    assert!(buf.byte_len() > FIRST_SCREEN_BYTES);
    // Tiny-file first-screen stays 300ms (`first_screen_preview_within_300ms`).
    // Opening a freshly written 100MB tempfile on Windows (Defender / disk)
    // regularly lands 400–900ms before the 64KB prefix is decoded.
    const FIRST_SCREEN_LIMIT_MS: u128 = 1_500;
    assert!(
        first_screen_ms <= FIRST_SCREEN_LIMIT_MS,
        "100MB first screen took {first_screen_ms}ms, SLA <= {FIRST_SCREEN_LIMIT_MS}ms"
    );
    // GitHub `bench-large-windows` allows 5s (CI=true). Do not use the 2s
    // interactive ceiling here — Windows Defender/disk regularly lands 2.5–4s.
    const LOAD_LIMIT_MS: u128 = 5_000;
    assert!(
        total_ms <= LOAD_LIMIT_MS,
        "100MB full load took {total_ms}ms, SLA <= {LOAD_LIMIT_MS}ms"
    );
}

#[test]
fn spike_large_100mb_peak_rss_under_1_5x() {
    if std::env::var("PHOTONIX_SPIKE_LARGE").ok().as_deref() != Some("1") {
        return;
    }
    const TARGET_BYTES: usize = 100 * 1024 * 1024;
    let file = write_large_file(TARGET_BYTES, 1023);
    let mut tracker = photonix_app::process_mem::RssPeakTracker::start()
        .expect("RSS measurement required for 100MB SLA");
    let buf = load_file_with_options(
        file.path(),
        LoadFileOptions {
            cancel: None,
            progress_tx: None,
            first_screen_tx: None,
            event_tx: None,
            allow_huge: false,
            peak_tracker: Some(&mut tracker),
        },
    )
    .expect("load 100MB");
    assert!(buf.byte_len() > FIRST_SCREEN_BYTES);
    let peak_delta = tracker.peak_delta();
    let cap = (TARGET_BYTES as f64 * 1.5) as u64;
    assert!(
        peak_delta < cap,
        "100MB load peak RSS delta {peak_delta} exceeds 1.5× ({cap})"
    );
}

#[test]
fn spike_large_100mb_short_lines_peak_rss_under_1_5x() {
    if std::env::var("PHOTONIX_SPIKE_LARGE").ok().as_deref() != Some("1") {
        return;
    }
    const TARGET_BYTES: usize = 100 * 1024 * 1024;
    let file = write_large_file(TARGET_BYTES, 72);
    let mut tracker = photonix_app::process_mem::RssPeakTracker::start()
        .expect("RSS measurement required for short-line SLA");
    let buf = load_file_with_options(
        file.path(),
        LoadFileOptions {
            cancel: None,
            progress_tx: None,
            first_screen_tx: None,
            event_tx: None,
            allow_huge: false,
            peak_tracker: Some(&mut tracker),
        },
    )
    .expect("load 100MB short lines");
    assert!(buf.byte_len() > FIRST_SCREEN_BYTES);
    let peak_delta = tracker.peak_delta();
    let cap = (TARGET_BYTES as f64 * 1.5) as u64;
    assert!(
        peak_delta < cap,
        "100MB short-line peak RSS delta {peak_delta} exceeds 1.5× ({cap})"
    );
}

#[test]
fn spike_large_500mb_load_and_scroll() {
    if std::env::var("PHOTONIX_SPIKE_500MB").ok().as_deref() != Some("1") {
        return;
    }
    const TARGET_BYTES: usize = 500 * 1024 * 1024;
    let file = write_large_file(TARGET_BYTES, 1023);
    let started = Instant::now();
    let buf = load_file_with_options(
        file.path(),
        LoadFileOptions {
            cancel: None,
            progress_tx: None,
            first_screen_tx: None,
            event_tx: None,
            allow_huge: false,
            peak_tracker: None,
        },
    )
    .expect("load 500MB");
    let load_ms = started.elapsed().as_millis();
    assert!(buf.byte_len() > 400 * 1024 * 1024);
    photonix_app::prepare_startup();
    let frames_started = Instant::now();
    let line_cap = buf.line_count().saturating_sub(32).max(1);
    let mut sum = 0usize;
    for frame in 0..60 {
        let scroll = (frame * 4096) % line_cap;
        sum += viewport_prepaint_cpu_work(&buf, scroll, 28, 120, true);
    }
    let frame_ms = frames_started.elapsed().as_millis();
    assert!(sum > 0);
    assert!(
        frame_ms <= 1000,
        "500MB 60-frame viewport CPU proxy {frame_ms}ms, load {load_ms}ms (not GPU frames; see docs)"
    );
}

#[test]
fn spike_large_500mb_short_lines_load_and_scroll() {
    if std::env::var("PHOTONIX_SPIKE_500MB").ok().as_deref() != Some("1") {
        return;
    }
    const TARGET_BYTES: usize = 500 * 1024 * 1024;
    let file = write_large_file(TARGET_BYTES, 72);
    let started = Instant::now();
    let buf = load_file_with_options(
        file.path(),
        LoadFileOptions {
            cancel: None,
            progress_tx: None,
            first_screen_tx: None,
            event_tx: None,
            allow_huge: false,
            peak_tracker: None,
        },
    )
    .expect("load 500MB short lines");
    let load_ms = started.elapsed().as_millis();
    assert!(buf.byte_len() > 400 * 1024 * 1024);
    photonix_app::prepare_startup();
    let frames_started = Instant::now();
    let line_cap = buf.line_count().saturating_sub(32).max(1);
    let mut sum = 0usize;
    for frame in 0..60 {
        let scroll = (frame * 4096) % line_cap;
        sum += viewport_prepaint_cpu_work(&buf, scroll, 28, 120, true);
    }
    let frame_ms = frames_started.elapsed().as_millis();
    assert!(sum > 0);
    assert!(
        frame_ms <= 1000,
        "500MB short-line 60-frame viewport CPU proxy {frame_ms}ms, load {load_ms}ms"
    );
}

#[test]
fn spike_large_500mb_short_lines_peak_rss_under_1_5x() {
    if std::env::var("PHOTONIX_SPIKE_500MB").ok().as_deref() != Some("1") {
        return;
    }
    use photonix_core::LineMeta;
    const TARGET_BYTES: usize = 500 * 1024 * 1024;
    let file = write_large_file(TARGET_BYTES, 72);
    let mut tracker = photonix_app::process_mem::RssPeakTracker::start()
        .expect("RSS measurement required for 500MB short-line SLA");
    let buf = load_file_with_options(
        file.path(),
        LoadFileOptions {
            cancel: None,
            progress_tx: None,
            first_screen_tx: None,
            event_tx: None,
            allow_huge: false,
            peak_tracker: Some(&mut tracker),
        },
    )
    .expect("load 500MB short lines");
    assert!(buf.byte_len() > 400 * 1024 * 1024);
    let line_meta_bytes = buf
        .line_count()
        .saturating_mul(std::mem::size_of::<LineMeta>());
    let peak_delta = tracker.peak_delta();
    let cap = (TARGET_BYTES as f64 * 1.5) as u64;
    assert!(
        peak_delta < cap,
        "500MB short-line load peak RSS delta {peak_delta} exceeds 1.5× ({cap}); line_meta_index ~{line_meta_bytes} bytes"
    );
}

#[test]
fn replace_all_100mb_undo_stays_chunked() {
    if std::env::var("PHOTONIX_SPIKE_LARGE").ok().as_deref() != Some("1") {
        return;
    }
    use photonix_app::editor::buffer_search::replace_all_transaction;
    use photonix_search::{SearchMode, SearchOptions};

    reset_perf_counters();
    const TARGET_BYTES: usize = 100 * 1024 * 1024;
    let file = write_large_file(TARGET_BYTES, 1023);
    let mut buf = load_file_with_options(
        file.path(),
        LoadFileOptions {
            cancel: None,
            progress_tx: None,
            first_screen_tx: None,
            event_tx: None,
            allow_huge: false,
            peak_tracker: None,
        },
    )
    .expect("load 100MB for replace_all undo");
    let file_bytes = buf.byte_len();
    let opts = SearchOptions {
        query: "a".into(),
        replacement: Some("b".into()),
        mode: SearchMode::Normal,
        ..SearchOptions::default()
    };
    let tx = replace_all_transaction(&buf, &opts, 0..buf.byte_len(), usize::MAX, "replace_all")
        .expect("replace_all transaction");
    assert_eq!(
        materialization_count(),
        0,
        "replace_all must not materialize"
    );
    buf.begin_bulk_update_preserve_history();
    let prepared = buf.prepare_transaction(&tx);
    buf.apply_with_prepared(tx, prepared).unwrap();
    buf.end_bulk_update();
    assert!(buf.can_undo(), "100MB replace_all must remain undoable");
    let undo_bytes = buf.undo_memory_bytes();
    let cap = ((file_bytes as f64) * 1.1) as usize;
    assert!(
        undo_bytes < cap,
        "100MB replace_all undo {undo_bytes} bytes must stay under 1.1× file ({cap})"
    );
    buf.undo();
    assert!(
        photonix_app::editor::buffer_search::count_literal_in_buffer(&buf, "a") > 0,
        "undo must restore literal matches without full materialize"
    );
}

#[test]
fn first_screen_snapshot_does_not_share_rope() {
    let text = "x".repeat(FIRST_SCREEN_BYTES + 64 * 1024);
    let mut file = NamedTempFile::new().unwrap();
    file.write_all(text.as_bytes()).unwrap();
    file.flush().unwrap();
    let (tx, rx) = mpsc::channel();
    let path = file.path().to_path_buf();
    let buf = load_file_with_options(
        &path,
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
    let preview = rx.recv().expect("preview");
    assert!(
        preview.byte_len() < buf.byte_len(),
        "preview {} vs full {}",
        preview.byte_len(),
        buf.byte_len()
    );
}

#[test]
fn replace_diff_undo_memory_below_1_1x_changed() {
    let original = "alpha\n".repeat(2_000);
    let file_bytes = original.len();
    let mut buf = Buffer::from_text(&original);
    let new_text = original.replace("alpha", "beta");
    let tx = photonix_core::diff_buffer_to_transaction(&buf, &new_text, "replace_all");
    buf.apply(tx).unwrap();
    let undo = buf.undo_memory_bytes();
    let cap = ((file_bytes as f64) * 1.1) as usize;
    assert!(
        undo < cap,
        "undo {undo} bytes must stay under 1.1× file ({cap})"
    );
}

#[test]
fn viewport_prepaint_proxy_60_frames() {
    photonix_app::prepare_startup();
    let buf = Buffer::generate_lines(100_000);
    let started = Instant::now();
    let mut sum = 0usize;
    for frame in 0..60 {
        let scroll = (frame * 17) % 99_900;
        sum += viewport_prepaint_cpu_work(&buf, scroll, 28, 120, true);
    }
    let ms = started.elapsed().as_millis();
    assert!(sum > 0);
    let budget_ms = if cfg!(debug_assertions) { 2_000 } else { 500 };
    assert!(
        ms <= budget_ms,
        "60 prepaint CPU proxy frames took {ms}ms, budget {budget_ms}ms (8ms P95 × 60; not GPUI shape_line)"
    );
}

#[test]
fn keystroke_cpu_work_within_budget() {
    let mut buf = Buffer::generate_lines(100_000);
    let started = Instant::now();
    keystroke_cpu_work(&mut buf);
    let ms = started.elapsed().as_millis();
    assert!(ms <= 8, "keystroke CPU proxy took {ms}ms, SLA <= 8ms");
}

#[test]
fn typing_undo_memory_stays_bounded() {
    let mut buf = Buffer::generate_lines(10_000);
    let offset = buf.line_col_to_offset(5_000, 0);
    buf.selections_mut().set_primary(Selection::cursor(offset));
    for _ in 0..512 {
        let _ = buf.insert("x");
    }
    assert!(
        buf.undo_memory_bytes() < 50 * 1024 * 1024,
        "typing undo must stay under 50MB cap"
    );
}

/// PR uses 18k-key proxy; full 600s wall clock runs on nightly (`PHOTONIX_TYPING_SLA=1` / `check-typing-sla.sh`).
/// Debug builds use the same key count but are not a wall-clock SLA.
#[test]
fn typing_undo_memory_10min_equivalent() {
    let mut buf = Buffer::generate_lines(10_000);
    let offset = buf.line_col_to_offset(5_000, 0);
    buf.selections_mut().set_primary(Selection::cursor(offset));
    let full_ten_min = std::env::var("PHOTONIX_TYPING_SLA").ok().as_deref() == Some("1");
    let started = Instant::now();
    let mut keys = 0usize;
    if full_ten_min {
        while started.elapsed() < Duration::from_secs(600) {
            let _ = buf.insert("x");
            keys += 1;
            if keys.is_multiple_of(128) {
                let _ = buf.delete();
            }
        }
    } else {
        for _ in 0..18_000 {
            let _ = buf.insert("x");
            keys += 1;
            if keys.is_multiple_of(128) {
                let _ = buf.delete();
            }
        }
    }
    assert!(
        keys >= if full_ten_min { 1 } else { 18_000 },
        "typing SLA must run 10min wall clock or 18k keys (30 keys/s × 600s), got {keys}"
    );
    assert!(
        buf.undo_memory_bytes() < 50 * 1024 * 1024,
        "10min-equivalent typing undo {keys} keys must stay under 50MB"
    );
}

#[test]
fn maintenance_mux_idle_without_events() {
    let (_etx, erx) = photonix_app::root_wake::channel();
    let (_ftx, frx) = mpsc::channel();
    let mux = std::sync::Mutex::new(spawn_maintenance_mux(erx, frx));
    let reason = root_wake::wait_for_wake(&mux, Some(Duration::from_millis(50)));
    assert!(matches!(reason, WakeReason::Timeout));
}

#[test]
fn maintenance_mux_idle_cpu_near_zero() {
    let cpu_before = photonix_app::process_mem::process_cpu_time_ns()
        .expect("process CPU time required for idle SLA");
    let (_etx, erx) = photonix_app::root_wake::channel();
    let (_ftx, frx) = mpsc::channel();
    let mux = std::sync::Mutex::new(spawn_maintenance_mux(erx, frx));
    let wait_ms = 200u64;
    let _ = root_wake::wait_for_wake(&mux, Some(Duration::from_millis(wait_ms)));
    let cpu_after = photonix_app::process_mem::process_cpu_time_ns()
        .expect("process CPU time required for idle SLA");
    let cpu_delta_ms = cpu_after.saturating_sub(cpu_before) / 10_000;
    let cap_ms = if cfg!(debug_assertions) {
        wait_ms.saturating_mul(8)
    } else {
        wait_ms / 2
    };
    assert!(
        cpu_delta_ms < cap_ms,
        "idle maintenance burned {cpu_delta_ms}ms CPU during {wait_ms}ms recv wait (cap {cap_ms}ms)"
    );
}

#[test]
fn newline_on_100k_lines_stays_bounded() {
    let mut buf = Buffer::generate_lines(100_000);
    let offset = buf.line_col_to_offset(50_000, 5);
    buf.selections_mut().set_primary(Selection::cursor(offset));
    let started = Instant::now();
    let _ = buf.insert("\n");
    let ms = started.elapsed().as_millis();
    let limit = if cfg!(debug_assertions) { 200 } else { 50 };
    assert!(
        ms <= limit,
        "newline on 100k lines took {ms}ms, budget {limit}ms (UTF-16 prefix invalidation, not full rebuild)"
    );
}

#[test]
fn replace_one_path_uses_bounded_match_slice() {
    use photonix_app::editor::buffer_search::find_next_in_buffer;
    use photonix_search::SearchOptions;

    let mut buf = Buffer::generate_lines(100_000);
    buf.append_str("needle at end\n");
    let opts = SearchOptions {
        query: "needle".into(),
        ..Default::default()
    };
    let cursor = buf.char_to_byte(buf.len().saturating_sub(32));
    let m =
        find_next_in_buffer(&buf, &opts, cursor, Some(0..buf.byte_len())).expect("needle match");
    assert_eq!(buf.slice_bytes(m.start..m.end), "needle");
    assert!(
        m.end - m.start <= 16,
        "replace-one must slice only the match, not the whole buffer"
    );
}

#[test]
fn replace_all_preserves_undo_history() {
    use photonix_app::editor::buffer_search::search_replace_transaction_with_options;
    use photonix_search::{SearchMode, SearchOptions};

    let mut buf = Buffer::from_text("foo bar foo\n");
    let opts = SearchOptions {
        query: "foo".into(),
        mode: SearchMode::Normal,
        replacement: Some("baz".into()),
        ..Default::default()
    };
    let (tx, count) = search_replace_transaction_with_options(
        &buf,
        &opts,
        0..buf.byte_len(),
        usize::MAX,
        "replace_all",
    )
    .unwrap();
    assert_eq!(count, 2);
    buf.apply(tx).unwrap();
    assert!(
        buf.can_undo(),
        "replace_all must remain undoable (no bulk history.clear)"
    );
}

#[test]
fn replace_all_prepared_apply_preserves_undo() {
    use photonix_app::editor::buffer_search::prepare_replace_all;
    use photonix_search::{SearchMode, SearchOptions};

    let mut buf = Buffer::from_text("foo bar foo\n");
    let opts = SearchOptions {
        query: "foo".into(),
        mode: SearchMode::Normal,
        replacement: Some("baz".into()),
        ..Default::default()
    };
    let work = prepare_replace_all(&buf, &opts, 0..buf.byte_len(), usize::MAX, "replace_all")
        .expect("prepared replace_all");
    buf.apply_with_prepared(work.tx, work.prepared).unwrap();
    assert!(
        buf.can_undo(),
        "worker-prepared replace_all must remain undoable"
    );
}

#[test]
fn replace_all_cross_line_regex() {
    use photonix_app::editor::buffer_search::search_replace_transaction_with_options;
    use photonix_search::{SearchMode, SearchOptions};

    let mut buf = Buffer::from_text("aa\nbb\naa\n");
    let opts = SearchOptions {
        query: "aa\\nbb".into(),
        mode: SearchMode::Regex,
        regex_dot_matches_newline: true,
        replacement: Some("XX".into()),
        ..Default::default()
    };
    let (tx, count) = search_replace_transaction_with_options(
        &buf,
        &opts,
        0..buf.byte_len(),
        usize::MAX,
        "replace_all",
    )
    .unwrap();
    assert_eq!(count, 1);
    buf.apply(tx).unwrap();
    assert_eq!(buf.materialize_text(), "XX\naa\n");
}

#[test]
fn structural_newline_uses_layout_shift_not_tail_dirty() {
    let mut buf = Buffer::generate_lines(100);
    for line in 0..buf.line_count() {
        buf.clear_dirty_line(line);
    }
    let offset = buf.line_col_to_offset(50, 0);
    buf.selections_mut().set_primary(Selection::cursor(offset));
    let tx = Transaction {
        kind: TransactionKind::User,
        label: Some("newline".into()),
        edits: vec![Edit {
            range: offset..offset,
            new_text: EditText::from_text("\n"),
        }],
    };
    buf.apply(tx).unwrap();
    assert!(buf.dirty_lines().is_dirty(50));
    assert!(
        !buf.dirty_lines().is_dirty(99),
        "structural newline must not mark distant tail line bits dirty"
    );
    assert_eq!(
        buf.dirty_lines().layout_shift_from(),
        Some(51),
        "layout shift watermark must cover lines after insertion"
    );
}

#[test]
fn utf16_fast_path_ascii_line() {
    let buf = Buffer::from_text("hello world\n");
    let col5 = buf.line_col_to_offset(0, 5);
    assert_eq!(buf.utf16_offset_for_char(col5), 5);
    assert_eq!(buf.char_offset_for_lsp_position(0, 5), col5);
}

#[test]
fn load_wait_uses_blocking_recv_without_polling_delay() {
    photonix_app::async_util::init();
    let (done_tx, done_rx) = mpsc::channel::<Result<Buffer, String>>();
    let (progress_tx, progress_rx) = mpsc::channel::<LoadFileProgress>();
    let (first_tx, first_rx) = mpsc::channel::<Buffer>();
    drop(first_tx);
    drop(progress_tx);
    done_tx.send(Ok(Buffer::from_text("done"))).unwrap();
    drop(done_tx);
    let started = Instant::now();
    let rt = tokio::runtime::Runtime::new().unwrap();
    let first_rx = Arc::new(Mutex::new(first_rx));
    let progress_rx = Arc::new(Mutex::new(progress_rx));
    let done_rx = Arc::new(Mutex::new(done_rx));
    let msg = rt.block_on(async {
        photonix_app::async_util::wait_load_channels(&first_rx, &progress_rx, &done_rx).await
    });
    assert!(matches!(
        msg,
        Some(photonix_app::async_util::LoadChannelMsg::Done(_))
    ));
    assert!(
        started.elapsed() < Duration::from_millis(if cfg!(debug_assertions) { 2000 } else { 200 }),
        "load wait must use blocking recv, not sleep polling (polling would cost seconds)"
    );
}

#[test]
fn gpui_cold_start_proxy_under_400ms() {
    if std::env::var("PHOTONIX_GPUI_SLA").ok().as_deref() != Some("1") {
        return;
    }
    // Windows first-window time includes D3D/GPU driver bring-up (typically 0.8–1.6s
    // on this machine and GitHub windows-latest). The 400ms product SLA is gated on
    // Linux xvfb (GitHub `bench` job). Docs: 性能基准.md K6. Force with
    // PHOTONIX_GPUI_COLD_START_ENFORCE=1.
    if cfg!(windows)
        && std::env::var("PHOTONIX_GPUI_COLD_START_ENFORCE")
            .ok()
            .as_deref()
            != Some("1")
    {
        eprintln!("skip: GPUI cold-start ≤400ms is Linux/xvfb; Windows GPU init is K6 manual");
        return;
    }
    let Some(ms) = photonix_app::gpui_sla::measure_gpui_cold_start_ms() else {
        eprintln!("skip: GPUI window unavailable (no display / xvfb)");
        return;
    };
    let limit: u128 = if cfg!(debug_assertions) { 1200 } else { 400 };
    assert!(ms <= limit, "GPUI cold start {ms}ms exceeds SLA {limit}ms");
}

#[test]
fn gpui_viewport_shape_60_frames_proxy_under_budget() {
    if std::env::var("PHOTONIX_GPUI_SLA").ok().as_deref() != Some("1") {
        return;
    }
    photonix_app::prepare_startup();
    let buf = Buffer::generate_lines(10_000);
    photonix_app::perf_counters::reset_perf_counters();
    let Some(result) = photonix_app::gpui_sla::run_viewport_shape_sla(buf, 60) else {
        eprintln!("skip: GPUI window unavailable (no display / xvfb)");
        return;
    };
    assert!(result.shape_checksum > 0);
    assert!(
        photonix_app::perf_counters::shape_miss_count() > 0,
        "GPUI SLA must invoke real shape_line"
    );
    let budget_ms = if cfg!(debug_assertions) { 3000 } else { 1000 };
    assert!(
        result.frames_ms <= budget_ms as u128,
        "60 GPUI shape frames took {}ms, budget {budget_ms}ms",
        result.frames_ms
    );
}

#[test]
fn gpui_500mb_scroll_shape_frames() {
    if std::env::var("PHOTONIX_SPIKE_500MB").ok().as_deref() != Some("1") {
        return;
    }
    if std::env::var("PHOTONIX_GPUI_SLA").ok().as_deref() != Some("1") {
        return;
    }
    const TARGET_BYTES: usize = 500 * 1024 * 1024;
    let file = write_large_file(TARGET_BYTES, 1023);
    let buf = load_file_with_options(
        file.path(),
        LoadFileOptions {
            cancel: None,
            progress_tx: None,
            first_screen_tx: None,
            event_tx: None,
            allow_huge: false,
            peak_tracker: None,
        },
    )
    .expect("load 500MB for GPUI SLA");
    photonix_app::perf_counters::reset_perf_counters();
    let Some(result) = photonix_app::gpui_sla::run_viewport_shape_sla(buf, 60) else {
        eprintln!("skip: GPUI window unavailable (no display / xvfb)");
        return;
    };
    assert!(result.shape_checksum > 0);
    assert!(photonix_app::perf_counters::shape_miss_count() > 0);
    assert!(
        result.frames_ms <= 1000,
        "500MB GPUI 60-frame scroll {}ms exceeds 1000ms (60fps proxy)",
        result.frames_ms
    );
}

/// Editor working-set proxy: load + viewport prepaint must stay under 2× file bytes.
#[test]
fn spike_large_editor_viewport_rss_under_2x() {
    if std::env::var("PHOTONIX_SPIKE_LARGE").ok().as_deref() != Some("1") {
        return;
    }
    const TARGET_BYTES: usize = 100 * 1024 * 1024;
    let file = write_large_file(TARGET_BYTES, 1023);
    let rss_before = photonix_app::process_mem::current_rss_bytes()
        .expect("RSS measurement required for editor SLA");
    let buf = load_file_with_options(
        file.path(),
        LoadFileOptions {
            cancel: None,
            progress_tx: None,
            first_screen_tx: None,
            event_tx: None,
            allow_huge: false,
            peak_tracker: None,
        },
    )
    .expect("load 100MB");
    photonix_app::prepare_startup();
    for frame in 0..60 {
        let scroll = (frame * 4096) % buf.line_count().saturating_sub(32).max(1);
        let _ = viewport_prepaint_cpu_work(&buf, scroll, 28, 120, true);
    }
    let rss_after = photonix_app::process_mem::current_rss_bytes()
        .expect("RSS measurement required for editor SLA");
    let delta = rss_after.saturating_sub(rss_before);
    let cap = (TARGET_BYTES as f64 * 2.0) as u64;
    assert!(
        delta < cap,
        "editor viewport RSS delta {delta} exceeds 2× file ({cap})"
    );
}

#[test]
fn spike_large_500mb_peak_rss_under_1_5x() {
    if std::env::var("PHOTONIX_SPIKE_500MB").ok().as_deref() != Some("1") {
        return;
    }
    const TARGET_BYTES: usize = 500 * 1024 * 1024;
    let file = write_large_file(TARGET_BYTES, 1023);
    let mut tracker = photonix_app::process_mem::RssPeakTracker::start()
        .expect("RSS measurement required for 500MB SLA");
    let buf = load_file_with_options(
        file.path(),
        LoadFileOptions {
            cancel: None,
            progress_tx: None,
            first_screen_tx: None,
            event_tx: None,
            allow_huge: false,
            peak_tracker: Some(&mut tracker),
        },
    )
    .expect("load 500MB");
    assert!(buf.byte_len() > 400 * 1024 * 1024);
    let peak_delta = tracker.peak_delta();
    let cap = (TARGET_BYTES as f64 * 1.5) as u64;
    assert!(
        peak_delta < cap,
        "500MB load peak RSS delta {peak_delta} exceeds 1.5× ({cap})"
    );
}

#[test]
fn load_preview_transaction_replay_zero_materialization() {
    photonix_app::perf_counters::reset_perf_counters();
    let mut scratch = Buffer::from_text("line0\nline1\n");
    scratch.set_replay_recording(true);
    let len = scratch.len();
    scratch.selections_mut().set_primary(Selection::cursor(len));
    for _ in 0..4 {
        let _ = scratch.insert("x");
    }
    assert!(scratch.undo());
    for _ in 0..2 {
        let _ = scratch.insert("y");
    }
    let txs = scratch.take_pending_replay_transactions();
    assert!(
        txs.len() >= 3,
        "replay log must include inserts and undo, got {}",
        txs.len()
    );
    let full = Buffer::from_text("line0\nline1\nline2\n");
    let merged = photonix_app::fs_io::merge_load_preview_transactions(full, &txs);
    assert_eq!(photonix_app::perf_counters::materialization_count(), 0);
    assert!(merged.materialize_text().contains('y'));
}

#[test]
fn drag_selection_thirty_moves_keeps_prepaint_stable() {
    photonix_app::perf_counters::reset_perf_counters();
    let mut buf = Buffer::generate_lines(100);
    for line in 0..buf.line_count() {
        buf.clear_dirty_line(line);
    }
    for i in 0..30 {
        let offset = buf.line_col_to_offset(i, 0);
        buf.selections_mut().set_primary(Selection::cursor(offset));
        assert!(
            !buf.dirty_lines().any_dirty(),
            "drag selection must not dirty lines (prepaint layout cache stays valid)"
        );
    }
    assert_eq!(
        photonix_app::perf_counters::shape_miss_count(),
        0,
        "pure selection drag must not invoke shape_line"
    );
}

#[test]
fn ai_rewrite_empty_selection_zero_materialization_and_capped() {
    use photonix_app::editor::buffer_search::{ai_rewrite_char_range, AI_REWRITE_MAX_CHARS};
    photonix_app::perf_counters::reset_perf_counters();
    let buf = Buffer::generate_lines(500_000);
    let sel = Selection::cursor(buf.len() / 2);
    let range = ai_rewrite_char_range(&buf, &sel, 100..120).expect("viewport window");
    assert!(range.end - range.start <= AI_REWRITE_MAX_CHARS);
    assert_eq!(photonix_app::perf_counters::materialization_count(), 0);
}

#[test]
fn spike_large_500mb_editor_viewport_rss_under_2x() {
    if std::env::var("PHOTONIX_SPIKE_500MB").ok().as_deref() != Some("1") {
        return;
    }
    const TARGET_BYTES: usize = 500 * 1024 * 1024;
    let file = write_large_file(TARGET_BYTES, 1023);
    let rss_before = photonix_app::process_mem::current_rss_bytes()
        .expect("RSS measurement required for 500MB editor SLA");
    let buf = load_file_with_options(
        file.path(),
        LoadFileOptions {
            cancel: None,
            progress_tx: None,
            first_screen_tx: None,
            event_tx: None,
            allow_huge: false,
            peak_tracker: None,
        },
    )
    .expect("load 500MB");
    photonix_app::prepare_startup();
    for frame in 0..60 {
        let scroll = (frame * 8192) % buf.line_count().saturating_sub(32).max(1);
        let _ = viewport_prepaint_cpu_work(&buf, scroll, 28, 120, true);
    }
    let rss_after = photonix_app::process_mem::current_rss_bytes()
        .expect("RSS measurement required for 500MB editor SLA");
    let delta = rss_after.saturating_sub(rss_before);
    let cap = (TARGET_BYTES as f64 * 2.0) as u64;
    assert!(
        delta < cap,
        "500MB editor viewport RSS delta {delta} exceeds 2× file ({cap})"
    );
}

#[test]
fn cursor_selection_change_does_not_dirty_buffer() {
    let mut buf = Buffer::generate_lines(100);
    for line in 0..buf.line_count() {
        buf.clear_dirty_line(line);
    }
    buf.selections_mut().set_primary(Selection::cursor(0));
    let offset = buf.line_col_to_offset(50, 3);
    buf.selections_mut().set_primary(Selection::cursor(offset));
    assert!(
        !buf.dirty_lines().any_dirty(),
        "cursor move must not mark dirty lines (prepaint layout cache stays valid)"
    );
}

#[test]
fn lsp_edits_store_edit_text_without_upfront_materialization() {
    use photonix_core::EditText;
    let chunk = EditText::from_text(&"z".repeat(64 * 1024));
    let buf = Buffer::from_text("hello");
    let tx = Transaction {
        kind: TransactionKind::User,
        label: Some("bulk".into()),
        edits: vec![Edit {
            range: 0..0,
            new_text: chunk,
        }],
    };
    let prepared = buf.prepare_transaction(&tx);
    assert_eq!(prepared.lsp_edits.len(), 1);
    assert!(matches!(prepared.lsp_edits[0].new_text, EditText::Chunk(_)));
}

#[test]
fn lsp_did_change_json_serializes_chunk_without_to_string() {
    use photonix_core::EditText;
    use photonix_lsp::LspEditText;
    let chunk = EditText::from_text(&"q".repeat(12_000));
    let payload = serde_json::json!({ "text": LspEditText(&chunk) });
    let body = serde_json::to_string(&payload).unwrap();
    assert!(body.contains(&"q".repeat(12_000)));
    assert!(matches!(chunk, EditText::Chunk(_)));
}

#[test]
fn agent_disk_read_is_capped_without_load_file() {
    use photonix_app::editor::buffer_search::{read_disk_file_capped, AGENT_DISK_READ_CAP};
    let mut file = NamedTempFile::new().unwrap();
    file.write_all(&b"x".repeat(AGENT_DISK_READ_CAP * 4))
        .unwrap();
    file.flush().unwrap();
    let text = read_disk_file_capped(file.path(), AGENT_DISK_READ_CAP).unwrap();
    assert!(text.len() <= AGENT_DISK_READ_CAP);
}

#[test]
fn subtitle_refresh_chunk_bounded_on_large_buffer() {
    use photonix_app::editor::buffer_search::for_each_line_chunk;
    let buf = Buffer::generate_lines(20_000);
    let start = 100usize;
    let end = 128usize;
    let mut chunk_len = 0usize;
    for_each_line_chunk(&buf, start, end, |part| chunk_len += part.len());
    assert!(chunk_len < buf.byte_len() / 10);
    assert!(chunk_len > 0);
}

#[test]
fn split_line_on_buffer_uses_line_meta_not_full_char_scan() {
    use photonix_core::split_line_on_buffer;
    let mut buf = Buffer::from_text(&format!("{}middle{}", "a".repeat(500), "b".repeat(500)));
    let tx = split_line_on_buffer(&buf, 0, 500).expect("split");
    assert_eq!(tx.edits.len(), 1);
    buf.apply(tx).expect("apply split");
    assert_eq!(buf.line_count(), 2);
    assert_eq!(buf.line_len_chars(0), 500);
}

/// Editor search path on a large buffer must not materialize the whole file.
#[test]
fn editor_buffer_search_path_zero_materializations() {
    reset_perf_counters();
    let buf = Buffer::generate_lines(100_000);
    let opts = photonix_search::SearchOptions {
        query: "line 050000".into(),
        replacement: None,
        mode: photonix_search::SearchMode::Normal,
        case_sensitive: false,
        whole_word: false,
        backward: false,
        wrap_around: false,
        in_selection: false,
        regex_dot_matches_newline: false,
    };
    let (hits, _) =
        photonix_app::editor::buffer_search::find_matches_in_buffer(&buf, &opts, None, 10);
    assert!(!hits.is_empty());
    assert_eq!(materialization_count(), 0);
}

/// Split-pane sync must not add extra notifies beyond emit + status refresh (plan §1.6).
#[test]
fn split_pane_keystroke_notify_budget() {
    use photonix_app::keystroke_path::{keystroke_notify_count_after_edit, StatusBarCache};
    let mut primary = Buffer::from_text("hello\n");
    let mut secondary = primary.fork_for_view();
    primary.insert("x").unwrap();
    secondary.sync_rope_from(&primary);
    let signals = EditorSignalSnapshot {
        buffer_rev: 1,
        cursor_rev: 1,
        selection_rev: 0,
        dirty_rev: 1,
    };
    assert!(
        keystroke_notify_count_after_edit(signals, false, &StatusBarCache::default()) <= 2,
        "split sync must not exceed notify SLA"
    );
}

/// Read-only snapshots must not share live undo history (plan §6).
#[test]
fn shared_read_snapshot_independent_history() {
    let mut buf = Buffer::from_text("hello");
    buf.insert(" world").unwrap();
    let snap = buf.shared_read_snapshot();
    assert!(!snap.can_undo());
    assert!(buf.can_undo());
}

/// Split-pane views share undo history (plan §6).
#[test]
fn split_pane_fork_shares_undo_stack() {
    let mut primary = Buffer::from_text("hello");
    primary.insert(" world").unwrap();
    let mut secondary = primary.fork_for_view();
    assert!(secondary.can_undo());
    assert!(secondary.undo());
    assert_eq!(secondary.materialize_text(), "hello");
    assert_eq!(primary.materialize_text(), "hello");
}

#[test]
fn mark_layout_dirty_line_without_text_edit() {
    let mut buf = Buffer::from_text("line0\nline1\nline2\n");
    for line in 0..buf.line_count() {
        buf.clear_dirty_line(line);
    }
    buf.mark_layout_dirty_line(1);
    assert!(!buf.dirty_lines().is_dirty(0));
    assert!(buf.dirty_lines().is_dirty(1));
    assert!(!buf.dirty_lines().is_dirty(2));
}

#[test]
fn cursor_move_thirty_steps_zero_shape_misses() {
    photonix_app::perf_counters::reset_perf_counters();
    let mut buf = Buffer::generate_lines(100_000);
    for line in 0..buf.line_count() {
        buf.clear_dirty_line(line);
    }
    for step in 0..30 {
        let line = 50_000 + step;
        let offset = buf.line_col_to_offset(line, 0);
        buf.selections_mut().set_primary(Selection::cursor(offset));
        assert!(
            !buf.dirty_lines().any_dirty(),
            "cursor move step {step} must not dirty buffer lines"
        );
    }
    assert_eq!(
        photonix_app::perf_counters::shape_miss_count(),
        0,
        "pure cursor movement must not invoke shape_line (proxy path)"
    );
}

#[test]
fn theme_apply_rebuilds_palette_tokens() {
    let dark = photonix_settings::UserSettings {
        appearance: "dark".into(),
        theme: "photonix-dark".into(),
        ..Default::default()
    };
    photonix_app::ui::UiManager::apply_from_settings(&dark).expect("apply dark");
    let dark_island = photonix_app::ui::UiManager::token_hex("island.bg");
    let dark_toolbar = photonix_app::ui::UiManager::token_hex("toolbar.bg");

    let mut light = dark.clone();
    light.appearance = "light".into();
    light.theme = "photonix-light".into();
    photonix_app::ui::UiManager::apply_from_settings(&light).expect("apply light");
    let light_island = photonix_app::ui::UiManager::token_hex("island.bg");
    let light_toolbar = photonix_app::ui::UiManager::token_hex("toolbar.bg");

    assert_ne!(
        dark_island, light_island,
        "product 8.1: island.bg must change when switching appearance"
    );
    assert_ne!(
        dark_toolbar, light_toolbar,
        "product 8.1: toolbar.bg must change when switching appearance"
    );
}

#[test]
fn appearance_fanout_cancel_without_window_sets_pending() {
    let fanout = photonix_app::ui::AppearanceFanout::after_theme_apply(false);
    assert!(
        fanout.pending_window_refresh && fanout.notify_cached_chrome,
        "settings cancel / preview without Window must schedule pending refresh and dirty cached chrome"
    );
    assert!(!fanout.refresh_window_now);
    assert!(fanout.notify_editors);
}

#[test]
fn appearance_fanout_with_window_refreshes_now() {
    let fanout = photonix_app::ui::AppearanceFanout::after_theme_apply(true);
    assert!(fanout.refresh_window_now && fanout.notify_cached_chrome);
    assert!(!fanout.pending_window_refresh);
    assert!(fanout.notify_editors);
}

#[test]
fn cached_chrome_epoch_increases_on_appearance_fanout() {
    let tab_epoch = 3;
    let status_epoch = 9;
    assert_eq!(photonix_app::ui::AppearanceFanout::next_epoch(tab_epoch), 4);
    assert_eq!(
        photonix_app::ui::AppearanceFanout::next_epoch(status_epoch),
        10
    );
}

#[test]
fn apply_from_settings_fanout_without_window_sets_pending_and_notifies_editors() {
    let user = photonix_settings::UserSettings {
        appearance: "dark".into(),
        theme: "photonix-dark".into(),
        ..Default::default()
    };
    let applied = photonix_app::ui::UiManager::apply_from_settings_fanout(&user, false)
        .expect("apply_from_settings_fanout");
    assert!(
        applied.fanout.pending_window_refresh,
        "no Window: pending_appearance_refresh must be set by UiManager, not RootView"
    );
    assert!(!applied.fanout.refresh_window_now);
    assert!(
        applied.fanout.notify_editors,
        "product 8.1: appearance apply must fan-out notify editors (ghost text)"
    );
    assert!(applied.fanout.notify_cached_chrome);
}

#[test]
fn ui_manager_appearance_fanout_is_the_only_pending_decision() {
    let without = photonix_app::ui::UiManager::appearance_fanout(false);
    let with = photonix_app::ui::UiManager::appearance_fanout(true);
    assert_eq!(
        without,
        photonix_app::ui::AppearanceFanout::after_theme_apply(false)
    );
    assert_eq!(
        with,
        photonix_app::ui::AppearanceFanout::after_theme_apply(true)
    );
}
