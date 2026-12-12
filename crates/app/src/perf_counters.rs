//! Dev-profile acceptance counters for SLA anchors (docs/大文件性能改造方案.md §验收).
//!
//! These are cheap atomics that let tests and perf logs assert the two
//! proposal invariants:
//!   - pure cursor movement → `SHAPE_MISSES` stays 0 (line shapes are cached,
//!     so no `shape_line` work is done when the buffer text is unchanged);
//!   - one keystroke → `NOTIFIES` ≤ 2 (notify storm convergence, Phase 1.6);
//!   - hot-path typing → `MATERIALIZATIONS` stays 0 (Phase 2.4).
//!
//! Both counters are incremented from the editor hot paths and are exported
//! so integration tests / the perf bench can read-and-reset them.

use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};

static SHAPE_MISSES: AtomicUsize = AtomicUsize::new(0);
static NOTIFIES: AtomicUsize = AtomicUsize::new(0);
static MATERIALIZATIONS: AtomicUsize = AtomicUsize::new(0);
static PREPAINT_MS: AtomicUsize = AtomicUsize::new(0);
static PAINT_MS: AtomicUsize = AtomicUsize::new(0);
static FRAME_ID: AtomicUsize = AtomicUsize::new(0);
static INPUT_TO_PREPAINT_MS: AtomicUsize = AtomicUsize::new(0);
static PREPAINT_TO_PAINT_MS: AtomicUsize = AtomicUsize::new(0);

// --- Markdown Preview Performance Counters (docs/Markdown预览性能方案.md §10) ---
static PREVIEW_ENTITY_RENDERS: AtomicUsize = AtomicUsize::new(0);
static PREVIEW_PARSE_CALLS: AtomicUsize = AtomicUsize::new(0);
static PREVIEW_LAYOUT_BLOCKS: AtomicUsize = AtomicUsize::new(0);
static PREVIEW_SHAPE_LINES: AtomicUsize = AtomicUsize::new(0);
static PREVIEW_FRAME_US: AtomicUsize = AtomicUsize::new(0);

/// Per-frame shape-key stamp cost histogram (plan Kate Phase K0 0.2).
/// Buckets are powers of two in nanoseconds: `[0,32) [32,64) [64,128) …
/// [4096,∞)` — after Phase K1 the stamps are O(1) array reads, so healthy
/// frames must land entirely in bucket 0/1.
static STAMP_BUCKETS: [AtomicUsize; 8] = [
    AtomicUsize::new(0),
    AtomicUsize::new(0),
    AtomicUsize::new(0),
    AtomicUsize::new(0),
    AtomicUsize::new(0),
    AtomicUsize::new(0),
    AtomicUsize::new(0),
    AtomicUsize::new(0),
];
static STAMP_TOTAL_NS: AtomicU64 = AtomicU64::new(0);
static STAMP_SAMPLES: AtomicUsize = AtomicUsize::new(0);

/// StyleId palette lookups on the runs hot path (plan Kate Phase K0 0.2 —
/// proves `colors[style_id]` stays O(1); a regression to string hashing would
/// show up as a spike paired with shape-miss latency).
static STYLE_QUERIES: AtomicUsize = AtomicUsize::new(0);

/// Count one line-shape computation (prepaint cache miss → `shape_line` call).
pub fn count_shape_miss() {
    SHAPE_MISSES.fetch_add(1, Ordering::Relaxed);
}

/// Count one `cx.notify()` on the keystroke/buffer-change path.
pub fn count_notify() {
    NOTIFIES.fetch_add(1, Ordering::Relaxed);
}

/// Count one full-buffer `String` materialization on a hot path.
pub fn count_materialization() {
    MATERIALIZATIONS.fetch_add(1, Ordering::Relaxed);
}

/// Total line-shape misses since the last `reset_perf_counters`.
pub fn shape_miss_count() -> usize {
    SHAPE_MISSES.load(Ordering::Relaxed)
}

/// Total notifies counted since the last `reset_perf_counters`.
pub fn notify_count() -> usize {
    NOTIFIES.load(Ordering::Relaxed)
}

