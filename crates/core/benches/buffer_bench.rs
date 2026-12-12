use criterion::{black_box, criterion_group, criterion_main, Criterion};
use photonix_core::{Buffer, Selection};

fn buffer_chunk_iteration(c: &mut Criterion) {
    c.bench_function("buffer_chunks_100k_no_text_materialize", |b| {
        let buf = Buffer::generate_lines(100_000);
        b.iter(|| {
            let mut sum = 0usize;
            buf.for_each_chunk(|chunk| {
                sum += chunk.len();
            });
            black_box(sum)
        });
    });
}

fn buffer_insert_delete(c: &mut Criterion) {
    c.bench_function("buffer_insert_delete_10k", |b| {
        b.iter(|| {
            let mut buf = Buffer::from_text("hello world");
            buf.selections_mut().set_primary(Selection::cursor(5));
            for _ in 0..10_000 {
                let _ = buf.insert(black_box("!"));
                let _ = buf.delete();
            }
            black_box(buf.len())
        });
    });
}

fn buffer_scroll_100k_lines(c: &mut Criterion) {
    c.bench_function("buffer_line_access_100k", |b| {
        let buf = Buffer::generate_lines(100_000);
        b.iter(|| {
            let mut sum = 0usize;
            for i in (0..100_000).step_by(97) {
                sum += buf.line_len_chars(i);
            }
            black_box(sum)
        });
    });
}

fn buffer_offset_to_line_col_100k(c: &mut Criterion) {
    c.bench_function("buffer_offset_to_line_col_100k", |b| {
        let buf = Buffer::generate_lines(100_000);
        let offsets: Vec<usize> = (0..100_000)
            .step_by(137)
            .map(|line| buf.line_col_to_offset(line, 5))
            .collect();
        b.iter(|| {
            let mut sum = 0usize;
            for &off in &offsets {
                let (line, col) = buf.offset_to_line_col(off);
                sum += line + col;
            }
            black_box(sum)
        });
    });
}

fn buffer_line_len_100k(c: &mut Criterion) {
    c.bench_function("buffer_line_len_chars_100k", |b| {
        let buf = Buffer::generate_lines(100_000);
        b.iter(|| {
            let mut sum = 0usize;
            for i in (0..100_000).step_by(53) {
                sum += buf.line_len_chars(i);
            }
            black_box(sum)
        });
    });
}

/// Plan Kate §3.3 / Phase K2 acceptance: multi-line paste into a 100k-line
/// document (insert + compensating delete so the document size stays fixed).
/// Red line ≤ 5ms — this number adjudicates the Fenwick follow-up for H2.
fn paste_multiline_100k_lines(c: &mut Criterion) {
    c.bench_function("paste_multiline_100k_lines", |b| {
        let mut buf = Buffer::generate_lines(100_000);
        let paste: String = (0..1000)
            .map(|i| format!("pasted line {i} with some content\n"))
            .collect();
        let paste_chars = paste.chars().count();
        b.iter(|| {
            let offset = buf.line_col_to_offset(50_000, 0);
            buf.selections_mut().set_primary(Selection::cursor(offset));
            black_box(buf.insert(&paste).ok());
            // Restore the document shape: select the pasted range and delete it.
            let head = buf.primary_selection().head();
            buf.selections_mut()
                .set_primary(Selection::new(head - paste_chars, head));
            black_box(buf.delete().ok())
        });
    });
}

/// Plan Kate §3.3 / Phase K2.3 acceptance: UTF-16 mapping on a deep line of a
/// 100k-line document must stay O(log n)-bounded (P95 ≤ 2µs). Alternates the
// forward and inverse maps over a rotating set of deep offsets.
fn utf16_deep_random_access(c: &mut Criterion) {
    c.bench_function("utf16_deep_random_access", |b| {
        let buf = Buffer::generate_lines(100_000);
        let anchors: Vec<usize> = (0..16)
            .map(|i| buf.line_col_to_offset(50_000 + i * 1_000, 7))
            .collect();
        let mut step = 0usize;
        b.iter(|| {
            let off = black_box(anchors[step % anchors.len()]);
            step += 1;
            if step.is_multiple_of(2) {
                black_box(buf.utf16_offset_for_char(off))
            } else {
                let u = buf.utf16_offset_for_char(off);
                black_box(buf.utf16_range_to_char_range(u..u + 1).start)
            }
        });
    });
}

criterion_group!(
    benches,
    buffer_chunk_iteration,
    buffer_insert_delete,
    buffer_scroll_100k_lines,
    buffer_offset_to_line_col_100k,
    buffer_line_len_100k,
    paste_multiline_100k_lines,
    utf16_deep_random_access
);
criterion_main!(benches);
