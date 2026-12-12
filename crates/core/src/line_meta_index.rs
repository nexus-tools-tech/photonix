//! Per-line metadata index (Scintilla Partitioning + LineVector discipline).
//!
//! Stores O(1) char / UTF-16 / byte lengths per line; patched locally on edit.
//! Structural edits record a lazy step — physical `metas` is not memmoved on
//! insert/delete until reconciliation (Partitioning reconcile on access).
//!
//! UTF-16 line-start prefix sums live here (formerly a separate `Utf16LineIndex`)
//! so per-line UTF-16 lengths are not duplicated in memory.

const UTF16_BLOCK_SIZE: usize = 256;

const LINE_META_ONE_UTF16_PER_CHAR: u8 = 1;
const LINE_META_BYTE_LEN_OVERFLOW: u8 = 2;
const LINE_META_CONTENT_UTF16_OVERFLOW: u8 = 4;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LineMeta {
    /// Content character count excluding trailing line break.
    pub char_count: u32,
    /// UTF-16 code units for the full rope line (including `\n` / `\r\n`).
    pub utf16_units: u32,
    /// UTF-16 code units for content chars only (excludes trailing `\n` / `\r\n`).
    content_utf16: u16,
    /// Byte length of the full rope line slice.
    byte_len: u16,
    /// Bit flags (`LINE_META_ONE_UTF16_PER_CHAR` when every content char is one UTF-16 unit).
    flags: u8,
    _pad: u8,
}

impl LineMeta {
    pub fn one_utf16_per_char(&self) -> bool {
        self.flags & LINE_META_ONE_UTF16_PER_CHAR != 0
    }

    /// True when every content char maps to exactly one UTF-16 unit — ASCII
    /// **and** any other BMP text (CJK etc.). Enables O(1) column↔UTF-16
    /// mapping without per-char rope scans (plan Kate §3.3 non-BMP isolation).
    pub fn bmp_one_unit_per_char(&self) -> bool {
        if self.one_utf16_per_char() {
            return true;
        }
        if self.content_utf16_overflow() {
            return false;
        }
        self.content_utf16 as usize == self.char_count_usize()
    }

    pub fn byte_len_overflow(&self) -> bool {
        self.flags & LINE_META_BYTE_LEN_OVERFLOW != 0
    }

    pub fn stamp_flags(&self) -> u8 {
        self.flags
    }

    pub fn content_utf16_overflow(&self) -> bool {
        self.flags & LINE_META_CONTENT_UTF16_OVERFLOW != 0
    }

    pub(crate) fn set_one_utf16_per_char(&mut self, value: bool) {
        if value {
            self.flags |= LINE_META_ONE_UTF16_PER_CHAR;
        } else {
            self.flags &= !LINE_META_ONE_UTF16_PER_CHAR;
        }
    }

    pub(crate) fn set_byte_len_overflow(&mut self, value: bool) {
        if value {
            self.flags |= LINE_META_BYTE_LEN_OVERFLOW;
        } else {
            self.flags &= !LINE_META_BYTE_LEN_OVERFLOW;
        }
    }

    pub(crate) fn set_content_utf16_overflow(&mut self, value: bool) {
        if value {
            self.flags |= LINE_META_CONTENT_UTF16_OVERFLOW;
        } else {
            self.flags &= !LINE_META_CONTENT_UTF16_OVERFLOW;
        }
    }

    pub fn char_count_usize(&self) -> usize {
        self.char_count as usize
    }

    pub fn content_utf16_usize(&self) -> usize {
        if self.content_utf16_overflow() {
            if self.one_utf16_per_char() {
                self.char_count as usize
            } else {
                // Force slow-path UTF-16 mapping (rope scan) when stored u16 overflows.
                0
            }
        } else {
            self.content_utf16 as usize
        }
    }

    pub fn utf16_units_usize(&self) -> usize {
        self.utf16_units as usize
    }

    pub fn byte_len_usize(&self) -> usize {
        if self.byte_len_overflow() {
            usize::MAX
        } else {
            self.byte_len as usize
        }
    }

