//! LSP diagnostics panel (Craft mode).

use std::path::{Path, PathBuf};
use std::sync::mpsc;

use photonix_core::EditText;
use photonix_i18n::t;
use std::sync::Arc;
use photonix_lsp::{Location, LspClient, LspError, LspManager, LSP_SYNC_TEXT_CAP_BYTES};
use photonix_syntax::language_for_path;

#[derive(Default)]
pub struct LspPanel {
    pub open: bool,
    pub message: String,
    pub diagnostics: Vec<String>,
    pub manager: Option<Arc<LspManager>>,
    client: Option<LspClient>,
    synced_path: Option<PathBuf>,
}

impl LspPanel {
    pub fn language_supported(path: &Path) -> bool {
        !matches!(language_for_path(path), photonix_core::LanguageHint::Plain)
    }

    /// Start language server on a background thread; UI receives the client via channel.
    pub fn start_workspace_async(
        &mut self,
        root: &Path,
        workspace_id: Option<String>,
    ) -> mpsc::Receiver<Result<LspClient, LspError>> {
        self.client = None;
        self.synced_path = None;
        self.message = t("lsp.connecting");
        self.diagnostics.clear();
        let (tx, rx) = mpsc::channel();
        let project_dir = if root.is_file() {
            root.parent().unwrap_or(root)
        } else {
            root
        };
        if !project_dir.join("Cargo.toml").exists() && !project_dir.join("Cargo.lock").exists() {
            let _ = tx.send(Err(LspError::Other("workspace is not a Rust project".into())));
            return rx;
        }
        let root = root.to_path_buf();
        std::thread::spawn(move || {
            let _guard = photonix_logging::enter_scope(photonix_logging::LogScope {
                workspace_id,
                doc_id: None,
            });
            let mut client = LspClient::new(&root)
                .with_server("rust-analyzer", vec![])
                .with_language_id("rust");
            let result = client
                .start_with_init_channel()
                .and_then(|init_rx| {
                    init_rx
                        .recv_timeout(std::time::Duration::from_millis(1500))
                        .map_err(|e| LspError::Other(e.to_string()))?
                })
                .map(|()| client);
            let _ = tx.send(result);
        });
        rx
    }

    pub fn apply_started_client(&mut self, result: Result<LspClient, LspError>) {
        match result {
            Ok(client) => {
                self.client = Some(client);
                self.message = t("lsp.panel.title");
                self.diagnostics.clear();
            }
            Err(LspError::Other(ref msg)) if msg == "workspace is not a Rust project" => {
                photonix_logging::px_debug!(
                    target: "lsp",
                    op = "lsp.init",
                    phase = "skip",
                    "Workspace is not a Rust project, rust-analyzer skipped"
                );
                self.message = t("lsp.unavailable");
                self.diagnostics.clear();
            }
            Err(e) => {
                photonix_logging::px_warn!(
                    target: "lsp",
                    op = "lsp.init",
                    phase = "fail",
                    error = %e,
                    "LSP initialize unavailable"
                );
                self.message = format!("{} ({e})", t("lsp.unavailable"));
                self.diagnostics.clear();
            }
        }
    }

    pub fn sync_document(&mut self, path: &Path, text: &str) {
        if !Self::language_supported(path) {
            self.diagnostics.clear();
            return;
        }
        if let Some(mgr) = &self.manager {
            let result = if mgr.is_document_open(path) {
                self.synced_path = Some(path.to_path_buf());
                Ok(())
            } else {
                Err(LspError::Other("document not yet initialized".into()))
            };
            match result {
                Ok(()) => self.update_diagnostics(),
                Err(e) => {
                    self.message = format!("{} ({e})", t("lsp.unavailable"));
                }
            }
            return;
        }
        let Some(client) = &mut self.client else {
            return;
        };
        let result = if self.synced_path.as_deref() == Some(path) {
            Ok(())
        } else {
            client.open_document(path, text).map(|()| {
                self.synced_path = Some(path.to_path_buf());
            })
        };
        match result {
            Ok(()) => self.update_diagnostics(),
            Err(e) => {
                photonix_logging::px_error!(
                    target: "lsp",
                    op = "lsp.sync",
                    phase = "fail",
                    path = %path.display(),
                    error = %e,
                    "LSP didOpen failed"
                );
                self.message = format!("{} ({e})", t("lsp.unavailable"));
            }
        }
    }

