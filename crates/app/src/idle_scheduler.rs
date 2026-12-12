//! Unified idle work scheduler (Scintilla SC_IDLESTYLING + ActionDuration discipline).
//!
//! Single queue, single estimator, dual-band budget — merged former idle dispatch
//! loops into one `IdleScheduler` (see `root.rs::poll_idle`).

use std::collections::VecDeque;

use photonix_core::ActionDuration;
use photonix_core::LanguageHint;

use crate::editor::MinimapBar;

const BUDGET_SCROLLING_MS: f64 = 5.0;
const BUDGET_IDLE_MS: f64 = 20.0;

pub fn idle_budget_duration(scrolling: bool) -> std::time::Duration {
    let ms = if scrolling {
        BUDGET_SCROLLING_MS
    } else {
        BUDGET_IDLE_MS
    };
    std::time::Duration::from_secs_f64(ms / 1000.0)
}

/// All time-sliced idle work, in one queue (proposal §3.4 "单一调度器").
#[derive(Debug, Clone)]
pub enum UnifiedIdleTask {
    Subtitle {
        version: u64,
        language: LanguageHint,
        next_line: usize,
    },
    Outline {
        version: u64,
        line: usize,
        partial: Vec<(usize, String)>,
    },
    MinimapBars {
        version: u64,
        next_line: usize,
        line_count: usize,
        max_line_len: usize,
        bars: Vec<MinimapBar>,
    },
    LineStats {
        version: u64,
        next_line: usize,
        line_count: usize,
        max_len: usize,
    },
    BracketMatch {
        version: u64,
        head: usize,
    },
    HighlightPatch {
        version: u64,
    },
    WordWrap {
        version: u64,
        next_line: usize,
        line_count: usize,
        max_chars: usize,
    },
    /// Large-file virtual minimap buckets (128 bars) — never built on paint path.
    VirtualMinimap {
        version: u64,
        next_bucket: usize,
        line_count: usize,
        bars: Vec<MinimapBar>,
    },
    /// Sidebar markdown preview re-parse (plan 三期 U4.3) — moved out of render.
    SidebarPreview {
        version: u64,
    },
    /// Center markdown preview line rebuild (plan 三期 U4.3) — moved out of render.
    #[allow(dead_code)]
    CenterPreview {
        version: u64,
        path: Option<std::path::PathBuf>,
    },
}

impl UnifiedIdleTask {
    fn kind(&self) -> &'static str {
        match self {
            Self::Subtitle { .. } => "subtitle",
            Self::Outline { .. } => "outline",
            Self::MinimapBars { .. } => "minimap",
            Self::LineStats { .. } => "line_stats",
            Self::BracketMatch { .. } => "bracket",
            Self::HighlightPatch { .. } => "highlight",
            Self::WordWrap { .. } => "word_wrap",
            Self::VirtualMinimap { .. } => "virtual_minimap",
            Self::SidebarPreview { .. } => "sidebar_preview",
            Self::CenterPreview { .. } => "center_preview",
        }
    }
}

pub struct IdleScheduler {
    tasks: VecDeque<UnifiedIdleTask>,
    estimator: ActionDuration,
    scrolling: bool,
    paused: bool,
}

impl IdleScheduler {
    pub fn new() -> Self {
        Self {
            tasks: VecDeque::new(),
            estimator: ActionDuration::default(),
            scrolling: false,
            paused: false,
        }
    }

    pub fn set_scrolling(&mut self, scrolling: bool) {
        self.scrolling = scrolling;
    }

    pub fn pause(&mut self) {
        self.paused = true;
    }

    pub fn resume(&mut self) {
        self.paused = false;
    }

    pub fn is_empty(&self) -> bool {
        self.tasks.is_empty()
    }

    pub fn clear(&mut self) {
        self.tasks.clear();
    }

    fn schedule(&mut self, kind: &'static str, task: UnifiedIdleTask) {
        self.tasks.retain(|t| t.kind() != kind);
        self.tasks.push_back(task);
    }

    pub fn schedule_subtitle(&mut self, version: u64, language: LanguageHint) {
        self.schedule(
            "subtitle",
            UnifiedIdleTask::Subtitle {
                version,
                language,
                next_line: 0,
            },
        );
    }

    pub fn schedule_outline(&mut self, version: u64) {
        self.schedule(
            "outline",
            UnifiedIdleTask::Outline {
                version,
                line: 0,
                partial: Vec::new(),
            },
        );
    }

    pub fn cancel_kind(&mut self, kind: &'static str) {
        self.tasks.retain(|t| t.kind() != kind);
    }

    pub fn cancel_minimap_tasks(&mut self) {
        self.cancel_kind("minimap");
        self.cancel_kind("virtual_minimap");
    }