    pub fn counts(char_count: u32, utf16_units: u32, byte_len: u32) -> Self {
        let mut meta = Self {
            char_count,
            utf16_units,
            content_utf16: char_count.min(u16::MAX as u32) as u16,
            byte_len: byte_len.min(u16::MAX as u32) as u16,
            flags: 0,
            _pad: 0,
        };
        if char_count > u16::MAX as u32 {
            meta.set_content_utf16_overflow(true);
        }
        if byte_len > u16::MAX as u32 {
            meta.set_byte_len_overflow(true);
        }
        meta.set_one_utf16_per_char(true);
        meta
    }

    pub fn from_line_index(line: usize) -> Self {
        Self::counts(line as u32, (line + 1) as u32, (line + 1) as u32)
    }

    pub(crate) fn from_line_measurements(
        char_count: usize,
        content_utf16: usize,
        utf16_units: usize,
        byte_len: usize,
        ascii_utf16: bool,
    ) -> Self {
        let mut meta = Self {
            char_count: char_count as u32,
            utf16_units: utf16_units as u32,
            content_utf16: content_utf16.min(u16::MAX as usize) as u16,
            byte_len: byte_len.min(u16::MAX as usize) as u16,
            flags: 0,
            _pad: 0,
        };
        if content_utf16 > u16::MAX as usize {
            meta.set_content_utf16_overflow(true);
        }
        if byte_len > u16::MAX as usize {
            meta.set_byte_len_overflow(true);
        }
        meta.set_one_utf16_per_char(ascii_utf16);
        meta
    }

    pub fn scaled_line_index(line: usize, scale: usize) -> Self {
        let chars = (line * scale) as u32;
        Self::counts(chars, chars + 1, chars + 1)
    }
}

#[derive(Debug, Clone, Default)]
pub struct LineMetaIndex {
    version: u64,
    metas: Vec<LineMeta>,
    /// Meta for newly inserted logical lines at `step_line..step_line+step_delta`.
    inserted: Vec<LineMeta>,
    /// First logical line that may hold placeholder meta after a structural edit.
    stale_from: usize,
    /// Lazy partition step: logical line `step_line` gained `step_delta` new lines.
    step_line: usize,
    step_delta: i64,
    /// Sum of per-line `utf16_units` (document UTF-16 length including line breaks).
    total_utf16_units: usize,
    utf16_block_sums: Vec<usize>,
    utf16_block_prefix: Vec<usize>,
    utf16_block_prefix_valid: usize,
}

impl LineMetaIndex {
    pub fn rebuild(
        &mut self,
        version: u64,
        line_count: usize,
        line_meta: impl Fn(usize) -> LineMeta,
    ) {
        self.version = version;
        self.step_line = 0;
        self.step_delta = 0;
        self.inserted.clear();
        self.stale_from = line_count;
        self.metas.clear();
        self.metas.reserve(line_count);
        for line in 0..line_count {
            self.metas.push(line_meta(line));
        }
        self.stale_from = line_count;
        self.rebuild_utf16_blocks();
    }

    fn utf16_units_for_line(&self, line: usize) -> usize {
        self.meta_for_line(line).utf16_units_usize()
    }

    fn adjust_utf16_block(&mut self, block: usize, old: usize, new: usize) {
        if old == new {
            return;
        }
        self.total_utf16_units = self.total_utf16_units.saturating_sub(old) + new;
        if block >= self.utf16_block_sums.len() {
            self.utf16_block_sums.resize(block + 1, 0);
        }
        self.utf16_block_sums[block] = self.utf16_block_sums[block] + new - old;
        self.utf16_block_prefix_valid = self.utf16_block_prefix_valid.min(block);
    }

