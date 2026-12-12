//! JSON-RPC transport for Language Server Protocol (stdio).

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{ChildStderr, ChildStdin, ChildStdout};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};

use serde_json::{json, Value};

use crate::edit_text_json::LspEditText;
use crate::{Diagnostic, Location, LspError, LspFormatEdit};
use photonix_core::EditText;

type LspReplySender = mpsc::Sender<Result<Value, LspError>>;
type PendingRequests = Arc<Mutex<HashMap<u64, LspReplySender>>>;

#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
pub struct NegotiatedCapabilities {
    pub definition: bool,
    pub declaration: bool,
    pub type_definition: bool,
    pub implementation: bool,
    pub references: bool,
    pub hover: bool,
    pub document_symbol: bool,
    pub workspace_symbol: bool,
    pub rename: bool,
    pub formatting: bool,
    pub semantic_tokens: bool,
    pub semantic_legend: Option<crate::semantic_tokens::SemanticTokensLegend>,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct LspDocumentSymbol {
    pub name: String,
    pub kind: u64,
    pub detail: Option<String>,
    pub line: usize,
    pub character: usize,
    pub end_line: usize,
    pub end_character: usize,
    pub children: Vec<LspDocumentSymbol>,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct LspWorkspaceSymbol {
    pub name: String,
    pub kind: u64,
    pub container_name: Option<String>,
    pub location: Location,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct LspSemanticTokens {
    pub result_id: Option<String>,
    pub data: Vec<u32>,
    pub legend: Option<crate::semantic_tokens::SemanticTokensLegend>,
}

enum IoCommand {
    Request {
        id: u64,
        method: String,
        params: Value,
        reply: mpsc::Sender<Result<Value, LspError>>,
    },
    Notification {
        method: String,
        params: Value,
    },
}

pub struct LspTransport {
    command_tx: mpsc::Sender<IoCommand>,
    next_id: AtomicU64,
    diagnostics: Arc<Mutex<Vec<Diagnostic>>>,
    capabilities: Arc<Mutex<NegotiatedCapabilities>>,
    _reader: JoinHandle<()>,
}

impl LspTransport {
    pub fn new(stdin: ChildStdin, stdout: ChildStdout, stderr: Option<ChildStderr>) -> Self {
        let (command_tx, command_rx) = mpsc::channel();
        let diagnostics = Arc::new(Mutex::new(Vec::new()));
        let diagnostics_reader = diagnostics.clone();

        if let Some(err_stream) = stderr {
            thread::spawn(move || {
                let mut reader = BufReader::new(err_stream);
                let mut line = String::new();
                while let Ok(n) = reader.read_line(&mut line) {
                    if n == 0 {
                        break;
                    }
                    tracing::debug!(target: "lsp", line = %line.trim_end(), "server stderr");
                    line.clear();
                }
            });
        }

        let reader = thread::spawn(move || io_loop(stdin, stdout, command_rx, diagnostics_reader));
        Self {
            command_tx,
            next_id: AtomicU64::new(1),
            diagnostics,
            capabilities: Arc::new(Mutex::new(NegotiatedCapabilities::default())),
            _reader: reader,
        }
    }

    pub fn diagnostics(&self) -> Arc<Mutex<Vec<Diagnostic>>> {
        self.diagnostics.clone()
    }

    pub fn capabilities(&self) -> NegotiatedCapabilities {
        self.capabilities.lock().map(|c| c.clone()).unwrap_or_default()
    }

    /// Non-blocking initialize handshake; caller receives result on the returned channel.
    pub fn initialize_async(&self, root: &Path) -> mpsc::Receiver<Result<(), LspError>> {
        let root_uri = path_to_uri(root);
        let reply_rx = self.send_request_async(
            "initialize",
            json!({
                "processId": std::process::id(),
                "rootUri": root_uri,
                "rootPath": root.to_string_lossy(),
                "workspaceFolders": [{
                    "uri": root_uri,
                    "name": root.file_name().and_then(|n| n.to_str()).unwrap_or("workspace")
                }],
                "capabilities": {
                    "general": {
                        "positionEncodings": ["utf-16", "utf-8"]
                    },
                    "textDocument": {
                        "synchronization": {
                            "dynamicRegistration": false,
                            "willSave": false,
                            "willSaveWaitUntil": false,
                            "didSave": true
                        },
                        "hover": { "contentFormat": ["plaintext", "markdown"] },
                        "definition": { "linkSupport": true },
                        "declaration": { "linkSupport": true },
                        "typeDefinition": { "linkSupport": true },
                        "implementation": { "linkSupport": true },
                        "references": {},
                        "documentSymbol": { "hierarchicalDocumentSymbolSupport": true },
                        "formatting": {},
                        "publishDiagnostics": {},
                        "semanticTokens": {
                            "requests": { "full": true },
                            "tokenTypes": crate::semantic_tokens::STANDARD_TOKEN_TYPES,
                            "tokenModifiers": [
                                "declaration", "definition", "readonly", "static",
                                "deprecated", "abstract", "async", "modification",
                                "documentation", "defaultLibrary"
                            ],
                            "formats": ["relative"]
                        }
                    },
                    "workspace": {
                        "symbol": {}
                    }
                },
                "clientInfo": {
                    "name": "Photonix",
                    "version": env!("CARGO_PKG_VERSION")
                }
            }),
        );
        let command_tx = self.command_tx.clone();
        let capabilities_store = self.capabilities.clone();
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let result = reply_rx
                .recv_timeout(std::time::Duration::from_secs(5))
                .map_err(|e| LspError::Other(e.to_string()))
                .and_then(|v| v)
                .and_then(|init_resp| {
                    if let Some(caps_val) = init_resp.get("capabilities") {
                        let parsed = parse_negotiated_capabilities(caps_val);
                        if let Ok(mut store) = capabilities_store.lock() {
                            *store = parsed;
                        }
                    }
                    command_tx
                        .send(IoCommand::Notification {
                            method: "initialized".into(),
                            params: json!({}),
                        })
                        .map_err(|e| LspError::Other(e.to_string()))
                });
            if let Err(ref e) = result {
                tracing::error!(
                    target: "lsp",
                    op = "lsp.init",
                    phase = "fail",
                    error = %e,
                    "LSP initialize failed"
                );
            } else {
                tracing::info!(
                    target: "lsp",
                    op = "lsp.init",
                    phase = "ok",
                    "LSP initialize complete"
                );
            }
            let _ = tx.send(result);
        });
        rx
    }

    pub fn did_open(&self, path: &Path, language_id: &str, text: &str) -> Result<(), LspError> {
        self.send_notification(
            "textDocument/didOpen",
            json!({
                "textDocument": {
                    "uri": path_to_uri(path),
                    "languageId": language_id,
                    "version": 1,
                    "text": text
                }
            }),
        )
    }

    pub fn did_close(&self, path: &Path) -> Result<(), LspError> {
        self.send_notification(
            "textDocument/didClose",
            json!({
                "textDocument": {
                    "uri": path_to_uri(path)
                }
            }),
        )
    }

    pub fn did_change_range(
        &self,
        path: &Path,
        version: u32,
        start_line: usize,
        start_char: usize,
        end_line: usize,
        end_char: usize,
        range_length: usize,
        new_text: &str,
    ) -> Result<(), LspError> {
        let text = EditText::from_text(new_text);
        self.did_change_ranges(
            path,
            version,
            &[(
                start_line,
                start_char,
                end_line,
                end_char,
                range_length,
                &text,
            )],
        )
    }

    pub fn did_change_ranges(
        &self,
        path: &Path,
        version: u32,
        changes: &[(usize, usize, usize, usize, usize, &EditText)],
    ) -> Result<(), LspError> {
        let content_changes: Vec<_> = changes
            .iter()
            .map(
                |(start_line, start_char, end_line, end_char, range_length, new_text)| {
                    json!({
                        "range": {
                            "start": { "line": start_line, "character": start_char },
                            "end": { "line": end_line, "character": end_char }
                        },
                        "rangeLength": range_length,
                        "text": LspEditText(new_text)
                    })
                },
            )
            .collect();
        self.send_notification(
            "textDocument/didChange",
            json!({
                "textDocument": { "uri": path_to_uri(path), "version": version },
                "contentChanges": content_changes
            }),
        )
    }

    pub fn request_async(
        &self,
        method: &str,
        params: Value,
    ) -> mpsc::Receiver<Result<Value, LspError>> {
        self.send_request_async(method, params)
    }

    pub fn hover(
        &self,
        path: &Path,
        line: usize,
        character: usize,
    ) -> mpsc::Receiver<Result<Option<String>, LspError>> {
        let reply_rx = self.request_async(
            "textDocument/hover",
            json!({
                "textDocument": { "uri": path_to_uri(path) },
                "position": { "line": line, "character": character }
            }),
        );
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let result = reply_rx
                .recv()
                .map_err(|e| LspError::Other(e.to_string()))
                .and_then(|v| v)
                .map(|resp| extract_hover_contents(&resp));
            let _ = tx.send(result);
        });
        rx
    }

    pub fn goto_definition(
        &self,
        path: &Path,
        line: usize,
        character: usize,
    ) -> mpsc::Receiver<Result<Vec<Location>, LspError>> {
        let reply_rx = self.request_async(
            "textDocument/definition",
            json!({
                "textDocument": { "uri": path_to_uri(path) },
                "position": { "line": line, "character": character }
            }),
        );
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let result = reply_rx
                .recv()
                .map_err(|e| LspError::Other(e.to_string()))
                .and_then(|v| v)
                .map(|resp| extract_locations(&resp));
            let _ = tx.send(result);
        });
        rx
    }

    pub fn goto_declaration(
        &self,
        path: &Path,
        line: usize,
        character: usize,
    ) -> mpsc::Receiver<Result<Vec<Location>, LspError>> {
        let reply_rx = self.request_async(
            "textDocument/declaration",
            json!({
                "textDocument": { "uri": path_to_uri(path) },
                "position": { "line": line, "character": character }
            }),
        );
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let result = reply_rx
                .recv()
                .map_err(|e| LspError::Other(e.to_string()))
                .and_then(|v| v)
                .map(|resp| extract_locations(&resp));
            let _ = tx.send(result);
        });
        rx
    }

    pub fn goto_type_definition(
        &self,
        path: &Path,
        line: usize,
        character: usize,
    ) -> mpsc::Receiver<Result<Vec<Location>, LspError>> {
        let reply_rx = self.request_async(
            "textDocument/typeDefinition",
            json!({
                "textDocument": { "uri": path_to_uri(path) },
                "position": { "line": line, "character": character }
            }),
        );
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let result = reply_rx
                .recv()
                .map_err(|e| LspError::Other(e.to_string()))
                .and_then(|v| v)
                .map(|resp| extract_locations(&resp));
            let _ = tx.send(result);
        });
        rx
    }

    pub fn goto_implementation(
        &self,
        path: &Path,
        line: usize,
        character: usize,
    ) -> mpsc::Receiver<Result<Vec<Location>, LspError>> {
        let reply_rx = self.request_async(
            "textDocument/implementation",
            json!({
                "textDocument": { "uri": path_to_uri(path) },
                "position": { "line": line, "character": character }
            }),
        );
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let result = reply_rx
                .recv()
                .map_err(|e| LspError::Other(e.to_string()))
                .and_then(|v| v)
                .map(|resp| extract_locations(&resp));
            let _ = tx.send(result);
        });
        rx
    }

    pub fn find_references(
        &self,
        path: &Path,
        line: usize,
        character: usize,
        include_declaration: bool,
    ) -> mpsc::Receiver<Result<Vec<Location>, LspError>> {
        let reply_rx = self.request_async(
            "textDocument/references",
            json!({
                "textDocument": { "uri": path_to_uri(path) },
                "position": { "line": line, "character": character },
                "context": { "includeDeclaration": include_declaration }
            }),
        );
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let result = reply_rx
                .recv()
                .map_err(|e| LspError::Other(e.to_string()))
                .and_then(|v| v)
                .map(|resp| extract_locations(&resp));
            let _ = tx.send(result);
        });
        rx
    }

    pub fn document_symbols(
        &self,
        path: &Path,
    ) -> mpsc::Receiver<Result<Vec<LspDocumentSymbol>, LspError>> {
        let reply_rx = self.request_async(
            "textDocument/documentSymbol",
            json!({
                "textDocument": { "uri": path_to_uri(path) }
            }),
        );
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let result = reply_rx
                .recv()
                .map_err(|e| LspError::Other(e.to_string()))
                .and_then(|v| v)
                .map(|resp| extract_document_symbols(&resp));
            let _ = tx.send(result);
        });
        rx
    }

    pub fn workspace_symbols(
        &self,
        query: &str,
    ) -> mpsc::Receiver<Result<Vec<LspWorkspaceSymbol>, LspError>> {
        let reply_rx = self.request_async(
            "workspace/symbol",
            json!({
                "query": query
            }),
        );
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let result = reply_rx
                .recv()
                .map_err(|e| LspError::Other(e.to_string()))
                .and_then(|v| v)
                .map(|resp| extract_workspace_symbols(&resp));
            let _ = tx.send(result);
        });
        rx
    }

    pub fn semantic_tokens_full(
        &self,
        path: &Path,
    ) -> mpsc::Receiver<Result<Option<LspSemanticTokens>, LspError>> {
        let reply_rx = self.request_async(
            "textDocument/semanticTokens/full",
            json!({
                "textDocument": { "uri": path_to_uri(path) }
            }),
        );
        let legend = self
            .capabilities
            .lock()
            .ok()
            .and_then(|c| c.semantic_legend.clone());
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let result = reply_rx
                .recv()
                .map_err(|e| LspError::Other(e.to_string()))
                .and_then(|v| v)
                .map(|resp| {
                    let mut tokens = extract_semantic_tokens(&resp);
                    if let Some(ref mut tok) = tokens {
                        tok.legend = legend;
                    }
                    tokens
                });
            let _ = tx.send(result);
        });
        rx
    }

    pub fn format_document(
        &self,
        path: &Path,
        tab_size: u32,
    ) -> mpsc::Receiver<Result<Vec<LspFormatEdit>, LspError>> {
        let reply_rx = self.request_async(
            "textDocument/formatting",
            json!({
                "textDocument": { "uri": path_to_uri(path) },
                "options": {
                    "tabSize": tab_size,
                    "insertSpaces": true
                }
            }),
        );
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let result = reply_rx
                .recv()
                .map_err(|e| LspError::Other(e.to_string()))
                .and_then(|v| v)
                .map(|resp| extract_format_edits(&resp).unwrap_or_default());
            let _ = tx.send(result);
        });
        rx
    }

    fn send_request_async(
        &self,
        method: &str,
        params: Value,
    ) -> mpsc::Receiver<Result<Value, LspError>> {
        let id = self.next_id.fetch_add(1, Ordering::SeqCst);
        let (reply_tx, reply_rx) = mpsc::channel();
        let _ = self.command_tx.send(IoCommand::Request {
            id,
            method: method.to_string(),
            params,
            reply: reply_tx,
        });
        reply_rx
    }

    fn send_notification(&self, method: &str, params: Value) -> Result<(), LspError> {
        self.command_tx
            .send(IoCommand::Notification {
                method: method.to_string(),
                params,
            })
            .map_err(|e| LspError::Other(e.to_string()))
    }
}

