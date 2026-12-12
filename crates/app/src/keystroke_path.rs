//! Keystroke notify budget helpers (large-file performance plan section 1.6).
//!
//! `count_notify()` is incremented from the same paths as GPUI `cx.notify()` on
//! buffer edits (`EditorView::emit_buffer_edit`) and status chrome refresh
//! (`RootView::sync_status_bar_chrome` when the cache misses).

use crate::editor::EditorSignalSnapshot;
use crate::perf_counters::{count_notify, notify_count, reset_perf_counters};
pub use crate::root_invalidation::StatusBarCache;

/// Mirrors `EditorView::emit_buffer_edit` plus coalesced status-bar chrome refresh.
pub fn keystroke_notify_count_after_edit(
    signals_after: EditorSignalSnapshot,
    doc_dirty: bool,
    cache: &StatusBarCache,
) -> usize {
    reset_perf_counters();
    count_notify();
    if cache.needs_refresh(signals_after, doc_dirty, 0) {
        count_notify();
    }
    notify_count()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn editor_plus_status_refresh_at_most_two() {
        let cache = StatusBarCache::default();
        let signals = EditorSignalSnapshot {
            buffer_rev: 1,
            cursor_rev: 1,
            selection_rev: 0,
            dirty_rev: 1,
        };
        assert_eq!(keystroke_notify_count_after_edit(signals, false, &cache), 2);
    }

    #[test]
    fn coalesced_status_skips_second_notify() {
        let mut cache = StatusBarCache::default();
        let signals = EditorSignalSnapshot {
            buffer_rev: 1,
            cursor_rev: 1,
            selection_rev: 0,
            dirty_rev: 1,
        };
        cache.store("L".into(), "".into(), "R".into(), signals, false, 0);
        assert_eq!(keystroke_notify_count_after_edit(signals, false, &cache), 1);
    }
}
