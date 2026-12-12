//! Workspace filesystem bridge for AI agent tools.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use photonix_ai::{unified_diff, EditMeta, HostError, ToolHost, WriteMeta};
use photonix_search::{
    search_workspace_files_with_overrides, SearchMode, SearchOptions, WorkspaceFileScope,
};
use photonix_workspace::{walk_workspace, IgnoreMatcher, Workspace};

use crate::agent_doc_bridge::AgentDocumentBridge;

pub struct WorkspaceToolHost {
    workspace: Workspace,
    ignore: IgnoreMatcher,
    doc_bridge: Option<Arc<Mutex<AgentDocumentBridge>>>,
    workspace_id: String,
    turn_baselines: Arc<Mutex<HashMap<PathBuf, String>>>,
}

impl WorkspaceToolHost {
    pub fn new(workspace: Workspace) -> Self {
        let workspace_id = workspace.id.0.clone();
        let ignore = workspace.load_ignore();
        Self {
            workspace,
            ignore,
            doc_bridge: None,
            workspace_id,
            turn_baselines: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    pub fn with_doc_bridge(
        workspace: Workspace,
        doc_bridge: Arc<Mutex<AgentDocumentBridge>>,
    ) -> Self {
        let mut host = Self::new(workspace);
        host.doc_bridge = Some(doc_bridge);
        host
    }

    fn resolve(&self, path: &Path) -> Result<PathBuf, HostError> {
        if let Some(open) = self.resolve_open_document(path) {
            return Ok(open);
        }
        let abs = if path.is_absolute() {
            path.to_path_buf()
        } else {
            self.workspace.root.join(path)
        };
        self.workspace
            .normalize_in_workspace(&abs)
            .ok_or(HostError::OutsideWorkspace)
    }

    fn resolve_open_document(&self, path: &Path) -> Option<PathBuf> {
        self.doc_bridge
            .as_ref()
            .and_then(|b| b.lock().ok())
            .and_then(|b| b.resolve_open_path(path))
    }

    pub fn calculate_turn_cumulative_diffs(&self) -> Vec<crate::chat_panel::FileDiffStats> {
        let Ok(baselines) = self.turn_baselines.lock() else {
            return Vec::new();
        };
        let mut results = Vec::new();
        for (abs, baseline) in baselines.iter() {
            let current = if self.is_open(abs) {
                self.doc_bridge
                    .as_ref()
                    .and_then(|b| b.lock().ok())
                    .and_then(|b| b.read_open_buffer_text(abs))
                    .or_else(|| self.read_source(abs).ok())
                    .unwrap_or_default()
            } else {
                self.read_source(abs).unwrap_or_default()
            };
            if current != *baseline {
                let label = self.rel_display(abs);
                let diff_text = unified_diff(baseline, &current, &label);
                let file_display = abs
                    .file_name()
                    .map(|n| n.to_string_lossy().to_string())
                    .unwrap_or_else(|| label.clone());
                let mut additions = 0;
                let mut deletions = 0;
                for line in diff_text.lines() {
                    if line.starts_with("+++ ") || line.starts_with("--- ") {
                        continue;
                    }
                    if line.starts_with('+') {
                        additions += 1;
                    } else if line.starts_with('-') {
                        deletions += 1;
                    }
                }
                results.push(crate::chat_panel::FileDiffStats {
                    file_display,
                    additions,
                    deletions,
                    diff_content: diff_text,
                });
            }
        }
        results
    }

    fn rel_display(&self, abs: &Path) -> String {
        abs.strip_prefix(&self.workspace.root)
            .unwrap_or(abs)
            .display()
            .to_string()
    }

    fn is_open(&self, abs: &Path) -> bool {
        self.doc_bridge
            .as_ref()
            .and_then(|b| b.lock().ok())
            .is_some_and(|b| b.is_open(abs))
    }

    fn read_source(&self, abs: &Path) -> Result<String, HostError> {
        // PDF files: parse full structured Markdown content for AI
        if abs
            .extension()
            .and_then(|s| s.to_str())
            .is_some_and(|s| s.eq_ignore_ascii_case("pdf"))
        {
            if abs.exists() {
                if let Ok(doc) = photonix_pdf::PdfDocument::open(abs) {
                    if let Ok(md) = photonix_pdf::pdf_to_markdown(
                        &doc,
                        &photonix_pdf::MarkdownExportOptions::default(),
                    ) {
                        if !md.trim().is_empty() {
                            return Ok(md);
                        }
                    }
                    if let Ok(text) = photonix_pdf::extract_all_text(&doc) {
                        if !text.trim().is_empty() {
                            return Ok(text);
                        }
                    }
                }
            }
        }

        if let Some(bridge) = &self.doc_bridge {
            if let Ok(guard) = bridge.lock() {
                if let Some(text) = guard.read_open_buffer_text(abs) {
                    if !text.is_empty() || !abs.is_file() {
                        return Ok(text);
                    }
                }
            }
        }
        if abs.is_dir() {
            return Ok(String::new());
        }
        if abs.is_file() {
            return crate::editor::buffer_search::read_disk_file_capped(
                abs,
                crate::editor::buffer_search::AGENT_DISK_READ_CAP,
            )
            .map_err(HostError::Io);
        }
        Ok(String::new())
    }

    fn is_ignored(&self, abs: &Path) -> bool {
        if self.is_open(abs) {
            return false;
        }
        let rel = abs
            .strip_prefix(&self.workspace.root)
            .unwrap_or(abs)
            .to_string_lossy()
            .replace('\\', "/");
        self.ignore.should_skip(&rel)
    }

    fn log_tool(&self, tool: &str, path: &Path) {
        tracing::debug!(
            target: "ai.agent.tool",
            op = "ai.tool",
            phase = "ok",
            workspace_id = %self.workspace_id,
            tool,
            path = %self.rel_display(path),
            "agent tool"
        );
    }

    fn grep_open_buffer(
        &self,
        abs: &Path,
        opts: &SearchOptions,
        max_matches: usize,
    ) -> Option<photonix_search::FileMatchGroup> {
        let bridge = self.doc_bridge.as_ref()?.lock().ok()?;
        let matches = bridge.grep_buffer_for_path(abs, opts, max_matches)?;
        Some(photonix_search::FileMatchGroup {
            source: photonix_search::MatchSource::Disk(abs.to_path_buf()),
            display_name: self.rel_display(abs),
            matches,
        })
    }
}

impl ToolHost for WorkspaceToolHost {
    fn peek_text(&self, path: &Path) -> Result<String, HostError> {
        let abs = self.resolve(path)?;
        if abs.is_dir() {
            return Err(HostError::NotFound(format!(
                "{} is a directory",
                self.rel_display(&abs)
            )));
        }
        if self.is_ignored(&abs) {
            return Err(HostError::Other(format!(
                "path is ignored by workspace rules: {}",
                self.rel_display(&abs)
            )));
        }
        self.read_source(&abs)
    }

    fn read_text(
        &self,
        path: &Path,
        offset: Option<usize>,
        limit: Option<usize>,
    ) -> Result<String, HostError> {
        let abs = self.resolve(path)?;
        self.log_tool("read", &abs);
        if !abs.is_dir() && self.is_ignored(&abs) {
            return Err(HostError::Other(format!(
                "path is ignored by workspace rules: {}",
                self.rel_display(&abs)
            )));
        }
        if abs.is_dir() {
            let mut names: Vec<String> = std::fs::read_dir(&abs)?
                .filter_map(|e| e.ok())
                .map(|e| {
                    let name = e.file_name().to_string_lossy().into_owned();
                    if e.path().is_dir() {
                        format!("{name}/")
                    } else {
                        name
                    }
                })
                .collect();
            names.sort();
            return Ok(names.join("\n"));
        }
        let rel_display = self.rel_display(&abs);
        let text = self.read_source(&abs)?;
        let lines: Vec<&str> = text.lines().collect();
        let total_lines = lines.len();
        if total_lines == 0 {
            return Ok(format!(
                "<path>{}</path>\n<type>file</type>\n<content>\n(Empty file)\n</content>",
                rel_display
            ));
        }
        let start = offset.unwrap_or(1).saturating_sub(1);
        let lim = limit.unwrap_or(2000);
        if start >= total_lines {
            return Ok(format!(
                "<path>{}</path>\n<type>file</type>\n<content>\n(Offset {} is out of range for this file — total {} lines)\n</content>",
                rel_display,
                start + 1,
                total_lines
            ));
        }
        let end = (start + lim).min(total_lines);
        let body = lines[start..end]
            .iter()
            .enumerate()
            .map(|(i, line)| {
                let truncated = truncate_line(line, MAX_READ_LINE_CHARS);
                format!("{}: {}", start + i + 1, truncated)
            })
            .collect::<Vec<_>>()
            .join("\n");

        let summary_note = if end < total_lines {
            format!(
                "\n\n(Showing lines {}-{} of {}. Use offset={} to continue.)",
                start + 1,
                end,
                total_lines,
                end + 1
            )
        } else {
            format!("\n\n(End of file - total {} lines)", total_lines)
        };

        Ok(format!(
            "<path>{}</path>\n<type>file</type>\n<content>\n{}{}\n</content>",
            rel_display,
            body,
            summary_note
        ))
    }

    fn list_dir(&self, path: &Path) -> Result<Vec<String>, HostError> {
        let abs = self.resolve(path)?;
        self.log_tool("list_dir", &abs);
        if !abs.is_dir() {
            return Err(HostError::NotFound(abs.display().to_string()));
        }
        let mut names: Vec<String> = std::fs::read_dir(&abs)?
            .filter_map(|e| e.ok())
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        Ok(names)
    }

    fn write_text(&self, path: &Path, content: &str) -> Result<WriteMeta, HostError> {
        let abs = self.resolve(path)?;
        self.log_tool("write", &abs);
        let on_disk = abs.is_file();
        let created = !on_disk && !self.is_open(&abs);
        let label = self.rel_display(&abs);
        let old = if self.is_open(&abs) {
            self.doc_bridge
                .as_ref()
                .and_then(|b| b.lock().ok())
                .and_then(|b| b.read_open_buffer_text(&abs))
                .unwrap_or_default()
        } else if on_disk {
            self.read_source(&abs).unwrap_or_default()
        } else {
            String::new()
        };
        if let Ok(mut baselines) = self.turn_baselines.lock() {
            baselines.entry(abs.clone()).or_insert_with(|| old.clone());
        }
        let diff = unified_diff(&old, content, &label);

        let is_open = self.is_open(&abs);
        photonix_logging::px_info!(
            target: "agent.host",
            op = "tool.write",
            path = %path.display(),
            abs = %abs.display(),
            is_open,
            "agent write_text called"
        );

        if is_open {
            if let Some(bridge) = &self.doc_bridge {
                if let Ok(mut guard) = bridge.lock() {
                    guard.queue_full_replace(abs.clone(), content.to_string(), label.clone());
                    photonix_logging::px_info!(
                        target: "agent.host",
                        op = "tool.write.queue",
                        abs = %abs.display(),
                        "agent write queued to doc_bridge"
                    );
                }
            }
        } else {
            if let Some(parent) = abs.parent() {
                std::fs::create_dir_all(parent)?;
            }
            std::fs::write(&abs, content)?;
            photonix_logging::px_info!(
                target: "agent.host",
                op = "tool.write.disk",
                abs = %abs.display(),
                bytes = content.len(),
                "agent write written directly to disk (not open in editor)"
            );
        }

        Ok(WriteMeta {
            path: abs,
            created,
            diff,
        })
    }

    fn edit_text(
        &self,
        path: &Path,
        old_string: &str,
        new_string: &str,
        replace_all: bool,
    ) -> Result<EditMeta, HostError> {
        let abs = self.resolve(path)?;
        self.log_tool("edit", &abs);
        let label = self.rel_display(&abs);

        let mut actual_old = old_string.to_string();
        let mut actual_new = new_string.to_string();

        let is_open = self.is_open(&abs);
        let current_text = if is_open {
            self.doc_bridge
                .as_ref()
                .and_then(|b| b.lock().ok())
                .and_then(|b| b.read_open_buffer_text(&abs))
                .or_else(|| self.read_source(&abs).ok())
                .unwrap_or_default()
        } else {
            self.read_source(&abs).unwrap_or_default()
        };
        if let Ok(mut baselines) = self.turn_baselines.lock() {
            baselines.entry(abs.clone()).or_insert_with(|| current_text.clone());
        }
        photonix_logging::px_info!(
            target: "agent.host",
            op = "tool.edit",
            path = %path.display(),
            abs = %abs.display(),
            is_open,
            "agent edit_text called"
        );

        if is_open {
            let mut count = self
                .doc_bridge
                .as_ref()
                .and_then(|b| b.lock().ok())
                .and_then(|b| b.count_literal_open(&abs, &actual_old))
                .unwrap_or(0);
            if count == 0 {
                if let Ok(text) = self.read_source(&abs) {
                    if let Some((ro, rn, c)) =
                        photonix_ai::patch::normalize_edit_strings(&text, old_string, new_string)
                    {
                        actual_old = ro;
                        actual_new = rn;
                        count = c;
                    }
                }
            }
            if count == 0 {
                photonix_logging::px_warn!(
                    target: "agent.host",
                    op = "tool.edit.not_found",
                    abs = %abs.display(),
                    label = %label,
                    "old_string not found in open document"
                );
                return Err(HostError::EditFailed(format!(
                    "old_string not found in {}",
                    label
                )));
            }
            if !replace_all && count > 1 {
                return Err(HostError::EditFailed(format!(
                    "old_string matches {count} times; set replace_all or use a more specific old_string"
                )));
            }
            let replacements = if replace_all { count } else { 1 };
            let diff = unified_diff(&actual_old, &actual_new, &label);
            if let Some(bridge) = &self.doc_bridge {
                if let Ok(mut guard) = bridge.lock() {
                    guard.queue_search_replace(
                        abs.clone(),
                        actual_old,
                        actual_new,
                        replace_all,
                        label.clone(),
                    );
                    photonix_logging::px_info!(
                        target: "agent.host",
                        op = "tool.edit.queue",
                        abs = %abs.display(),
                        replacements,
                        "agent edit queued to doc_bridge"
                    );
                }
            }
            return Ok(EditMeta {
                path: abs,
                replacements,
                diff,
            });
        }

        if !abs.is_file() {
            return Err(HostError::NotFound(abs.display().to_string()));
        }
        let mut buf = crate::fs_io::load_file(&abs)
            .map_err(|e| HostError::Io(std::io::Error::other(e.to_string())))?;
        let (tx, match_count) = match crate::editor::buffer_search::search_replace_transaction(
            &buf,
            &actual_old,
            &actual_new,
            replace_all,
            &label,
        ) {
            Some(pair) => pair,
            None => {
                let text = buf.materialize_text();
                if let Some((ro, rn, _)) =
                    photonix_ai::patch::normalize_edit_strings(&text, old_string, new_string)
                {
                    actual_old = ro;
                    actual_new = rn;
                    match crate::editor::buffer_search::search_replace_transaction(
                        &buf,
                        &actual_old,
                        &actual_new,
                        replace_all,
                        &label,
                    ) {
                        Some(pair) => pair,
                        None => {
                            return Err(HostError::EditFailed(format!(
                                "old_string not found in {}",
                                label
                            )));
                        }
                    }
                } else {
                    return Err(HostError::EditFailed(format!(
                        "old_string not found in {}",
                        label
                    )));
                }
            }
        };
        if !replace_all && match_count > 1 {
            return Err(HostError::EditFailed(format!(
                "old_string matches {match_count} times; set replace_all or use a more specific old_string"
            )));
        }
        let replacements = if replace_all { match_count } else { 1 };
        buf.apply(tx)
            .map_err(|e| HostError::EditFailed(e.to_string()))?;
        crate::fs_io::save_file(&buf)
            .map_err(|e| HostError::Io(std::io::Error::other(e.to_string())))?;
        let diff = unified_diff(&actual_old, &actual_new, &label);
        photonix_logging::px_info!(
            target: "agent.host",
            op = "tool.edit.disk",
            abs = %abs.display(),
            replacements,
            bytes = buf.byte_len(),
            "agent edit written directly to disk (not open in editor)"
        );

        Ok(EditMeta {
            path: abs,
            replacements,
            diff,
        })
    }

    fn trash(&self, path: &Path) -> Result<PathBuf, HostError> {
        let abs = self.resolve(path)?;
        self.log_tool("delete", &abs);
        if !abs.is_file() {
            return Err(HostError::NotFound(abs.display().to_string()));
        }
        let trash_dir = self.workspace.photonix_dir().join("trash");
        std::fs::create_dir_all(&trash_dir)?;
        let root = std::fs::canonicalize(&self.workspace.root)
            .unwrap_or_else(|_| self.workspace.root.clone());
        let abs_canon = std::fs::canonicalize(&abs).unwrap_or_else(|_| abs.clone());
        let rel = abs_canon.strip_prefix(&root).unwrap_or(abs_canon.as_path());
        let ts = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let dest = trash_dir.join(format!(
            "{}__{}",
            rel.to_string_lossy().replace(['/', '\\'], "__"),
            ts
        ));
        if let Some(parent) = dest.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::rename(&abs, &dest)?;
        if self.is_open(&abs) {
            if let Some(bridge) = &self.doc_bridge {
                if let Ok(mut guard) = bridge.lock() {
                    guard.queue_trash(abs.clone());
                }
            }
        }
        Ok(dest)
    }

    fn glob(&self, pattern: &str) -> Result<Vec<PathBuf>, HostError> {
        photonix_logging::px_debug!(
            target: "ai.agent.tool",
            op = "ai.tool",
            phase = "ok",
            workspace_id = %self.workspace_id,
            tool = "glob",
            pattern,
            "agent tool"
        );
        let files = walk_workspace(&self.workspace.root, &self.ignore);
        let mut matched = Vec::new();
        for path in files {
            let rel = path
                .strip_prefix(&self.workspace.root)
                .unwrap_or(&path)
                .to_string_lossy()
                .replace('\\', "/");
            if simple_glob_match(pattern, &rel) {
                matched.push(PathBuf::from(rel));
            }
        }
        matched.sort();
        Ok(matched)
    }

    fn grep(
        &self,
        pattern: &str,
        path: Option<&Path>,
        glob: Option<&str>,
    ) -> Result<String, HostError> {
        photonix_logging::px_debug!(
            target: "ai.agent.tool",
            op = "ai.tool",
            phase = "ok",
            workspace_id = %self.workspace_id,
            tool = "grep",
            pattern,
            path = ?path.map(|p| p.display().to_string()),
            "agent tool"
        );
        let opts = SearchOptions {
            query: pattern.to_string(),
            mode: SearchMode::Normal,
            ..SearchOptions::default()
        };

        if let Some(p) = path {
            let abs = self.resolve(p)?;
            if abs.is_file() {
                if self.is_ignored(&abs) {
                    return Err(HostError::Other(format!(
                        "path is ignored by workspace rules: {}",
                        self.rel_display(&abs)
                    )));
                }
                let mut out = String::new();
                if let Some(group) = self.grep_open_buffer(&abs, &opts, 200).or_else(|| {
                    photonix_search::search_single_workspace_file(
                        &self.workspace,
                        &abs,
                        &opts,
                        &std::collections::HashMap::new(),
                    )
                }) {
                    for m in &group.matches {
                        out.push_str(&format!(
                            "{}:{}: {}\n",
                            group.display_name,
                            m.line,
                            m.line_text.trim()
                        ));
                    }
                }
                if out.is_empty() {
                    out.push_str("(no matches)");
                }
                return Ok(out);
            }
        }

        let mut scope = WorkspaceFileScope::default_filters();
        scope.directory = path.map(|p| self.resolve(p)).transpose()?;
        if let Some(g) = glob {
            scope.include_globs = vec![g.to_string()];
        }
        let cancel = std::sync::atomic::AtomicBool::new(false);
        let mut session = search_workspace_files_with_overrides(
            &self.workspace,
            &opts,
            &scope,
            0,
            &cancel,
            200,
            &std::collections::HashMap::new(),
            None,
        );
        if let Some(bridge) = &self.doc_bridge {
            if let Ok(guard) = bridge.lock() {
                for (open_path, matches) in
                    guard.grep_open_paths(&opts, scope.directory.as_deref(), 200)
                {
                    if self.is_ignored(&open_path) {
                        continue;
                    }
                    session.groups.push(photonix_search::FileMatchGroup {
                        source: photonix_search::MatchSource::Disk(open_path.clone()),
                        display_name: self.rel_display(&open_path),
                        matches,
                    });
                }
            }
        }
        session.recompute_summary();
        let mut out = String::new();
        for group in &session.groups {
            for m in &group.matches {
                out.push_str(&format!(
                    "{}:{}: {}\n",
                    group.display_name,
                    m.line,
                    m.line_text.trim()
                ));
            }
        }
        if out.is_empty() {
            out.push_str("(no matches)");
        }
        Ok(out)
    }
}

fn simple_glob_match(pattern: &str, path: &str) -> bool {
    if pattern == "**/*" || pattern == "*" {
        return true;
    }
    if let Some(suffix) = pattern.strip_prefix("**/") {
        return path.ends_with(suffix) || path.contains(suffix);
    }
    if let Some(ext) = pattern.strip_prefix("*.") {
        return path.ends_with(&format!(".{ext}")) || path == ext;
    }
    path == pattern || path.ends_with(pattern)
}

const MAX_READ_LINE_CHARS: usize = 2000;

fn truncate_line(line: &str, max_chars: usize) -> String {
    let count = line.chars().count();
    if count <= max_chars {
        return line.to_string();
    }
    let truncated: String = line.chars().take(max_chars).collect();
    format!("{truncated}…")
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn host_read_write_roundtrip() {
        let dir = tempdir().unwrap();
        let ws = Workspace::open(dir.path().to_path_buf());
        let host = WorkspaceToolHost::new(ws);
        let rel = std::path::Path::new("a.md");
        host.write_text(rel, "# Hi").unwrap();
        let text = host.read_text(rel, None, None).unwrap();
        assert!(text.contains("Hi"));
    }

    #[test]
    fn host_read_grep_edit_delete_flow() {
        let dir = tempdir().unwrap();
        let ws = Workspace::open(dir.path().to_path_buf());
        let host = WorkspaceToolHost::new(ws);
        let rel = Path::new("notes.md");
        host.write_text(rel, "hello agent\nsecond line\n").unwrap();

        let read = host.read_text(rel, None, None).unwrap();
        assert!(read.contains("hello agent"));

        let hits = host.grep("agent", None, Some("notes.md")).unwrap();
        assert!(
            hits.contains("agent"),
            "grep should find file content, got: {hits}"
        );

        host.edit_text(rel, "hello agent", "hi agent", false)
            .unwrap();
        let after = std::fs::read_to_string(dir.path().join("notes.md")).unwrap();
        assert!(after.contains("hi agent"));

        host.trash(rel).unwrap();
        assert!(!dir.path().join("notes.md").exists());
    }

    #[test]
    fn host_rejects_outside_workspace() {
        let dir = tempdir().unwrap();
        let ws = Workspace::open(dir.path().to_path_buf());
        let host = WorkspaceToolHost::new(ws);
        let outside = dir.path().parent().unwrap().join("outside-agent.txt");
        std::fs::write(&outside, "secret").unwrap();
        let err = host.read_text(Path::new(&outside), None, None);
        assert!(matches!(err, Err(HostError::OutsideWorkspace)));
    }

    #[test]
    fn host_edits_open_file_outside_workspace() {
        use crate::agent_doc_bridge::{AgentDocumentBridge, AgentLiveDocs};
        use photonix_core::Buffer;

        let dir = tempdir().unwrap();
        let ws = Workspace::open(dir.path().to_path_buf());
        let outside_dir = tempdir().unwrap();
        let abs = outside_dir.path().join("outside.txt");
        std::fs::write(&abs, "old passage\n").unwrap();

        let mut live_buf = Buffer::from_text("old passage\n");
        live_buf.meta_mut().path = Some(abs.clone());

        let mut mgr = crate::documents::DocumentManager::empty();
        let mut slot = Buffer::from_text("old passage\n");
        slot.meta_mut().path = Some(abs.clone());
        mgr.push(slot, "outside.txt");
        mgr.docs[0].buffer = Buffer::from_text("");

        let bridge = AgentDocumentBridge::new_shared();
        let live = Arc::new(Mutex::new(AgentLiveDocs::default()));
        live.lock().unwrap().refresh(&mgr, Some(0), &live_buf);
        {
            let mut guard = bridge.lock().unwrap();
            guard.set_live_docs(live);
            guard.snapshot_open_docs(&mgr, Some(0), Some((abs.as_path(), "old passage\n")));
        }

        let host = WorkspaceToolHost::with_doc_bridge(ws, bridge.clone());
        let peeked = host.peek_text(Path::new("outside.txt")).unwrap();
        assert!(peeked.contains("old passage"));
        host.edit_text(
            Path::new("outside.txt"),
            "old passage",
            "new passage",
            false,
        )
        .unwrap();
        assert_eq!(std::fs::read_to_string(&abs).unwrap(), "old passage\n");
        assert_eq!(bridge.lock().unwrap().take_pending().len(), 1);
    }

    #[test]
    fn glob_returns_relative_paths() {
        let dir = tempdir().unwrap();
        std::fs::write(dir.path().join("a.txt"), "").unwrap();
        let ws = Workspace::open(dir.path().to_path_buf());
        let host = WorkspaceToolHost::new(ws);
        let paths = host.glob("*.txt").unwrap();
        assert_eq!(paths, vec![PathBuf::from("a.txt")]);
    }

    #[test]
    fn grep_single_file_path_does_not_match_prefix_siblings() {
        let dir = tempdir().unwrap();
        std::fs::write(dir.path().join("notes.md"), "needle here").unwrap();
        std::fs::write(dir.path().join("notes.mdx"), "needle elsewhere").unwrap();
        let ws = Workspace::open(dir.path().to_path_buf());
        let host = WorkspaceToolHost::new(ws);
        let hits = host
            .grep("needle", Some(Path::new("notes.md")), None)
            .unwrap();
        assert!(hits.contains("needle"));
        assert!(!hits.contains("notes.mdx"));
    }

    #[test]
    fn read_source_large_file_returns_bounded_prefix() {
        let dir = tempdir().unwrap();
        let rel = Path::new("big.txt");
        std::fs::write(dir.path().join(rel), "needle\n".repeat(512 * 1024)).unwrap();
        let ws = Workspace::open(dir.path().to_path_buf());
        let host = WorkspaceToolHost::new(ws);
        let text = host.read_text(rel, None, None).unwrap();
        assert!(
            text.chars().count() <= 32768,
            "read_source must not materialize whole huge file, got {} chars",
            text.chars().count()
        );
        assert!(text.contains("needle"));
    }

    #[test]
    fn trash_path_uses_relative_name_and_timestamp() {
        let dir = tempdir().unwrap();
        let ws = Workspace::open(dir.path().to_path_buf());
        let host = WorkspaceToolHost::new(ws.clone());
        std::fs::write(dir.path().join("a.txt"), "x").unwrap();
        let dest = host.trash(Path::new("a.txt")).unwrap();
        let dest_norm = dest.to_string_lossy().replace('\\', "/");
        assert!(
            dest_norm.contains(".photonix/trash/"),
            "unexpected trash dest: {dest_norm}"
        );
        assert!(!dir.path().join("a.txt").exists());
        let name = dest.file_name().unwrap().to_string_lossy();
        assert!(name.contains("__"));
        assert!(name.contains("a"));
    }

    #[test]
    fn open_file_write_queues_not_disk() {
        use crate::agent_doc_bridge::{AgentDocumentBridge, AgentLiveDocs};
        use photonix_core::Buffer;

        let dir = tempdir().unwrap();
        let ws = Workspace::open(dir.path().to_path_buf());
        let bridge = AgentDocumentBridge::new_shared();
        let abs = ws.root.join("open.md");
        std::fs::write(&abs, "old").unwrap();

        let mut mgr = crate::documents::DocumentManager::empty();
        let mut buf = Buffer::from_text("old");
        buf.meta_mut().path = Some(abs.clone());
        mgr.push(buf, "open.md");

        bridge
            .lock()
            .unwrap()
            .snapshot_open_docs(&mgr, Some(0), None);
        let live = Arc::new(Mutex::new(AgentLiveDocs::default()));
        live.lock()
            .unwrap()
            .refresh(&mgr, Some(0), &mgr.docs[0].buffer);
        bridge.lock().unwrap().set_live_docs(live);

        let host = WorkspaceToolHost::with_doc_bridge(ws, bridge.clone());
        host.write_text(Path::new("open.md"), "new").unwrap();
        assert_eq!(std::fs::read_to_string(&abs).unwrap(), "old");
        assert_eq!(bridge.lock().unwrap().take_pending().len(), 1);
    }

    #[test]
    fn calculate_turn_cumulative_diffs_aggregates_multiple_edits_on_same_file() {
        let dir = tempdir().unwrap();
        let ws = Workspace::open(dir.path().to_path_buf());
        let host = WorkspaceToolHost::new(ws.clone());
        let abs = ws.root.join("test.txt");
        std::fs::write(&abs, "line 1\nline 2\nline 3\n").unwrap();

        // Edit 1: change line 2 to modified 2
        host.edit_text(Path::new("test.txt"), "line 2", "modified 2", false).unwrap();
        // Edit 2: change line 3 to modified 3
        host.edit_text(Path::new("test.txt"), "line 3", "modified 3", false).unwrap();

        // Cumulative diff should show ONE diff entry for test.txt reflecting baseline vs current state
        let diffs = host.calculate_turn_cumulative_diffs();
        assert_eq!(diffs.len(), 1);
        assert_eq!(diffs[0].file_display, "test.txt");
        assert_eq!(diffs[0].additions, 2);
        assert_eq!(diffs[0].deletions, 2);
        assert!(diffs[0].diff_content.contains("-line 2"));
        assert!(diffs[0].diff_content.contains("+modified 2"));
        assert!(diffs[0].diff_content.contains("-line 3"));
        assert!(diffs[0].diff_content.contains("+modified 3"));
    }

    #[test]
    fn calculate_turn_cumulative_diffs_shows_multiple_files_separately() {
        let dir = tempdir().unwrap();
        let ws = Workspace::open(dir.path().to_path_buf());
        let host = WorkspaceToolHost::new(ws.clone());
        let f1 = ws.root.join("f1.txt");
        let f2 = ws.root.join("f2.txt");
        std::fs::write(&f1, "hello\n").unwrap();
        std::fs::write(&f2, "world\n").unwrap();

        host.edit_text(Path::new("f1.txt"), "hello", "hi", false).unwrap();
        host.edit_text(Path::new("f2.txt"), "world", "earth", false).unwrap();

        let diffs = host.calculate_turn_cumulative_diffs();
        assert_eq!(diffs.len(), 2);
        let displays: Vec<_> = diffs.iter().map(|d| d.file_display.as_str()).collect();
        assert!(displays.contains(&"f1.txt"));
        assert!(displays.contains(&"f2.txt"));
    }
}
