//! Tracks which document lines need layout / shape recomputation.
//!
//! O(1) `any_dirty` / `is_all_dirty`; bitset for granular lines. When `all_dirty`
//! is set (e.g. after bulk load), `clear_line` materialises the bitset so shaped
//! lines can be cleared one-by-one without invalidating the whole cache.

#[derive(Debug, Clone, Default)]
pub struct DirtyLineTracker {
    line_count: usize,
    all_dirty: bool,
    /// Packed dirty bits (only used when `!all_dirty`).
    bits: Vec<u64>,
    dirty_count: usize,
    /// Structural edits shift line indices at/above this line — shape cache eviction only.
    layout_shift_from: Option<usize>,
}

impl DirtyLineTracker {
    fn word_index(line: usize) -> usize {
        line / 64
    }

    fn bit_mask(line: usize) -> u64 {
        1u64 << (line % 64)
    }

    fn ensure_bits(&mut self, line_count: usize) {
        self.line_count = line_count;
        let words = line_count.div_ceil(64);
        if self.bits.len() < words {
            self.bits.resize(words, 0);
        } else {
            self.bits.truncate(words);
        }
    }

    fn materialise_all_dirty(&mut self) {
        if !self.all_dirty {
            return;
        }
        self.all_dirty = false;
        self.ensure_bits(self.line_count);
        for word in &mut self.bits {
            *word = u64::MAX;
        }
        if let Some(last) = self.bits.last_mut() {
            let valid = self.line_count % 64;
            if valid != 0 {
                *last &= (1u64 << valid) - 1;
            }
        }
        self.dirty_count = self.line_count;
    }

    fn set_dirty(&mut self, line: usize) {
        let word = Self::word_index(line);
        let mask = Self::bit_mask(line);
        if word < self.bits.len() && self.bits[word] & mask == 0 {
            self.bits[word] |= mask;
            self.dirty_count += 1;
        }
    }

    fn clear_dirty_bit(&mut self, line: usize) {
        let word = Self::word_index(line);
        let mask = Self::bit_mask(line);
        if word < self.bits.len() && self.bits[word] & mask != 0 {
            self.bits[word] &= !mask;
            self.dirty_count = self.dirty_count.saturating_sub(1);
        }
    }

    pub fn mark_range(&mut self, start_line: usize, end_line: usize, line_count: usize) {
        self.line_count = line_count;
        if line_count == 0 {
            self.all_dirty = true;
            self.bits.clear();
            self.dirty_count = 0;
            return;
        }
        if self.all_dirty {
            return;
        }
        self.ensure_bits(line_count);
        let start = start_line.min(line_count.saturating_sub(1));
        let end = end_line.min(line_count.saturating_sub(1));
        for line in start..=end {
            self.set_dirty(line);
        }
    }

    pub fn mark_all(&mut self) {
        self.all_dirty = true;
        self.bits.clear();
        self.dirty_count = self.line_count;
        self.layout_shift_from = None;
    }

    /// Record that line indices at/above `from_line` shifted (insert/delete line break).
    pub fn mark_layout_shift_from(&mut self, from_line: usize) {
        self.layout_shift_from = Some(
            self.layout_shift_from
                .map_or(from_line, |w| w.min(from_line)),
        );
    }

    pub fn layout_shift_from(&self) -> Option<usize> {
        self.layout_shift_from
    }

    pub fn clear_layout_shift(&mut self) {
        self.layout_shift_from = None;
    }

    pub fn clear_line(&mut self, line: usize) {
        if self.all_dirty {
            self.materialise_all_dirty();
        }
        if line < self.line_count {
            self.clear_dirty_bit(line);
        }
    }

    pub fn clear_all(&mut self) {
        self.all_dirty = false;
        self.bits.clear();
        self.dirty_count = 0;
        self.layout_shift_from = None;
    }