fn io_loop(
    stdin: ChildStdin,
    stdout: ChildStdout,
    command_rx: mpsc::Receiver<IoCommand>,
    diagnostics: Arc<Mutex<Vec<Diagnostic>>>,
) {
    let pending: PendingRequests = Arc::new(Mutex::new(HashMap::new()));
    let pending_writer = Arc::clone(&pending);

    let is_alive = Arc::new(std::sync::atomic::AtomicBool::new(true));
    let is_alive_writer = Arc::clone(&is_alive);

    thread::spawn(move || {
        let mut stdin = stdin;
        while let Ok(cmd) = command_rx.recv() {
            if !is_alive_writer.load(Ordering::Relaxed) {
                if let IoCommand::Request { reply, .. } = cmd {
                    let _ = reply.send(Err(LspError::Other("LSP server process exited".into())));
                }
                continue;
            }
            match cmd {
                IoCommand::Request {
                    id,
                    method,
                    params,
                    reply,
                } => {
                    if let Ok(mut map) = pending_writer.lock() {
                        map.insert(id, reply);
                    }
                    let msg = json!({
                        "jsonrpc": "2.0",
                        "id": id,
                        "method": method,
                        "params": params
                    });
                    if let Err(err) = write_message(&mut stdin, &msg) {
                        if let Ok(mut map) = pending_writer.lock() {
                            if let Some(tx) = map.remove(&id) {
                                let _ = tx.send(Err(err));
                            }
                        }
                    }
                }
                IoCommand::Notification { method, params } => {
                    let msg = json!({
                        "jsonrpc": "2.0",
                        "method": method,
                        "params": params
                    });
                    let _ = write_message(&mut stdin, &msg);
                }
            }
        }
    });

    let mut stdout = BufReader::new(stdout);
    loop {
        match read_message(&mut stdout) {
            Ok(msg) => {
                if let Some(id) = msg.get("id").and_then(|v| v.as_u64()) {
                    if let Ok(mut map) = pending.lock() {
                        if let Some(tx) = map.remove(&id) {
                            if let Some(err) = msg.get("error") {
                                let _ = tx.send(Err(LspError::Other(err.to_string())));
                            } else {
                                let result = msg
                                    .get("result")
                                    .cloned()
                                    .ok_or_else(|| LspError::Other("missing result".into()));
                                let _ = tx.send(result);
                            }
                        }
                    }
                    continue;
                }
                if let Some(method) = msg.get("method").and_then(|v| v.as_str()) {
                    if method == "textDocument/publishDiagnostics" {
                        if let Some(params) = msg.get("params") {
                            if let Ok(parsed) = parse_diagnostics(params) {
                                if let Ok(mut store) = diagnostics.lock() {
                                    *store = parsed;
                                }
                            }
                        }
                    }
                }
            }
            Err(LspError::Other(msg)) if msg == "shutdown" => {
                tracing::debug!(
                    target: "lsp",
                    op = "lsp.request",
                    phase = "ok",
                    reason = "shutdown",
                    "LSP read loop exiting"
                );
                break;
            }
            Err(LspError::Io(e)) => {
                tracing::error!(
                    target: "lsp",
                    op = "lsp.request",
                    phase = "fail",
                    error = %e,
                    reason = "io",
                    "LSP read loop exiting"
                );
                break;
            }
            Err(e) => {
                tracing::error!(
                    target: "lsp",
                    op = "lsp.request",
                    phase = "fail",
                    error = %e,
                    "LSP read loop exiting"
                );
                break;
            }
        }
    }

    is_alive.store(false, Ordering::Relaxed);
    if let Ok(mut map) = pending.lock() {
        for (_, reply) in map.drain() {
            let _ = reply.send(Err(LspError::Other("LSP server process exited or connection closed".into())));
        }
    };
}

