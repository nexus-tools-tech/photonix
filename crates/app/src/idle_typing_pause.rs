//! Typing debounce for idle scheduler (plan §3.4 — 80ms input preemption).

use std::time::{Duration, Instant};

#[derive(Debug, Default)]
pub struct IdleTypingPause {
    pub paused_until: Option<Instant>,
    resume_gen: u64,
}

impl IdleTypingPause {
    pub const PAUSE_MS: u64 = 80;

    pub fn pause_duration() -> Duration {
        Duration::from_millis(Self::PAUSE_MS)
    }

    /// Arm pause after a buffer edit; returns generation for the resume timer.
    pub fn on_edit(&mut self) -> u64 {
        self.resume_gen = self.resume_gen.wrapping_add(1);
        self.paused_until = Some(Instant::now() + Self::pause_duration());
        self.resume_gen
    }

    /// Clear pause when the matching timer fires; returns false if superseded.
    pub fn try_clear_pause(&mut self, gen: u64) -> bool {
        if self.resume_gen != gen {
            return false;
        }
        self.paused_until = None;
        true
    }

    pub fn is_paused_at(&self, now: Instant) -> bool {
        self.paused_until.is_some_and(|until| now < until)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stale_resume_timer_is_ignored() {
        let mut pause = IdleTypingPause::default();
        let gen1 = pause.on_edit();
        let _gen2 = pause.on_edit();
        assert!(!pause.try_clear_pause(gen1));
        assert!(pause.paused_until.is_some());
    }

    #[test]
    fn current_resume_timer_clears_pause() {
        let mut pause = IdleTypingPause::default();
        let gen = pause.on_edit();
        assert!(pause.try_clear_pause(gen));
        assert!(pause.paused_until.is_none());
    }

    #[test]
    fn pause_clears_after_80ms_duration() {
        let mut pause = IdleTypingPause::default();
        let gen = pause.on_edit();
        assert!(pause.is_paused_at(Instant::now()));
        std::thread::sleep(IdleTypingPause::pause_duration() + Duration::from_millis(10));
        assert!(pause.try_clear_pause(gen));
        assert!(pause.paused_until.is_none());
    }
}