    pub fn is_dirty(&self, line: usize) -> bool {
        if self.all_dirty {
            return true;
        }
        if line >= self.line_count {
            return true;
        }
        let word = Self::word_index(line);
        let mask = Self::bit_mask(line);
        word < self.bits.len() && self.bits[word] & mask != 0
    }

    pub fn is_all_dirty(&self) -> bool {
        self.all_dirty
    }

    pub fn any_dirty(&self) -> bool {
        self.all_dirty || self.dirty_count > 0
    }

    pub fn resize(&mut self, line_count: usize) {
        self.line_count = line_count;
        if self.all_dirty {
            self.dirty_count = line_count;
            return;
        }
        let old_words = self.bits.len();
        self.ensure_bits(line_count);
        if self.bits.len() > old_words {
            for word in &mut self.bits[old_words..] {
                *word = 0;
            }
            self.dirty_count = self.bits.iter().map(|w| w.count_ones() as usize).sum();
        } else if self.bits.len() < old_words {
            self.dirty_count = self.bits.iter().map(|w| w.count_ones() as usize).sum();
        }
    }

    pub fn dirty_line_indices(&self) -> Vec<usize> {
        if self.all_dirty {
            return Vec::new();
        }
        let mut out = Vec::new();
        self.for_each_dirty_line(|line| out.push(line));
        out
    }

    /// Iterate dirty lines without allocating (granular mode only).
    /// In `all_dirty` mode this yields nothing — callers must check
    /// [`Self::is_all_dirty`] first.
    pub fn for_each_dirty_line(&self, mut f: impl FnMut(usize)) {
        if self.all_dirty {
            return;
        }
        for (word_idx, &word) in self.bits.iter().enumerate() {
            let mut w = word;
            let base = word_idx * 64;
            while w != 0 {
                let bit = w.trailing_zeros() as usize;
                let line = base + bit;
                if line < self.line_count {
                    f(line);
                }
                w &= w - 1;
            }
        }
    }

    pub fn line_count(&self) -> usize {
        self.line_count
    }

    /// Cheap stamp for prepaint cache keys (avoids coupling to buffer version).
    pub fn fingerprint(&self) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        self.line_count.hash(&mut hasher);
        self.all_dirty.hash(&mut hasher);
        self.dirty_count.hash(&mut hasher);
        self.layout_shift_from().hash(&mut hasher);
        for idx in self.dirty_line_indices().iter().take(16) {
            idx.hash(&mut hasher);
        }
        hasher.finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clear_line_after_mark_all_enables_granular_tracking() {
        let mut dirty = DirtyLineTracker::default();
        dirty.resize(10);
        dirty.mark_all();
        assert!(dirty.is_all_dirty());
        dirty.clear_line(3);
        assert!(!dirty.is_all_dirty());
        assert!(!dirty.is_dirty(3));
        assert!(dirty.is_dirty(4));
        assert!(dirty.any_dirty());
    }

    #[test]
    fn any_dirty_is_constant_time() {
        let mut dirty = DirtyLineTracker::default();
        dirty.resize(100_000);
        dirty.mark_all();
        assert!(dirty.any_dirty());
        dirty.clear_line(0);
        assert!(dirty.any_dirty());
        dirty.clear_all();
        assert!(!dirty.any_dirty());
    }

    #[test]
    fn mark_range_sets_bits() {
        let mut dirty = DirtyLineTracker::default();
        dirty.mark_range(2, 4, 10);
        assert!(dirty.is_dirty(2));
        assert!(dirty.is_dirty(4));
        assert!(!dirty.is_dirty(1));
    }

    #[test]
    fn layout_shift_does_not_mark_tail_bits() {
        let mut dirty = DirtyLineTracker::default();
        dirty.resize(100);
        dirty.mark_range(50, 51, 100);
        dirty.mark_layout_shift_from(51);
        assert!(dirty.is_dirty(50));
        assert!(dirty.is_dirty(51));
        assert!(!dirty.is_dirty(99));
        assert_eq!(dirty.layout_shift_from(), Some(51));
    }
}