fn write_message(stdin: &mut ChildStdin, msg: &Value) -> Result<(), LspError> {
    let body = serde_json::to_string(msg).map_err(|e| LspError::Other(e.to_string()))?;
    let header = format!("Content-Length: {}\r\n\r\n", body.len());
    stdin.write_all(header.as_bytes())?;
    stdin.write_all(body.as_bytes())?;
    stdin.flush()?;
    Ok(())
}

fn read_message(stdout: &mut BufReader<ChildStdout>) -> Result<Value, LspError> {
    let mut content_length = None;
    loop {
        let mut line = String::new();
        let n = stdout.read_line(&mut line)?;
        if n == 0 {
            return Err(LspError::Other("shutdown".into()));
        }
        if line == "\r\n" {
            break;
        }
        if let Some(len) = line.strip_prefix("Content-Length:") {
            content_length = len.trim().parse().ok();
        }
    }
    let len = content_length.ok_or_else(|| LspError::Other("missing Content-Length".into()))?;
    let mut body = vec![0u8; len];
    stdout.read_exact(&mut body)?;
    serde_json::from_slice(&body).map_err(|e| LspError::Other(e.to_string()))
}

fn parse_diagnostics(params: &Value) -> Result<Vec<Diagnostic>, LspError> {
    let items = params
        .get("diagnostics")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();
    let mut out = Vec::new();
    for item in items {
        let message = item
            .get("message")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        let severity = match item.get("severity").and_then(|v| v.as_u64()) {
            Some(1) => "error",
            Some(2) => "warning",
            Some(3) => "info",
            Some(4) => "hint",
            _ => "info",
        }
        .to_string();
        let range = item.get("range");
        let start = range.and_then(|r| r.get("start"));
        let line = start
            .and_then(|s| s.get("line"))
            .and_then(|v| v.as_u64())
            .unwrap_or(0) as usize;
        let character = start
            .and_then(|s| s.get("character"))
            .and_then(|v| v.as_u64())
            .unwrap_or(0) as usize;
        out.push(Diagnostic {
            line,
            character,
            message,
            severity,
        });
    }
    Ok(out)
}