    /// Open + sync document: ≤4MB via `didOpen` text; larger via empty open + chunked `didChange`.
    pub fn sync_document_from_buffer(
        &mut self,
        path: &Path,
        buffer: &photonix_core::Buffer,
        chunks: Vec<String>,
    ) {
        if !Self::language_supported(path) {
            self.diagnostics.clear();
            return;
        }
        if self.is_synced(path) {
            self.update_diagnostics();
            return;
        }
        let byte_len = buffer.byte_len();
        if byte_len <= crate::editor::buffer_search::FULL_TEXT_CAP {
            if let Some(text) = crate::editor::buffer_search::materialize_for_lsp(buffer, false) {
                self.sync_document(path, &text);
            } else {
                photonix_logging::px_warn!(
                    target: "lsp",
                    op = "lsp.sync",
                    phase = "skip",
                    path = %path.display(),
                    reason = "file_too_large",
                    "LSP sync skipped: file too large"
                );
                self.message = t("lsp.file_too_large");
            }
            return;
        }
        if let Some(mgr) = &self.manager {
            let lang = language_for_path(path);
            if let Err(e) = mgr.open_document(path, "", lang.id()) {
                self.message = format!("{} ({e})", t("lsp.unavailable"));
                return;
            }
            self.synced_path = Some(path.to_path_buf());
            let mut synced_chars = 0usize;
            for chunk in chunks {
                let (line, col) = buffer.offset_to_line_col(synced_chars);
                let text = EditText::from_text(&chunk);
                let chunk_chars = chunk.chars().count();
                if let Err(e) =
                    mgr.change_document_ranges(path, &[(line, col, line, col, 0, &text)])
                {
                    self.message = format!("{} ({e})", t("lsp.unavailable"));
                    return;
                }
                synced_chars += chunk_chars;
            }
            self.message = t("lsp.panel.title");
            self.update_diagnostics();
            return;
        }
        let Some(client) = &mut self.client else {
            return;
        };
        match client.open_document(path, "") {
            Ok(()) => {
                self.synced_path = Some(path.to_path_buf());
            }
            Err(e) => {
                photonix_logging::px_error!(
                    target: "lsp",
                    op = "lsp.sync",
                    phase = "fail",
                    path = %path.display(),
                    error = %e,
                    "LSP chunked didOpen failed"
                );
                self.message = format!("{} ({e})", t("lsp.unavailable"));
                return;
            }
        }
        let mut synced_chars = 0usize;
        for chunk in chunks {
            let (line, col) = buffer.offset_to_line_col(synced_chars);
            let text = EditText::from_text(&chunk);
            let chunk_chars = chunk.chars().count();
            if let Err(e) = client.change_document_ranges(path, &[(line, col, line, col, 0, &text)])
            {
                photonix_logging::px_error!(
                    target: "lsp",
                    op = "lsp.sync",
                    phase = "fail",
                    path = %path.display(),
                    error = %e,
                    "LSP didChange failed"
                );
                self.message = format!("{} ({e})", t("lsp.unavailable"));
                return;
            }
            synced_chars += chunk_chars;
        }
        self.message = t("lsp.panel.title");
        self.update_diagnostics();
    }

    pub fn is_synced(&self, path: &Path) -> bool {
        if let Some(mgr) = &self.manager {
            mgr.is_document_open(path)
        } else {
            self.synced_path.as_deref() == Some(path)
        }
    }