/// Total full-text materializations since the last `reset_perf_counters`.
pub fn materialization_count() -> usize {
    MATERIALIZATIONS.load(Ordering::Relaxed)
}

/// Reset all counters (used by tests before simulating an interaction).
pub fn record_prepaint_ms(ms: usize) {
    PREPAINT_MS.store(ms, Ordering::Relaxed);
}

pub fn record_paint_ms(ms: usize) {
    PAINT_MS.store(ms, Ordering::Relaxed);
}

pub fn prepaint_ms() -> usize {
    PREPAINT_MS.load(Ordering::Relaxed)
}

pub fn paint_ms() -> usize {
    PAINT_MS.load(Ordering::Relaxed)
}

pub fn bump_frame_id() -> usize {
    FRAME_ID.fetch_add(1, Ordering::Relaxed) + 1
}

pub fn frame_id() -> usize {
    FRAME_ID.load(Ordering::Relaxed)
}

pub fn record_input_to_prepaint_ms(ms: usize) {
    INPUT_TO_PREPAINT_MS.store(ms, Ordering::Relaxed);
}

pub fn record_prepaint_to_paint_ms(ms: usize) {
    PREPAINT_TO_PAINT_MS.store(ms, Ordering::Relaxed);
}

pub fn input_to_prepaint_ms() -> usize {
    INPUT_TO_PREPAINT_MS.load(Ordering::Relaxed)
}

pub fn prepaint_to_paint_ms() -> usize {
    PREPAINT_TO_PAINT_MS.load(Ordering::Relaxed)
}

pub fn reset_perf_counters() {
    SHAPE_MISSES.store(0, Ordering::Relaxed);
    NOTIFIES.store(0, Ordering::Relaxed);
    MATERIALIZATIONS.store(0, Ordering::Relaxed);
    PREPAINT_MS.store(0, Ordering::Relaxed);
    PAINT_MS.store(0, Ordering::Relaxed);
    FRAME_ID.store(0, Ordering::Relaxed);
    INPUT_TO_PREPAINT_MS.store(0, Ordering::Relaxed);
    PREPAINT_TO_PAINT_MS.store(0, Ordering::Relaxed);
    for bucket in STAMP_BUCKETS.iter() {
        bucket.store(0, Ordering::Relaxed);
    }
    STAMP_TOTAL_NS.store(0, Ordering::Relaxed);
    STAMP_SAMPLES.store(0, Ordering::Relaxed);
    STYLE_QUERIES.store(0, Ordering::Relaxed);
    UI_INTERACTIONS.store(0, Ordering::Relaxed);
    UI_THREAD_IO_BYTES.store(0, Ordering::Relaxed);
    ROOT_RENDERS.store(0, Ordering::Relaxed);
    CHROME_COLLATERAL_RENDERS.store(0, Ordering::Relaxed);
    CHAT_MESSAGE_CLONES.store(0, Ordering::Relaxed);
    PREVIEW_ENTITY_RENDERS.store(0, Ordering::Relaxed);
    PREVIEW_PARSE_CALLS.store(0, Ordering::Relaxed);
    PREVIEW_LAYOUT_BLOCKS.store(0, Ordering::Relaxed);
    PREVIEW_SHAPE_LINES.store(0, Ordering::Relaxed);
    PREVIEW_FRAME_US.store(0, Ordering::Relaxed);
}

/// Read-and-reset convenience for perf logs.
pub fn take_notify_count() -> usize {
    NOTIFIES.swap(0, Ordering::Relaxed)
}

/// Read-and-reset convenience for perf logs.
pub fn take_shape_miss_count() -> usize {
    SHAPE_MISSES.swap(0, Ordering::Relaxed)
}

/// Read-and-reset convenience for perf logs.
pub fn take_materialization_count() -> usize {
    MATERIALIZATIONS.swap(0, Ordering::Relaxed)
}

// --- Phase K0 measurement extensions (docs/Kate对标大文件优化方案.md §Phase K0) ---

