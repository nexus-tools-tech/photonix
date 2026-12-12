//! In-memory workspace symbol index for Tier 2 cross-file navigation and symbol search.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

use photonix_syntax::{extract_symbols, language_for_path, SymbolRecord};
use photonix_workspace::{walk_workspace, IgnoreMatcher};

use crate::workspace::MAX_FILE_BYTES;

/// In-memory workspace symbol index.
#[derive(Debug, Default)]
pub struct WorkspaceSymbolIndex {
    workspace_root: PathBuf,
    symbols_by_name: HashMap<String, Vec<SymbolRecord>>,
    file_symbols: HashMap<PathBuf, Vec<SymbolRecord>>,
    dirty_buffers: HashMap<PathBuf, Vec<SymbolRecord>>,
}

impl WorkspaceSymbolIndex {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self {
            workspace_root: root.into(),
            symbols_by_name: HashMap::new(),
            file_symbols: HashMap::new(),
            dirty_buffers: HashMap::new(),
        }
    }

    pub fn workspace_root(&self) -> &Path {
        &self.workspace_root
    }

    /// Scan all files in workspace honoring .gitignore, extracting symbols.
    pub fn scan_workspace(&mut self) -> Result<usize, std::io::Error> {
        let ignore = IgnoreMatcher::load(&self.workspace_root);
        let paths = walk_workspace(&self.workspace_root, &ignore);

        self.symbols_by_name.clear();
        self.file_symbols.clear();

        let mut total_symbols = 0;

        for path in paths {
            if let Ok(meta) = fs::metadata(&path) {
                if meta.len() > MAX_FILE_BYTES {
                    continue;
                }
            } else {
                continue;
            }

            let lang = language_for_path(&path);
            if lang == photonix_core::LanguageHint::Plain {
                continue;
            }

            if let Ok(text) = fs::read_to_string(&path) {
                let syms = extract_symbols(&path, &text, lang);
                total_symbols += syms.len();
                self.index_file_symbols(path, syms);
            }
        }

        Ok(total_symbols)
    }

    /// Update index for a single file on disk (e.g. upon save).
    pub fn update_file(&mut self, path: &Path, content: &str) {
        let lang = language_for_path(path);
        let syms = extract_symbols(path, content, lang);
        self.dirty_buffers.remove(path);
        self.index_file_symbols(path.to_path_buf(), syms);
    }

    /// Remove a file from index (e.g. upon deletion).
    pub fn remove_file(&mut self, path: &Path) {
        self.dirty_buffers.remove(path);
        if let Some(old_syms) = self.file_symbols.remove(path) {
            for s in old_syms {
                if let Some(vec) = self.symbols_by_name.get_mut(&s.name) {
                    vec.retain(|r| r.path != path);
                    if vec.is_empty() {
                        self.symbols_by_name.remove(&s.name);
                    }
                }
            }
        }
    }

    /// Update memory dirty buffer overlay for an open editor tab.
    pub fn update_dirty_buffer(&mut self, path: &Path, content: &str) {
        let lang = language_for_path(path);
        let syms = extract_symbols(path, content, lang);
        self.dirty_buffers.insert(path.to_path_buf(), syms);
    }

    /// Remove dirty buffer overlay when tab closes or reverts.
    pub fn remove_dirty_buffer(&mut self, path: &Path) {
        self.dirty_buffers.remove(path);
    }

    /// Find exact symbol by name across workspace (dirty buffer takes precedence).
    pub fn find_exact(&self, name: &str) -> Vec<SymbolRecord> {
        let mut out = Vec::new();
        let mut visited_paths = std::collections::HashSet::new();

        // 1. Check dirty buffers first
        for (path, syms) in &self.dirty_buffers {
            visited_paths.insert(path);
            for s in syms {
                if s.name == name {
                    out.push(s.clone());
                }
            }
        }

        // 2. Check indexed disk symbols for files without dirty buffer
        if let Some(syms) = self.symbols_by_name.get(name) {
            for s in syms {
                if !visited_paths.contains(&s.path) {
                    out.push(s.clone());
                }
            }
        }

        out
    }

    /// Prefix / fuzzy search symbols across workspace.
    pub fn query(&self, query_str: &str, limit: usize) -> Vec<SymbolRecord> {
        if query_str.is_empty() {
            return Vec::new();
        }

        let query_lower = query_str.to_lowercase();
        let mut exact_matches = Vec::new();
        let mut prefix_matches = Vec::new();
        let mut contains_matches = Vec::new();

        let mut visited_paths = std::collections::HashSet::new();

        // 1. Process dirty buffers
        for (path, syms) in &self.dirty_buffers {
            visited_paths.insert(path);
            for s in syms {
                let name_lower = s.name.to_lowercase();
                if s.name == query_str {
                    exact_matches.push(s.clone());
                } else if name_lower.starts_with(&query_lower) {
                    prefix_matches.push(s.clone());
                } else if name_lower.contains(&query_lower) {
                    contains_matches.push(s.clone());
                }
            }
        }

        // 2. Process indexed file symbols
        for (name, syms) in &self.symbols_by_name {
            let name_lower = name.to_lowercase();
            let is_exact = name == query_str;
            let is_prefix = !is_exact && name_lower.starts_with(&query_lower);
            let is_contains = !is_exact && !is_prefix && name_lower.contains(&query_lower);

            if is_exact || is_prefix || is_contains {
                for s in syms {
                    if !visited_paths.contains(&s.path) {
                        if is_exact {
                            exact_matches.push(s.clone());
                        } else if is_prefix {
                            prefix_matches.push(s.clone());
                        } else {
                            contains_matches.push(s.clone());
                        }
                    }
                }
            }
        }

        let mut results = Vec::with_capacity(limit);
        for s in exact_matches.into_iter().chain(prefix_matches).chain(contains_matches) {
            if results.len() >= limit {
                break;
            }
            results.push(s);
        }

        results
    }

    fn index_file_symbols(&mut self, path: PathBuf, new_syms: Vec<SymbolRecord>) {
        if let Some(old_syms) = self.file_symbols.insert(path.clone(), new_syms.clone()) {
            for s in old_syms {
                if let Some(vec) = self.symbols_by_name.get_mut(&s.name) {
                    vec.retain(|r| r.path != path);
                }
            }
        }

        for s in new_syms {
            self.symbols_by_name
                .entry(s.name.clone())
                .or_default()
                .push(s);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn in_memory_symbol_update_and_lookup() {
        let mut index = WorkspaceSymbolIndex::new("/test");
        let path = PathBuf::from("/test/src/lib.rs");
        let code = r#"
pub struct UserConfig {
    pub name: String,
}

pub fn get_config() -> UserConfig {
    UserConfig { name: String::new() }
}
"#;
        index.update_file(&path, code);

        let exact = index.find_exact("UserConfig");
        assert_eq!(exact.len(), 1);
        assert_eq!(exact[0].name, "UserConfig");

        let q = index.query("get", 10);
        assert_eq!(q.len(), 1);
        assert_eq!(q[0].name, "get_config");
    }

    #[test]
    fn dirty_buffer_overrides_disk() {
        let mut index = WorkspaceSymbolIndex::new("/test");
        let path = PathBuf::from("/test/src/lib.rs");
        let old_code = "pub fn old_function() {}";
        index.update_file(&path, old_code);

        let new_code = "pub fn new_function() {}";
        index.update_dirty_buffer(&path, new_code);

        // old_function should not be returned from dirty buffer
        assert!(index.find_exact("old_function").is_empty());
        assert_eq!(index.find_exact("new_function").len(), 1);

        index.remove_dirty_buffer(&path);
        assert_eq!(index.find_exact("old_function").len(), 1);
    }
}