    pub fn sync_document_incremental_multi(
        &mut self,
        path: &Path,
        changes: &[(usize, usize, usize, usize, usize, &EditText)],
    ) {
        if !Self::language_supported(path) {
            return;
        }
        if let Some(mgr) = &self.manager {
            let expanded = expand_lsp_changes(changes);
            if expanded.is_empty() {
                self.message = t("lsp.edit_too_large");
                return;
            }
            let refs: Vec<_> = expanded
                .iter()
                .map(|(a, b, c, d, e, text)| (*a, *b, *c, *d, *e, text))
                .collect();
            let _ = mgr.change_document_ranges(path, &refs);
            self.update_diagnostics();
            return;
        }
        let Some(client) = &mut self.client else {
            return;
        };
        let expanded = expand_lsp_changes(changes);
        if expanded.is_empty() {
            self.message = t("lsp.edit_too_large");
            return;
        }
        let refs: Vec<_> = expanded
            .iter()
            .map(|(a, b, c, d, e, text)| (*a, *b, *c, *d, *e, text))
            .collect();
        let result = client.change_document_ranges(path, &refs);
        match result {
            Ok(()) => self.update_diagnostics(),
            Err(e) => {
                photonix_logging::px_error!(
                    target: "lsp",
                    op = "lsp.sync",
                    phase = "fail",
                    path = %path.display(),
                    error = %e,
                    "LSP incremental sync failed"
                );
                self.message = format!("{} ({e})", t("lsp.unavailable"));
            }
        }
    }

    fn update_diagnostics(&mut self) {
        let diags = if let Some(mgr) = &self.manager {
            mgr.all_diagnostics()
        } else if let Some(client) = &self.client {
            client.diagnostics()
        } else {
            return;
        };
        self.diagnostics = diags
            .iter()
            .map(|d| {
                format!(
                    "{}:{} {} — {}",
                    d.line + 1,
                    d.character + 1,
                    d.severity,
                    d.message
                )
            })
            .collect();
        if self.diagnostics.is_empty() {
            self.message = t("lsp.panel.title");
        }
    }

    pub fn poll_diagnostics(&mut self) {
        self.update_diagnostics();
    }

    pub fn clear(&mut self) {
        self.client = None;
        self.synced_path = None;
        self.message.clear();
        self.diagnostics.clear();
    }

    pub fn is_ready(&self) -> bool {
        if let Some(mgr) = &self.manager {
            !mgr.active_sessions().is_empty()
        } else {
            self.client.is_some() && !self.message.starts_with(&t("lsp.unavailable"))
        }
    }

    pub fn unavailable_message(&self) -> String {
        if self.is_ready() {
            String::new()
        } else {
            t("lsp.unavailable")
        }
    }

    pub fn hover_request(
        &self,
        path: &Path,
        line: usize,
        col: usize,
    ) -> Result<mpsc::Receiver<Result<String, LspError>>, LspError> {
        if let Some(mgr) = &self.manager {
            let lang = language_for_path(path);
            let rx = mgr.hover(path, line, col, lang.id());
            let (tx, proxy_rx) = mpsc::channel();
            std::thread::spawn(move || {
                let res = rx
                    .recv()
                    .map_err(|e| LspError::Other(e.to_string()))
                    .and_then(|v| v)
                    .map(|opt| opt.unwrap_or_default());
                let _ = tx.send(res);
            });
            return Ok(proxy_rx);
        }
        let client = self
            .client
            .as_ref()
            .ok_or_else(|| LspError::Other("no client".into()))?;
        client.hover_contents_async(path, line, col)
    }

    pub fn goto_definition_request(
        &self,
        path: &Path,
        line: usize,
        col: usize,
    ) -> Result<mpsc::Receiver<Result<Option<Location>, LspError>>, LspError> {
        let client = self
            .client
            .as_ref()
            .ok_or_else(|| LspError::Other("no client".into()))?;
        client.goto_definition_async(path, line, col)
    }

