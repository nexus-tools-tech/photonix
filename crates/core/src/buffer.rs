use std::borrow::Cow;
use std::cell::RefCell;
use std::ops::Range;
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::sync::Arc;

use parking_lot::Mutex;
use parking_lot::RwLock;
use ropey::Rope;

use crate::dirty_lines::DirtyLineTracker;
use crate::edit_text::EditText;
use crate::hex_view::{format_hex_dump_window, read_hex_bytes_from_path};
use crate::history::SharedHistory;
use crate::line_arc_cache::LineArcCache;
use crate::line_meta_index::{LineMeta, LineMetaIndex};
use crate::selection::{Selection, SelectionSet};
use crate::transaction::{Edit, Transaction, TransactionKind};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Eol {
    Lf,
    CrLf,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum LanguageHint {
    Plain,
    Markdown,
    Rust,
    JavaScript,
    TypeScript,
    Python,
    Go,
    Json,
    Yaml,
    Toml,
    Html,
    Css,
    Shell,
    Sql,
    Srt,
    C,
    Cpp,
    Java,
    CSharp,
    Ruby,
    Php,
    Custom,
}

impl LanguageHint {
    pub fn id(&self) -> &'static str {
        match self {
            LanguageHint::Plain => "plaintext",
            LanguageHint::Markdown => "markdown",
            LanguageHint::Rust => "rust",
            LanguageHint::JavaScript => "javascript",
            LanguageHint::TypeScript => "typescript",
            LanguageHint::Python => "python",
            LanguageHint::Go => "go",
            LanguageHint::Json => "json",
            LanguageHint::Yaml => "yaml",
            LanguageHint::Toml => "toml",
            LanguageHint::Html => "html",
            LanguageHint::Css => "css",
            LanguageHint::Shell => "shell",
            LanguageHint::Sql => "sql",
            LanguageHint::Srt => "srt",
            LanguageHint::C => "c",
            LanguageHint::Cpp => "cpp",
            LanguageHint::Java => "java",
            LanguageHint::CSharp => "csharp",
            LanguageHint::Ruby => "ruby",
            LanguageHint::Php => "php",
            LanguageHint::Custom => "custom",
        }
    }

    /// Whether this language is a programming code language supporting symbol navigation (definitions, references, implementations).
    pub fn is_code(&self) -> bool {
        matches!(
            self,
            LanguageHint::Rust
                | LanguageHint::JavaScript
                | LanguageHint::TypeScript
                | LanguageHint::Python
                | LanguageHint::Go
                | LanguageHint::C
                | LanguageHint::Cpp
                | LanguageHint::Java
                | LanguageHint::CSharp
                | LanguageHint::Ruby
                | LanguageHint::Php
                | LanguageHint::Shell
                | LanguageHint::Sql
        )
    }
}

#[derive(Debug, Clone)]
pub struct BufferMeta {
    pub path: Option<PathBuf>,
    pub encoding: String,
    pub eol: Eol,
    pub language: LanguageHint,
    pub readonly: bool,
    /// True when `readonly` was forced by a bad-encoding guard (plan Kate
    /// §5.7): decode errors exceeded the threshold, so the text is lossy and
    /// the UI must surface a persistent warning banner.
    pub decode_degraded: bool,
    pub custom_language: Option<String>,
}

impl Default for BufferMeta {
    fn default() -> Self {
        Self {
            path: None,
            encoding: "UTF-8".into(),
            eol: Eol::Lf,
            language: LanguageHint::Plain,
            readonly: false,
            decode_degraded: false,
            custom_language: None,
        }
    }
}

/// LSP `TextDocumentContentChangeEvent` payload captured before `apply`.
#[derive(Debug, Clone, PartialEq)]
pub struct LspTextEdit {
    pub start_line: usize,
    pub start_character: usize,
    pub end_line: usize,
    pub end_character: usize,
    pub range_length: usize,
    pub new_text: EditText,
}

/// Inverse + LSP payload computed off the UI thread for large `apply` paths.
#[derive(Debug, Clone)]
pub struct PreparedTransaction {
    pub inverse: Transaction,
    pub lsp_edits: Vec<LspTextEdit>,
}

/// Tree-sitter style point — row plus **byte** column within the row.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct TsPoint {
    pub row: u32,
    pub col: u32,
}

/// Byte + point edit record captured during `apply` for incremental
/// tree-sitter parsing (plan Kate §3.2). Positions are exact — no zero-fill.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TsInputEdit {
    pub start_byte: usize,
    pub old_end_byte: usize,
    pub new_end_byte: usize,
    pub start_point: TsPoint,
    pub old_end_point: TsPoint,
    pub new_end_point: TsPoint,
}

const TS_EDITS_CAP: usize = 64;

static NEXT_DOC_ID: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

/// Shared per-document tree-sitter edit journal (plan audit P2/B3).
///
/// Split views clone the `Arc`, so exactly one journal exists per logical
/// document: interleaved edits from any view accumulate in application order
/// and every attach drains the *same* queue — no view can replay stale edits
/// over another view's full reset.
#[derive(Debug, Default)]
pub struct DocEditJournal {
    state: Mutex<JournalState>,
}

#[derive(Debug, Default)]
struct JournalState {
    edits: Vec<TsInputEdit>,
    overflow: bool,
}

impl DocEditJournal {
    fn push_batch(&self, edits: Vec<TsInputEdit>) {
        let mut st = self.state.lock();
        if st.edits.len() + edits.len() > TS_EDITS_CAP {
            st.edits.clear();
            st.overflow = true;
            return;
        }
        st.edits.extend(edits);
    }

    fn take(&self) -> (Vec<TsInputEdit>, bool) {
        let mut st = self.state.lock();
        (
            std::mem::take(&mut st.edits),
            std::mem::take(&mut st.overflow),
        )
    }

    fn invalidate(&self) {
        let mut st = self.state.lock();
        if !st.edits.is_empty() || !st.overflow {
            st.edits.clear();
            st.overflow = true;
        }
    }
}

/// Stable per-document identity for highlight sessions: `id` is unique per
/// logical document (split views share it — one worker tree per doc), and
/// `epoch` bumps whenever the underlying rope is swapped wholesale, telling
/// views to detach + re-attach their session.
#[derive(Debug)]
pub struct DocIdentity {
    id: u64,
    epoch: std::sync::atomic::AtomicU64,
}

impl DocIdentity {
    fn fresh() -> Self {
        Self {
            id: NEXT_DOC_ID.fetch_add(1, Ordering::Relaxed),
            epoch: std::sync::atomic::AtomicU64::new(0),
        }
    }

    pub fn id(&self) -> u64 {
        self.id
    }

    pub fn epoch(&self) -> u64 {
        self.epoch.load(Ordering::Relaxed)
    }

    fn bump_epoch(&self) {
        self.epoch.fetch_add(1, Ordering::Relaxed);
    }
}

fn ts_point_for_char(rope: &Rope, char_idx: usize) -> TsPoint {
    let ch = char_idx.min(rope.len_chars());
    let row = rope.char_to_line(ch);
    let line_start = rope.line_to_char(row);
    let col = rope
        .char_to_byte(ch)
        .saturating_sub(rope.char_to_byte(line_start));
    TsPoint {
        row: row as u32,
        col: col as u32,
    }
}

#[derive(Clone, Debug)]
struct LineMetaCacheEntry {
    version: u64,
    index: Arc<LineMetaIndex>,
}

impl LineMetaCacheEntry {
    fn new(version: u64, index: LineMetaIndex) -> Self {
        Self {
            version,
            index: Arc::new(index),
        }
    }

    fn index_mut(&mut self) -> &mut LineMetaIndex {
        Arc::make_mut(&mut self.index)
    }
}

/// Per-line text generation counters (Kate plan §3.1): O(1) shape-cache key
/// stamp replacing per-query whole-line content hashing.
///
/// Discipline:
/// - non-structural edits bump gens only for the touched line range (small);
/// - structural edits rely on `layout_shift_from` cache eviction for the tail
///   and bump only the edited head, so a multi-line paste never pays O(doc);
/// - full resets (load / hex swap / rope sync from another buffer) rebase the
///   epoch so every stamp changes at once without touching the vec.
#[derive(Debug, Clone, Default)]
struct LineGens {
    base: u64,
    gens: Vec<u32>,
}

impl LineGens {
    fn stamp(&self, line: usize) -> u64 {
        let g = self.gens.get(line).copied().unwrap_or(0) as u64;
        self.base
            .wrapping_mul(0x9E37_79B9_7F4A_7C15)
            .rotate_left(31)
            ^ g
    }

    fn ensure_len(&mut self, len: usize) {
        if self.gens.len() < len {
            let extra = len - self.gens.len();
            // Grow in chunks so tiny edits don't realloc repeatedly on growing docs.
            self.gens.resize(self.gens.len() + extra.max(256), 0);
            self.gens.truncate(len);
        }
    }

    fn bump_range(&mut self, start: usize, end: usize) {
        if start > end {
            return;
        }
        self.ensure_len(end + 1);
        for g in &mut self.gens[start..=end] {
            *g = g.wrapping_add(1);
        }
    }

    fn rebase(&mut self) {
        self.base = self.base.wrapping_add(1);
    }
}

#[derive(Debug)]
pub struct Buffer {
    rope: Arc<RwLock<Rope>>,
    meta: BufferMeta,
    version: u64,
    selections: SelectionSet,
    history: Arc<SharedHistory>,
    line_meta_cache: RefCell<Option<LineMetaCacheEntry>>,
    line_arc_cache: RefCell<LineArcCache>,
    line_gens: RefCell<LineGens>,
    dirty_lines: DirtyLineTracker,
    bulk_update_depth: u32,
    bulk_clear_history: bool,
    history_frozen: bool,
    /// Set when a bulk append deferred per-append line-meta patching; the
    /// matching `end_bulk_update` rebuilds the index once (Phase 3 load SLA:
    /// per-append patching with UTF-16 block rebuilds is O(n²/chunk)).
    bulk_meta_deferred: bool,
    last_lsp_edits: Vec<LspTextEdit>,
    /// Load-preview replay log (transactions applied while `replay_recording`).
    pending_replay_transactions: Vec<Transaction>,
    replay_recording: bool,
    hex_raw: Option<Arc<[u8]>>,
    hex_source_len: u64,
    hex_window_start_byte: usize,
    /// Shared per-document TS edit journal (split views share the Arc).
    journal: Arc<DocEditJournal>,
    /// Shared per-document session identity.
    identity: Arc<DocIdentity>,
}

