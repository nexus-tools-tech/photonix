use criterion::{black_box, criterion_group, criterion_main, Criterion};
use photonix_core::{Buffer, Selection};

fn viewport_line_access(c: &mut Criterion) {
    c.bench_function("viewport_line_len_100k", |b| {
        let buf = Buffer::generate_lines(100_000);
        b.iter(|| {
            let mut sum = 0usize;
            for line in 50_000..50_028 {
                sum += buf.line_len_chars(line);
            }
            black_box(sum)
        });
    });
}

fn offset_hotpath(c: &mut Criterion) {
    c.bench_function("offset_to_line_col_mid_100k", |b| {
        let buf = Buffer::generate_lines(100_000);
        let mid = buf.line_col_to_offset(50_000, 10);
        b.iter(|| black_box(buf.offset_to_line_col(mid)));
    });
}

fn buffer_keystroke_hotpath(c: &mut Criterion) {
    c.bench_function("keystroke_insert_100k_lines", |b| {
        let mut buf = Buffer::generate_lines(100_000);
        let offset = buf.line_col_to_offset(50_000, 5);
        buf.selections_mut().set_primary(Selection::cursor(offset));
        b.iter(|| {
            let _ = buf.insert(black_box("x"));
            let _ = buf.delete();
            black_box(buf.version())
        });
    });
}

fn keystroke_insert_mid_100k_lines(c: &mut Criterion) {
    c.bench_function("keystroke_insert_mid_100k_lines", |b| {
        let mut buf = Buffer::generate_lines(100_000);
        let offset = buf.line_col_to_offset(50_000, 5);
        buf.selections_mut().set_primary(Selection::cursor(offset));
        b.iter(|| {
            let _ = buf.insert(black_box("!"));
            let head = buf.primary_selection().head();
            black_box(buf.offset_to_line_col(head));
            black_box(buf.line_len_chars(50_000));
            black_box(buf.utf16_offset_for_char(head));
            let _ = buf.delete();
        });
    });
}

fn register_keystroke_buffer_hotpath_bench(c: &mut Criterion, name: &str) {
    c.bench_function(name, |b| {
        let mut buf = Buffer::generate_lines(100_000);
        let end = buf.len();
        buf.selections_mut().set_primary(Selection::cursor(end));
        b.iter(|| {
            let _ = buf.insert(black_box("!"));
            let head = buf.primary_selection().head();
            let (line, col) = buf.offset_to_line_col(head);
            black_box((line, col, buf.line_len_chars(line)));
            let _ = buf.delete();
        });
    });
}

fn keystroke_100k_lines_buffer_hotpath(c: &mut Criterion) {
    register_keystroke_buffer_hotpath_bench(c, "keystroke_100k_lines_buffer_hotpath");
}

/// Legacy Criterion id — same buffer hotpath proxy (not GPUI prepaint→paint).
fn keystroke_100k_lines_end_to_end(c: &mut Criterion) {
    register_keystroke_buffer_hotpath_bench(c, "keystroke_100k_lines_end_to_end");
}

fn buffer_load_chunked_1mb(c: &mut Criterion) {
    c.bench_function("buffer_load_chunked_1mb", |b| {
        b.iter(|| {
            let mut buf = Buffer::from_text("");
            buf.begin_bulk_update();
            let chunk = "x".repeat(128 * 1024);
            for _ in 0..8 {
                buf.append_str(&chunk);
            }
            buf.end_bulk_update();
            black_box(buf.line_count());
        });
    });
}

fn buffer_load_chunked_10mb(c: &mut Criterion) {
    c.bench_function("buffer_load_chunked_10mb", |b| {
        b.iter(|| {
            let mut buf = Buffer::from_text("");
            buf.begin_bulk_update();
            let chunk = "x".repeat(128 * 1024);
            for _ in 0..80 {
                buf.append_str(&chunk);
            }
            buf.end_bulk_update();
            black_box(buf.byte_len())
        });
    });
}

/// 100MB chunked append proxy — run in CI when `PHOTONIX_BENCH_LARGE=1` (docs/性能基准.md).
fn buffer_load_chunked_100mb(c: &mut Criterion) {
    c.bench_function("buffer_load_chunked_100mb", |b| {
        let chunk = "x".repeat(128 * 1024);
        b.iter(|| {
            let mut buf = Buffer::from_text("");
            buf.begin_bulk_update();
            for _ in 0..800 {
                buf.append_str(&chunk);
            }
            buf.end_bulk_update();
            black_box(buf.byte_len())
        });
    });
}

fn viewport_prepaint_proxy(c: &mut Criterion) {
    photonix_app::prepare_startup();
    c.bench_function("viewport_prepaint_cpu_100k", |b| {
        let buf = Buffer::generate_lines(100_000);
        b.iter(|| {
            black_box(photonix_app::editor::viewport_prepaint_cpu_work(
                &buf, 50_000, 28, 120, true,
            ))
        });
    });
}