    pub fn format_request(
        &self,
        path: &Path,
    ) -> Result<mpsc::Receiver<Result<Vec<photonix_lsp::LspFormatEdit>, LspError>>, LspError> {
        if let Some(mgr) = &self.manager {
            let lang = language_for_path(path);
            return Ok(mgr.format(path, 4, lang.id()));
        }
        let client = self
            .client
            .as_ref()
            .ok_or_else(|| LspError::Other("no client".into()))?;
        client.format_async(path)
    }
}

#[cfg(test)]
impl LspPanel {
    #[allow(dead_code)]
    pub fn set_workspace_root(&mut self, root: &Path) {
        self.client = Some(
            LspClient::new(root)
                .with_server("rust-analyzer", vec![])
                .with_language_id("rust"),
        );
        if let Some(client) = &mut self.client {
            match client.start_with_init_channel() {
                Ok(init_rx) => match init_rx.recv() {
                    Ok(Ok(())) => {
                        self.message = t("lsp.panel.title");
                        self.diagnostics.clear();
                    }
                    Ok(Err(e)) => {
                        self.message = format!("{} ({e})", t("lsp.unavailable"));
                        self.diagnostics.clear();
                    }
                    Err(e) => {
                        self.message = format!("{} ({e})", t("lsp.unavailable"));
                        self.diagnostics.clear();
                    }
                },
                Err(e) => {
                    self.message = format!("{} ({e})", t("lsp.unavailable"));
                    self.diagnostics.clear();
                }
            }
        }
    }
}

fn expand_lsp_changes(
    changes: &[(usize, usize, usize, usize, usize, &EditText)],
) -> Vec<(usize, usize, usize, usize, usize, EditText)> {
    let mut out = Vec::new();
    for &(start_line, start_char, end_line, end_char, range_len, text) in changes {
        if text.byte_len() <= LSP_SYNC_TEXT_CAP_BYTES {
            out.push((
                start_line,
                start_char,
                end_line,
                end_char,
                range_len,
                text.clone(),
            ));
            continue;
        }
        let pieces = split_edit_text_chunks(text, LSP_SYNC_TEXT_CAP_BYTES);
        if pieces.is_empty() {
            continue;
        }
        let line = start_line;
        let mut character = start_char;
        let mut remaining_range = range_len;
        for piece in pieces {
            let chars = piece.char_count();
            out.push((line, character, line, character, remaining_range, piece));
            character = character.saturating_add(chars);
            remaining_range = 0;
        }
    }
    out
}

fn split_edit_text_chunks(text: &EditText, max_bytes: usize) -> Vec<EditText> {
    if text.byte_len() <= max_bytes {
        return vec![text.clone()];
    }
    let mut out = Vec::new();
    let mut batch = String::new();
    let push_batch = |batch: &mut String, out: &mut Vec<EditText>| {
        if !batch.is_empty() {
            out.push(EditText::from_text(batch));
            batch.clear();
        }
    };
    match text {
        EditText::Inline(s) => {
            for ch in s.chars() {
                let enc = ch.len_utf8();
                if batch.len() + enc > max_bytes {
                    push_batch(&mut batch, &mut out);
                }
                batch.push(ch);
            }
            push_batch(&mut batch, &mut out);
        }
        EditText::Chunk(r) => {
            for chunk in r.chunks() {
                for ch in chunk.chars() {
                    let enc = ch.len_utf8();
                    if batch.len() + enc > max_bytes {
                        push_batch(&mut batch, &mut out);
                    }
                    batch.push(ch);
                }
            }
            push_batch(&mut batch, &mut out);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn oversized_insert_splits_into_multiple_changes() {
        let big = EditText::from_text(&"x".repeat(LSP_SYNC_TEXT_CAP_BYTES + 4096));
        let expanded = expand_lsp_changes(&[(0, 0, 0, 0, 0, &big)]);
        assert!(expanded.len() >= 2);
        assert!(expanded
            .iter()
            .all(|(_, _, _, _, _, t)| t.byte_len() <= LSP_SYNC_TEXT_CAP_BYTES));
    }
}