impl std::str::FromStr for Buffer {
    type Err = std::convert::Infallible;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Ok(Self::from_text(s))
    }
}

fn compute_line_meta_for_line(rope: &Rope, line: usize) -> LineMeta {
    if line >= rope.len_lines() {
        return LineMeta::default();
    }
    let slice = rope.line(line);
    let byte_len = slice.len_bytes();
    let mut char_count = 0usize;
    let mut content_utf16 = 0usize;
    let mut ascii_utf16 = true;
    let mut utf16_units = 0usize;
    for ch in slice.chars() {
        let units = ch.len_utf16();
        utf16_units += units;
        match ch {
            '\n' | '\r' => break,
            _ => {
                char_count += 1;
                content_utf16 += units;
                if units != 1 {
                    ascii_utf16 = false;
                }
            }
        }
    }
    LineMeta::from_line_measurements(
        char_count,
        content_utf16,
        utf16_units,
        byte_len,
        ascii_utf16,
    )
}

fn arc_from_trimmed_line_content(slice: ropey::RopeSlice<'_>) -> Arc<str> {
    match slice.as_str() {
        Some(s) => match trim_line_end(s) {
            Cow::Borrowed(t) => Arc::from(t),
            Cow::Owned(t) => Arc::from(t),
        },
        None => {
            let s = slice.to_string();
            match trim_line_end(&s) {
                Cow::Borrowed(t) => Arc::from(t),
                Cow::Owned(t) => Arc::from(t),
            }
        }
    }
}

impl Buffer {
    pub fn from_text(text: &str) -> Self {
        let mut buf = Self {
            rope: Arc::new(RwLock::new(Rope::from_str(text))),
            meta: BufferMeta::default(),
            version: 0,
            selections: SelectionSet::single(0),
            history: Arc::new(SharedHistory::new()),
            line_meta_cache: RefCell::new(None),
            line_arc_cache: RefCell::new(LineArcCache::default()),
            line_gens: RefCell::new(LineGens::default()),
            dirty_lines: DirtyLineTracker::default(),
            bulk_update_depth: 0,
            bulk_clear_history: true,
            history_frozen: false,
            bulk_meta_deferred: false,
            last_lsp_edits: Vec::new(),
            pending_replay_transactions: Vec::new(),
            replay_recording: false,
            journal: Arc::new(DocEditJournal::default()),
            identity: Arc::new(DocIdentity::fresh()),
            hex_raw: None,
            hex_source_len: 0,
            hex_window_start_byte: 0,
        };
        buf.rebuild_line_meta();
        buf.dirty_lines.resize(buf.line_count());
        buf.dirty_lines.mark_all();
        buf
    }

