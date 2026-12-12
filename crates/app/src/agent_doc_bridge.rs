//! Open-document mirror for agent tools (buffer-first writes).

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use photonix_core::Buffer;

use crate::documents::{paths_refer_to_same_file, DocumentManager};
use crate::editor::buffer_search::{bounded_buffer_prefix, count_literal_in_buffer};

#[derive(Debug, Clone)]
pub enum PendingDocEdit {
    FullReplace {
        path: PathBuf,
        new_content: String,
        label: String,
    },
    SearchReplace {
        path: PathBuf,
        old_string: String,
        new_string: String,
        replace_all: bool,
        label: String,
    },
}

/// Snapshot of open tab buffers for agent tools (rope clone is cheap).
#[derive(Debug, Default)]
pub struct AgentLiveDocs {
    tabs: Vec<(PathBuf, Buffer)>,
}

impl AgentLiveDocs {
    pub fn refresh(
        &mut self,
        docs: &DocumentManager,
        loaded_idx: Option<usize>,
        loaded_buffer: &Buffer,
    ) {
        self.tabs.clear();
        for (i, doc) in docs.docs.iter().enumerate() {
            let loaded = loaded_idx == Some(i);
            // The active tab's rope lives in the editor; the document slot is an
            // empty placeholder. Prefer Document.path so swapped tabs stay visible.
            let path = if loaded {
                loaded_buffer
                    .meta()
                    .path
                    .clone()
                    .or_else(|| doc.path.clone())
                    .or_else(|| doc.buffer.meta().path.clone())
            } else {
                doc.path.clone().or_else(|| doc.buffer.meta().path.clone())
            };
            let Some(path) = path else {
                continue;
            };
            let buffer = if loaded {
                loaded_buffer.shared_read_snapshot()
            } else {
                doc.buffer.shared_read_snapshot()
            };
            self.tabs.push((path, buffer));
        }
    }

    pub fn buffer_for(&self, abs: &Path) -> Option<&Buffer> {
        self.tabs
            .iter()
            .find(|(p, _)| paths_refer_to_same_file(p.as_path(), abs))
            .map(|(_, b)| b)
    }

    pub fn count_literal(&self, abs: &Path, needle: &str) -> Option<usize> {
        Some(count_literal_in_buffer(self.buffer_for(abs)?, needle))
    }

    pub fn grep_buffer(
        &self,
        abs: &Path,
        opts: &photonix_search::SearchOptions,
        max_matches: usize,
    ) -> Option<Vec<photonix_search::LineMatch>> {
        let buf = self.buffer_for(abs)?;
        let (matches, _) =
            crate::editor::buffer_search::find_all_line_matches_in_buffer(buf, opts, max_matches);
        if matches.is_empty() {
            None
        } else {
            Some(matches)
        }
    }

    pub fn open_paths(&self) -> impl Iterator<Item = &Path> {
        self.tabs.iter().map(|(path, _)| path.as_path())
    }
}

fn agent_buffer_snippet(buf: &Buffer) -> String {
    crate::editor::buffer_search::materialize_if_small(buf)
        .unwrap_or_else(|| bounded_buffer_prefix(buf, 8192.min(buf.len())))
}

#[derive(Debug, Default)]
pub struct AgentDocumentBridge {
    open_paths: HashSet<PathBuf>,
    pending: Vec<PendingDocEdit>,
    pending_trash: Vec<PathBuf>,
    live_docs: Option<Arc<Mutex<AgentLiveDocs>>>,
}

impl AgentDocumentBridge {
    pub fn new_shared() -> Arc<Mutex<Self>> {
        Arc::new(Mutex::new(Self::default()))
    }

    pub fn clear(&mut self) {
        self.open_paths.clear();
        self.pending.clear();
        self.pending_trash.clear();
    }

    pub fn set_live_docs(&mut self, live: Arc<Mutex<AgentLiveDocs>>) {
        self.live_docs = Some(live);
    }

    pub fn count_literal_open(&self, abs: &Path, needle: &str) -> Option<usize> {
        let live = self.live_docs.as_ref()?.lock().ok()?;
        live.count_literal(abs, needle)
    }

    pub fn snapshot_open_docs(
        &mut self,
        docs: &DocumentManager,
        _loaded_idx: Option<usize>,
        active_editor: Option<(&Path, &str)>,
    ) {
        self.open_paths.clear();
        for doc in &docs.docs {
            if let Some(path) = doc.path.clone().or_else(|| doc.buffer.meta().path.clone()) {
                self.open_paths.insert(path);
            }
        }
        if let Some((path, _)) = active_editor {
            self.open_paths.insert(path.to_path_buf());
        }
    }

