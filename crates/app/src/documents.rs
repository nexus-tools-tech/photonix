//! Multi-document tab model.

use std::path::PathBuf;

use photonix_core::Buffer;

use crate::editor::MinimapSnapshot;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DocLoadState {
    /// Buffer contents are in memory.
    Loaded,
    /// Path recorded; load on first activation.
    Pending,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct DocId(pub usize);

pub struct Document {
    /// Stable identity that does not change when tabs are closed/reordered.
    pub key: u64,
    pub buffer: Buffer,
    pub title: String,
    pub dirty: bool,
    /// Buffer version at last load/save — used to detect real edits.
    pub baseline_version: u64,
    pub scroll_line: usize,
    pub cursor: usize,
    /// When false, Markdown files render in preview mode.
    pub markdown_source_mode: bool,
    pub load_state: DocLoadState,
    pub path: Option<PathBuf>,
    /// Stable id for untitled tabs.
    pub untitled_id: Option<u32>,
    /// Backup store key for hot-exit body text.
    pub backup_id: Option<String>,
    /// Fingerprint of on-disk content at last load/save.
    pub disk_fingerprint: Option<u64>,
    /// Bookmark line numbers (0-based).
    pub bookmarks: Vec<usize>,
    /// Selection anchor when it differs from `cursor` (head).
    pub selection_anchor: usize,
    /// Keeps `dirty` true after backup restore until save (baseline matches buffer).
    pub dirty_override: bool,
    /// User-visible reason when hot-exit backup was skipped.
    pub backup_skipped: Option<String>,
    /// Last painted minimap for this tab (follows the document, not the editor).
    pub minimap: Option<MinimapSnapshot>,
}

pub struct DocumentManager {
    pub(crate) docs: Vec<Document>,
    active: usize,
    next_key: u64,
}

impl DocumentManager {
    pub fn empty() -> Self {
        Self {
            docs: Vec::new(),
            active: 0,
            next_key: 1,
        }
    }

    fn alloc_key(&mut self) -> u64 {
        let key = self.next_key;
        self.next_key = self.next_key.saturating_add(1).max(1);
        key
    }

    pub fn key_at(&self, index: usize) -> Option<u64> {
        self.docs.get(index).map(|d| d.key)
    }

    pub fn index_for_key(&self, key: u64) -> Option<usize> {
        self.docs.iter().position(|d| d.key == key)
    }

    pub fn is_empty(&self) -> bool {
        self.docs.is_empty()
    }

    pub fn has_documents(&self) -> bool {
        !self.docs.is_empty()
    }

    pub fn with_single(buffer: Buffer, title: impl Into<String>) -> Self {
        let baseline_version = buffer.version();
        let path = buffer.meta().path.clone();
        Self {
            docs: vec![Document {
                key: 1,
                buffer,
                title: title.into(),
                dirty: false,
                baseline_version,
                scroll_line: 0,
                cursor: 0,
                markdown_source_mode: true,
                load_state: DocLoadState::Loaded,
                path,
                untitled_id: None,
                backup_id: None,
                disk_fingerprint: None,
                bookmarks: Vec::new(),
                selection_anchor: 0,
                dirty_override: false,
                backup_skipped: None,
                minimap: None,
            }],
            active: 0,
            next_key: 2,
        }
    }

    pub fn active(&self) -> &Document {
        self.docs
            .get(self.active)
            .expect("no active document — check is_empty() first")
    }

    pub fn active_mut(&mut self) -> &mut Document {
        self.docs
            .get_mut(self.active)
            .expect("no active document — check is_empty() first")
    }

    pub fn active_index(&self) -> usize {
        self.active
    }

    pub fn set_active(&mut self, index: usize) {
        if index < self.docs.len() {
            self.active = index;
        }
    }

    pub fn tabs(&self) -> impl Iterator<Item = (usize, &str)> {
        self.docs
            .iter()
            .enumerate()
            .map(|(i, d)| (i, d.title.as_str()))
    }

    pub fn push(&mut self, buffer: Buffer, title: impl Into<String>) -> DocId {
        let id = self.docs.len();
        let baseline_version = buffer.version();
        let path = buffer.meta().path.clone();
        let key = self.alloc_key();
        self.docs.push(Document {
            key,
            buffer,
            title: title.into(),
            dirty: false,
            baseline_version,
            scroll_line: 0,
            cursor: 0,
            markdown_source_mode: true,
            load_state: DocLoadState::Loaded,
            path,
            untitled_id: None,
            backup_id: None,
            disk_fingerprint: None,
            bookmarks: Vec::new(),
            selection_anchor: 0,
            dirty_override: false,
            backup_skipped: None,
            minimap: None,
        });
        self.active = id;
        DocId(id)
    }

    pub fn push_untitled(
        &mut self,
        buffer: Buffer,
        title: impl Into<String>,
        untitled_id: u32,
    ) -> DocId {
        let id = self.docs.len();
        let baseline_version = buffer.version();
        let key = self.alloc_key();
        self.docs.push(Document {
            key,
            buffer,
            title: title.into(),
            dirty: false,
            baseline_version,
            scroll_line: 0,
            cursor: 0,
            markdown_source_mode: true,
            load_state: DocLoadState::Loaded,
            path: None,
            untitled_id: Some(untitled_id),
            backup_id: None,
            disk_fingerprint: None,
            bookmarks: Vec::new(),
            selection_anchor: 0,
            dirty_override: false,
            backup_skipped: None,
            minimap: None,
        });
        self.active = id;
        DocId(id)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn push_from_backup(
        &mut self,
        buffer: Buffer,
        title: impl Into<String>,
        path: Option<PathBuf>,
        untitled_id: Option<u32>,
        backup_id: Option<String>,
        disk_fingerprint: Option<u64>,
        bookmarks: Vec<usize>,
        scroll_line: usize,
        cursor: usize,
        selection_anchor: usize,
        markdown_source_mode: bool,
    ) -> DocId {
        let id = self.docs.len();
        let baseline_version = buffer.version();
        let key = self.alloc_key();
        self.docs.push(Document {
            key,
            buffer,
            title: title.into(),
            dirty: true,
            dirty_override: true,
            baseline_version,
            scroll_line,
            cursor,
            selection_anchor,
            markdown_source_mode,
            load_state: DocLoadState::Loaded,
            path,
            untitled_id,
            backup_id,
            disk_fingerprint,
            bookmarks,
            backup_skipped: None,
            minimap: None,
        });
        self.active = id;
        DocId(id)
    }

    pub fn push_pending_with_meta(
        &mut self,
        path: PathBuf,
        title: impl Into<String>,
        backup_id: Option<String>,
        disk_fingerprint: Option<u64>,
        bookmarks: Vec<usize>,
    ) -> DocId {
        let id = self.docs.len();
        let mut buffer = Buffer::from_text("");
        buffer.meta_mut().path = Some(path.clone());
        let dirty_override = backup_id.is_some();
        let key = self.alloc_key();
        self.docs.push(Document {
            key,
            buffer,
            title: title.into(),
            dirty: dirty_override,
            baseline_version: 0,
            scroll_line: 0,
            cursor: 0,
            markdown_source_mode: true,
            load_state: DocLoadState::Pending,
            path: Some(path),
            untitled_id: None,
            backup_id,
            disk_fingerprint,
            bookmarks,
            selection_anchor: 0,
            dirty_override,
            backup_skipped: None,
            minimap: None,
        });
        self.active = id;
        DocId(id)
    }

    pub fn push_pending(&mut self, path: PathBuf, title: impl Into<String>) -> DocId {
        let id = self.docs.len();
        let mut buffer = Buffer::from_text("");
        buffer.meta_mut().path = Some(path.clone());
        let key = self.alloc_key();
        self.docs.push(Document {
            key,
            buffer,
            title: title.into(),
            dirty: false,
            baseline_version: 0,
            scroll_line: 0,
            cursor: 0,
            markdown_source_mode: true,
            load_state: DocLoadState::Pending,
            path: Some(path),
            untitled_id: None,
            backup_id: None,
            disk_fingerprint: None,
            bookmarks: Vec::new(),
            selection_anchor: 0,
            dirty_override: false,
            backup_skipped: None,
            minimap: None,
        });
        self.active = id;
        DocId(id)
    }

    pub fn is_pending(&self, index: usize) -> bool {
        self.docs
            .get(index)
            .is_some_and(|d| d.load_state == DocLoadState::Pending)
    }

    pub fn mark_loaded(&mut self, index: usize, buffer: Buffer) {
        if let Some(doc) = self.docs.get_mut(index) {
            doc.baseline_version = buffer.version();
            doc.path = buffer.meta().path.clone();
            doc.buffer = buffer;
            doc.load_state = DocLoadState::Loaded;
            doc.minimap = None;
            if doc.dirty_override {
                doc.dirty = true;
            }
        }
    }

    pub fn mark_saved(&mut self, index: usize, version: u64) {
        if let Some(doc) = self.docs.get_mut(index) {
            doc.baseline_version = version;
            doc.dirty = false;
            doc.dirty_override = false;
            doc.backup_skipped = None;
        }
    }

    pub fn close_tab(&mut self, index: usize) -> bool {
        if index >= self.docs.len() {
            return false;
        }
        self.docs.remove(index);
        if self.docs.is_empty() {
            self.active = 0;
            return true;
        }
        if self.active >= self.docs.len() {
            self.active = self.docs.len() - 1;
        } else if index < self.active {
            self.active -= 1;
        }
        true
    }

    pub fn len(&self) -> usize {
        self.docs.len()
    }

    pub fn any_dirty(&self) -> bool {
        self.docs.iter().any(|d| d.dirty)
    }

    /// Remap a document slot index after `removed` was deleted.
    /// `None` means the index referred to the removed document.
    pub fn remap_index_after_remove(index: usize, removed: usize) -> Option<usize> {
        if index == removed {
            None
        } else if index > removed {
            Some(index - 1)
        } else {
            Some(index)
        }
    }

    /// Tab index for an already-open file path, if any.
    ///
    /// Pass the editor's loaded path/index when the active tab's buffer lives in the
    /// editor (swapped out of the document slot). The loaded index is only trusted
    /// when that slot still claims the same path — otherwise a close that shifts
    /// later tabs into the old index would mix titles with the live buffer.
    pub fn index_for_path(
        &self,
        path: &std::path::Path,
        loaded_editor_path: Option<&std::path::Path>,
        loaded_idx: Option<usize>,
    ) -> Option<usize> {
        if let (Some(editor_path), Some(idx)) = (loaded_editor_path, loaded_idx) {
            if paths_refer_to_same_file(editor_path, path) {
                if let Some(doc) = self.docs.get(idx) {
                    let slot_matches = doc
                        .path
                        .as_deref()
                        .is_some_and(|open| paths_refer_to_same_file(open, path));
                    if slot_matches {
                        return Some(idx);
                    }
                }
            }
        }
        self.docs.iter().position(|d| {
            if d.load_state == DocLoadState::Pending {
                return d
                    .path
                    .as_deref()
                    .is_some_and(|open| paths_refer_to_same_file(open, path));
            }
            d.path
                .as_deref()
                .or(d.buffer.meta().path.as_deref())
                .is_some_and(|open| paths_refer_to_same_file(open, path))
        })
    }
}

impl Document {
    pub fn set_disk_path(&mut self, path: PathBuf) {
        if let Some(name) = path.file_name().and_then(|n| n.to_str()) {
            self.title = name.to_string();
        }
        self.path = Some(path.clone());
        self.buffer.meta_mut().path = Some(path);
    }
}

/// Lexically normalize a path for equivalence comparison.
/// - Unifies `\` and `/` separators to `/`.
/// - Strips Windows verbatim prefixes (`\\?\` and `//?/`).
/// - Strips trailing slashes.
/// - Case-folds on Windows (case-insensitive filesystem).
pub(crate) fn normalize_path_for_compare(p: &std::path::Path) -> String {
    let s = p.to_string_lossy();
    let mut s = s.replace('\\', "/");
    if let Some(stripped) = s.strip_prefix("//?/") {
        s = stripped.to_string();
    } else if let Some(stripped) = s.strip_prefix("/?/") {
        s = stripped.to_string();
    }
    while s.len() > 1 && s.ends_with('/') {
        s.pop();
    }
    #[cfg(windows)]
    {
        s.to_ascii_lowercase()
    }
    #[cfg(not(windows))]
    {
        s
    }
}

pub(crate) fn paths_refer_to_same_file(a: &std::path::Path, b: &std::path::Path) -> bool {
    let norm_a = normalize_path_for_compare(a);
    let norm_b = normalize_path_for_compare(b);
    if norm_a == norm_b {
        return true;
    }
    if norm_a.is_empty() || norm_b.is_empty() {
        return false;
    }

    // Bare filename comparison: if either path is a simple filename without slashes
    // (e.g. "check.md" matching "d:/workspace/browser-plus-plus/check.md").
    let has_slash_a = norm_a.contains('/');
    let has_slash_b = norm_b.contains('/');
    if !has_slash_a || !has_slash_b {
        let name_a = norm_a.rsplit('/').next().unwrap_or(&norm_a);
        let name_b = norm_b.rsplit('/').next().unwrap_or(&norm_b);
        if name_a == name_b {
            return true;
        }
    }

    // Relative suffix comparison: e.g. "browser-plus-plus/check.md" matching "d:/workspace/browser-plus-plus/check.md"
    let a_is_rel = !norm_a.starts_with('/') && !norm_a.contains(':');
    let b_is_rel = !norm_b.starts_with('/') && !norm_b.contains(':');
    if a_is_rel && !b_is_rel && norm_b.ends_with(&format!("/{}", norm_a)) {
        return true;
    }
    if b_is_rel && !a_is_rel && norm_a.ends_with(&format!("/{}", norm_b)) {
        return true;
    }

    // Disk canonicalization fallback if both paths can be resolved on disk
    match (a.canonicalize(), b.canonicalize()) {
        (Ok(ca), Ok(cb)) => normalize_path_for_compare(&ca) == normalize_path_for_compare(&cb),
        _ => false,
    }
}

fn paths_equal(a: &std::path::Path, b: &std::path::Path) -> bool {
    normalize_path_for_compare(a) == normalize_path_for_compare(b)
}

#[cfg(test)]
mod tests {
    use super::*;
    use photonix_core::Buffer;

    #[test]
    fn index_for_path_finds_open_document() {
        let mut buf = Buffer::from_text("hello");
        buf.meta_mut().path = Some(std::path::PathBuf::from("test.txt"));
        let mut mgr = DocumentManager::empty();
        mgr.push(buf, "test.txt");
        assert_eq!(
            mgr.index_for_path(std::path::Path::new("test.txt"), None, None),
            Some(0)
        );
    }

    #[test]
    fn index_for_path_finds_active_editor_document() {
        let mut buf = Buffer::from_text("hello");
        buf.meta_mut().path = Some(std::path::PathBuf::from("active.txt"));
        let mut mgr = DocumentManager::empty();
        mgr.push(buf, "active.txt");
        // Active tab buffer swapped into editor; document slot is empty.
        let empty = Buffer::from_text("");
        mgr.docs[0].buffer = empty;
        let path = std::path::Path::new("active.txt");
        assert_eq!(
            mgr.index_for_path(path, None, None),
            Some(0),
            "Document.path still identifies the swapped-out live tab"
        );
        assert_eq!(mgr.index_for_path(path, Some(path), Some(0)), Some(0));
    }

    #[test]
    fn push_from_backup_marks_dirty_override() {
        let buf = Buffer::from_text("unsaved");
        let mut mgr = DocumentManager::empty();
        let id = mgr.push_from_backup(
            buf,
            "test",
            None,
            None,
            Some("bid".into()),
            None,
            vec![],
            2,
            3,
            1,
            true,
        );
        let doc = &mgr.docs[id.0];
        assert!(doc.dirty);
        assert!(doc.dirty_override);
        assert_eq!(doc.scroll_line, 2);
        assert_eq!(doc.cursor, 3);
        assert_eq!(doc.selection_anchor, 1);
    }

    #[test]
    fn pending_tab_stays_unloaded_until_mark_loaded() {
        let path = std::path::PathBuf::from("pending.txt");
        let mut mgr = DocumentManager::empty();
        let id = mgr.push_pending(path.clone(), "pending.txt");
        assert!(mgr.is_pending(id.0));
        assert_eq!(mgr.docs[id.0].buffer.len(), 0);
        let mut buf = Buffer::from_text("loaded");
        buf.meta_mut().path = Some(path);
        mgr.mark_loaded(id.0, buf);
        assert!(!mgr.is_pending(id.0));
        assert_eq!(mgr.active().buffer.line_cow(0).as_ref(), "loaded");
    }

    #[test]
    fn tabs_hold_independent_minimap_snapshots() {
        use crate::editor::MinimapBar;

        let mut mgr = DocumentManager::empty();
        mgr.push(Buffer::from_text("a\nb"), "a");
        mgr.push(Buffer::from_text("c\nd\ne"), "b");
        mgr.docs[0].minimap = Some(MinimapSnapshot::from_bars(
            0,
            vec![
                MinimapBar { width_frac: 0.2 },
                MinimapBar { width_frac: 1.0 },
            ],
            true,
        ));
        mgr.docs[1].minimap = Some(MinimapSnapshot::from_bars(
            0,
            vec![MinimapBar { width_frac: 1.0 }],
            true,
        ));
        assert_eq!(mgr.docs[0].minimap.as_ref().unwrap().bars.len(), 2);
        assert_eq!(mgr.docs[1].minimap.as_ref().unwrap().bars.len(), 1);

        mgr.mark_loaded(0, Buffer::from_text("replaced"));
        assert!(mgr.docs[0].minimap.is_none());
        assert!(mgr.docs[1].minimap.is_some());
    }

    #[test]
    fn remap_index_after_remove_drops_closed_slot() {
        assert_eq!(DocumentManager::remap_index_after_remove(0, 0), None);
        assert_eq!(DocumentManager::remap_index_after_remove(2, 0), Some(1));
        assert_eq!(DocumentManager::remap_index_after_remove(1, 2), Some(1));
    }

    #[test]
    fn close_tab_preserves_remaining_keys_and_active_file() {
        let mut mgr = DocumentManager::empty();
        let mut a = Buffer::from_text("aaa");
        a.meta_mut().path = Some(std::path::PathBuf::from("a.txt"));
        let mut b = Buffer::from_text("bbb");
        b.meta_mut().path = Some(std::path::PathBuf::from("b.txt"));
        let mut c = Buffer::from_text("ccc");
        c.meta_mut().path = Some(std::path::PathBuf::from("c.txt"));
        mgr.push(a, "a.txt");
        mgr.push(b, "b.txt");
        mgr.push(c, "c.txt");
        mgr.set_active(0);
        let b_key = mgr.key_at(1).unwrap();
        let c_key = mgr.key_at(2).unwrap();

        assert!(mgr.close_tab(0));
        assert_eq!(mgr.len(), 2);
        assert_eq!(mgr.active_index(), 0);
        assert_eq!(mgr.docs[0].title, "b.txt");
        assert_eq!(mgr.docs[0].key, b_key);
        assert_eq!(mgr.docs[1].key, c_key);
        assert_eq!(mgr.index_for_key(c_key), Some(1));
        assert_eq!(
            mgr.index_for_path(
                std::path::Path::new("a.txt"),
                Some(std::path::Path::new("a.txt")),
                Some(0)
            ),
            None,
            "stale editor index must not map closed file onto the next tab"
        );
        assert_eq!(
            mgr.index_for_path(std::path::Path::new("b.txt"), None, None),
            Some(0)
        );
    }

    #[test]
    fn keys_survive_closing_a_preceding_tab() {
        let mut mgr = DocumentManager::empty();
        mgr.push(Buffer::from_text("a"), "a");
        mgr.push(Buffer::from_text("b"), "b");
        mgr.push(Buffer::from_text("c"), "c");
        mgr.set_active(2);
        let c_key = mgr.key_at(2).unwrap();
        assert!(mgr.close_tab(1));
        assert_eq!(mgr.active_index(), 1);
        assert_eq!(mgr.index_for_key(c_key), Some(1));
        assert_eq!(mgr.docs[1].title, "c");
    }
    #[test]
    fn paths_refer_to_same_file_handles_slashes_and_prefixes() {
        assert!(paths_refer_to_same_file(
            std::path::Path::new("D:/Workspace/project/file.md"),
            std::path::Path::new("D:\\Workspace\\project\\file.md"),
        ));
        // Verbatim-prefix stripping + case-insensitive drive comparison are
        // Windows-only semantics (case-folding is cfg(windows) in
        // normalize_path_for_compare; on Unix D:/... is a distinct path).
        #[cfg(windows)]
        assert!(paths_refer_to_same_file(
            std::path::Path::new(r"\\?\D:\Workspace\project\file.md"),
            std::path::Path::new("d:/workspace/project/file.md"),
        ));
        assert!(paths_refer_to_same_file(
            std::path::Path::new("file.md"),
            std::path::Path::new("D:\\Workspace\\project\\file.md"),
        ));
        assert!(paths_refer_to_same_file(
            std::path::Path::new("project/file.md"),
            std::path::Path::new("D:\\Workspace\\project\\file.md"),
        ));
        assert!(!paths_refer_to_same_file(
            std::path::Path::new("D:/Workspace/a/file.md"),
            std::path::Path::new("D:/Workspace/b/file.md"),
        ));
    }
}