    fn rope(&self) -> parking_lot::RwLockReadGuard<'_, Rope> {
        self.rope.read()
    }

    fn rope_mut(&self) -> parking_lot::RwLockWriteGuard<'_, Rope> {
        self.rope.write()
    }

    fn bump_version(&mut self) {
        self.version += 1;
        if let Some(entry) = self.line_meta_cache.borrow_mut().as_mut() {
            entry.version = self.version;
            entry.index_mut().set_version(self.version);
        }
    }

    fn rebuild_line_meta(&mut self) {
        let line_count = self.line_count();
        let version = self.version;
        let arc = Arc::clone(&self.rope);
        let mut index = LineMetaIndex::default();
        index.rebuild(version, line_count, |line| {
            let rope = arc.read();
            compute_line_meta_for_line(&rope, line)
        });
        *self.line_meta_cache.borrow_mut() = Some(LineMetaCacheEntry::new(version, index));
    }

    fn ensure_line_meta(&self) {
        let line_count = self.line_count();
        let version = self.version;
        let needs = {
            let cache = self.line_meta_cache.borrow();
            match cache.as_ref() {
                Some(entry) => {
                    entry.version != version || entry.index.effective_line_count() != line_count
                }
                None => true,
            }
        };
        if !needs {
            if let Some(entry) = self.line_meta_cache.borrow_mut().as_mut() {
                if entry.version != version {
                    entry.version = version;
                    entry.index_mut().set_version(version);
                }
            }
            return;
        }
        let arc = Arc::clone(&self.rope);
        let mut cache = self.line_meta_cache.borrow_mut();
        let mut index = cache
            .take()
            .map(|entry| Arc::try_unwrap(entry.index).unwrap_or_else(|arc| (*arc).clone()))
            .unwrap_or_default();
        if index.effective_line_count() != line_count || index.version() != version {
            index.rebuild(version, line_count, |line| {
                let rope = arc.read();
                compute_line_meta_for_line(&rope, line)
            });
        } else {
            index.set_version(version);
        }
        *cache = Some(LineMetaCacheEntry::new(version, index));
    }

    fn patch_line_meta_from_line(&mut self, start_line: usize, end_line: usize) {
        if self.bulk_update_depth > 0 && self.bulk_meta_deferred {
            // A bulk append already deferred the whole index to
            // `end_bulk_update` — keep every later bulk edit consistent.
            return;
        }
        let line_count = self.line_count();
        let version = self.version;
        let arc = Arc::clone(&self.rope);
        let mut cache = self.line_meta_cache.borrow_mut();
        let mut entry = cache
            .take()
            .unwrap_or_else(|| LineMetaCacheEntry::new(version, LineMetaIndex::default()));
        entry.version = version;
        entry
            .index_mut()
            .patch_from_line(version, start_line, end_line, line_count, |line| {
                let rope = arc.read();
                compute_line_meta_for_line(&rope, line)
            });
        *cache = Some(entry);
    }

    /// After a structural insert, `edit_dirty_range` is computed *before* the
    /// rope grows, so `end_line` is only the caret line. New lines would keep
    /// `LineMeta::default()` (char_count 0) and the editor would wrap them as
    /// blank until a full rebuild (restart / file load). Cover the inserted
    /// block plus the split suffix: `start_line ..= start_line + line_delta`.
    fn meta_patch_end_after_edit(
        start_line: usize,
        end_line: usize,
        line_delta: i64,
        line_count: usize,
    ) -> usize {
        if line_count == 0 {
            return 0;
        }
        let last = line_count - 1;
        if line_delta > 0 {
            start_line
                .saturating_add(line_delta as usize)
                .max(end_line)
                .min(last)
        } else {
            end_line.min(last)
        }
    }

    fn patch_line_meta_after_edit(&mut self, start_line: usize, end_line: usize, line_delta: i64) {
        let end =
            Self::meta_patch_end_after_edit(start_line, end_line, line_delta, self.line_count());
        self.patch_line_meta_from_line(start_line, end);
    }

    fn commit_bulk_caches(&mut self) {
        self.version += 1;
        let version = self.version;
        let line_count = self.line_count();
        let mut cache = self.line_meta_cache.borrow_mut();
        if let Some(entry) = cache.as_mut() {
            if entry.index.effective_line_count() == line_count {
                entry.version = version;
                entry.index_mut().set_version(version);
                return;
            }
        }
        let arc = Arc::clone(&self.rope);
        let mut idx = cache
            .take()
            .map(|entry| Arc::try_unwrap(entry.index).unwrap_or_else(|arc| (*arc).clone()))
            .unwrap_or_default();
        idx.rebuild(version, line_count, |line| {
            let rope = arc.read();
            compute_line_meta_for_line(&rope, line)
        });
        *cache = Some(LineMetaCacheEntry::new(version, idx));
    }

    pub fn set_replay_recording(&mut self, recording: bool) {
        self.replay_recording = recording;
        if !recording {
            self.pending_replay_transactions.clear();
        }
    }

    pub fn replay_recording(&self) -> bool {
        self.replay_recording
    }

    /// Drain transactions recorded during load-preview editing (includes undo/redo).
    pub fn take_pending_replay_transactions(&mut self) -> Vec<Transaction> {
        let txs = self.pending_replay_transactions.clone();
        self.pending_replay_transactions.clear();
        txs
    }

    fn push_pending_replay(&mut self, tx: Transaction) {
        if self.replay_recording && self.bulk_update_depth == 0 && !tx.edits.is_empty() {
            self.pending_replay_transactions.push(tx);
        }
    }

    fn mark_dirty_range(&mut self, start_line: usize, end_line: usize) {
        let line_count = self.line_count();
        self.dirty_lines.resize(line_count);
        self.dirty_lines
            .mark_range(start_line, end_line, line_count);
        if line_count > 0 {
            let last = end_line.min(line_count - 1);
            let start = start_line.min(last);
            if start <= last {
                // O(1) per line: shape-cache key stamps (plan Kate §3.1).
                self.line_gens.borrow_mut().bump_range(start, last);
                let count = last - start + 1;
                if count <= 8 {
                    let lines: Vec<usize> = (start..=last).collect();
                    self.line_arc_cache.borrow_mut().invalidate_lines(&lines);
                } else {
                    self.line_arc_cache.borrow_mut().invalidate_from(start);
                }
            }
        }
    }

    fn mark_structural_dirty(&mut self, start_line: usize, end_line: usize, line_delta: i64) {
        let line_count = self.line_count();
        self.dirty_lines.resize(line_count);
        let extra = line_delta.unsigned_abs() as usize;
        let dirty_end = if line_delta > 0 {
            (end_line + extra).min(line_count.saturating_sub(1))
        } else {
            end_line.min(line_count.saturating_sub(1))
        };
        self.dirty_lines
            .mark_range(start_line, dirty_end, line_count);
        let shift_from = start_line.saturating_add(1).min(line_count);
        if shift_from < line_count {
            self.dirty_lines.mark_layout_shift_from(shift_from);
            self.line_arc_cache.borrow_mut().invalidate_from(shift_from);
            // Tail lines change identity on structural edits; the layout-shift
            // watermark evicts their cached shapes at next prepaint, so only
            // bump gens for the edited head — never O(doc) (plan Kate §3.1).
            let head_end = shift_from.saturating_sub(1).min(dirty_end);
            if start_line <= head_end {
                self.line_gens.borrow_mut().bump_range(start_line, head_end);
            }
        } else if start_line <= dirty_end {
            self.line_gens
                .borrow_mut()
                .bump_range(start_line, dirty_end);
        }
        if start_line <= dirty_end {
            let count = dirty_end.saturating_sub(start_line) + 1;
            if count <= 8 {
                let lines: Vec<usize> = (start_line..=dirty_end).collect();
                self.line_arc_cache.borrow_mut().invalidate_lines(&lines);
            } else {
                self.line_arc_cache.borrow_mut().invalidate_from(start_line);
            }
        }
    }

    fn edit_dirty_range(&self, edits: &[Edit]) -> (usize, usize) {
        let min_start = edits.iter().map(|e| e.range.start).min().unwrap_or(0);
        let (start_line, _) = self.offset_to_line_col(min_start);
        let max_end_line = edits
            .iter()
            .map(|e| {
                let end = e.range.end.min(self.len());
                self.offset_to_line_col(end.saturating_sub(1).min(self.len().saturating_sub(1)))
                    .0
            })
            .max()
            .unwrap_or(start_line);
        (start_line, max_end_line)
    }

    fn mark_dirty_after_edits(
        &mut self,
        start_line: usize,
        end_line: usize,
        structural: bool,
        line_delta: i64,
    ) {
        if structural {
            self.mark_structural_dirty(start_line, end_line, line_delta);
        } else {
            self.mark_dirty_range(start_line, end_line);
        }
    }

    /// O(1) per-line text stamp for shape cache keys (plan Kate §3.1).
    /// Incrementally bumped on edit; rebased on full content resets. Never
    /// hashes line contents — that cost moved to edit time (bounded by the
    /// edited range) instead of every cache lookup.
    pub fn line_text_stamp(&self, line: usize) -> u64 {
        self.line_gens.borrow().stamp(line)
    }

    /// Rebase all line stamps at once (full content reset: load / hex swap /
    /// rope replace). Every stamp changes without touching the per-line vec.
    fn rebase_line_gens(&mut self) {
        self.line_gens.borrow_mut().rebase();
    }

    /// Pre-state byte/point positions for each edit (edits are non-overlapping
    /// and applied in descending order, so original coordinates stay valid).
    fn ts_pre_positions(&self, edits: &[Edit]) -> Vec<(usize, usize, TsPoint, TsPoint)> {
        if self.is_hex_mode() || edits.is_empty() {
            return Vec::new();
        }
        let rope = self.rope();
        edits
            .iter()
            .map(|e| {
                let start = e.range.start.min(rope.len_chars());
                let end = e.range.end.min(rope.len_chars()).max(start);
                let start_pt = ts_point_for_char(&rope, start);
                let old_end_pt = ts_point_for_char(&rope, end);
                (
                    rope.char_to_byte(start),
                    rope.char_to_byte(end),
                    start_pt,
                    old_end_pt,
                )
            })
            .collect()
    }

    /// Append journal entries for an applied transaction (plan Kate §3.2).
    /// Cap coalesces to a single overflow marker so consumers re-parse fully.
    fn record_ts_edits(&self, edits: &[Edit], pre: &[(usize, usize, TsPoint, TsPoint)]) {
        if pre.is_empty() {
            return;
        }
        let rope = self.rope();
        let mut computed: Vec<TsInputEdit> = Vec::with_capacity(edits.len());
        for (edit, (start_byte, old_end_byte, start_pt, old_end_pt)) in edits.iter().zip(pre.iter())
        {
            let new_end_char = edit.range.start.min(rope.len_chars()) + edit.new_text.char_count();
            let new_end_point = ts_point_for_char(&rope, new_end_char);
            computed.push(TsInputEdit {
                start_byte: *start_byte,
                old_end_byte: *old_end_byte,
                new_end_byte: *start_byte + edit.new_text.byte_len(),
                start_point: *start_pt,
                old_end_point: *old_end_pt,
                new_end_point,
            });
        }
        drop(rope);
        self.journal.push_batch(computed);
    }

    /// Drain the shared journal (`overflow=true` ⇒ full re-parse).
    pub fn take_ts_edits(&self) -> (Vec<TsInputEdit>, bool) {
        self.journal.take()
    }

    /// Invalidate the journal — consumers must full-reparse (bulk edits,
    /// load appends, rope swaps bypass per-edit capture).
    fn invalidate_ts_journal(&self) {
        self.journal.invalidate();
    }

    /// Session id for this logical document (split views share it).
    pub fn doc_id(&self) -> u64 {
        self.identity.id()
    }

    /// Identity epoch — bumps when the underlying rope is swapped wholesale.
    pub fn doc_epoch(&self) -> u64 {
        self.identity.epoch()
    }

    /// Cheap owned snapshot of the rope — O(log n) structural clone for
    /// background highlighting sessions (plan Kate §3.2). No text copy.
    pub fn snapshot_rope(&self) -> Rope {
        self.rope().clone()
    }

    /// Run a batch of raw rope reads under ONE read guard (plan Kate §4.4):
    /// per-frame loops (selection overlay / caret painting) otherwise pay a
    /// parking_lot acquisition per coordinate query.
    pub fn with_rope<R>(&self, f: impl FnOnce(&Rope) -> R) -> R {
        let rope = self.rope();
        f(&rope)
    }

    pub fn append_str(&mut self, text: &str) {
        if text.is_empty() {
            return;
        }
        let (start_line, end_line) = {
            let mut rope = self.rope_mut();
            let start_line = rope.len_lines().saturating_sub(1);
            let insert_at = rope.len_chars();
            rope.insert(insert_at, text);
            let end_line = rope.len_lines().saturating_sub(1);
            (start_line, end_line)
        };
        self.invalidate_ts_journal();
        if self.bulk_update_depth > 0 {
            // Defer per-append line-meta patching to `end_bulk_update`: each
            // append would otherwise pay O(doc) (tail-line recompute + UTF-16
            // block rebuild for |Δlines|>1), making chunked loading quadratic
            // — the Phase 3 load SLA regression surfaced by the K0 benches.
            self.line_meta_cache.borrow_mut().take();
            self.bulk_meta_deferred = true;
        } else if self.history_frozen {
            self.patch_line_meta_from_line(start_line, end_line);
        } else {
            self.bump_version();
            self.patch_line_meta_from_line(start_line, end_line);
            self.mark_dirty_range(start_line, end_line);
        }
        self.clamp_selections();
    }

    pub fn set_history_frozen(&mut self, frozen: bool) {
        let was_frozen = self.history_frozen;
        self.history_frozen = frozen;
        if was_frozen && !frozen && self.bulk_update_depth == 0 {
            self.ensure_line_meta();
        }
    }

    pub fn begin_bulk_update(&mut self) {
        self.begin_bulk_update_with_options(true);
    }

    /// Bulk apply without clearing undo history (search replace-all, diff undo groups).
    pub fn begin_bulk_update_preserve_history(&mut self) {
        self.begin_bulk_update_with_options(false);
    }

    fn begin_bulk_update_with_options(&mut self, clear_history: bool) {
        self.bulk_update_depth += 1;
        if self.bulk_update_depth == 1 {
            self.history_frozen = true;
            self.bulk_clear_history = clear_history;
        }
    }

    pub fn end_bulk_update(&mut self) {
        if self.bulk_update_depth == 0 {
            return;
        }
        self.bulk_update_depth -= 1;
        if self.bulk_update_depth == 0 {
            if self.bulk_meta_deferred {
                // Cache was dropped during the bulk run → commit rebuilds the
                // whole index once from the final rope.
                self.line_meta_cache.borrow_mut().take();
                self.bulk_meta_deferred = false;
            }
            self.commit_bulk_caches();
            self.history_frozen = false;
            if self.bulk_clear_history {
                self.history.clear();
            }
            self.bulk_clear_history = true;
            self.dirty_lines.resize(self.line_count());
            self.dirty_lines.mark_all();
            self.rebase_line_gens();
            self.dirty_lines.clear_layout_shift();
            self.clamp_selections();
        }
    }

    pub fn is_bulk_updating(&self) -> bool {
        self.bulk_update_depth > 0
    }

    pub fn dirty_lines(&self) -> &DirtyLineTracker {
        &self.dirty_lines
    }

    pub fn clear_dirty_line(&mut self, line: usize) {
        self.dirty_lines.clear_line(line);
    }

    /// Drop the structural layout-shift watermark after the viewport has been
    /// rebuilt. Leaving it set forced a full prepaint on every subsequent frame.
    pub fn clear_layout_shift(&mut self) {
        self.dirty_lines.clear_layout_shift();
    }

    /// Mark a line for layout/gutter rebuild without a text edit (bookmark / modified gutter).
    pub fn mark_layout_dirty_line(&mut self, line: usize) {
        if self.line_count() == 0 {
            return;
        }
        let line = line.min(self.line_count().saturating_sub(1));
        self.mark_dirty_range(line, line);
    }

    /// Create a buffer from UTF-8 bytes (Spike: UTF-8 only).
    pub fn from_utf8(bytes: &[u8]) -> Result<Self, ApplyError> {
        let text = std::str::from_utf8(bytes).map_err(|_| ApplyError::InvalidUtf8)?;
        Ok(Self::from_text(text))
    }

    /// Generate a large buffer for virtualization / perf smoke tests.
    pub fn generate_lines(line_count: usize) -> Self {
        let text = (0..line_count)
            .map(|i| format!("line {i:06} — photonix spike virtualization sample"))
            .collect::<Vec<_>>()
            .join("\n");
        Self::from_text(&text)
    }

    pub fn with_meta(mut self, meta: BufferMeta) -> Self {
        self.meta = meta;
        self
    }

    /// Conditionally flip the buffer read-only (bad-encoding guard, plan
    /// Kate §5.7): a document that failed to decode cleanly must not be
    /// saved back over the original bytes. Also flags the meta so the editor
    /// can render the persistent degraded-encoding warning bar.
    pub fn mark_readonly_if(mut self, condition: bool) -> Self {
        if condition {
            self.meta.readonly = true;
            self.meta.decode_degraded = true;
        }
        self
    }

    #[cfg(test)]
    pub fn text(&self) -> String {
        self.materialize_text()
    }

    pub fn materialize_text(&self) -> String {
        self.rope().to_string()
    }

    pub fn for_each_chunk<F: FnMut(&str)>(&self, mut f: F) {
        for chunk in self.rope().chunks() {
            f(chunk);
        }
    }

    pub fn len(&self) -> usize {
        self.rope().len_chars()
    }

    pub fn byte_len(&self) -> usize {
        self.rope().len_bytes()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn line_count(&self) -> usize {
        self.rope().len_lines()
    }

    pub fn virtual_line_count(&self) -> usize {
        self.hex_total_lines().unwrap_or_else(|| self.line_count())
    }

    pub fn line(&self, index: usize) -> String {
        self.line_cow(index).to_string()
    }

    /// Line text without trailing line break; cached `Arc<str>` per line (invalidated via dirty lines).
    pub fn line_cow(&self, index: usize) -> Arc<str> {
        if let Some(hit) = self.line_arc_cache.borrow_mut().get(self.version, index) {
            return hit;
        }
        let arc = {
            let rope = self.rope();
            if index >= rope.len_lines() {
                Arc::from("")
            } else {
                arc_from_trimmed_line_content(rope.line(index))
            }
        };
        self.line_arc_cache
            .borrow_mut()
            .insert(self.version, index, Arc::clone(&arc));
        arc
    }

    /// Character length of a line excluding trailing `\n` / `\r` (O(1) via `LineMetaIndex`).
    pub fn line_len_chars(&self, index: usize) -> usize {
        self.ensure_line_meta();
        self.line_meta_cache
            .borrow()
            .as_ref()
            .map(|entry| entry.index.char_count(index))
            .unwrap_or(0)
    }

    /// Display length for layout/paint. If line-meta lagged an in-place paste
    /// (`char_count == 0` while the rope already has text), trust the rope so
    /// the line is not shaped as a blank placeholder.
    pub fn line_display_len(&self, index: usize) -> usize {
        let meta = self.line_len_chars(index);
        if meta > 0 {
            return meta;
        }
        let cow = self.line_cow(index);
        if cow.is_empty() {
            0
        } else {
            cow.chars().count()
        }
    }

    /// Character offset at the start of `line` (0-based).
    pub fn line_start_char(&self, line: usize) -> usize {
        let rope = self.rope();
        if line >= rope.len_lines() {
            return self.len();
        }
        rope.line_to_char(line)
    }

    /// UTF-16 offset at the start of `line` (document coordinates).
    pub fn line_start_utf16(&self, line: usize) -> usize {
        self.ensure_line_meta();
        let mut cache = self.line_meta_cache.borrow_mut();
        let entry = cache.as_mut().expect("line meta");
        entry.index_mut().line_start_utf16(line)
    }

    /// Map (line, col) char positions to a buffer char offset.
    pub fn line_col_to_offset(&self, line: usize, col: usize) -> usize {
        let line = line.min(self.line_count().saturating_sub(1));
        let line_start = self.line_start_char(line);
        let line_len = self.line_len_chars(line);
        line_start + col.min(line_len)
    }

    /// Convert a char offset to a byte offset in UTF-8 storage.
    pub fn char_to_byte(&self, char_idx: usize) -> usize {
        self.rope().char_to_byte(char_idx.min(self.len()))
    }

    /// Convert a byte offset to a char offset.
    pub fn byte_to_char(&self, byte_idx: usize) -> usize {
        let rope = self.rope();
        rope.byte_to_char(byte_idx.min(rope.len_bytes()))
    }

    /// Slice `len` chars from `start` without materializing the whole buffer.
    pub fn slice_chars(&self, start: usize, len: usize) -> String {
        let start = start.min(self.len());
        let end = (start + len).min(self.len());
        if start >= end {
            return String::new();
        }
        self.rope().slice(start..end).to_string()
    }

    pub fn char_at(&self, index: usize) -> Option<char> {
        if index >= self.len() {
            return None;
        }
        Some(self.rope().char(index))
    }

    /// Slice a byte window around `center_byte` for localized scans (bracket match, etc.).
    pub fn slice_bytes_window(&self, center_byte: usize, window: usize) -> (String, usize) {
        let rope = self.rope();
        let len_bytes = rope.len_bytes();
        if len_bytes == 0 {
            return (String::new(), 0);
        }
        let center = center_byte.min(len_bytes.saturating_sub(1));
        let half = window / 2;
        let start = center.saturating_sub(half);
        let end = (center + half).min(len_bytes);
        let slice = rope.byte_slice(start..end);
        (slice.to_string(), start)
    }

    /// Copy rope contents from another buffer without `text()` materialization.
    pub fn sync_rope_from(&mut self, other: &Self) {
        if Arc::ptr_eq(&self.rope, &other.rope) {
            *self.line_meta_cache.borrow_mut() = other.line_meta_cache.borrow().clone();
            *self.line_gens.borrow_mut() = other.line_gens.borrow().clone();
            // Adopt the source document's shared journal + identity so both
            // views feed ONE session with ONE edit queue.
            self.journal = Arc::clone(&other.journal);
            self.identity = Arc::clone(&other.identity);
            if self.version != other.version {
                self.version = other.version;
                self.dirty_lines = other.dirty_lines.clone();
                self.clamp_selections();
            }
            return;
        }
        self.rope = Arc::clone(&other.rope);
        self.version = other.version;
        self.journal = Arc::clone(&other.journal);
        self.identity = Arc::clone(&other.identity);
        *self.line_meta_cache.borrow_mut() = other.line_meta_cache.borrow().clone();
        self.rebase_line_gens();
        self.invalidate_ts_journal();
        self.line_arc_cache.borrow_mut().clear();
        self.dirty_lines.mark_all();
        self.clamp_selections();
    }

    /// Read-only snapshot for search/export workers — shares rope + LineMetaIndex Arc,
    /// **not** live undo history (plan §6).
    pub fn shared_read_snapshot(&self) -> Self {
        self.fork_internal(false)
    }

    /// Clone rope for a secondary view (split pane); shares undo history with the primary.
    pub fn fork_for_view(&self) -> Self {
        self.fork_internal(true)
    }

    fn fork_internal(&self, share_history: bool) -> Self {
        Self {
            rope: Arc::clone(&self.rope),
            meta: self.meta.clone(),
            version: self.version,
            selections: self.selections.clone(),
            history: if share_history {
                Arc::clone(&self.history)
            } else {
                Arc::new(SharedHistory::new())
            },
            line_meta_cache: RefCell::new(self.line_meta_cache.borrow().clone()),
            line_arc_cache: RefCell::new(LineArcCache::default()),
            line_gens: RefCell::new(self.line_gens.borrow().clone()),
            dirty_lines: self.dirty_lines.clone(),
            bulk_update_depth: 0,
            bulk_clear_history: true,
            history_frozen: false,
            bulk_meta_deferred: false,
            last_lsp_edits: Vec::new(),
            pending_replay_transactions: Vec::new(),
            replay_recording: false,
            journal: Arc::clone(&self.journal),
            identity: Arc::clone(&self.identity),
            hex_raw: self.hex_raw.clone(),
            hex_source_len: self.hex_source_len,
            hex_window_start_byte: self.hex_window_start_byte,
        }
    }

    /// Independent prefix snapshot for first-screen preview (does **not** share the rope Arc).
    pub fn snapshot_prefix_bytes(&self, max_bytes: usize) -> Self {
        let rope = self.rope();
        let end_byte = max_bytes.min(rope.len_bytes());
        let end_char = rope.byte_to_char(end_byte);
        let prefix_rope = if end_char == 0 {
            Rope::new()
        } else {
            rope.slice(0..end_char).into()
        };
        drop(rope);
        let mut buf = Self::from_rope(prefix_rope);
        buf.meta = self.meta.clone();
        buf.hex_raw = None;
        buf.hex_source_len = 0;
        buf.hex_window_start_byte = 0;
        buf
    }

    /// Build a buffer from an existing rope (load snapshot / tests).
    pub fn from_rope(rope: Rope) -> Self {
        let mut buf = Self {
            rope: Arc::new(RwLock::new(rope)),
            meta: BufferMeta::default(),
            version: 0,
            selections: SelectionSet::single(0),
            history: Arc::new(SharedHistory::new()),
            line_meta_cache: RefCell::new(None),
            line_arc_cache: RefCell::new(LineArcCache::default()),
            line_gens: RefCell::new(LineGens::default()),
            dirty_lines: DirtyLineTracker::default(),
            bulk_update_depth: 0,
            bulk_clear_history: true,
            history_frozen: false,
            bulk_meta_deferred: false,
            last_lsp_edits: Vec::new(),
            pending_replay_transactions: Vec::new(),
            replay_recording: false,
            journal: Arc::new(DocEditJournal::default()),
            identity: Arc::new(DocIdentity::fresh()),
            hex_raw: None,
            hex_source_len: 0,
            hex_window_start_byte: 0,
        };
        buf.rebuild_line_meta();
        buf.dirty_lines.resize(buf.line_count());
        buf.dirty_lines.mark_all();
        buf
    }

    /// Join `count` lines starting at `start_line` without materializing the whole buffer.
    pub fn lines_window_text(&self, start_line: usize, count: usize) -> String {
        let start = start_line.min(self.line_count());
        let end = (start + count).min(self.line_count());
        if start >= end {
            return String::new();
        }
        let mut out = String::new();
        for (i, line_idx) in (start..end).enumerate() {
            if i > 0 {
                out.push('\n');
            }
            out.push_str(self.line_cow(line_idx).as_ref());
        }
        out
    }

    /// Replace entire buffer text in-place — **tests only** (bypasses undo / diff discipline).
    #[cfg(test)]
    pub fn replace_all_text(&mut self, text: &str) {
        {
            let mut rope = self.rope_mut();
            *rope = Rope::from_str(text);
        }
        self.bump_version();
        self.rebuild_line_meta();
        self.rebase_line_gens();
        self.identity.bump_epoch();
        self.invalidate_ts_journal();
        self.line_arc_cache.borrow_mut().clear();
        self.dirty_lines.resize(self.line_count());
        self.dirty_lines.mark_all();
        self.clamp_selections();
    }

    pub fn version(&self) -> u64 {
        self.version
    }

    pub fn meta(&self) -> &BufferMeta {
        &self.meta
    }

    pub fn meta_mut(&mut self) -> &mut BufferMeta {
        &mut self.meta
    }

    pub fn selections(&self) -> &SelectionSet {
        &self.selections
    }

    pub fn selections_mut(&mut self) -> &mut SelectionSet {
        &mut self.selections
    }

    pub fn primary_selection(&self) -> Selection {
        self.selections.primary()
    }

    pub fn can_undo(&self) -> bool {
        self.history.can_undo()
    }

    pub fn can_redo(&self) -> bool {
        self.history.can_redo()
    }

    pub fn set_undo_limit(&mut self, entries: usize) {
        self.history.set_scale_limit(entries);
    }

    pub fn set_single_inverse_char_limit(&mut self, chars: usize) {
        self.history.set_single_inverse_char_limit(chars);
    }

    pub fn undo_memory_bytes(&self) -> usize {
        self.history.total_inverse_bytes()
    }

    pub fn last_lsp_edits(&self) -> &[LspTextEdit] {
        &self.last_lsp_edits
    }

    pub fn clear_last_lsp_edits(&mut self) {
        self.last_lsp_edits.clear();
    }

    pub fn cursor_line_col(&self) -> (usize, usize) {
        let head = self.primary_selection().head();
        let (line, col) = self.offset_to_line_col(head);
        (line + 1, col + 1)
    }

    pub fn offset_to_line_col(&self, offset: usize) -> (usize, usize) {
        let offset = offset.min(self.len());
        let rope = self.rope();
        let line = rope.char_to_line(offset);
        let line_start = rope.line_to_char(line);
        (line, offset.saturating_sub(line_start))
    }

    pub fn goto_line(&mut self, line_1_based: usize) {
        let line = line_1_based
            .saturating_sub(1)
            .min(self.line_count().saturating_sub(1));
        let offset = self.line_start_char(line);
        self.selections.set_primary(Selection::cursor(offset));
    }

    pub fn goto_line_col(&mut self, line_1_based: usize, col_1_based: usize) {
        let line = line_1_based
            .saturating_sub(1)
            .min(self.line_count().saturating_sub(1));
        let offset = self.line_start_char(line);
        let col = col_1_based.saturating_sub(1);
        let line_len = self.line_len_chars(line);
        let final_offset = offset + col.min(line_len);
        self.selections.set_primary(Selection::cursor(final_offset.min(self.len())));
    }

    pub fn set_cursor_offset(&mut self, offset: usize) {
        self.selections
            .set_primary(Selection::cursor(offset.min(self.len())));
    }

    /// Capture LSP ranges **before** applying edits (document coordinates for didChange).
    fn compute_lsp_edits(&self, tx: &Transaction) -> Vec<LspTextEdit> {
        if tx.edits.is_empty() {
            return Vec::new();
        }
        tx.edits
            .iter()
            .map(|e| {
                let start = e.range.start.min(self.len());
                let end = e.range.end.min(self.len()).max(start);
                let (start_line, _) = self.offset_to_line_col(start);
                let (end_line, _) = self.offset_to_line_col(end);
                let start_utf16 = self.utf16_offset_for_char(start);
                let end_utf16 = self.utf16_offset_for_char(end);
                let start_character = start_utf16.saturating_sub(self.line_start_utf16(start_line));
                let end_character = end_utf16.saturating_sub(self.line_start_utf16(end_line));
                LspTextEdit {
                    start_line,
                    start_character,
                    end_line,
                    end_character,
                    range_length: end_utf16.saturating_sub(start_utf16),
                    new_text: e.new_text.clone(),
                }
            })
            .collect()
    }

    /// Precompute inverse + LSP edits (safe on a `fork_for_view` snapshot on a worker thread).
    pub fn prepare_transaction(&self, tx: &Transaction) -> PreparedTransaction {
        PreparedTransaction {
            inverse: self.invert_edits(&tx.edits),
            lsp_edits: self.compute_lsp_edits(tx),
        }
    }

    pub fn apply(&mut self, tx: Transaction) -> Result<(), ApplyError> {
        let prepared = self.prepare_transaction(&tx);
        self.apply_with_prepared(tx, prepared)
    }

    pub fn apply_with_prepared(
        &mut self,
        tx: Transaction,
        prepared: PreparedTransaction,
    ) -> Result<(), ApplyError> {
        if self.meta.readonly {
            return Err(ApplyError::ReadOnly);
        }
        if tx.edits.is_empty() {
            return Ok(());
        }

        let (start_line, end_line) = self.edit_dirty_range(&tx.edits);
        let lines_before = self.line_count();
        let ts_pre = self.ts_pre_positions(&tx.edits);
        for edit in tx.edits.iter().rev() {
            self.apply_edit(edit, true);
        }
        let structural = lines_before != self.line_count();
        let line_delta = self.line_count() as i64 - lines_before as i64;
        let inverse = prepared.inverse;
        if self.bulk_update_depth == 0 && !self.history_frozen {
            self.bump_version();
            self.patch_line_meta_after_edit(start_line, end_line, line_delta);
            self.mark_dirty_after_edits(start_line, end_line, structural, line_delta);
            self.record_ts_edits(&tx.edits, &ts_pre);
            self.history.push(tx.clone(), inverse);
            self.push_pending_replay(tx);
        } else if self.bulk_update_depth > 0 {
            self.patch_line_meta_after_edit(start_line, end_line, line_delta);
            // Bulk batches bypass per-edit capture — force a full session re-parse.
            if !tx.edits.is_empty() {
                self.invalidate_ts_journal();
            }
            // `begin_bulk_update_preserve_history` still records one undo group
            // (replace_all / diff apply). Clearing bulk drops the inverse.
            if !self.bulk_clear_history {
                self.history.push(tx.clone(), inverse);
                self.push_pending_replay(tx);
            }
        } else if self.bulk_update_depth == 0 && self.history_frozen {
            self.bump_version();
            self.patch_line_meta_after_edit(start_line, end_line, line_delta);
            self.mark_dirty_after_edits(start_line, end_line, structural, line_delta);
            self.record_ts_edits(&tx.edits, &ts_pre);
            self.push_pending_replay(tx);
        }
        self.last_lsp_edits = prepared.lsp_edits;
        self.clamp_selections();
        Ok(())
    }

    pub fn undo(&mut self) -> bool {
        let Some(inverse) = self.history.pop_undo() else {
            return false;
        };
        let (start_line, end_line) = self.edit_dirty_range(&inverse.edits);
        let lines_before = self.line_count();
        let ts_pre = self.ts_pre_positions(&inverse.edits);
        for edit in inverse.edits.iter().rev() {
            self.apply_edit(edit, true);
        }
        let structural = lines_before != self.line_count();
        let line_delta = self.line_count() as i64 - lines_before as i64;
        self.bump_version();
        self.patch_line_meta_after_edit(start_line, end_line, line_delta);
        self.mark_dirty_after_edits(start_line, end_line, structural, line_delta);
        self.record_ts_edits(&inverse.edits, &ts_pre);
        self.push_pending_replay(Transaction {
            kind: TransactionKind::User,
            label: Some("undo".into()),
            edits: inverse.edits.clone(),
        });
        self.clamp_selections();
        true
    }

    pub fn redo(&mut self) -> bool {
        let Some(tx) = self.history.pop_redo() else {
            return false;
        };
        let (start_line, end_line) = self.edit_dirty_range(&tx.edits);
        let lines_before = self.line_count();
        let ts_pre = self.ts_pre_positions(&tx.edits);
        for edit in tx.edits.iter().rev() {
            self.apply_edit(edit, true);
        }
        let structural = lines_before != self.line_count();
        let line_delta = self.line_count() as i64 - lines_before as i64;
        self.bump_version();
        self.patch_line_meta_after_edit(start_line, end_line, line_delta);
        self.mark_dirty_after_edits(start_line, end_line, structural, line_delta);
        self.record_ts_edits(&tx.edits, &ts_pre);
        self.push_pending_replay(tx.clone());
        self.clamp_selections();
        true
    }

    pub fn insert(&mut self, text: &str) -> Result<(), ApplyError> {
        let sel = self.primary_selection();
        let tx = Transaction {
            kind: TransactionKind::User,
            label: Some("insert".into()),
            edits: vec![Edit {
                range: sel.range(),
                new_text: EditText::from_text(text),
            }],
        };
        self.apply(tx)
    }

    /// Insert text at multiple cursor positions (column insert / multi-cursor paste).
    pub fn insert_at_cursors(&mut self, fragments: &[String]) -> Result<(), ApplyError> {
        if self.meta.readonly {
            return Err(ApplyError::ReadOnly);
        }
        if fragments.is_empty() {
            return Ok(());
        }
        let cursors: Vec<usize> = self.selections.all().iter().map(|s| s.head()).collect();
        if cursors.is_empty() {
            return Ok(());
        }
        let mut edits = Vec::new();
        for (i, &cursor) in cursors.iter().enumerate() {
            let insert_text = if fragments.len() == 1 {
                fragments[0].clone()
            } else {
                fragments.get(i).cloned().unwrap_or_default()
            };
            edits.push(Edit {
                range: cursor..cursor,
                new_text: EditText::from_text(&insert_text),
            });
        }
        edits.sort_by_key(|b| std::cmp::Reverse(b.range.start));
        let new_selections: Vec<Selection> = edits
            .iter()
            .map(|e| Selection::cursor(e.range.start + e.new_text.char_count()))
            .collect();
        let tx = Transaction {
            kind: TransactionKind::User,
            label: Some("column insert".into()),
            edits,
        };
        self.apply(tx)?;
        self.selections.replace_all(new_selections);
        self.clamp_selections();
        Ok(())
    }

    pub fn delete(&mut self) -> Result<(), ApplyError> {
        let sel = self.primary_selection();
        if sel.is_empty() {
            return Ok(());
        }
        let tx = Transaction {
            kind: TransactionKind::User,
            label: Some("delete".into()),
            edits: vec![Edit {
                range: sel.range(),
                new_text: EditText::empty(),
            }],
        };
        self.apply(tx)
    }

    pub fn replace_selection(
        &mut self,
        text: &str,
        kind: TransactionKind,
    ) -> Result<(), ApplyError> {
        let sel = self.primary_selection();
        let tx = Transaction {
            kind,
            label: Some("replace".into()),
            edits: vec![Edit {
                range: sel.range(),
                new_text: EditText::from_text(text),
            }],
        };
        self.apply(tx)
    }

    fn apply_edit(&mut self, edit: &Edit, move_cursor: bool) {
        let mut rope = self.rope_mut();
        let len = rope.len_chars();
        let start = edit.range.start.min(len);
        let end = edit.range.end.min(len).max(start);
        rope.remove(start..end);
        edit.new_text.insert_into_rope(&mut rope, start);
        if move_cursor {
            let cursor = start + edit.new_text.char_count();
            drop(rope);
            self.selections.set_primary(Selection::cursor(cursor));
        }
    }

    fn invert_edits(&self, edits: &[Edit]) -> Transaction {
        let rope = self.rope();
        let mut inverse = Vec::with_capacity(edits.len());
        for edit in edits {
            let old = if edit.range.start >= edit.range.end {
                EditText::empty()
            } else {
                let start = edit.range.start.min(rope.len_chars());
                let end = edit.range.end.min(rope.len_chars()).max(start);
                EditText::from_rope_slice(rope.slice(start..end))
            };
            let new_start = edit.range.start;
            let new_end = edit.range.start + edit.new_text.char_count();
            inverse.push(Edit {
                range: new_start..new_end,
                new_text: old,
            });
        }
        Transaction {
            kind: TransactionKind::User,
            label: Some("inverse".into()),
            edits: inverse,
        }
    }

    fn clamp_selections(&mut self) {
        let len = self.len();
        self.selections.clamp(len);
    }

    /// UTF-16 code unit length (for IME / GPUI input).
    pub fn utf16_len(&self) -> usize {
        self.ensure_line_meta();
        self.line_meta_cache
            .borrow()
            .as_ref()
            .map(|entry| entry.index.total_utf16_len())
            .unwrap_or(0)
    }

    pub fn utf16_offset_for_char(&self, char_offset: usize) -> usize {
        let char_offset = char_offset.min(self.len());
        if char_offset == 0 {
            return 0;
        }
        if char_offset >= self.len() {
            return self.utf16_len();
        }
        let (line, col) = self.offset_to_line_col(char_offset);
        let line_start_utf16 = self.line_start_utf16(line);
        self.ensure_line_meta();
        let meta = self
            .line_meta_cache
            .borrow()
            .as_ref()
            .map(|entry| entry.index.meta(line))
            .unwrap_or_default();
        if meta.bmp_one_unit_per_char() {
            return line_start_utf16 + col.min(meta.char_count_usize());
        }
        let mut utf16 = line_start_utf16;
        let rope = self.rope();
        if line < rope.len_lines() {
            for (i, ch) in rope.line(line).chars().enumerate() {
                if i >= col || ch == '\n' || ch == '\r' {
                    break;
                }
                utf16 += ch.len_utf16();
            }
        }
        let content_end = self.line_start_char(line) + self.line_len_chars(line);
        if char_offset > content_end {
            for ch in rope.slice(content_end..char_offset).chars() {
                utf16 += ch.len_utf16();
            }
        }
        utf16
    }

    pub fn utf16_range_to_char_range(&self, range_utf16: Range<usize>) -> Range<usize> {
        let start = self.char_offset_for_utf16(range_utf16.start);
        let end = self.char_offset_for_utf16(range_utf16.end);
        start..end.max(start)
    }

    /// Map LSP `(line, character)` UTF-16 coordinates to a buffer char offset.
    pub fn char_offset_for_lsp_position(&self, line: usize, character: usize) -> usize {
        let line = line.min(self.line_count().saturating_sub(1));
        let utf16 = self.line_start_utf16(line).saturating_add(character);
        self.char_offset_for_utf16(utf16)
    }

    fn char_offset_for_utf16(&self, utf16_offset: usize) -> usize {
        if utf16_offset == 0 {
            return 0;
        }
        self.ensure_line_meta();
        let total = self
            .line_meta_cache
            .borrow()
            .as_ref()
            .map(|entry| entry.index.total_utf16_len())
            .unwrap_or(0);
        if utf16_offset >= total {
            return self.len();
        }
        let mut cache = self.line_meta_cache.borrow_mut();
        let entry = cache.as_mut().expect("line meta");
        let index = entry.index_mut();
        let line = index
            .line_for_utf16(utf16_offset)
            .min(self.line_count().saturating_sub(1));
        let line_start_utf16 = index.line_start_utf16(line);
        let meta = index.meta(line);
        let col_utf16 = utf16_offset.saturating_sub(line_start_utf16);
        let content_utf16 = meta.content_utf16_usize();
        if meta.bmp_one_unit_per_char() && content_utf16 > 0 && col_utf16 <= content_utf16 {
            return self.line_start_char(line) + col_utf16.min(meta.char_count_usize());
        }
        let mut utf16 = line_start_utf16;
        let mut char_idx = self.line_start_char(line);
        let rope = self.rope();
        if line < rope.len_lines() {
            for ch in rope.line(line).chars() {
                if utf16 >= utf16_offset {
                    break;
                }
                utf16 += ch.len_utf16();
                char_idx += 1;
            }
        }
        char_idx.min(self.len())
    }

    pub fn char_range_to_byte_range(&self, char_range: Range<usize>) -> Range<usize> {
        let start = self.char_to_byte(char_range.start);
        let end = self.char_to_byte(char_range.end.min(self.len()));
        start..end
    }

    pub fn byte_range_to_char_range(&self, byte_range: Range<usize>) -> Range<usize> {
        let start = self.byte_to_char(byte_range.start);
        let end = self.byte_to_char(byte_range.end.min(self.rope().len_bytes()));
        start..end
    }

    pub fn byte_range_to_utf16_range(&self, byte_range: Range<usize>) -> Range<usize> {
        let char_range = self.byte_range_to_char_range(byte_range);
        let start = self.utf16_offset_for_char(char_range.start);
        let end = self.utf16_offset_for_char(char_range.end);
        start..end
    }

    pub fn slice_bytes(&self, byte_range: Range<usize>) -> String {
        let rope = self.rope();
        let start = byte_range.start.min(rope.len_bytes());
        let end = byte_range.end.min(rope.len_bytes());
        if start >= end {
            return String::new();
        }
        rope.byte_slice(start..end).to_string()
    }

    // --- Hex viewport mode ---

    pub fn is_hex_mode(&self) -> bool {
        self.hex_raw.is_some() || self.hex_source_len > 0
    }

    pub fn hex_total_lines(&self) -> Option<usize> {
        if !self.is_hex_mode() {
            return None;
        }
        let bytes = if let Some(ref raw) = self.hex_raw {
            raw.len()
        } else {
            self.hex_source_len as usize
        };
        Some(bytes.div_ceil(16))
    }

    pub fn hex_window_start_line(&self) -> usize {
        self.hex_window_start_byte / 16
    }

    pub fn hex_window_start_byte(&self) -> usize {
        self.hex_window_start_byte
    }

    pub fn hex_raw_snapshot(&self) -> Option<Arc<[u8]>> {
        self.hex_raw.clone()
    }

    pub fn set_hex_raw(&mut self, raw: Arc<[u8]>) {
        self.hex_raw = Some(raw);
        self.hex_source_len = 0;
    }

    pub fn set_hex_streaming_source(&mut self, source_len: u64) {
        self.hex_source_len = source_len;
        self.hex_raw = None;
    }

    pub fn replace_hex_window(&mut self, start_byte: usize, line_count: usize) {
        let byte_count = line_count * 16;
        let bytes = if let Some(ref raw) = self.hex_raw {
            let end = (start_byte + byte_count).min(raw.len());
            raw[start_byte..end].to_vec()
        } else if let Some(ref path) = self.meta.path.clone() {
            read_hex_bytes_from_path(path, start_byte, byte_count).unwrap_or_default()
        } else {
            return;
        };
        let text = format_hex_dump_window(&bytes, start_byte, line_count);
        self.apply_hex_window_text(start_byte, text);
    }

    /// Build rope + `LineMetaIndex` off the UI thread (hex viewport double-buffer).
    pub fn prepare_hex_viewport_rope(formatted: &str) -> (Rope, LineMetaIndex) {
        let rope = Rope::from_str(formatted);
        let line_count = rope.len_lines().max(1);
        let mut index = LineMetaIndex::default();
        index.rebuild(0, line_count, |line| {
            compute_line_meta_for_line(&rope, line)
        });
        (rope, index)
    }

    /// Apply a preformatted hex viewport (disk read already done off the UI thread).
    pub fn apply_hex_window_text(&mut self, start_byte: usize, text: String) {
        let (rope, index) = Self::prepare_hex_viewport_rope(&text);
        self.apply_hex_window_prepared(start_byte, rope, index);
    }

    /// Swap hex viewport from a rope built on a background thread (no UI-thread `from_str`).
    pub fn apply_hex_window_from_rope(&mut self, start_byte: usize, rope: Rope) {
        let line_count = rope.len_lines().max(1);
        let mut index = LineMetaIndex::default();
        index.rebuild(0, line_count, |line| {
            compute_line_meta_for_line(&rope, line)
        });
        self.apply_hex_window_prepared(start_byte, rope, index);
    }

    /// Swap hex viewport with pre-built line meta (no UI-thread `rebuild_line_meta`).
    pub fn apply_hex_window_prepared(
        &mut self,
        start_byte: usize,
        rope: Rope,
        line_meta: LineMetaIndex,
    ) {
        {
            *self.rope.write() = rope;
        }
        self.hex_window_start_byte = start_byte;
        self.bump_version();
        self.rebase_line_gens();
        self.identity.bump_epoch();
        self.invalidate_ts_journal();
        *self.line_meta_cache.borrow_mut() = Some(LineMetaCacheEntry::new(self.version, line_meta));
        self.line_arc_cache.borrow_mut().clear();
        self.dirty_lines.resize(self.line_count());
        self.dirty_lines.mark_all();
        self.clamp_selections();
    }
}