    fn rebuild_utf16_blocks(&mut self) {
        // Single pass: block sums, running prefix and document total are all
        // derived in one sweep (plan Kate §3.3 — halves prior two-pass cost).
        let line_count = self.effective_count();
        let num_blocks = line_count.div_ceil(UTF16_BLOCK_SIZE).max(1);
        self.total_utf16_units = 0;
        self.utf16_block_sums.clear();
        self.utf16_block_sums.resize(num_blocks, 0);
        self.utf16_block_prefix.clear();
        self.utf16_block_prefix.push(0);
        self.utf16_block_prefix_valid = 0;
        let mut total = 0usize;
        let mut block_acc = 0usize;
        for line in 0..line_count {
            let block = line / UTF16_BLOCK_SIZE;
            if line > 0 && block != (line - 1) / UTF16_BLOCK_SIZE {
                let prev = block - 1;
                self.utf16_block_sums[prev] = block_acc;
                total += block_acc;
                let next_prefix = self.utf16_block_prefix[prev] + block_acc;
                self.utf16_block_prefix.push(next_prefix);
                self.utf16_block_prefix_valid = prev + 1;
                block_acc = 0;
            }
            block_acc += self.utf16_units_for_line(line);
        }
        if line_count > 0 {
            let last_block = (line_count - 1) / UTF16_BLOCK_SIZE;
            self.utf16_block_sums[last_block] = block_acc;
            total += block_acc;
            let next_prefix = self.utf16_block_prefix[last_block] + block_acc;
            self.utf16_block_prefix.push(next_prefix);
            self.utf16_block_prefix_valid = last_block + 1;
        }
        self.total_utf16_units = total;
    }

    fn ensure_utf16_block_prefix(&mut self, through_block: usize) {
        if self.utf16_block_prefix.is_empty() {
            self.rebuild_utf16_blocks();
            return;
        }
        while self.utf16_block_prefix_valid <= through_block {
            let block = self.utf16_block_prefix_valid;
            let block_sum = self.utf16_block_sums.get(block).copied().unwrap_or(0);
            let next = self.utf16_block_prefix[block] + block_sum;
            if block + 1 < self.utf16_block_prefix.len() {
                self.utf16_block_prefix[block + 1] = next;
            } else {
                self.utf16_block_prefix.push(next);
            }
            self.utf16_block_prefix_valid = block + 1;
        }
    }

    /// UTF-16 offset at the start of `line` (lazy block prefix, O(block size)).
    pub fn line_start_utf16(&mut self, line: usize) -> usize {
        if line == 0 {
            return 0;
        }
        let block = line / UTF16_BLOCK_SIZE;
        self.ensure_utf16_block_prefix(block);
        let base_line = block * UTF16_BLOCK_SIZE;
        let mut start = self.utf16_block_prefix[block];
        for l in base_line..line {
            start += self.utf16_units_for_line(l);
        }
        start
    }

    pub fn total_utf16_len(&self) -> usize {
        self.total_utf16_units
    }

    pub fn line_for_utf16(&mut self, offset: usize) -> usize {
        let n = self.effective_count();
        if n == 0 {
            return 0;
        }
        let last_block = (n - 1) / UTF16_BLOCK_SIZE;
        self.ensure_utf16_block_prefix(last_block);
        // Binary search the monotone prefix array (plan Kate §3.3): the prior
        // linear block walk was O(blocks) — up to n/256 steps on deep hits.
        let mut lo = 0usize;
        let mut hi = last_block.min(self.utf16_block_prefix.len().saturating_sub(1));
        while lo < hi {
            let mid = lo + (hi - lo).div_ceil(2);
            if self.utf16_block_prefix[mid] <= offset {
                lo = mid;
            } else {
                hi = mid - 1;
            }
        }
        let mut line = lo * UTF16_BLOCK_SIZE;
        let mut pos = self.utf16_block_prefix[lo];
        while line < n && pos + self.utf16_units_for_line(line) <= offset {
            pos += self.utf16_units_for_line(line);
            line += 1;
        }
        line.min(n.saturating_sub(1))
    }

    fn effective_count(&self) -> usize {
        (self.metas.len() as i64 + self.step_delta).max(0) as usize
    }

