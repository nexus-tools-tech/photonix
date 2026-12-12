//! EMA duration estimator (Scintilla `ActionDuration`, α = 0.25).

use std::time::Duration;

const ALPHA: f64 = 0.25;

#[derive(Debug, Clone, Copy, Default)]
pub struct ActionDuration {
    /// Exponential moving average of milliseconds per work unit (line / chunk).
    ms_per_unit: f64,
}

impl ActionDuration {
    pub fn record(&mut self, elapsed: Duration) {
        self.record_work(1, elapsed);
    }

    /// Record `units` of work that took `elapsed` (Scintilla AddSample).
    pub fn record_work(&mut self, units: usize, elapsed: Duration) {
        let units = units.max(1) as f64;
        let ms_per = (elapsed.as_secs_f64() * 1000.0) / units;
        if self.ms_per_unit <= 0.0 {
            self.ms_per_unit = ms_per;
        } else {
            self.ms_per_unit = ALPHA * ms_per + (1.0 - ALPHA) * self.ms_per_unit;
        }
    }

    pub fn estimate_ms(&self) -> f64 {
        self.ms_per_unit
    }

    /// How many units fit in `budget_ms` given the calibrated cost per unit.
    pub fn units_for_budget(&self, budget_ms: f64, _units_per_ms: f64) -> usize {
        self.units_for_budget_ms(budget_ms)
    }

    pub fn units_for_budget_ms(&self, budget_ms: f64) -> usize {
        if self.ms_per_unit <= 0.0 {
            return budget_ms.max(1.0) as usize;
        }
        (budget_ms / self.ms_per_unit).max(1.0) as usize
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn calibrates_units_from_samples() {
        let mut d = ActionDuration::default();
        d.record_work(10, Duration::from_millis(10));
        assert_eq!(d.units_for_budget_ms(20.0), 20);
        d.record_work(10, Duration::from_millis(10));
        assert!(d.units_for_budget_ms(5.0) >= 1);
    }
}