fn trim_line_end(text: &str) -> Cow<'_, str> {
    if text.ends_with("\r\n") {
        Cow::Owned(text.trim_end_matches("\r\n").to_string())
    } else if text.ends_with('\n') {
        Cow::Owned(text.trim_end_matches('\n').to_string())
    } else if text.ends_with('\r') {
        Cow::Owned(text.trim_end_matches('\r').to_string())
    } else {
        Cow::Borrowed(text)
    }
}

#[derive(Debug, thiserror::Error)]
pub enum ApplyError {
    #[error("buffer is read-only")]
    ReadOnly,
    #[error("invalid utf-8")]
    InvalidUtf8,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::edit_text::EditText;
    use crate::transaction::{Edit, Transaction, TransactionKind};

    #[test]
    fn mark_layout_dirty_line_without_text_edit() {
        let mut buf = Buffer::from_text("line0\nline1\nline2\n");
        for line in 0..buf.line_count() {
            buf.clear_dirty_line(line);
        }
        buf.mark_layout_dirty_line(1);
        assert!(!buf.dirty_lines().is_dirty(0));
        assert!(buf.dirty_lines().is_dirty(1));
        assert!(!buf.dirty_lines().is_dirty(2));
    }

    #[test]
    fn insert_and_undo() {
        let mut buf = Buffer::from_text("hello");
        buf.selections_mut().set_primary(Selection::cursor(5));
        buf.insert(" world").unwrap();
        assert_eq!(buf.text(), "hello world");
        assert!(buf.undo());
        assert_eq!(buf.text(), "hello");
    }

