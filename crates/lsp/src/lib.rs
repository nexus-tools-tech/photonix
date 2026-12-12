//! Language Server Protocol client (optional feature).

#[cfg(feature = "lsp")]
mod edit_text_json;
#[cfg(feature = "lsp")]
pub mod manager;
pub mod position;
#[cfg(feature = "lsp")]
pub mod rpc;
#[cfg(feature = "lsp")]
pub mod semantic_tokens;
#[cfg(feature = "lsp")]
pub mod text_edit;

#[cfg(feature = "lsp")]
pub use edit_text_json::{LspEditText, LSP_SYNC_TEXT_CAP_BYTES};
#[cfg(feature = "lsp")]
pub use manager::{LspManager, LspServerConfig};
pub use position::*;
#[cfg(feature = "lsp")]
pub use rpc::{
    LspDocumentSymbol, LspSemanticTokens, LspWorkspaceSymbol, NegotiatedCapabilities,
};
#[cfg(feature = "lsp")]
pub use semantic_tokens::{
    decode_semantic_tokens, DecodedSemanticToken, SemanticTokensLegend, MODIFIER_DECLARATION,
    MODIFIER_DEFINITION, MODIFIER_DEPRECATED, MODIFIER_READONLY, STANDARD_TOKEN_TYPES,
};

use std::collections::HashMap;
use std::path::{Path, PathBuf};
#[cfg(feature = "lsp")]
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};

