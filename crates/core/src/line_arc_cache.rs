//! Per-line `Arc<str>` cache — avoids repeated rope line materialization within a buffer version.

use std::num::NonZeroUsize;
use std::sync::Arc;

use lru::LruCache;

const MAX_CACHED_LINES: usize = 1024;

#[derive(Debug)]
pub struct LineArcCache {
    version: u64,
    map: LruCache<usize, Arc<str>>,
}

impl Default for LineArcCache {
    fn default() -> Self {
        Self {
            version: 0,
            map: LruCache::new(NonZeroUsize::new(MAX_CACHED_LINES).expect("non-zero")),
        }
    }
}

impl LineArcCache {
    pub fn get(&mut self, version: u64, line: usize) -> Option<Arc<str>> {
        if self.version != version {
            self.map.clear();
            self.version = version;
            return None;
        }
        self.map.get(&line).cloned()
    }

    pub fn insert(&mut self, version: u64, line: usize, arc: Arc<str>) {
        if self.version != version {
            self.map.clear();
            self.version = version;
        }
        self.map.put(line, arc);
    }

    pub fn invalidate_lines(&mut self, lines: &[usize]) {
        for line in lines {
            self.map.pop(line);
        }
    }

    /// Evict cached lines at/above `from_line` after structural index shift (O(cache)).
    pub fn invalidate_from(&mut self, from_line: usize) {
        let keys: Vec<usize> = self
            .map
            .iter()
            .filter_map(|(line, _)| (*line >= from_line).then_some(*line))
            .collect();
        for line in keys {
            self.map.pop(&line);
        }
    }

    pub fn clear(&mut self) {
        self.map.clear();
    }
}