/// Record one shape-key stamp measurement (both stamps of a visible line,
/// measured together) in nanoseconds.
pub fn record_stamp_query_ns(ns: u64) {
    let bucket = match ns {
        0..=31 => 0,
        32..=63 => 1,
        64..=127 => 2,
        128..=255 => 3,
        256..=511 => 4,
        512..=1023 => 5,
        1024..=4095 => 6,
        _ => 7,
    };
    STAMP_BUCKETS[bucket].fetch_add(1, Ordering::Relaxed);
    STAMP_TOTAL_NS.fetch_add(ns, Ordering::Relaxed);
    STAMP_SAMPLES.fetch_add(1, Ordering::Relaxed);
}

/// Snapshot of the stamp-cost histogram (bucket i = `[32^?…)` ranges above).
pub fn stamp_histogram() -> [usize; 8] {
    [
        STAMP_BUCKETS[0].load(Ordering::Relaxed),
        STAMP_BUCKETS[1].load(Ordering::Relaxed),
        STAMP_BUCKETS[2].load(Ordering::Relaxed),
        STAMP_BUCKETS[3].load(Ordering::Relaxed),
        STAMP_BUCKETS[4].load(Ordering::Relaxed),
        STAMP_BUCKETS[5].load(Ordering::Relaxed),
        STAMP_BUCKETS[6].load(Ordering::Relaxed),
        STAMP_BUCKETS[7].load(Ordering::Relaxed),
    ]
}

/// Mean stamp cost in ns (0 when no samples).
pub fn stamp_mean_ns() -> u64 {
    let samples = STAMP_SAMPLES.load(Ordering::Relaxed);
    if samples == 0 {
        return 0;
    }
    STAMP_TOTAL_NS.load(Ordering::Relaxed) / samples as u64
}

pub fn take_stamp_histogram() -> ([usize; 8], u64, usize) {
    let hist = [
        STAMP_BUCKETS[0].swap(0, Ordering::Relaxed),
        STAMP_BUCKETS[1].swap(0, Ordering::Relaxed),
        STAMP_BUCKETS[2].swap(0, Ordering::Relaxed),
        STAMP_BUCKETS[3].swap(0, Ordering::Relaxed),
        STAMP_BUCKETS[4].swap(0, Ordering::Relaxed),
        STAMP_BUCKETS[5].swap(0, Ordering::Relaxed),
        STAMP_BUCKETS[6].swap(0, Ordering::Relaxed),
        STAMP_BUCKETS[7].swap(0, Ordering::Relaxed),
    ];
    (
        hist,
        STAMP_TOTAL_NS.swap(0, Ordering::Relaxed),
        STAMP_SAMPLES.swap(0, Ordering::Relaxed),
    )
}

/// Count one StyleId palette lookup (`palette_color`) on the runs hot path.
pub fn count_style_query() {
    STYLE_QUERIES.fetch_add(1, Ordering::Relaxed);
}

pub fn style_query_count() -> usize {
    STYLE_QUERIES.load(Ordering::Relaxed)
}

pub fn take_style_query_count() -> usize {
    STYLE_QUERIES.swap(0, Ordering::Relaxed)
}

// --- Phase U0 measurement extensions (docs/UI交互响应性优化方案.md §Phase U0) ---

/// UI interactions observed (menu toggles, tab ops, button presses, drags).
static UI_INTERACTIONS: AtomicUsize = AtomicUsize::new(0);
/// Bytes synchronously read/written on the UI thread (session/config IO).
/// Contract after Phase U2: stays 0 except the explicit quit-time flush.
static UI_THREAD_IO_BYTES: AtomicUsize = AtomicUsize::new(0);
/// Full `RootView::render` executions (the whole-app broadcast tax).
static ROOT_RENDERS: AtomicUsize = AtomicUsize::new(0);
/// Chrome-entity renders observed while their entity was NOT dirtied by
/// itself (i.e. re-rendered as collateral of a root broadcast).
/// Contract after Phase U1: ~0 for menu/drag/button interactions.
static CHROME_COLLATERAL_RENDERS: AtomicUsize = AtomicUsize::new(0);
/// Deep clones of the chat message list (drag-path contract: 0 per move).
static CHAT_MESSAGE_CLONES: AtomicUsize = AtomicUsize::new(0);