    fn logical_to_physical(&self, line: usize) -> Option<usize> {
        if self.step_delta == 0 {
            return Some(line);
        }
        if self.step_delta > 0 {
            let delta = self.step_delta as usize;
            if line < self.step_line {
                Some(line)
            } else if line < self.step_line + delta {
                None
            } else {
                Some(line - delta)
            }
        } else {
            let delta = (-self.step_delta) as usize;
            if line < self.step_line {
                Some(line)
            } else {
                Some(line + delta)
            }
        }
    }

    fn is_inserted_line(&self, line: usize) -> bool {
        self.step_delta > 0
            && line >= self.step_line
            && line < self.step_line + self.step_delta as usize
    }

    /// Splice the insert gap into `metas` — one memmove, no full rope scan.
    fn materialize_gap(&mut self) {
        if self.step_delta <= 0 {
            return;
        }
        if self.inserted.is_empty() {
            self.step_delta = 0;
            self.inserted.clear();
            self.step_line = 0;
            return;
        }
        let at = self.step_line.min(self.metas.len());
        self.metas.splice(at..at, self.inserted.drain(..));
        self.stale_from = self.stale_from.min(at);
        self.step_line = 0;
        self.step_delta = 0;
    }

    /// Drain tombstoned physical lines at `step_line` for `|step_delta|` when deleting lazily.
    fn materialize_deletions(&mut self) {
        if self.step_delta >= 0 {
            return;
        }
        let removed = (-self.step_delta) as usize;
        let from = self.step_line.min(self.metas.len());
        let to = (from + removed).min(self.metas.len());
        if from < to {
            self.metas.drain(from..to);
        }
        self.stale_from = self.stale_from.min(self.step_line);
        self.step_line = 0;
        self.step_delta = 0;
    }

    fn materialize_structural_step(&mut self) {
        if self.step_delta > 0 {
            self.materialize_gap();
        } else if self.step_delta < 0 {
            self.materialize_deletions();
        }
    }

    fn reconcile_step(&mut self, line_count: usize, line_meta: &dyn Fn(usize) -> LineMeta) {
        self.materialize_structural_step();
        self.reconcile_line_count(line_count, line_meta);
    }

    fn meta_for_line(&self, line: usize) -> LineMeta {
        if self.is_inserted_line(line) {
            let idx = line - self.step_line;
            return self.inserted.get(idx).copied().unwrap_or_default();
        }
        if let Some(phys) = self.logical_to_physical(line) {
            return self.metas.get(phys).copied().unwrap_or_default();
        }
        LineMeta::default()
    }