    pub fn schedule_minimap_bars(&mut self, version: u64, line_count: usize) {
        self.cancel_kind("virtual_minimap");
        if self.minimap_bars_in_progress(version, line_count) {
            return;
        }
        self.tasks.retain(|t| t.kind() != "minimap");
        self.tasks.push_front(UnifiedIdleTask::MinimapBars {
            version,
            next_line: 0,
            line_count,
            max_line_len: 1,
            bars: Vec::with_capacity(line_count.min(128)),
        });
    }

    pub fn schedule_virtual_minimap(&mut self, version: u64, line_count: usize) {
        self.cancel_kind("minimap");
        if self.virtual_minimap_in_progress(version, line_count) {
            return;
        }
        let bucket_count = crate::editor::minimap_bar_count(line_count.max(1));
        self.tasks.retain(|t| t.kind() != "virtual_minimap");
        self.tasks.push_front(UnifiedIdleTask::VirtualMinimap {
            version,
            next_bucket: 0,
            line_count,
            bars: Vec::with_capacity(bucket_count),
        });
    }

    fn minimap_bars_in_progress(&self, version: u64, line_count: usize) -> bool {
        self.tasks.iter().any(|t| {
            matches!(
                t,
                UnifiedIdleTask::MinimapBars {
                    version: v,
                    line_count: lc,
                    ..
                } if *v == version && *lc == line_count
            )
        })
    }

    fn virtual_minimap_in_progress(&self, version: u64, line_count: usize) -> bool {
        self.tasks.iter().any(|t| {
            matches!(
                t,
                UnifiedIdleTask::VirtualMinimap {
                    version: v,
                    line_count: lc,
                    ..
                } if *v == version && *lc == line_count
            )
        })
    }

    pub fn schedule_line_stats(&mut self, version: u64, line_count: usize) {
        self.schedule(
            "line_stats",
            UnifiedIdleTask::LineStats {
                version,
                next_line: 0,
                line_count,
                max_len: 1,
            },
        );
    }

    pub fn schedule_bracket_match(&mut self, version: u64, head: usize) {
        self.schedule("bracket", UnifiedIdleTask::BracketMatch { version, head });
    }

    pub fn schedule_highlight_patch(&mut self, version: u64) {
        self.schedule("highlight", UnifiedIdleTask::HighlightPatch { version });
    }

    pub fn schedule_word_wrap(&mut self, version: u64, line_count: usize, max_chars: usize) {
        self.schedule(
            "word_wrap",
            UnifiedIdleTask::WordWrap {
                version,
                next_line: 0,
                line_count,
                max_chars,
            },
        );
    }

    pub fn schedule_sidebar_preview(&mut self, version: u64) {
        self.schedule(
            "sidebar_preview",
            UnifiedIdleTask::SidebarPreview { version },
        );
    }

    #[allow(dead_code)]
    pub fn schedule_center_preview(&mut self, version: u64, path: Option<std::path::PathBuf>) {
        self.schedule(
            "center_preview",
            UnifiedIdleTask::CenterPreview { version, path },
        );
    }

    pub fn pop_front(&mut self) -> Option<UnifiedIdleTask> {
        self.tasks.pop_front()
    }

    /// Dispatch one queued task slice under the active budget (plan §3.4 `step`).
    /// Returns `None` when the budget is exhausted or the queue is empty.
    /// `Some(true)` when the task finished; `Some(false)` when it must resume later.
    #[cfg(test)]
    pub fn step<F>(
        &mut self,
        lines: usize,
        budget: &IdleStepBudget,
        mut dispatch: F,
    ) -> Option<bool>
    where
        F: FnMut(&mut UnifiedIdleTask, usize) -> bool,
    {
        if Self::step_budget_exhausted(budget) {
            return None;
        }
        let mut task = self.pop_front()?;
        let slice_start = std::time::Instant::now();
        let done = dispatch(&mut task, lines);
        self.record_step_work(lines.max(1), slice_start.elapsed());
        if !done {
            self.push_front(task);
        }
        Some(done)
    }

    pub fn push_front(&mut self, task: UnifiedIdleTask) {
        self.tasks.push_front(task);
    }

    pub fn push_back(&mut self, task: UnifiedIdleTask) {
        self.tasks.push_back(task);
    }

    pub fn is_paused(&self) -> bool {
        self.paused
    }

    pub fn scrolling(&self) -> bool {
        self.scrolling
    }

    pub fn budget(&self) -> std::time::Duration {
        idle_budget_duration(self.scrolling)
    }

    /// Convert the current time budget into a line/chunk step count via EMA.
    pub fn lines_for_budget(&self) -> usize {
        let ms = if self.scrolling {
            BUDGET_SCROLLING_MS
        } else {
            BUDGET_IDLE_MS
        };
        self.estimator.units_for_budget_ms(ms).max(1)
    }

    /// Active step budget for one `poll_idle` slice (plan §3.4).
    pub fn begin_step_budget(&self) -> IdleStepBudget {
        IdleStepBudget {
            lines: self.lines_for_budget(),
            deadline: std::time::Instant::now() + self.budget(),
        }
    }