    /// Map a tool path to an open tab: same file, or a unique basename match.
    /// Lets `commit_log.txt` hit `D:\commit_log.txt` when that tab is open.
    pub fn resolve_open_path(&self, requested: &Path) -> Option<PathBuf> {
        let mut paths: Vec<PathBuf> = self.open_paths.iter().cloned().collect();
        if let Some(live) = &self.live_docs {
            if let Ok(guard) = live.lock() {
                for p in guard.open_paths() {
                    if !paths
                        .iter()
                        .any(|existing| paths_refer_to_same_file(existing, p))
                    {
                        paths.push(p.to_path_buf());
                    }
                }
            }
        }
        for p in &paths {
            if paths_refer_to_same_file(p, requested) {
                return Some(p.clone());
            }
        }
        let Some(req_name) = requested.file_name() else {
            return None;
        };
        let mut unique: Option<PathBuf> = None;
        for p in &paths {
            let Some(name) = p.file_name() else {
                continue;
            };
            let same = {
                #[cfg(windows)]
                {
                    name.eq_ignore_ascii_case(req_name)
                }
                #[cfg(not(windows))]
                {
                    name == req_name
                }
            };
            if !same {
                continue;
            }
            if unique
                .as_ref()
                .is_some_and(|existing| !paths_refer_to_same_file(existing, p))
            {
                return None;
            }
            unique = Some(p.clone());
        }
        unique
    }

    pub fn is_open(&self, abs: &Path) -> bool {
        self.open_paths
            .iter()
            .any(|p| paths_refer_to_same_file(p, abs))
    }

    /// Read open document text from live buffer snapshots (no String mirror map).
    pub fn read_open_buffer_text(&self, abs: &Path) -> Option<String> {
        let live = self.live_docs.as_ref()?.lock().ok()?;
        live.buffer_for(abs).map(agent_buffer_snippet)
    }

    pub fn queue_full_replace(&mut self, abs: PathBuf, content: String, label: String) {
        self.pending.push(PendingDocEdit::FullReplace {
            path: abs,
            new_content: content,
            label,
        });
    }

    pub fn queue_search_replace(
        &mut self,
        abs: PathBuf,
        old_string: String,
        new_string: String,
        replace_all: bool,
        label: String,
    ) {
        self.pending.push(PendingDocEdit::SearchReplace {
            path: abs,
            old_string,
            new_string,
            replace_all,
            label,
        });
    }

    pub fn grep_buffer_for_path(
        &self,
        abs: &Path,
        opts: &photonix_search::SearchOptions,
        max_matches: usize,
    ) -> Option<Vec<photonix_search::LineMatch>> {
        let live = self.live_docs.as_ref()?.lock().ok()?;
        live.grep_buffer(abs, opts, max_matches)
    }

    pub fn grep_open_paths(
        &self,
        opts: &photonix_search::SearchOptions,
        scope_directory: Option<&Path>,
        max_matches: usize,
    ) -> Vec<(PathBuf, Vec<photonix_search::LineMatch>)> {
        let Some(live) = &self.live_docs else {
            return Vec::new();
        };
        let Ok(guard) = live.lock() else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for path in guard.open_paths() {
            if let Some(dir) = scope_directory {
                if !path.starts_with(dir) {
                    continue;
                }
            }
            if let Some(matches) = guard.grep_buffer(path, opts, max_matches) {
                out.push((path.to_path_buf(), matches));
            }
        }
        out
    }

    pub fn take_pending(&mut self) -> Vec<PendingDocEdit> {
        std::mem::take(&mut self.pending)
    }

    pub fn queue_trash(&mut self, path: PathBuf) {
        self.open_paths
            .retain(|p| !paths_refer_to_same_file(p, &path));
        self.pending_trash.push(path);
    }

    pub fn take_pending_trash(&mut self) -> Vec<PathBuf> {
        std::mem::take(&mut self.pending_trash)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use photonix_core::Buffer;

    #[test]
    fn live_docs_reads_active_buffer() {
        let mut mgr = DocumentManager::empty();
        let mut buf = Buffer::from_text("from slot");
        buf.meta_mut().path = Some(PathBuf::from("a.md"));
        mgr.push(buf, "a.md");

        let mut live = AgentLiveDocs::default();
        live.refresh(&mgr, Some(0), &mgr.docs[0].buffer);

        let mut bridge = AgentDocumentBridge::default();
        bridge.set_live_docs(Arc::new(Mutex::new(live)));
        bridge.snapshot_open_docs(&mgr, Some(0), None);
        assert_eq!(
            bridge.read_open_buffer_text(Path::new("a.md")),
            Some("from slot".into())
        );
    }

    #[test]
    fn live_docs_includes_swapped_active_tab() {
        let abs = if cfg!(windows) {
            PathBuf::from(r"D:\commit_log.txt")
        } else {
            PathBuf::from("/tmp/commit_log.txt")
        };
        let mut live_buf = Buffer::from_text("quoted passage");
        live_buf.meta_mut().path = Some(abs.clone());

        let mut mgr = DocumentManager::empty();
        let mut slot = Buffer::from_text("quoted passage");
        slot.meta_mut().path = Some(abs.clone());
        mgr.push(slot, "commit_log.txt");
        mgr.docs[0].buffer = Buffer::from_text("");

        let mut live = AgentLiveDocs::default();
        live.refresh(&mgr, Some(0), &live_buf);

        let mut bridge = AgentDocumentBridge::default();
        bridge.set_live_docs(Arc::new(Mutex::new(live)));
        bridge.snapshot_open_docs(&mgr, Some(0), Some((abs.as_path(), "quoted passage")));
        assert!(bridge.is_open(&abs));
        assert_eq!(
            bridge.read_open_buffer_text(&abs),
            Some("quoted passage".into())
        );
        assert_eq!(
            bridge.resolve_open_path(Path::new("commit_log.txt")),
            Some(abs)
        );
    }
}
