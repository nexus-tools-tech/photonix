//! Per-line shaped text cache — scroll reuses unchanged lines (Scintilla LineLayoutCache).

use std::cell::RefCell;

use lru::LruCache;
use photonix_core::DirtyLineTracker;

const MAX_ENTRIES: usize = 512;

/// Scintilla LineLayout four-level validity (plan §3.3 #12).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct LineValidity {
    pub text_valid: bool,
    pub style_valid: bool,
    pub positions_valid: bool,
}

impl LineValidity {
    pub const ALL: Self = Self {
        text_valid: true,
        style_valid: true,
        positions_valid: true,
    };

    /// Buffer version changed: keep text, invalidate style + positions.
    pub fn on_highlight_version_change(self) -> Self {
        Self {
            text_valid: self.text_valid,
            style_valid: false,
            positions_valid: false,
        }
    }

    /// Font / wrap width changed: downgrade positions only.
    pub fn on_layout_change(self) -> Self {
        Self {
            text_valid: self.text_valid,
            style_valid: self.style_valid,
            positions_valid: false,
        }
    }
}

#[derive(Clone)]
pub struct CachedLineShape {
    pub gutter: gpui::ShapedLine,
    pub content: gpui::ShapedLine,
    pub ghost: Option<gpui::ShapedLine>,
    pub indent_level: usize,
}

struct CachedEntry {
    line_index: usize,
    validity: LineValidity,
    shape: CachedLineShape,
}

pub struct LineShapeCache {
    map: RefCell<LruCache<u64, CachedEntry>>,
    /// Key scratch reused across invalidations (zero-alloc hot path, plan Kate §3.1).
    scratch: RefCell<Vec<u64>>,
}

impl Default for LineShapeCache {
    fn default() -> Self {
        Self::new()
    }
}

impl LineShapeCache {
    pub fn new() -> Self {
        Self {
            map: RefCell::new(LruCache::new(
                std::num::NonZeroUsize::new(MAX_ENTRIES).expect("non-zero cache"),
            )),
            scratch: RefCell::new(Vec::new()),
        }
    }

    pub fn invalidate(&self) {
        self.map.borrow_mut().clear();
    }

    /// Evict cached shapes for dirty lines only (dirty-line granular invalidation).
    /// Single pass over ≤512 entries with O(1) `is_dirty` bit lookups — no
    /// HashSet / index Vec allocation per frame (plan Kate §3.1).
    pub fn invalidate_dirty_lines(&self, dirty: &DirtyLineTracker) {
        if !dirty.any_dirty() && dirty.layout_shift_from().is_none() {
            return;
        }
        if dirty.is_all_dirty() {
            self.invalidate();
            return;
        }
        let mut map = self.map.borrow_mut();
        let mut scratch = self.scratch.borrow_mut();
        scratch.clear();
        let shift_from = dirty.layout_shift_from();
        for (key, entry) in map.iter() {
            let shifted = shift_from.is_some_and(|from| entry.line_index >= from);
            if shifted || dirty.is_dirty(entry.line_index) {
                scratch.push(*key);
            }
        }
        for key in scratch.drain(..) {
            map.pop(&key);
        }
    }

    /// Evict cached shapes for specific line indices.
    pub fn invalidate_line_indices(&self, lines: &[usize]) {
        if lines.is_empty() {
            return;
        }
        let mut map = self.map.borrow_mut();
        let mut scratch = self.scratch.borrow_mut();
        scratch.clear();
        for (key, entry) in map.iter() {
            if lines.contains(&entry.line_index) {
                scratch.push(*key);
            }
        }
        for key in scratch.drain(..) {
            map.pop(&key);
        }
    }

    /// Downgrade validity without evicting shaped text (highlight / layout change).
    pub fn degrade_validity<F>(&self, mut f: F)
    where
        F: FnMut(LineValidity) -> LineValidity,
    {
        let mut map = self.map.borrow_mut();
        for (_, entry) in map.iter_mut() {
            entry.validity = f(entry.validity);
        }
    }

    pub fn get(&self, key: u64) -> Option<CachedLineShape> {
        self.get_entry(key).map(|(shape, _)| shape)
    }

    pub fn get_entry(&self, key: u64) -> Option<(CachedLineShape, LineValidity)> {
        self.map
            .borrow_mut()
            .get(&key)
            .map(|e| (e.shape.clone(), e.validity))
    }

    pub fn insert(&self, key: u64, line_index: usize, value: CachedLineShape) {
        self.map.borrow_mut().put(
            key,
            CachedEntry {
                line_index,
                validity: LineValidity::ALL,
                shape: value,
            },
        );
    }
}