fn parse_negotiated_capabilities(caps: &Value) -> NegotiatedCapabilities {
    let (semantic_tokens, semantic_legend) = if let Some(provider) = caps.get("semanticTokensProvider") {
        let legend = provider.get("legend").and_then(|leg| {
            let token_types = leg.get("tokenTypes")?
                .as_array()?
                .iter()
                .filter_map(|v| v.as_str().map(String::from))
                .collect::<Vec<_>>();
            let token_modifiers = leg.get("tokenModifiers")?
                .as_array()?
                .iter()
                .filter_map(|v| v.as_str().map(String::from))
                .collect::<Vec<_>>();
            Some(crate::semantic_tokens::SemanticTokensLegend {
                token_types,
                token_modifiers,
            })
        });
        (true, legend)
    } else {
        (false, None)
    };

    NegotiatedCapabilities {
        definition: caps.get("definitionProvider").map(|v| v != &Value::Bool(false)).unwrap_or(false),
        declaration: caps.get("declarationProvider").map(|v| v != &Value::Bool(false)).unwrap_or(false),
        type_definition: caps.get("typeDefinitionProvider").map(|v| v != &Value::Bool(false)).unwrap_or(false),
        implementation: caps.get("implementationProvider").map(|v| v != &Value::Bool(false)).unwrap_or(false),
        references: caps.get("referencesProvider").map(|v| v != &Value::Bool(false)).unwrap_or(false),
        hover: caps.get("hoverProvider").map(|v| v != &Value::Bool(false)).unwrap_or(false),
        document_symbol: caps.get("documentSymbolProvider").map(|v| v != &Value::Bool(false)).unwrap_or(false),
        workspace_symbol: caps.get("workspaceSymbolProvider").map(|v| v != &Value::Bool(false)).unwrap_or(false),
        rename: caps.get("renameProvider").map(|v| v != &Value::Bool(false)).unwrap_or(false),
        formatting: caps.get("documentFormattingProvider").map(|v| v != &Value::Bool(false)).unwrap_or(false),
        semantic_tokens,
        semantic_legend,
    }
}

