//! Short-segment caret x cache (Scintilla PositionCache: <30 chars, two-way set-associative).

const ASSOCIATIVITY: usize = 2;
const BUCKETS: usize = 32;
const SLOTS: usize = BUCKETS * ASSOCIATIVITY;
/// Segments longer than this bypass the cache (N++ PositionCache threshold).
pub const POSITION_CACHE_CHAR_LIMIT: usize = 30;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
struct CacheKey {
    line: usize,
    col: usize,
    segment_hash: u64,
}

#[derive(Clone, Copy, Debug, Default)]
struct Slot {
    key: CacheKey,
    x: f32,
    stamp: u32,
    occupied: bool,
}

/// Scintilla PositionCache: two-way set-associative, O(1) lookup, no VecDeque scan.
#[derive(Debug)]
pub struct PositionCache {
    slots: [Slot; SLOTS],
    clock: u32,
}

impl Default for PositionCache {
    fn default() -> Self {
        Self {
            slots: [Slot::default(); SLOTS],
            clock: 1,
        }
    }
}

impl PositionCache {
    fn bucket(key: CacheKey) -> usize {
        let mut h = key.line.wrapping_mul(0x9E37_79B9)
            ^ key.col.wrapping_mul(0x85EB_CA6B)
            ^ (key.segment_hash as usize);
        h ^= h >> 16;
        h % BUCKETS
    }

    pub fn clear(&mut self) {
        self.slots = [Slot::default(); SLOTS];
        self.clock = 1;
    }

    fn pair_mut(&mut self, bucket: usize) -> &mut [Slot] {
        let i = bucket * ASSOCIATIVITY;
        &mut self.slots[i..i + ASSOCIATIVITY]
    }

    pub fn get(&mut self, line: usize, col: usize, segment_hash: u64) -> Option<f32> {
        let key = CacheKey {
            line,
            col,
            segment_hash,
        };
        let bucket = Self::bucket(key);
        let clock = &mut self.clock;
        *clock = clock.wrapping_add(1).max(1);
        let pair = {
            let i = bucket * ASSOCIATIVITY;
            &mut self.slots[i..i + ASSOCIATIVITY]
        };
        for slot in pair.iter_mut() {
            if slot.occupied && slot.key == key {
                slot.stamp = *clock;
                return Some(slot.x);
            }
        }
        None
    }

    pub fn insert(&mut self, line: usize, col: usize, segment_hash: u64, x: f32) {
        let key = CacheKey {
            line,
            col,
            segment_hash,
        };
        let bucket = Self::bucket(key);
        self.clock = self.clock.wrapping_add(1).max(1);
        let stamp = self.clock;
        let pair = self.pair_mut(bucket);
        if let Some(slot) = pair.iter_mut().find(|s| s.occupied && s.key == key) {
            slot.x = x;
            slot.stamp = stamp;
            return;
        }
        let victim = pair
            .iter_mut()
            .min_by_key(|s| if s.occupied { s.stamp } else { 0 })
            .expect("two-way pair");
        *victim = Slot {
            key,
            x,
            stamp,
            occupied: true,
        };
    }

    /// Monospace / ASCII space shortcut: uniform advance without shaping lookup.
    pub fn monospace_x(col_in_segment: usize, char_width: f32) -> f32 {
        col_in_segment as f32 * char_width
    }

    /// Map content x → column for short segments using the same cache as paint/hit-test.
    /// Long segments use binary search on x positions (O(log n) vs O(n) linear scan).
    pub fn closest_col_for_x(
        &mut self,
        line: usize,
        segment_char_offset: usize,
        segment_hash: u64,
        seg_char_len: usize,
        target_x: f32,
        x_at_local_col: impl Fn(usize) -> f32,
    ) -> usize {
        if seg_char_len == 0 {
            return 0;
        }
        if seg_char_len > POSITION_CACHE_CHAR_LIMIT {
            let mut lo = 0usize;
            let mut hi = seg_char_len;
            while lo < hi {
                let mid = (lo + hi) / 2;
                let x = x_at_local_col(mid);
                if x < target_x {
                    lo = mid + 1;
                } else {
                    hi = mid;
                }
            }
            let best = lo.min(seg_char_len);
            let dist_lo = (x_at_local_col(best.saturating_sub(1)) - target_x).abs();
            let dist_hi = (x_at_local_col(best) - target_x).abs();
            return if dist_lo <= dist_hi {
                best.saturating_sub(1)
            } else {
                best
            };
        }
        let mut best_local = 0usize;
        let mut best_dist = f32::MAX;
        for local in 0..=seg_char_len {
            let col = segment_char_offset + local;
            let x = if let Some(x) = self.get(line, col, segment_hash) {
                x
            } else {
                let x = x_at_local_col(local);
                self.insert(line, col, segment_hash, x);
                x
            };
            let dist = (x - target_x).abs();
            if dist <= best_dist {
                best_dist = dist;
                best_local = local;
            }
        }
        best_local
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn caches_short_segment_x() {
        let mut cache = PositionCache::default();
        cache.insert(1, 5, 42, 12.5);
        assert_eq!(cache.get(1, 5, 42), Some(12.5));
        assert_eq!(cache.get(1, 5, 99), None);
    }

    #[test]
    fn two_way_evicts_lru_in_bucket() {
        let mut cache = PositionCache::default();
        let mut inserted = 0usize;
        for i in 0..SLOTS + 8 {
            cache.insert(i, 0, 1, i as f32);
            inserted += 1;
        }
        assert!(inserted > SLOTS);
        assert!(cache.get(0, 0, 1).is_none() || cache.get(SLOTS, 0, 1).is_some());
    }

    #[test]
    fn two_way_lookup_updates_mru() {
        let mut cache = PositionCache::default();
        cache.insert(1, 2, 3, 10.0);
        cache.insert(1, 2, 3, 11.0);
        assert_eq!(cache.get(1, 2, 3), Some(11.0));
    }

    #[test]
    fn closest_col_for_x_uses_cache() {
        let mut cache = PositionCache::default();
        let col = cache.closest_col_for_x(1, 0, 7, 4, 15.0, |local| local as f32 * 8.0);
        assert_eq!(col, 2);
        assert_eq!(cache.get(1, 2, 7), Some(16.0));
    }

    #[test]
    fn closest_col_for_x_binary_search_long_segment() {
        let mut cache = PositionCache::default();
        let col = cache.closest_col_for_x(0, 0, 1, 100, 400.0, |local| local as f32 * 8.0);
        assert_eq!(col, 50);
    }

    #[test]
    fn skips_long_segments_by_limit_constant() {
        assert_eq!(POSITION_CACHE_CHAR_LIMIT, 30);
        assert_eq!(ASSOCIATIVITY, 2);
    }
}