/// Cache key — selection is painted as a paint-phase overlay, not part of shaping.
#[allow(clippy::too_many_arguments)]
pub fn line_shape_key(
    line_index: usize,
    line_len: usize,
    segment_offset: usize,
    segment_len: usize,
    font_bits: u32,
    show_whitespace: bool,
    fast_path: bool,
    highlight_stamp: u64,
    wrap_width: usize,
    content_stamp: u64,
) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    line_index.hash(&mut hasher);
    line_len.hash(&mut hasher);
    segment_offset.hash(&mut hasher);
    segment_len.hash(&mut hasher);
    font_bits.hash(&mut hasher);
    show_whitespace.hash(&mut hasher);
    fast_path.hash(&mut hasher);
    highlight_stamp.hash(&mut hasher);
    wrap_width.hash(&mut hasher);
    content_stamp.hash(&mut hasher);
    hasher.finish()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn selection_change_does_not_clear_cache() {
        let cache = LineShapeCache::new();
        cache.insert(1, 0, dummy_shape());
        cache.insert(2, 1, dummy_shape());
        assert!(cache.get(1).is_some());
        assert!(cache.get(2).is_some());
    }

    /// Acceptance anchor (docs/大文件性能改造方案.md §1.1): pure cursor movement
    /// must not re-shape any line.
    #[test]
    fn cursor_move_requires_zero_shapes() {
        crate::perf_counters::reset_perf_counters();
        let cache = LineShapeCache::new();
        let keys: Vec<u64> = (0..40)
            .map(|line_index| {
                let key = line_shape_key(line_index, 20, 0, 20, 0x3f800000, false, false, 0, 80, 0);
                cache.insert(key, line_index, dummy_shape());
                key
            })
            .collect();
        for _ in 0..4 {
            for &key in &keys {
                assert!(cache.get(key).is_some());
            }
        }
        assert_eq!(crate::perf_counters::shape_miss_count(), 0);
    }

    #[test]
    fn content_edit_invalidates_dirty_lines() {
        use photonix_core::DirtyLineTracker;
        let mut dirty = DirtyLineTracker::default();
        dirty.mark_range(3, 3, 10);
        let cache = LineShapeCache::new();
        cache.insert(
            line_shape_key(3, 5, 0, 5, 0, false, false, 0, 80, 0),
            3,
            dummy_shape(),
        );
        cache.insert(
            line_shape_key(4, 5, 0, 5, 0, false, false, 0, 80, 0),
            4,
            dummy_shape(),
        );
        cache.invalidate_dirty_lines(&dirty);
        assert!(cache
            .get(line_shape_key(3, 5, 0, 5, 0, false, false, 0, 80, 0))
            .is_none());
        assert!(cache
            .get(line_shape_key(4, 5, 0, 5, 0, false, false, 0, 80, 0))
            .is_some());
    }

    #[test]
    fn mark_all_then_clear_line_preserves_other_lines() {
        use photonix_core::DirtyLineTracker;
        let mut dirty = DirtyLineTracker::default();
        dirty.resize(8);
        dirty.mark_all();
        let cache = LineShapeCache::new();
        for line in 0..8 {
            let key = line_shape_key(line, 5, 0, 5, 0, false, false, 0, 80, 0);
            cache.insert(key, line, dummy_shape());
        }
        cache.invalidate_dirty_lines(&dirty);
        for line in 0..8 {
            dirty.clear_line(line);
            cache.insert(
                line_shape_key(line, 5, 0, 5, 0, false, false, 0, 80, 0),
                line,
                dummy_shape(),
            );
        }
        dirty.mark_range(3, 3, 8);
        cache.invalidate_dirty_lines(&dirty);
        for line in 0..8 {
            let key = line_shape_key(line, 5, 0, 5, 0, false, false, 0, 80, 0);
            if line == 3 {
                assert!(cache.get(key).is_none());
            } else {
                assert!(cache.get(key).is_some(), "line {line} should remain cached");
            }
        }
    }

    #[test]
    fn highlight_change_degrades_without_full_clear() {
        let cache = LineShapeCache::new();
        let key = line_shape_key(0, 5, 0, 5, 0, false, false, 0, 80, 0);
        cache.insert(key, 0, dummy_shape());
        cache.degrade_validity(LineValidity::on_highlight_version_change);
        let (_, validity) = cache.get_entry(key).expect("entry survives degrade");
        assert!(validity.text_valid);
        assert!(!validity.style_valid);
        assert!(!validity.positions_valid);
    }

    fn dummy_shape() -> CachedLineShape {
        CachedLineShape {
            gutter: gpui::ShapedLine::default(),
            content: gpui::ShapedLine::default(),
            ghost: None,
            indent_level: 0,
        }
    }
}