pub(crate) fn path_to_uri(path: &Path) -> String {
    if let Ok(url) = url::Url::from_file_path(path) {
        url.to_string()
    } else {
        let mut p = path.to_string_lossy().replace('\\', "/");
        if !p.starts_with('/') {
            p = format!("/{p}");
        }
        format!("file://{p}")
    }
}

pub(crate) fn uri_to_path(uri: &str) -> Option<PathBuf> {
    if let Ok(url) = url::Url::parse(uri) {
        if let Ok(path) = url.to_file_path() {
            return Some(path);
        }
    }
    let raw = uri.strip_prefix("file://")?;
    let decoded = urlencoding_decode(raw);
    let mut p = decoded.as_str();
    if cfg!(windows) && p.starts_with('/') && p.len() >= 3 && p.chars().nth(2) == Some(':') {
        p = &p[1..];
    }
    Some(PathBuf::from(p.replace('/', std::path::MAIN_SEPARATOR_STR)))
}

fn urlencoding_decode(input: &str) -> String {
    let mut out = String::new();
    let mut bytes = input.bytes();
    while let Some(b) = bytes.next() {
        if b == b'%' {
            let h1 = bytes.next().and_then(hex_val);
            let h2 = bytes.next().and_then(hex_val);
            if let (Some(h1), Some(h2)) = (h1, h2) {
                out.push((h1 << 4 | h2) as char);
            } else {
                out.push('%');
            }
        } else {
            out.push(b as char);
        }
    }
    out
}

fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

pub(crate) fn extract_hover_contents(resp: &Value) -> Option<String> {
    let contents = resp.get("contents")?;
    if let Some(s) = contents.as_str() {
        return Some(s.to_string());
    }
    if let Some(arr) = contents.as_array() {
        let joined = arr
            .iter()
            .filter_map(|item| {
                item.as_str()
                    .or_else(|| item.get("value").and_then(|v| v.as_str()))
            })
            .collect::<Vec<_>>()
            .join("\n");
        if !joined.is_empty() {
            return Some(joined);
        }
    }
    contents
        .get("value")
        .and_then(|v| v.as_str())
        .map(str::to_string)
        .or_else(|| Some(contents.to_string()))
}

pub(crate) fn extract_locations(resp: &Value) -> Vec<Location> {
    let mut out = Vec::new();
    if resp.is_null() {
        return out;
    }
    if let Some(arr) = resp.as_array() {
        for item in arr {
            if let Some(loc) = parse_single_location(item) {
                out.push(loc);
            }
        }
    } else if let Some(loc) = parse_single_location(resp) {
        out.push(loc);
    }
    out
}

fn parse_single_location(val: &Value) -> Option<Location> {
    // 1. LocationLink: { targetUri, targetSelectionRange, targetRange }
    if let Some(target_uri) = val.get("targetUri").and_then(|v| v.as_str()) {
        let path = uri_to_path(target_uri)?;
        let range = val
            .get("targetSelectionRange")
            .or_else(|| val.get("targetRange"))?;
        let start = range.get("start")?;
        let end = range.get("end").unwrap_or(start);
        let line = start.get("line")?.as_u64()? as usize;
        let character = start.get("character")?.as_u64()? as usize;
        let end_line = end.get("line").and_then(|v| v.as_u64()).unwrap_or(line as u64) as usize;
        let end_character = end
            .get("character")
            .and_then(|v| v.as_u64())
            .unwrap_or(character as u64) as usize;
        return Some(Location {
            path,
            line,
            character,
            end_line,
            end_character,
        });
    }

    // 2. Standard Location: { uri, range }
    if let Some(uri) = val.get("uri").and_then(|v| v.as_str()) {
        let path = uri_to_path(uri)?;
        let range = val.get("range")?;
        let start = range.get("start")?;
        let end = range.get("end").unwrap_or(start);
        let line = start.get("line")?.as_u64()? as usize;
        let character = start.get("character")?.as_u64()? as usize;
        let end_line = end.get("line").and_then(|v| v.as_u64()).unwrap_or(line as u64) as usize;
        let end_character = end
            .get("character")
            .and_then(|v| v.as_u64())
            .unwrap_or(character as u64) as usize;
        return Some(Location {
            path,
            line,
            character,
            end_line,
            end_character,
        });
    }

    None
}