    #[test]
    fn utf8_insert() {
        let mut buf = Buffer::from_text("你好");
        buf.selections_mut().set_primary(Selection::cursor(2));
        buf.insert("世界").unwrap();
        assert_eq!(buf.text(), "你好世界");
    }

    #[test]
    fn ai_transaction_undo_once() {
        let mut buf = Buffer::from_text("raw text");
        buf.selections_mut().set_primary(Selection::new(0, 8));
        buf.replace_selection("polished text", TransactionKind::Ai)
            .unwrap();
        assert_eq!(buf.text(), "polished text");
        assert!(buf.undo());
        assert_eq!(buf.text(), "raw text");
    }

    #[test]
    fn merged_typing_undo_restores_text_without_panic() {
        let mut buf = Buffer::from_text("hello world");
        buf.selections_mut().set_primary(Selection::cursor(5));
        for ch in ["a", "b", "c"] {
            buf.insert(ch).unwrap();
        }
        assert_eq!(buf.text(), "helloabc world");
        assert!(buf.undo());
        assert_eq!(buf.text(), "hello world");
    }

    #[test]
    fn merged_typing_undo_redo_roundtrip() {
        let mut buf = Buffer::from_text("hello world");
        buf.selections_mut().set_primary(Selection::cursor(5));
        for ch in ["a", "b", "c"] {
            buf.insert(ch).unwrap();
        }
        assert_eq!(buf.text(), "helloabc world");
        assert!(buf.undo());
        assert_eq!(buf.text(), "hello world");
        assert!(buf.redo());
        assert_eq!(buf.text(), "helloabc world");
    }