fn scroll_frames_prepaint_proxy(c: &mut Criterion) {
    photonix_app::prepare_startup();
    c.bench_function("scroll_60_frames_prepaint_proxy_100k", |b| {
        let buf = Buffer::generate_lines(100_000);
        b.iter(|| {
            let mut sum = 0usize;
            for frame in 0..60 {
                let scroll = (frame * 17) % 99_900;
                sum +=
                    photonix_app::editor::viewport_prepaint_cpu_work(&buf, scroll, 28, 120, true);
            }
            black_box(sum)
        });
    });
}

/// Plan Kate Phase K0 0.1: one frame of fully hot-cache scrolling — every
/// visible line hits the LineShapeCache (key = O(1) per-line gens stamps).
/// Red line ≤ 2ms/frame proxy.
fn scroll_hot_cache_100k_lines(c: &mut Criterion) {
    use photonix_app::editor::line_shape_cache::{line_shape_key, CachedLineShape, LineShapeCache};
    let cache = LineShapeCache::new();
    // Prefill exactly one viewport worth of shapes (28 lines × 1 segment).
    let keys: Vec<u64> = (0..28)
        .map(|line| {
            let key = line_shape_key(line, 80, 0, 80, 0x3f80_0000, false, false, 7, 120, 3);
            cache.insert(
                key,
                line,
                CachedLineShape {
                    gutter: gpui::ShapedLine::default(),
                    content: gpui::ShapedLine::default(),
                    ghost: None,
                    indent_level: 0,
                },
            );
            key
        })
        .collect();
    c.bench_function("scroll_hot_cache_100k_lines", |b| {
        b.iter(|| {
            // Per-frame invalidation sweep over a clean dirty tracker + the
            // viewport hit loop (get_entry clones the shaped line like prepaint).
            let dirty = photonix_core::DirtyLineTracker::default();
            cache.invalidate_dirty_lines(&dirty);
            let mut hits = 0usize;
            for &key in &keys {
                if cache.get_entry(key).is_some() {
                    hits += 1;
                }
            }
            black_box(hits)
        });
    });
}

/// Plan Kate Phase K0 0.1 `highlight_second_pass_zero_reparse`: re-querying an
/// unchanged document through the highlight session must perform **zero**
/// parse work — the styled-through fast path returns cached spans.
/// The zero-parse contract itself is asserted in photonix-syntax unit tests;
/// this bench pins the latency of that path (red line ≤ 2ms).
fn highlight_second_pass_zero_reparse(c: &mut Criterion) {
    use photonix_core::LanguageHint;
    use photonix_syntax::HighlightWorker;
    let worker = HighlightWorker::global();
    let code: String = (0..200)
        .map(|i| format!("fn f{i}() {{ let s = \"v{i}\"; }}\n"))
        .collect();
    let rope = ropey::Rope::from_str(&code);
    // Attach once outside the timed loop (that's the one allowed full parse).
    worker
        .session_attach(0xBEEF, LanguageHint::Rust, None, rope.clone(), 1, 1)
        .recv()
        .expect("attach reply");
    c.bench_function("highlight_second_pass_zero_reparse", |b| {
        b.iter(|| {
            let rx = worker.session_apply(
                0xBEEF,
                LanguageHint::Rust,
                None,
                rope.clone(),
                Vec::new(),
                false,
                1,
                2,
            );
            let (_, _, spans) = rx.recv().expect("session apply reply");
            black_box(spans.len())
        })
    });
}

/// Plan Kate Phase K0 0.1 `shape_cold_line_1kb`: cold-shape CPU proxy for a
/// single ~1KB line (materialization + wrap segmentation + stamp/key +
/// span-boundary walk) — tracks the K4.1 StyleId win on the miss path.
fn shape_cold_line_1kb(c: &mut Criterion) {
    let long_line =
        "let value = compute(some_argument, another_argument); // trailing note\n".repeat(14);
    let buf = Buffer::from_text(long_line.trim_end());
    // Dense synthetic decoration edges across the line (1024-cap regime).
    let span_edges: Vec<usize> = (0..1024).map(|i| i * 2).collect();
    c.bench_function("shape_cold_line_1kb", |b| {
        b.iter(|| {
            black_box(photonix_app::editor::shape_cold_line_cpu_work(
                &buf,
                0,
                120,
                true,
                &span_edges,
            ))
        });
    });
}

criterion_group!(
    benches,
    viewport_line_access,
    offset_hotpath,
    buffer_keystroke_hotpath,
    keystroke_insert_mid_100k_lines,
    keystroke_100k_lines_buffer_hotpath,
    keystroke_100k_lines_end_to_end,
    viewport_prepaint_proxy,
    scroll_frames_prepaint_proxy,
    scroll_hot_cache_100k_lines,
    highlight_second_pass_zero_reparse,
    shape_cold_line_1kb,
    buffer_load_chunked_1mb,
    buffer_load_chunked_10mb,
    buffer_load_chunked_100mb
);
criterion_main!(benches);