pub(crate) fn extract_document_symbols(resp: &Value) -> Vec<LspDocumentSymbol> {
    let mut out = Vec::new();
    let Some(arr) = resp.as_array() else {
        return out;
    };
    for item in arr {
        if let Some(sym) = parse_document_symbol(item) {
            out.push(sym);
        }
    }
    out
}

fn parse_document_symbol(val: &Value) -> Option<LspDocumentSymbol> {
    let name = val.get("name")?.as_str()?.to_string();
    let kind = val.get("kind")?.as_u64()?;
    let detail = val.get("detail").and_then(|v| v.as_str()).map(str::to_string);
    let range = val.get("selectionRange").or_else(|| val.get("range"))?;
    let start = range.get("start")?;
    let end = range.get("end").unwrap_or(start);
    let line = start.get("line")?.as_u64()? as usize;
    let character = start.get("character")?.as_u64()? as usize;
    let end_line = end.get("line").and_then(|v| v.as_u64()).unwrap_or(line as u64) as usize;
    let end_character = end
        .get("character")
        .and_then(|v| v.as_u64())
        .unwrap_or(character as u64) as usize;

    let children = val
        .get("children")
        .and_then(|v| v.as_array())
        .map(|arr| arr.iter().filter_map(parse_document_symbol).collect())
        .unwrap_or_default();

    Some(LspDocumentSymbol {
        name,
        kind,
        detail,
        line,
        character,
        end_line,
        end_character,
        children,
    })
}

pub(crate) fn extract_workspace_symbols(resp: &Value) -> Vec<LspWorkspaceSymbol> {
    let mut out = Vec::new();
    let Some(arr) = resp.as_array() else {
        return out;
    };
    for item in arr {
        let Some(name) = item.get("name").and_then(|v| v.as_str()) else { continue; };
        let kind = item.get("kind").and_then(|v| v.as_u64()).unwrap_or(0);
        let container_name = item.get("containerName").and_then(|v| v.as_str()).map(str::to_string);
        let Some(loc_val) = item.get("location") else { continue; };
        let Some(location) = parse_single_location(loc_val) else { continue; };
        out.push(LspWorkspaceSymbol {
            name: name.to_string(),
            kind,
            container_name,
            location,
        });
    }
    out
}