    #[test]
    fn delete_selection() {
        let mut buf = Buffer::from_text("hello world");
        buf.selections_mut().set_primary(Selection::new(5, 11));
        buf.delete().unwrap();
        assert_eq!(buf.text(), "hello");
        assert!(buf.undo());
        assert_eq!(buf.text(), "hello world");
    }

    #[test]
    fn from_utf8_valid() {
        let buf = Buffer::from_utf8(b"# hi").unwrap();
        assert_eq!(buf.text(), "# hi");
    }

    #[test]
    fn large_buffer_line_count() {
        let buf = Buffer::generate_lines(10_000);
        assert_eq!(buf.line_count(), 10_000);
        assert!(buf.text().contains("line 009999"));
    }

    #[test]
    fn offset_to_line_col_utf8() {
        let buf = Buffer::from_text("你好\n世界");
        assert_eq!(buf.offset_to_line_col(0), (0, 0));
        assert_eq!(buf.offset_to_line_col(2), (0, 2));
        assert_eq!(buf.offset_to_line_col(3), (1, 0));
        assert_eq!(buf.offset_to_line_col(5), (1, 2));
    }

    #[test]
    fn line_col_to_offset_roundtrip() {
        let buf = Buffer::generate_lines(100);
        for line in 0..100 {
            let col = buf.line_len_chars(line).min(5);
            let off = buf.line_col_to_offset(line, col);
            assert_eq!(buf.offset_to_line_col(off), (line, col));
        }
    }