pub fn count_ui_interaction() {
    UI_INTERACTIONS.fetch_add(1, Ordering::Relaxed);
}

pub fn ui_interaction_count() -> usize {
    UI_INTERACTIONS.load(Ordering::Relaxed)
}

pub fn count_ui_thread_io(bytes: usize) {
    UI_THREAD_IO_BYTES.fetch_add(bytes, Ordering::Relaxed);
}

pub fn ui_thread_io_bytes() -> usize {
    UI_THREAD_IO_BYTES.load(Ordering::Relaxed)
}

pub fn take_ui_thread_io_bytes() -> usize {
    UI_THREAD_IO_BYTES.swap(0, Ordering::Relaxed)
}

pub fn count_root_render() {
    ROOT_RENDERS.fetch_add(1, Ordering::Relaxed);
}

pub fn root_render_count() -> usize {
    ROOT_RENDERS.load(Ordering::Relaxed)
}

pub fn count_chrome_collateral_render() {
    CHROME_COLLATERAL_RENDERS.fetch_add(1, Ordering::Relaxed);
}

pub fn chrome_collateral_render_count() -> usize {
    CHROME_COLLATERAL_RENDERS.load(Ordering::Relaxed)
}

pub fn count_chat_message_clone(len: usize) {
    if len > 0 {
        CHAT_MESSAGE_CLONES.fetch_add(1, Ordering::Relaxed);
    }
}

pub fn chat_message_clone_count() -> usize {
    CHAT_MESSAGE_CLONES.load(Ordering::Relaxed)
}

// --- Preview Perf Counters (docs/Markdown预览性能方案.md §10) ---

pub fn count_preview_entity_render() {
    PREVIEW_ENTITY_RENDERS.fetch_add(1, Ordering::Relaxed);
}

pub fn count_preview_parse_call() {
    PREVIEW_PARSE_CALLS.fetch_add(1, Ordering::Relaxed);
}

pub fn count_preview_layout_blocks(n: usize) {
    PREVIEW_LAYOUT_BLOCKS.fetch_add(n, Ordering::Relaxed);
}

pub fn count_preview_shape_lines(n: usize) {
    PREVIEW_SHAPE_LINES.fetch_add(n, Ordering::Relaxed);
}

pub fn record_preview_frame_us(us: usize) {
    PREVIEW_FRAME_US.store(us, Ordering::Relaxed);
}

pub fn preview_entity_renders() -> usize {
    PREVIEW_ENTITY_RENDERS.load(Ordering::Relaxed)
}

pub fn preview_parse_calls() -> usize {
    PREVIEW_PARSE_CALLS.load(Ordering::Relaxed)
}

pub fn preview_layout_blocks() -> usize {
    PREVIEW_LAYOUT_BLOCKS.load(Ordering::Relaxed)
}

pub fn preview_shape_lines() -> usize {
    PREVIEW_SHAPE_LINES.load(Ordering::Relaxed)
}

pub fn preview_frame_us() -> usize {
    PREVIEW_FRAME_US.load(Ordering::Relaxed)
}

pub fn take_preview_parse_calls() -> usize {
    PREVIEW_PARSE_CALLS.swap(0, Ordering::Relaxed)
}