pub(crate) fn extract_semantic_tokens(resp: &Value) -> Option<LspSemanticTokens> {
    let result_id = resp.get("resultId").and_then(|v| v.as_str()).map(str::to_string);
    let data = resp
        .get("data")
        .and_then(|v| v.as_array())?
        .iter()
        .filter_map(|v| v.as_u64().map(|n| n as u32))
        .collect();
    Some(LspSemanticTokens {
        result_id,
        data,
        legend: None,
    })
}

pub(crate) fn extract_format_edits(resp: &Value) -> Option<Vec<LspFormatEdit>> {
    let edits = resp.as_array()?;
    let mut out = Vec::with_capacity(edits.len());
    for edit in edits {
        let range = edit.get("range")?;
        let start = range.get("start")?;
        let end = range.get("end")?;
        let new_text = edit.get("newText")?.as_str()?.to_string();
        out.push(LspFormatEdit {
            start_line: start.get("line")?.as_u64()? as usize,
            start_character: start.get("character")?.as_u64()? as usize,
            end_line: end.get("line")?.as_u64()? as usize,
            end_character: end.get("character")?.as_u64()? as usize,
            new_text,
        });
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn path_to_uri_windows_style() {
        let uri = path_to_uri(Path::new("C:/tmp/foo.rs"));
        assert!(uri.starts_with("file://"));
        assert!(uri.contains("tmp"));
    }

    #[test]
    fn uri_to_path_windows_drive_letter() {
        // On Windows the drive-letter URI resolves to a native D:\ path; on
        // Unix the same URI is a plain absolute path (/D:/...) via Url::to_file_path.
        let path = uri_to_path("file:///D:/Workspace/foo.rs").unwrap();
        #[cfg(windows)]
        assert_eq!(path, PathBuf::from(r"D:\Workspace\foo.rs"));
        #[cfg(not(windows))]
        assert_eq!(path, PathBuf::from("/D:/Workspace/foo.rs"));

        let path2 = uri_to_path("file:///c%3A/tmp/space%20file.rs").unwrap();
        #[cfg(windows)]
        assert_eq!(path2, PathBuf::from(r"c:\tmp\space file.rs"));
        #[cfg(not(windows))]
        assert_eq!(path2, PathBuf::from("/c:/tmp/space file.rs"));
    }

    #[test]
    fn extracts_plain_hover() {
        let v = json!({ "contents": "hello" });
        assert_eq!(extract_hover_contents(&v).as_deref(), Some("hello"));
    }

    #[test]
    fn parses_location_link() {
        let v = json!([{
            "targetUri": "file:///D:/Workspace/src/lib.rs",
            "targetRange": { "start": { "line": 10, "character": 4 }, "end": { "line": 10, "character": 20 } },
            "targetSelectionRange": { "start": { "line": 10, "character": 7 }, "end": { "line": 10, "character": 15 } }
        }]);
        let locs = extract_locations(&v);
        assert_eq!(locs.len(), 1);
        #[cfg(windows)]
        assert_eq!(locs[0].path, PathBuf::from(r"D:\Workspace\src\lib.rs"));
        #[cfg(not(windows))]
        assert_eq!(locs[0].path, PathBuf::from("/D:/Workspace/src/lib.rs"));
        assert_eq!(locs[0].line, 10);
        assert_eq!(locs[0].character, 7);
    }

    #[test]
    fn initialize_fails_gracefully_when_process_exits_immediately() {
        let mut cmd = if cfg!(windows) {
            let mut c = std::process::Command::new("cmd");
            c.args(["/c", "exit 1"]);
            c
        } else {
            let mut c = std::process::Command::new("sh");
            c.args(["-c", "exit 1"]);
            c
        };
        cmd.stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped());
        let mut child = cmd.spawn().expect("spawn dummy process");
        let stdin = child.stdin.take().unwrap();
        let stdout = child.stdout.take().unwrap();
        let stderr = child.stderr.take();
        let transport = LspTransport::new(stdin, stdout, stderr);
        let rx = transport.initialize_async(Path::new("."));
        let res = rx.recv_timeout(std::time::Duration::from_secs(3));
        assert!(res.is_ok(), "Expected rx to receive result without hanging");
        let init_result = res.unwrap();
        assert!(init_result.is_err(), "Expected initialize to fail when process exits");
    }
}
