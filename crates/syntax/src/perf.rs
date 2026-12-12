//! Worker-side parse counters (plan Kate Phase K0 / audit item "无 worker parse 计数器").
//!
//! Cheap relaxed atomics so benches and acceptance tests can assert the
//! session-model invariant: scrolling an already-parsed document costs zero
//! parse work (`highlight_second_pass_zero_reparse`), and edits pay exactly
//! one incremental re-parse.

use std::sync::atomic::{AtomicUsize, Ordering};

static FULL_PARSES: AtomicUsize = AtomicUsize::new(0);
static INCREMENTAL_PARSES: AtomicUsize = AtomicUsize::new(0);

/// Count one full-document parse (fresh attach, overflow fallback, or legacy
/// viewport job).
pub fn count_full_parse() {
    FULL_PARSES.fetch_add(1, Ordering::Relaxed);
}

/// Count one incremental re-parse against a persisted tree.
pub fn count_incremental_parse() {
    INCREMENTAL_PARSES.fetch_add(1, Ordering::Relaxed);
}

pub fn full_parse_count() -> usize {
    FULL_PARSES.load(Ordering::Relaxed)
}

pub fn incremental_parse_count() -> usize {
    INCREMENTAL_PARSES.load(Ordering::Relaxed)
}

/// Read-and-reset convenience for acceptance tests.
pub fn take_parse_counts() -> (usize, usize) {
    (
        FULL_PARSES.swap(0, Ordering::Relaxed),
        INCREMENTAL_PARSES.swap(0, Ordering::Relaxed),
    )
}

pub fn reset_parse_counters() {
    FULL_PARSES.store(0, Ordering::Relaxed);
    INCREMENTAL_PARSES.store(0, Ordering::Relaxed);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counters_round_trip() {
        reset_parse_counters();
        assert_eq!(take_parse_counts(), (0, 0));
        count_full_parse();
        count_full_parse();
        count_incremental_parse();
        assert_eq!(take_parse_counts(), (2, 1));
        assert_eq!(full_parse_count(), 0);
    }
}
