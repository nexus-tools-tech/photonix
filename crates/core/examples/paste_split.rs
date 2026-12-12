use photonix_core::{Buffer, Selection};
use std::time::Instant;

fn main() {
    let mut buf = Buffer::generate_lines(100_000);
    let paste: String = (0..1000)
        .map(|i| format!("pasted line {i} with some content\n"))
        .collect();
    let paste_chars = paste.chars().count();

    // Warm-up round.
    for _ in 0..3 {
        let offset = buf.line_col_to_offset(50_000, 0);
        buf.selections_mut().set_primary(Selection::cursor(offset));
        let _ = buf.insert(&paste);
        let head = buf.primary_selection().head();
        buf.selections_mut()
            .set_primary(Selection::new(head - paste_chars, head));
        let _ = buf.delete();
    }

    const ROUNDS: usize = 20;
    let mut insert_total = 0u128;
    let mut delete_total = 0u128;
    for _ in 0..ROUNDS {
        let offset = buf.line_col_to_offset(50_000, 0);
        buf.selections_mut().set_primary(Selection::cursor(offset));
        let t0 = Instant::now();
        let _ = buf.insert(&paste);
        let t1 = Instant::now();
        let head = buf.primary_selection().head();
        buf.selections_mut()
            .set_primary(Selection::new(head - paste_chars, head));
        let _ = buf.delete();
        let t2 = Instant::now();
        insert_total += (t1 - t0).as_micros();
        delete_total += (t2 - t1).as_micros();
    }
    println!(
        "insert_avg_ms={:.3} delete_avg_ms={:.3} ({} rounds)",
        insert_total as f64 / ROUNDS as f64 / 1000.0,
        delete_total as f64 / ROUNDS as f64 / 1000.0,
        ROUNDS
    );
}