    #[test]
    fn line_len_chars_no_newline_count() {
        let buf = Buffer::from_text("abc\ndef");
        assert_eq!(buf.line_len_chars(0), 3);
        assert_eq!(buf.line_len_chars(1), 3);
    }

    #[test]
    fn paste_into_new_line_is_visible_length() {
        let mut buf = Buffer::from_text("hello");
        let at = buf.len();
        buf.selections_mut().set_primary(Selection::cursor(at));
        buf.insert("\n").unwrap();
        assert_eq!(buf.text(), "hello\n", "newline at eof");
        assert_eq!(buf.line_count(), 2);
        assert_eq!(buf.line_display_len(1), 0);
        buf.insert("韦士大夫22221").unwrap();
        assert_eq!(
            buf.text(),
            "hello\n韦士大夫22221",
            "paste must land on the new line, text={:?}",
            buf.text()
        );
        assert_eq!(buf.line_cow(1).as_ref(), "韦士大夫22221");
        assert_eq!(
            buf.line_display_len(1),
            "韦士大夫22221".chars().count(),
            "pasted text on a new line must have a non-zero display length"
        );
    }

    #[test]
    fn utf16_roundtrip() {
        let buf = Buffer::from_text("你好world");
        let utf16_len = buf.utf16_len();
        assert!(utf16_len >= 7);
        let char_range = buf.utf16_range_to_char_range(0..2);
        assert_eq!(char_range, 0..2);
    }

    #[test]
    fn utf16_byte_range_uses_line_index_not_full_scan() {
        let mut text = String::new();
        for i in 0..50_000 {
            text.push_str(&format!("line {i:05} 订单信息\n"));
        }
        let buf = Buffer::from_text(&text);
        let started = std::time::Instant::now();
        for _ in 0..200 {
            let sel = buf.primary_selection().range();
            let byte_range = buf.char_range_to_byte_range(sel);
            let _ = buf.byte_range_to_utf16_range(byte_range);
        }
        let elapsed = started.elapsed();
        assert!(
            elapsed.as_millis() < 500,
            "byte_range_to_utf16_range too slow on large buffer: {elapsed:?}"
        );
        let mid = buf.line_col_to_offset(25_000, 0);
        let u16 = buf.utf16_offset_for_char(mid);
        assert_eq!(buf.utf16_range_to_char_range(u16..u16).start, mid);
    }

    #[test]
    fn utf16_counts_newlines() {
        let buf = Buffer::from_text("a\nb\nc");
        assert_eq!(buf.utf16_len(), 5);
        assert_eq!(buf.utf16_offset_for_char(2), 2);
        assert_eq!(buf.utf16_range_to_char_range(2..3), 2..3);
    }

    #[test]
    fn bulk_preserve_history_keeps_prior_undo() {
        let mut buf = Buffer::from_text("hello");
        buf.insert("!").unwrap();
        assert!(buf.can_undo());
        buf.begin_bulk_update_preserve_history();
        buf.append_str(" world");
        buf.end_bulk_update();
        assert!(
            buf.can_undo(),
            "preserve_history must not clear undo stack on bulk end"
        );
    }

    #[test]
    fn bulk_preserve_history_records_prepared_apply() {
        let mut buf = Buffer::from_text("aaa");
        let tx = Transaction {
            kind: TransactionKind::User,
            label: Some("replace_all".into()),
            edits: vec![Edit {
                range: 0..3,
                new_text: EditText::from_text("bbb"),
            }],
        };
        buf.begin_bulk_update_preserve_history();
        let prepared = buf.prepare_transaction(&tx);
        buf.apply_with_prepared(tx, prepared).unwrap();
        buf.end_bulk_update();
        assert!(
            buf.can_undo(),
            "preserve_history bulk apply must record the transaction"
        );
        assert_eq!(buf.materialize_text(), "bbb");
        assert!(buf.undo());
        assert_eq!(buf.materialize_text(), "aaa");
    }

    #[test]
    fn line_text_stamp_changes_with_line_bytes() {
        let mut buf = Buffer::from_text("abc\ndef\n");
        // Stamps track per-line identity over time (key also contains
        // line_index, so distinct lines may legally share a stamp).
        let s0 = buf.line_text_stamp(0);
        let s1 = buf.line_text_stamp(1);
        let offset = buf.line_col_to_offset(0, 1);
        buf.apply(Transaction {
            kind: TransactionKind::User,
            label: None,
            edits: vec![Edit {
                range: offset..offset,
                new_text: EditText::from_text("Z"),
            }],
        })
        .unwrap();
        assert_ne!(buf.line_text_stamp(0), s0);
        // Untouched line keeps its stamp — O(1) lookup, no content hashing.
        assert_eq!(buf.line_text_stamp(1), s1);
    }