    pub fn step_budget_exhausted(budget: &IdleStepBudget) -> bool {
        std::time::Instant::now() >= budget.deadline
    }

    pub fn record_step_work(&mut self, units: usize, elapsed: std::time::Duration) {
        self.estimator.record_work(units.max(1), elapsed);
    }
}

/// Per-slice budget handed to idle task dispatch (Scintilla `step` discipline).
#[derive(Debug, Clone, Copy)]
pub struct IdleStepBudget {
    pub lines: usize,
    pub deadline: std::time::Instant,
}

impl Default for IdleScheduler {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn step_dispatches_task_slice() {
        let mut scheduler = IdleScheduler::new();
        scheduler.schedule_line_stats(1, 4);
        let budget = scheduler.begin_step_budget();
        let done = scheduler.step(budget.lines, &budget, |task, _lines| {
            if let UnifiedIdleTask::LineStats {
                next_line,
                line_count,
                ..
            } = task
            {
                *next_line = *line_count;
            }
            true
        });
        assert_eq!(done, Some(true));
        assert!(scheduler.is_empty());
    }

    #[test]
    fn step_budget_has_lines_and_deadline() {
        let scheduler = IdleScheduler::new();
        let budget = scheduler.begin_step_budget();
        assert!(budget.lines >= 1);
        assert!(!IdleScheduler::step_budget_exhausted(&budget));
        let mut scheduler = scheduler;
        scheduler.record_step_work(8, std::time::Duration::from_micros(200));
        assert!(scheduler.lines_for_budget() >= 1);
    }

    #[test]
    fn clear_and_pause_on_buffer_edit_pattern() {
        let mut scheduler = IdleScheduler::new();
        scheduler.schedule_line_stats(1, 1000);
        scheduler.schedule_bracket_match(1, 42);
        assert!(!scheduler.is_empty());
        scheduler.clear();
        scheduler.pause();
        assert!(scheduler.is_empty());
        assert!(scheduler.is_paused());
    }

    #[test]
    fn scrolling_idle_budget_is_tighter_than_idle() {
        assert_eq!(idle_budget_duration(true).as_millis(), 5);
        assert_eq!(idle_budget_duration(false).as_millis(), 20);
        assert!(idle_budget_duration(true) < idle_budget_duration(false));
    }

    #[test]
    fn schedule_minimap_cancels_virtual_minimap() {
        let mut scheduler = IdleScheduler::new();
        scheduler.schedule_virtual_minimap(1, 1000);
        scheduler.schedule_minimap_bars(2, 10);
        let task = scheduler.pop_front().unwrap();
        assert!(matches!(
            task,
            UnifiedIdleTask::MinimapBars { version: 2, .. }
        ));
        assert!(scheduler.is_empty());
    }

    #[test]
    fn cancel_minimap_tasks_drops_both_kinds() {
        let mut scheduler = IdleScheduler::new();
        scheduler.schedule_minimap_bars(1, 8);
        scheduler.schedule_line_stats(1, 8);
        scheduler.cancel_minimap_tasks();
        let task = scheduler.pop_front().unwrap();
        assert!(matches!(task, UnifiedIdleTask::LineStats { .. }));
        assert!(scheduler.is_empty());
    }

    #[test]
    fn reschedule_same_minimap_keeps_progress() {
        let mut scheduler = IdleScheduler::new();
        scheduler.schedule_minimap_bars(1, 200);
        let mut task = scheduler.pop_front().unwrap();
        if let UnifiedIdleTask::MinimapBars { next_line, .. } = &mut task {
            *next_line = 64;
        } else {
            panic!("expected minimap bars");
        }
        scheduler.push_front(task);
        scheduler.schedule_line_stats(1, 200);
        scheduler.schedule_minimap_bars(1, 200);
        let task = scheduler.pop_front().unwrap();
        match task {
            UnifiedIdleTask::MinimapBars {
                next_line, version, ..
            } => {
                assert_eq!(version, 1);
                assert_eq!(next_line, 64, "aux reschedule must not restart bird's-eye");
            }
            other => panic!("minimap must stay at front, got {other:?}"),
        }
    }

    #[test]
    fn reschedule_new_version_restarts_minimap() {
        let mut scheduler = IdleScheduler::new();
        scheduler.schedule_minimap_bars(1, 200);
        let mut task = scheduler.pop_front().unwrap();
        if let UnifiedIdleTask::MinimapBars { next_line, .. } = &mut task {
            *next_line = 64;
        }
        scheduler.push_front(task);
        scheduler.schedule_minimap_bars(2, 200);
        match scheduler.pop_front().unwrap() {
            UnifiedIdleTask::MinimapBars {
                version, next_line, ..
            } => {
                assert_eq!(version, 2);
                assert_eq!(next_line, 0);
            }
            other => panic!("expected restarted minimap, got {other:?}"),
        }
    }
}