    /// Patch metadata from `start_line` through `end_line` after an edit.
    /// Structural line-count changes use lazy step — no `Vec::insert` memmove.
    pub fn patch_from_line(
        &mut self,
        version: u64,
        start_line: usize,
        end_line: usize,
        line_count: usize,
        line_meta: impl Fn(usize) -> LineMeta,
    ) {
        if self.metas.is_empty() {
            self.rebuild(version, line_count, &line_meta);
            return;
        }
        let old_effective = self.effective_count();
        self.version = version;

        if line_count != old_effective {
            if line_count > old_effective {
                let added = line_count - old_effective;
                let eof_growth = start_line + 1 >= old_effective;
                if eof_growth {
                    if self.step_delta > 0 {
                        self.materialize_gap();
                    } else if self.step_delta < 0 {
                        self.materialize_deletions();
                    }
                    if self.metas.len() < line_count {
                        self.metas.resize(line_count, LineMeta::default());
                    }
                } else if self.step_delta > 0 {
                    if start_line == self.step_line {
                        self.step_delta += added as i64;
                        while self.inserted.len() < self.step_delta as usize {
                            self.inserted.push(LineMeta::default());
                        }
                    } else {
                        self.materialize_gap();
                        self.step_line = start_line;
                        self.step_delta = added as i64;
                        self.inserted.resize(added, LineMeta::default());
                    }
                } else if self.step_delta < 0 {
                    self.materialize_deletions();
                    self.step_line = start_line;
                    self.step_delta = added as i64;
                    self.inserted.resize(added, LineMeta::default());
                } else {
                    self.step_line = start_line;
                    self.step_delta = added as i64;
                    self.inserted.resize(added, LineMeta::default());
                }
            } else {
                let removed = old_effective - line_count;
                if self.step_delta > 0 {
                    self.materialize_gap();
                }
                if self.step_delta < 0 {
                    if start_line == self.step_line {
                        self.step_delta -= removed as i64;
                    } else {
                        self.materialize_deletions();
                        self.step_line = start_line;
                        self.step_delta = -(removed as i64);
                    }
                } else {
                    self.step_line = start_line;
                    self.step_delta = -(removed as i64);
                }
                self.stale_from = self.stale_from.min(start_line);
            }
        }

        if line_count > 0 {
            let last = end_line.min(line_count - 1);
            for line in start_line..=last {
                let meta = line_meta(line);
                let old_units = self.meta_for_line(line).utf16_units_usize();
                if self.is_inserted_line(line) {
                    let idx = line - self.step_line;
                    if idx < self.inserted.len() {
                        self.inserted[idx] = meta;
                    }
                } else if let Some(phys) = self.logical_to_physical(line) {
                    if phys >= self.metas.len() {
                        self.metas.resize(phys + 1, LineMeta::default());
                    }
                    self.metas[phys] = meta;
                }
                if meta.utf16_units_usize() != old_units {
                    self.adjust_utf16_block(
                        line / UTF16_BLOCK_SIZE,
                        old_units,
                        meta.utf16_units_usize(),
                    );
                }
            }
            self.stale_from = self.stale_from.min(last.saturating_add(1));
        }

        if self.effective_count() != line_count {
            self.materialize_structural_step();
            if self.metas.len() < line_count {
                for line in self.metas.len()..line_count {
                    self.metas.push(line_meta(line));
                }
            } else {
                self.metas.truncate(line_count);
            }
        } else if line_count == old_effective && self.step_delta == 0 {
            self.step_line = 0;
        }

        if line_count != old_effective {
            let delta = line_count as i64 - old_effective as i64;
            if delta.abs() <= 1 && self.step_delta.abs() <= 1 {
                self.ensure_utf16_block_capacity();
                self.invalidate_utf16_prefix_from_line(start_line);
            } else {
                self.rebuild_utf16_blocks();
            }
        }
    }

    fn ensure_utf16_block_capacity(&mut self) {
        let line_count = self.effective_count();
        let num_blocks = line_count.div_ceil(UTF16_BLOCK_SIZE).max(1);
        if self.utf16_block_sums.len() < num_blocks {
            self.utf16_block_sums.resize(num_blocks, 0);
        }
        if self.utf16_block_prefix.is_empty() {
            self.utf16_block_prefix.push(0);
        }
    }

    fn invalidate_utf16_prefix_from_line(&mut self, line: usize) {
        let block = line / UTF16_BLOCK_SIZE;
        self.utf16_block_prefix_valid = block.min(self.utf16_block_prefix_valid);
        if self.utf16_block_prefix.len() > block + 1 {
            self.utf16_block_prefix.truncate(block + 1);
        }
    }

    /// Fill stale meta slots up through `line` (inclusive) on demand.
    pub fn ensure_meta_through(&mut self, line: usize, line_meta: impl Fn(usize) -> LineMeta) {
        let end = line;
        if end < self.stale_from {
            return;
        }
        for idx in self.stale_from..=end {
            let meta = line_meta(idx);
            let old_units = self.meta_for_line(idx).utf16_units_usize();
            if self.is_inserted_line(idx) {
                let i = idx - self.step_line;
                if i < self.inserted.len() {
                    self.inserted[i] = meta;
                }
            } else if let Some(phys) = self.logical_to_physical(idx) {
                if phys < self.metas.len() {
                    self.metas[phys] = meta;
                }
            }
            if meta.utf16_units_usize() != old_units {
                self.adjust_utf16_block(
                    idx / UTF16_BLOCK_SIZE,
                    old_units,
                    meta.utf16_units_usize(),
                );
            }
        }
        self.stale_from = end.saturating_add(1);
        if self.stale_from >= self.effective_count() {
            self.stale_from = self.effective_count();
        }
    }