    #[test]
    fn structural_paste_does_not_bump_tail_gens() {
        // Plan Kate §3.1: multi-line paste must stay O(edited head) for stamps;
        // tail identity changes are covered by layout-shift eviction instead.
        let mut buf = Buffer::generate_lines(100);
        let tails: Vec<u64> = (60..100).map(|l| buf.line_text_stamp(l)).collect();
        let paste_at = buf.line_col_to_offset(10, 0);
        let pasted = "x\n".repeat(500);
        buf.apply(Transaction {
            kind: TransactionKind::User,
            label: Some("paste".into()),
            edits: vec![Edit {
                range: paste_at..paste_at,
                new_text: EditText::from_text(&pasted),
            }],
        })
        .unwrap();
        // Head line was touched.
        assert_ne!(buf.line_text_stamp(10), 0);
        // Tail lines beyond the shift watermark keep their gens without an O(doc) sweep.
        for (i, line) in (60..100).enumerate() {
            let shifted = line + 500;
            assert_eq!(buf.line_text_stamp(shifted), tails[i]);
        }
    }

    #[test]
    fn newline_layout_shift_can_be_cleared_after_rebuild() {
        let mut buf = Buffer::from_text("aaa\nbbb\nccc\n");
        let at = buf.line_col_to_offset(1, 0);
        buf.apply(Transaction {
            kind: TransactionKind::User,
            label: Some("newline".into()),
            edits: vec![Edit {
                range: at..at,
                new_text: EditText::from_text("\n"),
            }],
        })
        .unwrap();
        assert!(buf.dirty_lines().layout_shift_from().is_some());
        buf.clear_layout_shift();
        assert!(buf.dirty_lines().layout_shift_from().is_none());
    }

    #[test]
    fn chunked_append_rebuilds_meta_once_on_unfreeze() {
        let mut buf = Buffer::from_text("");
        buf.begin_bulk_update();
        for i in 0..100 {
            buf.append_str(&format!("row {i}\n"));
        }
        buf.end_bulk_update();
        assert_eq!(buf.line_count(), 101);
        assert_eq!(buf.utf16_len(), buf.len());
    }

    #[test]
    fn multiline_insert_line_lens_match_rope() {
        fn assert_lens(buf: &Buffer) {
            for i in 0..buf.line_count() {
                let expected = buf.line_cow(i).chars().count();
                assert_eq!(
                    buf.line_len_chars(i),
                    expected,
                    "line {i} meta len {} != rope {}",
                    buf.line_len_chars(i),
                    expected
                );
            }
        }

        let mut buf = Buffer::from_text("aaa\nbbb\nccc\n");
        let at = buf.line_col_to_offset(1, 1);
        buf.selections_mut().set_primary(Selection::cursor(at));
        buf.insert("X\nYYY\nZZ").unwrap();
        assert_lens(&buf);
        assert_eq!(buf.line_cow(2).as_ref(), "YYY");

        let mut eof = Buffer::from_text("only");
        let eof_at = eof.len();
        eof.selections_mut().set_primary(Selection::cursor(eof_at));
        eof.insert("\nsecond\nthird").unwrap();
        assert_lens(&eof);
        assert_eq!(eof.line_cow(1).as_ref(), "second");
        assert_eq!(eof.line_cow(2).as_ref(), "third");

        let mut mid = Buffer::generate_lines(80);
        let at = mid.line_col_to_offset(10, 0);
        mid.selections_mut().set_primary(Selection::cursor(at));
        mid.insert(&"paste-line\n".repeat(20)).unwrap();
        assert_lens(&mid);
        assert_eq!(mid.line_cow(10).as_ref(), "paste-line");
        assert!(mid.undo());
        assert_lens(&mid);
        assert!(mid.redo());
        assert_lens(&mid);
    }

    #[test]
    fn sync_rope_from_copies_without_text() {
        let a = Buffer::generate_lines(100);
        let mut b = Buffer::from_text("short");
        b.sync_rope_from(&a);
        assert_eq!(b.line_count(), a.line_count());
        assert_eq!(b.line_len_chars(50), a.line_len_chars(50));
    }

    #[test]
    fn sync_rope_from_copies_line_meta_cache() {
        let mut a = Buffer::from_text("line0\nline1\n");
        a.append_str("line2\n");
        let mut b = Buffer::from_text("x");
        b.sync_rope_from(&a);
        assert_eq!(b.line_len_chars(1), a.line_len_chars(1));
        assert_eq!(b.line_start_utf16(2), a.line_start_utf16(2));
    }

    #[test]
    fn shared_read_snapshot_has_independent_history() {
        let mut buf = Buffer::from_text("hello");
        buf.insert(" world").unwrap();
        let snap = buf.shared_read_snapshot();
        assert!(!snap.can_undo());
        assert!(buf.can_undo());
    }

    #[test]
    fn fork_for_view_shares_history() {
        let mut buf = Buffer::from_text("hello");
        buf.selections_mut().set_primary(Selection::cursor(5));
        buf.insert(" world").unwrap();
        let mut fork = buf.fork_for_view();
        assert_eq!(fork.text(), buf.text());
        assert!(fork.can_undo());
        assert!(buf.can_undo());
        assert!(fork.undo());
        assert_eq!(fork.text(), "hello");
        assert_eq!(buf.text(), "hello");
    }

    #[test]
    fn fork_for_view_shares_line_meta_index_arc() {
        let buf = Buffer::from_text("a\nb\nc\n");
        let _ = buf.line_len_chars(1);
        let fork = buf.fork_for_view();
        let a = buf.line_meta_cache.borrow();
        let b = fork.line_meta_cache.borrow();
        assert!(a.is_some() && b.is_some());
        assert!(Arc::ptr_eq(
            &a.as_ref().unwrap().index,
            &b.as_ref().unwrap().index
        ));
    }

    #[test]
    fn fork_for_view_100k_lines_shares_line_meta_index_arc() {
        let buf = Buffer::generate_lines(100_000);
        let _ = buf.line_len_chars(50_000);
        let fork = buf.shared_read_snapshot();
        let shares_index = {
            let a = buf.line_meta_cache.borrow();
            let b = fork.line_meta_cache.borrow();
            Arc::ptr_eq(&a.as_ref().unwrap().index, &b.as_ref().unwrap().index)
        };
        assert!(shares_index);
        assert_eq!(fork.line_len_chars(50_000), buf.line_len_chars(50_000));
    }

    #[test]
    fn bulk_append_preserves_incremental_line_meta() {
        let mut buf = Buffer::from_text("");
        buf.begin_bulk_update();
        for i in 0..500 {
            buf.append_str(&format!("line {i:04}\n"));
        }
        buf.end_bulk_update();
        assert_eq!(buf.line_count(), 501);
        assert_eq!(buf.line_len_chars(250), 9);
        assert!(buf.line_start_utf16(400) > 0);
    }

    #[test]
    fn lsp_edits_use_pre_apply_document_coordinates() {
        let mut buf = Buffer::from_text("hello world");
        let tx = Transaction {
            kind: TransactionKind::User,
            label: None,
            edits: vec![Edit {
                range: 5..11,
                new_text: EditText::empty(),
            }],
        };
        buf.apply(tx).unwrap();
        let edits = buf.last_lsp_edits();
        assert_eq!(edits.len(), 1);
        let e = &edits[0];
        assert_eq!(e.range_length, 6);
        assert_eq!(e.start_line, 0);
        assert_eq!(e.start_character, 5);
        assert_eq!(e.end_line, 0);
        assert_eq!(e.end_character, 11);
        assert_eq!(e.new_text, EditText::empty());
    }

    #[test]
    fn line_cow_survives_rope_chunk_boundary() {
        let mut buf = Buffer::from_text(&"a".repeat(70_000));
        buf.append_str("\nb");
        assert_eq!(buf.line_len_chars(0), 70_000);
        assert_eq!(buf.line_cow(0).len(), 70_000);
        assert_eq!(buf.line_cow(1).as_ref(), "b");
    }

    #[test]
    fn line_arc_cache_reuses_same_version() {
        let buf = Buffer::from_text("alpha\nbeta\n");
        let a = buf.line_cow(0);
        let b = buf.line_cow(0);
        assert!(Arc::ptr_eq(&a, &b));
    }

    #[test]
    fn snapshot_prefix_is_independent_rope() {
        let buf = Buffer::generate_lines(10_000);
        let snap = buf.snapshot_prefix_bytes(1024);
        assert!(snap.byte_len() < buf.byte_len());
        assert!(!Arc::ptr_eq(&buf.rope, &snap.rope));
    }

    #[test]
    fn for_each_chunk_matches_materialize() {
        let buf = Buffer::from_text("hello\nworld");
        let mut chunks = String::new();
        buf.for_each_chunk(|c| chunks.push_str(c));
        assert_eq!(chunks, buf.materialize_text());
    }

    #[test]
    fn empty_replacement_buffer_must_not_provide_saved_anchor() {
        let mut live = Buffer::from_text("hello world");
        live.set_cursor_offset(6);
        let captured_head = live.primary_selection().head();
        let captured_anchor = live.primary_selection().anchor();
        let _ = std::mem::replace(&mut live, Buffer::from_text(""));
        assert_eq!(live.primary_selection().anchor(), 0);
        assert_eq!(captured_head, 6);
        assert_eq!(captured_anchor, 6);
        // Restoring with the replacement's 0-anchor would select the prefix.
        let mut restored = Buffer::from_text("hello world");
        restored
            .selections_mut()
            .set_primary(Selection::new(0, captured_head));
        assert_eq!(restored.primary_selection().range(), 0..6);
        restored
            .selections_mut()
            .set_primary(Selection::new(captured_anchor, captured_head));
        assert!(restored.primary_selection().is_empty());
        assert_eq!(restored.primary_selection().head(), 6);
    }
}