pub fn take_preview_entity_renders() -> usize {
    PREVIEW_ENTITY_RENDERS.swap(0, Ordering::Relaxed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counters_round_trip() {
        reset_perf_counters();
        assert_eq!(shape_miss_count(), 0);
        assert_eq!(notify_count(), 0);
        assert_eq!(materialization_count(), 0);
        count_shape_miss();
        count_notify();
        count_notify();
        count_materialization();
        assert_eq!(shape_miss_count(), 1);
        assert_eq!(notify_count(), 2);
        assert_eq!(materialization_count(), 1);
        assert_eq!(take_notify_count(), 2);
        assert_eq!(take_shape_miss_count(), 1);
        assert_eq!(take_materialization_count(), 1);
        assert_eq!(notify_count(), 0);
    }

    #[test]
    fn keystroke_notify_budget_contract() {
        reset_perf_counters();
        count_notify();
        assert!(
            notify_count() <= 2,
            "single edit path must stay within SLA ≤2"
        );
    }

    #[test]
    fn keystroke_materialization_zero_contract() {
        reset_perf_counters();
        assert_eq!(materialization_count(), 0);
    }

    #[test]
    fn stamp_histogram_buckets_and_reset() {
        reset_perf_counters();
        record_stamp_query_ns(10);
        record_stamp_query_ns(40);
        record_stamp_query_ns(200);
        record_stamp_query_ns(9_999);
        let hist = stamp_histogram();
        assert_eq!(hist[0], 1);
        assert_eq!(hist[1], 1);
        assert_eq!(hist[3], 1);
        assert_eq!(hist[7], 1);
        assert!(stamp_mean_ns() > 0);
        let (_, total, samples) = take_stamp_histogram();
        assert_eq!(samples, 4);
        assert!(total >= 10 + 40 + 200 + 9_999 - 3); // integer division slack
        assert_eq!(stamp_histogram(), [0; 8]);
    }

    #[test]
    fn style_query_counter_round_trip() {
        reset_perf_counters();
        count_style_query();
        count_style_query();
        assert_eq!(take_style_query_count(), 2);
        assert_eq!(style_query_count(), 0);
    }

    #[test]
    fn ui_interaction_counters_round_trip() {
        reset_perf_counters();
        count_ui_interaction();
        count_ui_interaction();
        count_root_render();
        count_chrome_collateral_render();
        count_chat_message_clone(0); // empty histories must not count
        assert_eq!(ui_interaction_count(), 2);
        assert_eq!(root_render_count(), 1);
        assert_eq!(chrome_collateral_render_count(), 1);
        assert_eq!(chat_message_clone_count(), 0);
        count_chat_message_clone(5);
        assert_eq!(chat_message_clone_count(), 1);
        reset_perf_counters();
        assert_eq!(ui_interaction_count(), 0);
        assert_eq!(root_render_count(), 0);
        assert_eq!(chrome_collateral_render_count(), 0);
        assert_eq!(chat_message_clone_count(), 0);
    }

    /// Contract (docs/UI交互响应性优化方案.md §第八部分): the UI thread performs
    /// zero synchronous session/config IO on interaction paths. Only the
    /// explicit quit-time flush may write, and it does not go through this
    /// counter.
    #[test]
    fn preview_counters_round_trip() {
        reset_perf_counters();
        assert_eq!(preview_entity_renders(), 0);
        assert_eq!(preview_parse_calls(), 0);
        assert_eq!(preview_layout_blocks(), 0);
        assert_eq!(preview_shape_lines(), 0);
        assert_eq!(preview_frame_us(), 0);

        count_preview_entity_render();
        count_preview_parse_call();
        count_preview_parse_call();
        count_preview_layout_blocks(12);
        count_preview_shape_lines(42);
        record_preview_frame_us(1500);

        assert_eq!(preview_entity_renders(), 1);
        assert_eq!(preview_parse_calls(), 2);
        assert_eq!(preview_layout_blocks(), 12);
        assert_eq!(preview_shape_lines(), 42);
        assert_eq!(preview_frame_us(), 1500);

        assert_eq!(take_preview_parse_calls(), 2);
        assert_eq!(preview_parse_calls(), 0);
        assert_eq!(take_preview_entity_renders(), 1);
        assert_eq!(preview_entity_renders(), 0);

        reset_perf_counters();
        assert_eq!(preview_layout_blocks(), 0);
        assert_eq!(preview_shape_lines(), 0);
        assert_eq!(preview_frame_us(), 0);
    }

    #[test]
    fn ui_thread_io_zero_contract() {
        reset_perf_counters();
        count_ui_thread_io(128);
        assert_eq!(take_ui_thread_io_bytes(), 128);
        assert_eq!(take_ui_thread_io_bytes(), 0);
    }
}