    pub fn reconcile_line_count(
        &mut self,
        line_count: usize,
        line_meta: impl Fn(usize) -> LineMeta,
    ) {
        let expected = line_count;
        if self.step_delta != 0 {
            self.reconcile_step(expected, &line_meta);
            return;
        }
        let actual = self.metas.len();
        if actual == expected {
            if self.stale_from >= expected {
                self.step_delta = 0;
                self.step_line = 0;
            }
            return;
        }
        if actual < expected {
            for line in actual..expected {
                self.metas.push(line_meta(line));
            }
        } else {
            self.metas.truncate(expected);
        }
        self.stale_from = expected;
        self.step_delta = 0;
        self.step_line = 0;
        self.inserted.clear();
        self.rebuild_utf16_blocks();
    }

    pub fn char_count(&self, line: usize) -> usize {
        self.meta_for_line(line).char_count_usize()
    }

    pub fn meta(&self, line: usize) -> LineMeta {
        self.meta_for_line(line)
    }

    pub fn char_count_lazy(&mut self, line: usize, line_meta: impl Fn(usize) -> LineMeta) -> usize {
        if line < self.stale_from {
            return self.char_count(line);
        }
        self.ensure_meta_through(line, &line_meta);
        self.char_count(line)
    }

    pub fn utf16_units(&self, line: usize) -> usize {
        self.meta_for_line(line).utf16_units_usize()
    }

    pub fn utf16_units_lazy(
        &mut self,
        line: usize,
        line_meta: impl Fn(usize) -> LineMeta,
    ) -> usize {
        if line < self.stale_from {
            return self.utf16_units(line);
        }
        self.ensure_meta_through(line, &line_meta);
        self.utf16_units(line)
    }

    pub fn byte_len(&self, line: usize) -> usize {
        self.meta_for_line(line).byte_len_usize()
    }

    pub fn line_count(&self) -> usize {
        self.effective_count()
    }

    pub fn effective_line_count(&self) -> usize {
        self.effective_count()
    }

    pub fn version(&self) -> u64 {
        self.version
    }

    pub fn set_version(&mut self, version: u64) {
        self.version = version;
    }

    pub fn step_line(&self) -> usize {
        self.step_line
    }

    pub fn step_delta(&self) -> i64 {
        self.step_delta
    }

    pub fn stale_from(&self) -> usize {
        self.stale_from
    }