use photonix_core::EditText;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum LspError {
    #[error("LSP feature disabled; enable `lsp` feature")]
    Disabled,
    #[error("no language server configured for {0}")]
    NoServer(String),
    #[error("io: {0}")]
    Io(#[from] std::io::Error),
    #[error("{0}")]
    Other(String),
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct LspFormatEdit {
    pub start_line: usize,
    pub start_character: usize,
    pub end_line: usize,
    pub end_character: usize,
    pub new_text: String,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct HoverResult {
    pub contents: String,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct LspLocation {
    pub path: PathBuf,
    pub line: usize,
    pub character: usize,
    pub end_line: usize,
    pub end_character: usize,
}

pub type Location = LspLocation;

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct Diagnostic {
    pub line: usize,
    pub character: usize,
    pub message: String,
    pub severity: String,
}

/// LSP client with JSON-RPC over stdio when the `lsp` feature is enabled.
pub struct LspClient {
    server_cmd: Option<(String, Vec<String>)>,
    root: PathBuf,
    language_id: String,
    #[cfg(feature = "lsp")]
    diagnostics: Arc<Mutex<Vec<Diagnostic>>>,
    #[cfg(feature = "lsp")]
    child: Option<Child>,
    #[cfg(feature = "lsp")]
    transport: Option<rpc::LspTransport>,
    #[cfg(feature = "lsp")]
    open_documents: HashMap<PathBuf, u32>,
    #[cfg(feature = "lsp")]
    open_path: Option<PathBuf>,
    #[cfg(feature = "lsp")]
    open_version: u32,
}

impl LspClient {
    pub fn new(root: impl AsRef<Path>) -> Self {
        Self {
            server_cmd: None,
            root: root.as_ref().to_path_buf(),
            language_id: "plaintext".into(),
            #[cfg(feature = "lsp")]
            diagnostics: Arc::new(Mutex::new(Vec::new())),
            #[cfg(feature = "lsp")]
            child: None,
            #[cfg(feature = "lsp")]
            transport: None,
            #[cfg(feature = "lsp")]
            open_documents: HashMap::new(),
            #[cfg(feature = "lsp")]
            open_path: None,
            #[cfg(feature = "lsp")]
            open_version: 1,
        }
    }

    pub fn with_server(mut self, program: impl Into<String>, args: Vec<String>) -> Self {
        self.server_cmd = Some((program.into(), args));
        self
    }

    pub fn with_language_id(mut self, language_id: impl Into<String>) -> Self {
        self.language_id = language_id.into();
        self
    }

    /// Return negotiated capabilities of the running language server.
    #[cfg(feature = "lsp")]
    pub fn capabilities(&self) -> NegotiatedCapabilities {
        self.transport
            .as_ref()
            .map(|t| t.capabilities())
            .unwrap_or_default()
    }

    /// Check if a document is tracked as open by this client.
    #[cfg(feature = "lsp")]
    pub fn is_document_open(&self, path: &Path) -> bool {
        self.open_documents.contains_key(path)
    }

    /// Spawn the language server; returns initialize handshake on a channel (non-blocking).
    pub fn start_with_init_channel(
        &mut self,
    ) -> Result<mpsc::Receiver<Result<(), LspError>>, LspError> {
        let Some((program, args)) = self.server_cmd.clone() else {
            return Err(LspError::NoServer("unknown".into()));
        };
        #[cfg(feature = "lsp")]
        {
            let mut cmd = Command::new(&program);
            #[cfg(windows)]
            {
                use std::os::windows::process::CommandExt;
                cmd.creation_flags(0x08000000);
            }
            let cwd = if self.root.is_file() {
                self.root.parent().unwrap_or(&self.root)
            } else {
                &self.root
            };
            cmd.args(&args)
                .current_dir(cwd)
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped());
            let mut child = match cmd.spawn() {
                Ok(c) => c,
                Err(e) => {
                    tracing::error!(
                        target: "lsp",
                        op = "lsp.start",
                        phase = "fail",
                        program = %program,
                        error = %e,
                        "LSP spawn failed"
                    );
                    return Err(LspError::Io(e));
                }
            };
            let stdin = child
                .stdin
                .take()
                .ok_or_else(|| LspError::Other("no stdin".into()))?;
            let stdout = child
                .stdout
                .take()
                .ok_or_else(|| LspError::Other("no stdout".into()))?;
            let transport = rpc::LspTransport::new(stdin, stdout, child.stderr.take());
            self.diagnostics = transport.diagnostics();
            let init_rx = transport.initialize_async(&self.root);
            self.transport = Some(transport);
            self.child = Some(child);
            tracing::info!(
                target: "lsp",
                op = "lsp.start",
                phase = "ok",
                program = %program,
                "LSP process started"
            );
            Ok(init_rx)
        }
        #[cfg(not(feature = "lsp"))]
        {
            let _ = (program, args);
            Err(LspError::Disabled)
        }
    }

    /// Spawn the language server and run LSP initialize handshake.
    pub fn start(&mut self) -> Result<(), LspError> {
        self.start_with_init_channel()?
            .recv()
            .map_err(|e| LspError::Other(e.to_string()))?
    }

    /// Notify the server that a document is open (required before hover/format).
    pub fn open_document(&mut self, path: &Path, text: &str) -> Result<(), LspError> {
        #[cfg(feature = "lsp")]
        {
            let Some(transport) = &self.transport else {
                return Err(LspError::Other("LSP not started".into()));
            };
            transport.did_open(path, &self.language_id, text)?;
            self.open_documents.insert(path.to_path_buf(), 1);
            self.open_path = Some(path.to_path_buf());
            self.open_version = 1;
            Ok(())
        }
        #[cfg(not(feature = "lsp"))]
        {
            let _ = (path, text);
            Err(LspError::Disabled)
        }
    }

    /// Notify the server that a document was closed.
    pub fn close_document(&mut self, path: &Path) -> Result<(), LspError> {
        #[cfg(feature = "lsp")]
        {
            let Some(transport) = &self.transport else {
                return Err(LspError::Other("LSP not started".into()));
            };
            self.open_documents.remove(path);
            if self.open_path.as_deref() == Some(path) {
                self.open_path = None;
            }
            transport.did_close(path)?;
            Ok(())
        }
        #[cfg(not(feature = "lsp"))]
        {
            let _ = path;
            Err(LspError::Disabled)
        }
    }

    pub fn change_document_ranges(
        &mut self,
        path: &Path,
        changes: &[(usize, usize, usize, usize, usize, &EditText)],
    ) -> Result<(), LspError> {
        #[cfg(feature = "lsp")]
        {
            let Some(transport) = &self.transport else {
                return Err(LspError::Other("LSP not started".into()));
            };
            let ver = self.open_documents.entry(path.to_path_buf()).or_insert(1);
            *ver = ver.saturating_add(1);
            let version = *ver;
            transport.did_change_ranges(path, version, changes)?;
            self.open_path = Some(path.to_path_buf());
            self.open_version = version;
            Ok(())
        }
        #[cfg(not(feature = "lsp"))]
        {
            let _ = (path, changes);
            Err(LspError::Disabled)
        }
    }

    /// Notify the server of an incremental edit using buffer-derived positions (no client text mirror).
    #[allow(clippy::too_many_arguments)]
    pub fn change_document_range(
        &mut self,
        path: &Path,
        start_line: usize,
        start_char: usize,
        end_line: usize,
        end_char: usize,
        range_length: usize,
        new_text: &str,
    ) -> Result<(), LspError> {
        #[cfg(feature = "lsp")]
        {
            let Some(transport) = &self.transport else {
                return Err(LspError::Other("LSP not started".into()));
            };
            let ver = self.open_documents.entry(path.to_path_buf()).or_insert(1);
            *ver = ver.saturating_add(1);
            let version = *ver;
            transport.did_change_range(
                path,
                version,
                start_line,
                start_char,
                end_line,
                end_char,
                range_length,
                new_text,
            )?;
            self.open_path = Some(path.to_path_buf());
            self.open_version = version;
            Ok(())
        }
        #[cfg(not(feature = "lsp"))]
        {
            let _ = (
                path,
                start_line,
                start_char,
                end_line,
                end_char,
                range_length,
                new_text,
            );
            Err(LspError::Disabled)
        }
    }

    /// Non-blocking hover — prefer this over any sync API on the UI thread.
    #[cfg(feature = "lsp")]
    pub fn hover_async(
        &self,
        path: &Path,
        line: usize,
        character: usize,
    ) -> Result<mpsc::Receiver<Result<HoverResult, LspError>>, LspError> {
        let Some(transport) = &self.transport else {
            return Err(LspError::Other("LSP not started".into()));
        };
        let reply_rx = transport.hover(path, line, character);
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let result = reply_rx
                .recv()
                .map_err(|e| LspError::Other(e.to_string()))
                .and_then(|v| v)
                .map(|contents| HoverResult {
                    contents: contents.unwrap_or_default(),
                });
            let _ = tx.send(result);
        });
        Ok(rx)
    }

    /// Like [`Self::hover_async`], but the channel carries plain hover text (no extra mapper thread).
    #[cfg(feature = "lsp")]
    pub fn hover_contents_async(
        &self,
        path: &Path,
        line: usize,
        character: usize,
    ) -> Result<mpsc::Receiver<Result<String, LspError>>, LspError> {
        let Some(transport) = &self.transport else {
            return Err(LspError::Other("LSP not started".into()));
        };
        let reply_rx = transport.hover(path, line, character);
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let result = reply_rx
                .recv()
                .map_err(|e| LspError::Other(e.to_string()))
                .and_then(|v| v)
                .map(|contents| contents.unwrap_or_default());
            let _ = tx.send(result);
        });
        Ok(rx)
    }

    /// Go to definition returning the first resolved location (for single-target compatibility).
    #[cfg(feature = "lsp")]
    pub fn goto_definition_async(
        &self,
        path: &Path,
        line: usize,
        character: usize,
    ) -> Result<mpsc::Receiver<Result<Option<Location>, LspError>>, LspError> {
        let Some(transport) = &self.transport else {
            return Err(LspError::Other("LSP not started".into()));
        };
        let reply_rx = transport.goto_definition(path, line, character);
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let result = reply_rx
                .recv()
                .map_err(|e| LspError::Other(e.to_string()))
                .and_then(|v| v)
                .map(|locs| locs.into_iter().next());
            let _ = tx.send(result);
        });
        Ok(rx)
    }

    /// Go to definition returning all candidate locations.
    #[cfg(feature = "lsp")]
    pub fn goto_definition_all_async(
        &self,
        path: &Path,
        line: usize,
        character: usize,
    ) -> Result<mpsc::Receiver<Result<Vec<Location>, LspError>>, LspError> {
        let Some(transport) = &self.transport else {
            return Err(LspError::Other("LSP not started".into()));
        };
        Ok(transport.goto_definition(path, line, character))
    }

    /// Go to declaration returning candidate locations.
    #[cfg(feature = "lsp")]
    pub fn goto_declaration_async(
        &self,
        path: &Path,
        line: usize,
        character: usize,
    ) -> Result<mpsc::Receiver<Result<Vec<Location>, LspError>>, LspError> {
        let Some(transport) = &self.transport else {
            return Err(LspError::Other("LSP not started".into()));
        };
        Ok(transport.goto_declaration(path, line, character))
    }

    /// Go to type definition returning candidate locations.
    #[cfg(feature = "lsp")]
    pub fn goto_type_definition_async(
        &self,
        path: &Path,
        line: usize,
        character: usize,
    ) -> Result<mpsc::Receiver<Result<Vec<Location>, LspError>>, LspError> {
        let Some(transport) = &self.transport else {
            return Err(LspError::Other("LSP not started".into()));
        };
        Ok(transport.goto_type_definition(path, line, character))
    }

    /// Go to implementation returning candidate locations.
    #[cfg(feature = "lsp")]
    pub fn goto_implementation_async(
        &self,
        path: &Path,
        line: usize,
        character: usize,
    ) -> Result<mpsc::Receiver<Result<Vec<Location>, LspError>>, LspError> {
        let Some(transport) = &self.transport else {
            return Err(LspError::Other("LSP not started".into()));
        };
        Ok(transport.goto_implementation(path, line, character))
    }

    /// Find all references to symbol.
    #[cfg(feature = "lsp")]
    pub fn find_references_async(
        &self,
        path: &Path,
        line: usize,
        character: usize,
    ) -> Result<mpsc::Receiver<Result<Vec<Location>, LspError>>, LspError> {
        self.find_references_ext_async(path, line, character, true)
    }

    /// Find all references to symbol, optionally including declarations.
    #[cfg(feature = "lsp")]
    pub fn find_references_ext_async(
        &self,
        path: &Path,
        line: usize,
        character: usize,
        include_declaration: bool,
    ) -> Result<mpsc::Receiver<Result<Vec<Location>, LspError>>, LspError> {
        let Some(transport) = &self.transport else {
            return Err(LspError::Other("LSP not started".into()));
        };
        Ok(transport.find_references(path, line, character, include_declaration))
    }

    /// Query document symbols for the outline/structure view.
    #[cfg(feature = "lsp")]
    pub fn document_symbols_async(
        &self,
        path: &Path,
    ) -> Result<mpsc::Receiver<Result<Vec<LspDocumentSymbol>, LspError>>, LspError> {
        let Some(transport) = &self.transport else {
            return Err(LspError::Other("LSP not started".into()));
        };
        Ok(transport.document_symbols(path))
    }

    /// Query workspace symbols matching query.
    #[cfg(feature = "lsp")]
    pub fn workspace_symbols_async(
        &self,
        query: &str,
    ) -> Result<mpsc::Receiver<Result<Vec<LspWorkspaceSymbol>, LspError>>, LspError> {
        let Some(transport) = &self.transport else {
            return Err(LspError::Other("LSP not started".into()));
        };
        Ok(transport.workspace_symbols(query))
    }

    /// Query semantic tokens for syntax highlighting overlay.
    #[cfg(feature = "lsp")]
    pub fn semantic_tokens_async(
        &self,
        path: &Path,
    ) -> Result<mpsc::Receiver<Result<Option<LspSemanticTokens>, LspError>>, LspError> {
        let Some(transport) = &self.transport else {
            return Err(LspError::Other("LSP not started".into()));
        };
        Ok(transport.semantic_tokens_full(path))
    }

    #[cfg(feature = "lsp")]
    pub fn format_async(
        &self,
        path: &Path,
    ) -> Result<mpsc::Receiver<Result<Vec<LspFormatEdit>, LspError>>, LspError> {
        self.format_with_tab_size_async(path, 4)
    }

    #[cfg(feature = "lsp")]
    pub fn format_with_tab_size_async(
        &self,
        path: &Path,
        tab_size: u32,
    ) -> Result<mpsc::Receiver<Result<Vec<LspFormatEdit>, LspError>>, LspError> {
        let Some(transport) = &self.transport else {
            return Err(LspError::Other("LSP not started".into()));
        };
        Ok(transport.format_document(path, tab_size))
    }

    pub fn diagnostics(&self) -> Vec<Diagnostic> {
        #[cfg(feature = "lsp")]
        {
            self.diagnostics
                .lock()
                .map(|d| d.clone())
                .unwrap_or_default()
        }
        #[cfg(not(feature = "lsp"))]
        {
            let _ = &self.root;
            Vec::new()
        }
    }
}

impl Drop for LspClient {
    fn drop(&mut self) {
        #[cfg(feature = "lsp")]
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;

    #[test]
    #[cfg(not(feature = "lsp"))]
    fn disabled_without_feature() {
        let client = LspClient::new("/tmp");
        let _ = client;
        assert!(true);
    }

    #[test]
    #[cfg(feature = "lsp")]
    fn disabled_without_feature() {
        let client = LspClient::new("/tmp");
        assert!(client
            .hover_contents_async(Path::new("a.rs"), 0, 0)
            .is_err());
    }
}
