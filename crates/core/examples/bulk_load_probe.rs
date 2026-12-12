use photonix_core::Buffer;
use std::time::Instant;

fn bench_size(total_mb: usize) {
    let chunk = "x".repeat(128 * 1024);
    let chunks = total_mb * 8;
    let t = Instant::now();
    let mut buf = Buffer::from_text("");
    buf.begin_bulk_update();
    for _ in 0..chunks {
        buf.append_str(&chunk);
    }
    buf.end_bulk_update();
    println!(
        "{total_mb}MB: {:?} ({chunks} chunks, lines={})",
        t.elapsed(),
        buf.line_count()
    );
}

fn main() {
    bench_size(1);
    bench_size(2);
    bench_size(4);
    bench_size(8);
}