    #[cfg(test)]
    fn physical_len(&self) -> usize {
        self.metas.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn line_meta_struct_is_compact() {
        assert_eq!(std::mem::size_of::<LineMeta>(), 16);
    }

    #[test]
    fn patch_grows_on_append() {
        let mut idx = LineMetaIndex::default();
        idx.rebuild(1, 2, LineMeta::from_line_index);
        idx.patch_from_line(2, 1, 3, 4, |line| {
            LineMeta::counts(
                (line * 2) as u32,
                (line * 2 + 1) as u32,
                (line * 2 + 1) as u32,
            )
        });
        assert_eq!(idx.char_count(2), 4);
        assert_eq!(idx.line_count(), 4);
    }

    #[test]
    fn single_line_edit_only_touches_one_meta() {
        let mut idx = LineMetaIndex::default();
        idx.rebuild(1, 5, |_| LineMeta::counts(10, 11, 11));
        idx.patch_from_line(1, 2, 2, 5, |line| {
            if line == 2 {
                LineMeta::counts(99, 100, 100)
            } else {
                LineMeta::counts(10, 11, 11)
            }
        });
        assert_eq!(idx.char_count(2), 99);
        assert_eq!(idx.char_count(0), 10);
        assert!(idx.stale_from() <= 4);
        idx.ensure_meta_through(4, |_| LineMeta::counts(10, 11, 11));
        assert_eq!(idx.char_count(4), 10);
    }

    #[test]
    fn stacked_eof_appends_extend_lazy_step() {
        let mut idx = LineMetaIndex::default();
        idx.rebuild(1, 1, |_| LineMeta::counts(0, 1, 1));
        idx.patch_from_line(1, 0, 2, 4, LineMeta::from_line_index);
        assert_eq!(idx.line_count(), 4);
        assert_eq!(idx.step_delta(), 0);
        assert_eq!(idx.physical_len(), 4);
        idx.patch_from_line(1, 3, 6, 7, |line| LineMeta::scaled_line_index(line, 10));
        assert_eq!(idx.line_count(), 7);
        assert_eq!(idx.step_delta(), 0);
        assert_eq!(idx.physical_len(), 7);
        assert_eq!(idx.char_count(4), 40);
        assert_eq!(idx.char_count(6), 60);
    }

    #[test]
    fn disjoint_insert_reconciles_before_new_step() {
        let mut idx = LineMetaIndex::default();
        idx.rebuild(1, 5, |line| {
            LineMeta::counts((line + 1) as u32, (line + 2) as u32, (line + 2) as u32)
        });
        idx.patch_from_line(2, 1, 1, 6, |line| {
            if line == 1 {
                LineMeta::counts(99, 100, 100)
            } else {
                LineMeta::default()
            }
        });
        assert_eq!(idx.step_delta(), 1);
        assert_eq!(idx.char_count(1), 99);
        idx.patch_from_line(3, 4, 5, 8, |line| match line {
            4 => LineMeta::counts(77, 78, 78),
            5 => LineMeta::counts(88, 89, 89),
            _ => LineMeta::default(),
        });
        assert_eq!(idx.step_delta(), 2);
        assert_eq!(idx.physical_len(), 6);
        assert_eq!(idx.line_count(), 8);
        assert_eq!(idx.char_count(1), 99);
        assert_eq!(idx.char_count(2), 2);
        assert_eq!(idx.char_count(3), 3);
        assert_eq!(idx.char_count(4), 77);
        assert_eq!(idx.char_count(6), 4);
    }

    #[test]
    fn insert_line_without_memmove() {
        let mut idx = LineMetaIndex::default();
        idx.rebuild(1, 3, |line| {
            LineMeta::counts((line + 1) as u32, (line + 2) as u32, (line + 2) as u32)
        });
        let phys_len_before = idx.physical_len();
        idx.patch_from_line(2, 1, 1, 4, |line| {
            if line == 1 {
                LineMeta::counts(50, 51, 51)
            } else {
                LineMeta::default()
            }
        });
        assert_eq!(idx.char_count(1), 50);
        assert_eq!(idx.physical_len(), phys_len_before);
        assert_eq!(idx.step_delta(), 1);
        assert_eq!(idx.char_count(2), 2);
    }

    fn meta_units(units: usize) -> LineMeta {
        LineMeta::counts(units as u32, units as u32, units as u32)
    }

    #[test]
    fn utf16_single_line_edit_shifts_tail_without_full_rebuild() {
        let mut idx = LineMetaIndex::default();
        idx.rebuild(1, 5, |_| meta_units(10));
        assert_eq!(idx.line_start_utf16(4), 40);
        idx.patch_from_line(2, 2, 2, 5, |line| {
            if line == 2 {
                meta_units(15)
            } else {
                meta_units(10)
            }
        });
        assert_eq!(idx.line_start_utf16(2), 20);
        assert_eq!(idx.line_start_utf16(3), 35);
        assert_eq!(idx.line_start_utf16(4), 45);
        assert_eq!(idx.total_utf16_len(), 55);
    }

    #[test]
    fn utf16_insert_line_grows_starts() {
        let mut idx = LineMetaIndex::default();
        idx.rebuild(1, 3, |line| meta_units(line + 2));
        idx.patch_from_line(1, 1, 1, 4, |line| {
            if line == 1 {
                meta_units(50)
            } else if line == 0 {
                meta_units(2)
            } else if line == 2 {
                meta_units(3)
            } else {
                meta_units(4)
            }
        });
        assert_eq!(idx.line_count(), 4);
        assert_eq!(idx.line_start_utf16(2), 52);
    }

    #[test]
    fn utf16_mid_document_char_edit_is_local() {
        let mut idx = LineMetaIndex::default();
        idx.rebuild(1, 100_000, |_| meta_units(11));
        let before = idx.line_start_utf16(50_000);
        idx.patch_from_line(1, 50_000, 50_000, 100_000, |line| {
            if line == 50_000 {
                meta_units(12)
            } else {
                meta_units(11)
            }
        });
        assert_eq!(idx.line_start_utf16(50_000), before);
        assert_eq!(idx.line_start_utf16(50_001), before + 12);
        assert_eq!(
            idx.line_start_utf16(99_999),
            idx.line_start_utf16(50_001) + (99_999 - 50_001) * 11
        );
    }

    #[test]
    fn utf16_lazy_fill_after_insert() {
        let mut idx = LineMetaIndex::default();
        idx.rebuild(1, 3, |_| meta_units(10));
        idx.patch_from_line(1, 1, 1, 4, |_| meta_units(10));
        idx.ensure_meta_through(2, |_| meta_units(10));
        assert_eq!(idx.line_start_utf16(3), 30);
    }

    #[test]
    fn utf16_insert_does_not_memmove_until_disjoint_edit() {
        let mut idx = LineMetaIndex::default();
        idx.rebuild(1, 4, |_| meta_units(8));
        let phys = idx.physical_len();
        idx.patch_from_line(2, 1, 1, 5, |line| {
            if line == 1 {
                meta_units(3)
            } else {
                meta_units(8)
            }
        });
        assert_eq!(idx.physical_len(), phys);
        assert_eq!(idx.step_delta(), 1);
        idx.patch_from_line(3, 4, 4, 6, |_| meta_units(8));
        assert_eq!(idx.step_delta(), 0);
        assert_eq!(idx.line_count(), 6);
    }

    #[test]
    fn delete_line_without_immediate_physical_drain() {
        let mut idx = LineMetaIndex::default();
        idx.rebuild(1, 5, |line| {
            LineMeta::counts((line + 1) as u32, (line + 2) as u32, (line + 2) as u32)
        });
        let phys_len_before = idx.physical_len();
        idx.patch_from_line(2, 1, 1, 4, |line| {
            if line == 1 {
                LineMeta::counts(99, 100, 100)
            } else {
                LineMeta::default()
            }
        });
        assert_eq!(idx.line_count(), 4);
        assert_eq!(idx.physical_len(), phys_len_before);
        assert_eq!(idx.step_delta(), -1);
        assert_eq!(idx.step_line(), 1);
        assert_eq!(idx.char_count(1), 99);
        // Logical line 2 was physical line 3 before deletion.
        assert_eq!(idx.char_count(2), 4);
        idx.materialize_deletions();
        assert_eq!(idx.step_delta(), 0);
        assert_eq!(idx.physical_len(), 4);
        assert_eq!(idx.line_count(), 4);
        assert_eq!(idx.char_count(2), 4);
    }

    #[test]
    fn disjoint_delete_reconciles_before_new_step() {
        let mut idx = LineMetaIndex::default();
        idx.rebuild(1, 6, |line| {
            LineMeta::counts((line + 1) as u32, (line + 2) as u32, (line + 2) as u32)
        });
        idx.patch_from_line(2, 1, 1, 5, |_| LineMeta::default());
        assert_eq!(idx.step_delta(), -1);
        assert_eq!(idx.physical_len(), 6);
        idx.patch_from_line(3, 4, 4, 4, |_| LineMeta::default());
        assert_eq!(idx.step_delta(), -1);
        assert_eq!(idx.physical_len(), 5);
        assert_eq!(idx.line_count(), 4);
    }

    #[test]
    fn utf16_deep_line_start_is_bounded_work() {
        let mut idx = LineMetaIndex::default();
        idx.rebuild(1, 200_000, |_| meta_units(4));
        idx.patch_from_line(2, 100_000, 100_000, 200_000, |line| {
            if line == 100_000 {
                meta_units(5)
            } else {
                meta_units(4)
            }
        });
        let started = std::time::Instant::now();
        let _ = idx.line_start_utf16(150_000);
        assert!(
            started.elapsed() < std::time::Duration::from_millis(5),
            "line_start must not scan from edit point"
        );
    }
}
