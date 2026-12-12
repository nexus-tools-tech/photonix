//! Multi-language server manager and process session pool.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};

use photonix_core::EditText;

use crate::rpc::{LspDocumentSymbol, LspSemanticTokens, LspWorkspaceSymbol};
use crate::{Diagnostic, Location, LspClient, LspError, LspFormatEdit};

/// Configuration for launching a language server.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct LspServerConfig {
    pub server_id: String,
    pub languages: Vec<String>,
    pub command: String,
    pub args: Vec<String>,
    pub root_markers: Vec<String>,
}

/// Manages multiple language server sessions pooled by (ServerId, ProjectRoot).
pub struct LspManager {
    configs: Vec<LspServerConfig>,
    sessions: Arc<Mutex<HashMap<(String, PathBuf), Arc<Mutex<LspClient>>>>>,
    open_files: Arc<Mutex<HashMap<PathBuf, (String, PathBuf)>>>,
    failed_sessions: Arc<Mutex<HashMap<(String, PathBuf), std::time::Instant>>>,
}

impl Default for LspManager {
    fn default() -> Self {
        Self::new()
    }
}

impl LspManager {
    /// Create a new `LspManager` with built-in configurations for mainstream languages.
    pub fn new() -> Self {
        let configs = vec![
            LspServerConfig {
                server_id: "rust-analyzer".into(),
                languages: vec!["rust".into(), "rs".into()],
                command: "rust-analyzer".into(),
                args: vec![],
                root_markers: vec!["Cargo.toml".into(), "Cargo.lock".into()],
            },
            LspServerConfig {
                server_id: "typescript-language-server".into(),
                languages: vec![
                    "typescript".into(),
                    "javascript".into(),
                    "typescriptreact".into(),
                    "javascriptreact".into(),
                    "ts".into(),
                    "js".into(),
                    "tsx".into(),
                    "jsx".into(),
                ],
                command: "typescript-language-server".into(),
                args: vec!["--stdio".into()],
                root_markers: vec![
                    "tsconfig.json".into(),
                    "jsconfig.json".into(),
                    "package.json".into(),
                ],
            },
            LspServerConfig {
                server_id: "pyright".into(),
                languages: vec!["python".into(), "py".into()],
                command: "pyright-langserver".into(),
                args: vec!["--stdio".into()],
                root_markers: vec![
                    "pyproject.toml".into(),
                    "setup.py".into(),
                    "requirements.txt".into(),
                    "Pipfile".into(),
                    ".git".into(),
                ],
            },
            LspServerConfig {
                server_id: "gopls".into(),
                languages: vec!["go".into()],
                command: "gopls".into(),
                args: vec![],
                root_markers: vec!["go.mod".into(), "go.work".into(), ".git".into()],
            },
            LspServerConfig {
                server_id: "clangd".into(),
                languages: vec![
                    "c".into(),
                    "cpp".into(),
                    "h".into(),
                    "hpp".into(),
                    "objc".into(),
                    "objcpp".into(),
                ],
                command: "clangd".into(),
                args: vec!["--background-index".into()],
                root_markers: vec![
                    "compile_commands.json".into(),
                    "CMakeLists.txt".into(),
                    "compile_flags.txt".into(),
                    ".git".into(),
                ],
            },
            LspServerConfig {
                server_id: "csharp-ls".into(),
                languages: vec!["csharp".into(), "cs".into()],
                command: "csharp-ls".into(),
                args: vec![],
                root_markers: vec!["*.sln".into(), "*.csproj".into(), ".git".into()],
            },
            LspServerConfig {
                server_id: "vscode-html".into(),
                languages: vec!["html".into(), "htm".into()],
                command: "vscode-html-language-server".into(),
                args: vec!["--stdio".into()],
                root_markers: vec!["package.json".into(), ".git".into()],
            },
            LspServerConfig {
                server_id: "vscode-css".into(),
                languages: vec!["css".into(), "scss".into(), "less".into()],
                command: "vscode-css-language-server".into(),
                args: vec!["--stdio".into()],
                root_markers: vec!["package.json".into(), ".git".into()],
            },
            LspServerConfig {
                server_id: "vscode-json".into(),
                languages: vec!["json".into(), "jsonc".into()],
                command: "vscode-json-language-server".into(),
                args: vec!["--stdio".into()],
                root_markers: vec!["package.json".into(), ".git".into()],
            },
        ];

        Self {
            configs,
            sessions: Arc::new(Mutex::new(HashMap::new())),
            open_files: Arc::new(Mutex::new(HashMap::new())),
            failed_sessions: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    /// Register or override an LSP server configuration.
    pub fn add_config(&mut self, config: LspServerConfig) {
        self.configs.retain(|c| c.server_id != config.server_id);
        self.configs.push(config);
    }

    /// Find the server config matching a language identifier or file extension.
    pub fn find_config(&self, lang_or_ext: &str) -> Option<&LspServerConfig> {
        let needle = lang_or_ext.to_lowercase();
        self.configs
            .iter()
            .find(|cfg| cfg.languages.iter().any(|l| l.to_lowercase() == needle))
    }

    /// Find project root for a given file path using root markers.
    pub fn find_project_root(file_path: &Path, markers: &[String]) -> PathBuf {
        let start_dir = if file_path.is_file() {
            file_path.parent()
        } else {
            Some(file_path)
        };

        let mut curr = start_dir;
        let mut git_root = None;

        while let Some(dir) = curr {
            if dir.join(".git").exists() && git_root.is_none() {
                git_root = Some(dir.to_path_buf());
            }

            for marker in markers {
                if marker.starts_with("*.") {
                    let ext = &marker[1..];
                    if let Ok(entries) = std::fs::read_dir(dir) {
                        for entry in entries.flatten() {
                            let name = entry.file_name();
                            if name.to_string_lossy().ends_with(ext) {
                                return dir.to_path_buf();
                            }
                        }
                    }
                } else if dir.join(marker).exists() {
                    return dir.to_path_buf();
                }
            }

            curr = dir.parent();
        }

        git_root
            .or_else(|| start_dir.map(Path::to_path_buf))
            .unwrap_or_else(|| PathBuf::from("."))
    }

    /// Probe if a server executable is available on the system PATH or in `node_modules/.bin`.
    pub fn resolve_server_executable(cmd: &str, project_root: Option<&Path>) -> Option<PathBuf> {
        // 1. Check project node_modules/.bin
        if let Some(root) = project_root {
            let bin_dir = root.join("node_modules").join(".bin");
            #[cfg(windows)]
            {
                let cmd_file = bin_dir.join(format!("{cmd}.cmd"));
                if cmd_file.is_file() {
                    return Some(cmd_file);
                }
                let exe_file = bin_dir.join(format!("{cmd}.exe"));
                if exe_file.is_file() {
                    return Some(exe_file);
                }
            }
            let direct = bin_dir.join(cmd);
            if direct.is_file() {
                return Some(direct);
            }
        }

        // 2. Direct path check
        let path_obj = Path::new(cmd);
        if path_obj.is_file() {
            return Some(path_obj.to_path_buf());
        }

        // 3. Search PATH
        if let Some(paths) = std::env::var_os("PATH") {
            for dir in std::env::split_paths(&paths) {
                #[cfg(windows)]
                {
                    let with_exe = dir.join(format!("{cmd}.exe"));
                    if with_exe.is_file() {
                        return Some(with_exe);
                    }
                    let with_cmd = dir.join(format!("{cmd}.cmd"));
                    if with_cmd.is_file() {
                        return Some(with_cmd);
                    }
                    let with_bat = dir.join(format!("{cmd}.bat"));
                    if with_bat.is_file() {
                        return Some(with_bat);
                    }
                }
                let cand = dir.join(cmd);
                if cand.is_file() {
                    return Some(cand);
                }
            }
        }

        None
    }

    /// Get an existing LSP client or spawn a new one for the given file and language.
    pub fn get_or_spawn_client(
        &self,
        file_path: &Path,
        lang_id: &str,
    ) -> Result<Arc<Mutex<LspClient>>, LspError> {
        let config = self
            .find_config(lang_id)
            .ok_or_else(|| LspError::NoServer(lang_id.into()))?;

        let root = Self::find_project_root(file_path, &config.root_markers);
        let key = (config.server_id.clone(), root.clone());

        {
            let sessions = self.sessions.lock().unwrap();
            if let Some(client) = sessions.get(&key) {
                return Ok(client.clone());
            }
        }

        {
            let failed = self.failed_sessions.lock().unwrap();
            if let Some(t) = failed.get(&key) {
                if t.elapsed() < std::time::Duration::from_secs(15) {
                    return Err(LspError::Other(format!(
                        "LSP server '{}' failed to start recently (cooldown active)",
                        config.server_id
                    )));
                }
            }
        }

        // Resolve executable
        let exe = Self::resolve_server_executable(&config.command, Some(&root))
            .map(|p| p.to_string_lossy().to_string())
            .unwrap_or_else(|| config.command.clone());

        let mut client = LspClient::new(&root)
            .with_server(exe, config.args.clone())
            .with_language_id(lang_id);

        let init_result = (|| -> Result<LspClient, LspError> {
            let init_rx = client.start_with_init_channel()?;
            // Wait for initialize response to establish capabilities with timeout
            init_rx
                .recv_timeout(std::time::Duration::from_millis(1500))
                .map_err(|e| LspError::Other(format!("LSP initialize failed or timed out: {e}")))??;
            Ok(client)
        })();

        match init_result {
            Ok(client) => {
                if let Ok(mut failed) = self.failed_sessions.lock() {
                    failed.remove(&key);
                }
                let client_arc = Arc::new(Mutex::new(client));
                let mut sessions = self.sessions.lock().unwrap();
                sessions.insert(key, client_arc.clone());
                Ok(client_arc)
            }
            Err(e) => {
                if let Ok(mut failed) = self.failed_sessions.lock() {
                    failed.insert(key, std::time::Instant::now());
                }
                Err(e)
            }
        }
    }

    /// Check whether a document is already opened in an active language server session.
    pub fn is_document_open(&self, path: &Path) -> bool {
        let files = self.open_files.lock().unwrap();
        files.contains_key(path)
    }

    /// Notify that a document was opened in an editor tab.
    pub fn open_document(&self, path: &Path, text: &str, lang_id: &str) -> Result<(), LspError> {
        let client = self.get_or_spawn_client(path, lang_id)?;
        let mut lock = client.lock().unwrap();
        lock.open_document(path, text)?;

        if let Some(config) = self.find_config(lang_id) {
            let root = Self::find_project_root(path, &config.root_markers);
            let mut files = self.open_files.lock().unwrap();
            files.insert(path.to_path_buf(), (config.server_id.clone(), root));
        }
        Ok(())
    }

    /// Send incremental range edits to the appropriate language server.
    pub fn change_document_ranges(
        &self,
        path: &Path,
        changes: &[(usize, usize, usize, usize, usize, &EditText)],
    ) -> Result<(), LspError> {
        let key = {
            let files = self.open_files.lock().unwrap();
            files.get(path).cloned()
        };
        let Some(key) = key else {
            return Ok(());
        };

        let client = {
            let sessions = self.sessions.lock().unwrap();
            sessions.get(&key).cloned()
        };
        let Some(client) = client else {
            return Ok(());
        };

        let mut lock = client.lock().unwrap();
        lock.change_document_ranges(path, changes)
    }

    /// Send a single range edit to the appropriate language server.
    #[allow(clippy::too_many_arguments)]
    pub fn change_document_range(
        &self,
        path: &Path,
        start_line: usize,
        start_char: usize,
        end_line: usize,
        end_char: usize,
        range_length: usize,
        new_text: &str,
    ) -> Result<(), LspError> {
        let key = {
            let files = self.open_files.lock().unwrap();
            files.get(path).cloned()
        };
        let Some(key) = key else {
            return Ok(());
        };

        let client = {
            let sessions = self.sessions.lock().unwrap();
            sessions.get(&key).cloned()
        };
        let Some(client) = client else {
            return Ok(());
        };

        let mut lock = client.lock().unwrap();
        lock.change_document_range(
            path,
            start_line,
            start_char,
            end_line,
            end_char,
            range_length,
            new_text,
        )
    }

    /// Notify that a document was closed.
    pub fn close_document(&self, path: &Path) -> Result<(), LspError> {
        let key = {
            let mut files = self.open_files.lock().unwrap();
            files.remove(path)
        };
        let Some(key) = key else {
            return Ok(());
        };

        let client = {
            let sessions = self.sessions.lock().unwrap();
            sessions.get(&key).cloned()
        };
        let Some(client) = client else {
            return Ok(());
        };

        let mut lock = client.lock().unwrap();
        lock.close_document(path)
    }

    /// Asynchronously query Go to Definition.
    pub fn goto_definition(
        &self,
        path: &Path,
        line: usize,
        col: usize,
        lang_id: &str,
    ) -> mpsc::Receiver<Result<Vec<Location>, LspError>> {
        self.run_query(path, lang_id, move |client| {
            client.goto_definition_all_async(path, line, col)
        })
    }

    /// Asynchronously query Go to Declaration.
    pub fn goto_declaration(
        &self,
        path: &Path,
        line: usize,
        col: usize,
        lang_id: &str,
    ) -> mpsc::Receiver<Result<Vec<Location>, LspError>> {
        self.run_query(path, lang_id, move |client| {
            client.goto_declaration_async(path, line, col)
        })
    }

    /// Asynchronously query Go to Type Definition.
    pub fn goto_type_definition(
        &self,
        path: &Path,
        line: usize,
        col: usize,
        lang_id: &str,
    ) -> mpsc::Receiver<Result<Vec<Location>, LspError>> {
        self.run_query(path, lang_id, move |client| {
            client.goto_type_definition_async(path, line, col)
        })
    }

    /// Asynchronously query Go to Implementation.
    pub fn goto_implementation(
        &self,
        path: &Path,
        line: usize,
        col: usize,
        lang_id: &str,
    ) -> mpsc::Receiver<Result<Vec<Location>, LspError>> {
        self.run_query(path, lang_id, move |client| {
            client.goto_implementation_async(path, line, col)
        })
    }

    /// Asynchronously find all references to symbol.
    pub fn find_references(
        &self,
        path: &Path,
        line: usize,
        col: usize,
        lang_id: &str,
    ) -> mpsc::Receiver<Result<Vec<Location>, LspError>> {
        self.run_query(path, lang_id, move |client| {
            client.find_references_async(path, line, col)
        })
    }

    /// Asynchronously request symbol hover documentation.
    pub fn hover(
        &self,
        path: &Path,
        line: usize,
        col: usize,
        lang_id: &str,
    ) -> mpsc::Receiver<Result<Option<String>, LspError>> {
        let (tx, rx) = mpsc::channel();
        let client_res = self.get_or_spawn_client(path, lang_id);
        match client_res {
            Ok(client_arc) => {
                let lock = client_arc.lock().unwrap();
                match lock.hover_contents_async(path, line, col) {
                    Ok(inner_rx) => {
                        std::thread::spawn(move || {
                            let res = inner_rx
                                .recv()
                                .map_err(|e| LspError::Other(e.to_string()))
                                .and_then(|v| v)
                                .map(|s| if s.is_empty() { None } else { Some(s) });
                            let _ = tx.send(res);
                        });
                    }
                    Err(e) => {
                        let _ = tx.send(Err(e));
                    }
                }
            }
            Err(e) => {
                let _ = tx.send(Err(e));
            }
        }
        rx
    }

    /// Asynchronously request document symbols.
    pub fn document_symbols(
        &self,
        path: &Path,
        lang_id: &str,
    ) -> mpsc::Receiver<Result<Vec<LspDocumentSymbol>, LspError>> {
        let (tx, rx) = mpsc::channel();
        let client_res = self.get_or_spawn_client(path, lang_id);
        match client_res {
            Ok(client_arc) => {
                let lock = client_arc.lock().unwrap();
                match lock.document_symbols_async(path) {
                    Ok(inner_rx) => return inner_rx,
                    Err(e) => {
                        let _ = tx.send(Err(e));
                    }
                }
            }
            Err(e) => {
                let _ = tx.send(Err(e));
            }
        }
        rx
    }

    /// Asynchronously request workspace symbols matching query.
    pub fn workspace_symbols(
        &self,
        query: &str,
    ) -> mpsc::Receiver<Result<Vec<LspWorkspaceSymbol>, LspError>> {
        let (tx, rx) = mpsc::channel();
        let sessions: Vec<Arc<Mutex<LspClient>>> = {
            let map = self.sessions.lock().unwrap();
            map.values().cloned().collect()
        };

        if sessions.is_empty() {
            let _ = tx.send(Ok(Vec::new()));
            return rx;
        }

        let query = query.to_string();
        std::thread::spawn(move || {
            let mut all_symbols = Vec::new();
            for client_arc in sessions {
                let rx_opt = {
                    let lock = client_arc.lock().unwrap();
                    lock.workspace_symbols_async(&query).ok()
                };
                if let Some(rx) = rx_opt {
                    if let Ok(Ok(syms)) = rx.recv() {
                        all_symbols.extend(syms);
                    }
                }
            }
            let _ = tx.send(Ok(all_symbols));
        });

        rx
    }

    /// Asynchronously request semantic tokens.
    pub fn semantic_tokens(
        &self,
        path: &Path,
        lang_id: &str,
    ) -> mpsc::Receiver<Result<Option<LspSemanticTokens>, LspError>> {
        let (tx, rx) = mpsc::channel();
        let client_res = self.get_or_spawn_client(path, lang_id);
        match client_res {
            Ok(client_arc) => {
                let lock = client_arc.lock().unwrap();
                match lock.semantic_tokens_async(path) {
                    Ok(inner_rx) => return inner_rx,
                    Err(e) => {
                        let _ = tx.send(Err(e));
                    }
                }
            }
            Err(e) => {
                let _ = tx.send(Err(e));
            }
        }
        rx
    }

    /// Format document using active language server.
    pub fn format(
        &self,
        path: &Path,
        tab_size: u32,
        lang_id: &str,
    ) -> mpsc::Receiver<Result<Vec<LspFormatEdit>, LspError>> {
        let (tx, rx) = mpsc::channel();
        let client_res = self.get_or_spawn_client(path, lang_id);
        match client_res {
            Ok(client_arc) => {
                let lock = client_arc.lock().unwrap();
                match lock.format_with_tab_size_async(path, tab_size) {
                    Ok(inner_rx) => return inner_rx,
                    Err(e) => {
                        let _ = tx.send(Err(e));
                    }
                }
            }
            Err(e) => {
                let _ = tx.send(Err(e));
            }
        }
        rx
    }

    /// Get current diagnostics for open file.
    pub fn diagnostics(&self, path: &Path) -> Vec<Diagnostic> {
        let key = {
            let files = self.open_files.lock().unwrap();
            files.get(path).cloned()
        };
        let Some(key) = key else {
            return Vec::new();
        };

        let client = {
            let sessions = self.sessions.lock().unwrap();
            sessions.get(&key).cloned()
        };
        let Some(client) = client else {
            return Vec::new();
        };

        let lock = client.lock().unwrap();
        lock.diagnostics()
    }

    /// Get current diagnostics aggregated across all active language server sessions.
    pub fn all_diagnostics(&self) -> Vec<Diagnostic> {
        let sessions: Vec<Arc<Mutex<LspClient>>> = {
            let map = self.sessions.lock().unwrap();
            map.values().cloned().collect()
        };
        let mut out = Vec::new();
        for client_arc in sessions {
            let lock = client_arc.lock().unwrap();
            out.extend(lock.diagnostics());
        }
        out
    }

    /// Return active session identifiers and project roots.
    pub fn active_sessions(&self) -> Vec<(String, PathBuf)> {
        let map = self.sessions.lock().unwrap();
        map.keys().cloned().collect()
    }

    fn run_query<T: Send + 'static>(
        &self,
        path: &Path,
        lang_id: &str,
        query_fn: impl FnOnce(&LspClient) -> Result<mpsc::Receiver<Result<T, LspError>>, LspError>,
    ) -> mpsc::Receiver<Result<T, LspError>> {
        let (tx, rx) = mpsc::channel();
        let client_res = self.get_or_spawn_client(path, lang_id);
        match client_res {
            Ok(client_arc) => {
                let lock = client_arc.lock().unwrap();
                match query_fn(&lock) {
                    Ok(inner_rx) => return inner_rx,
                    Err(e) => {
                        let _ = tx.send(Err(e));
                    }
                }
            }
            Err(e) => {
                let _ = tx.send(Err(e));
            }
        }
        rx
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn root_detection_finds_cargo_toml() {
        let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        let root = LspManager::find_project_root(&manifest.join("src/lib.rs"), &["Cargo.toml".into()]);
        assert!(root.join("Cargo.toml").exists());
    }

    #[test]
    fn config_lookup_by_language_and_extension() {
        let manager = LspManager::new();
        assert!(manager.find_config("rust").is_some());
        assert!(manager.find_config("rs").is_some());
        assert!(manager.find_config("typescript").is_some());
        assert!(manager.find_config("ts").is_some());
        assert!(manager.find_config("python").is_some());
        assert!(manager.find_config("py").is_some());
        assert!(manager.find_config("go").is_some());
        assert!(manager.find_config("cpp").is_some());
        assert!(manager.find_config("csharp").is_some());
        assert!(manager.find_config("unknown_lang").is_none());
    }
}
