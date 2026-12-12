//! Multi-tier navigation engine (LSP + AST Symbol Index + Text Search) and navigation history.

use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use photonix_lsp::LspManager;
use photonix_search::WorkspaceSymbolIndex;
use photonix_syntax::SymbolKind;

/// Navigation candidate source tier.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NavCandidateSource {
    Lsp,          // [语义]
    SymbolIndex,  // [语法符号]
    TextSearch,   // [文本匹配]
}

impl NavCandidateSource {
    pub fn badge(&self) -> &'static str {
        match self {
            Self::Lsp => "[语义]",
            Self::SymbolIndex => "[语法符号]",
            Self::TextSearch => "[文本匹配]",
        }
    }
}

/// A target destination candidate for code navigation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NavCandidate {
    pub source: NavCandidateSource,
    pub path: PathBuf,
    pub line: usize,        // 0-based
    pub col: usize,         // 0-based Unicode scalar char col
    pub end_line: usize,    // 0-based
    pub end_col: usize,     // 0-based Unicode scalar char col
    pub symbol_kind: Option<SymbolKind>,
    pub preview_line: String,
    pub container: Option<String>,
}

/// Entry in the navigation jump history.
#[derive(Debug, Clone, PartialEq)]
pub struct NavHistoryEntry {
    pub path: PathBuf,
    pub line: usize,        // 0-based
    pub col: usize,         // 0-based Unicode scalar char col
    pub scroll_line: usize,
}

/// Navigation query kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NavQueryKind {
    Definition,
    Declaration,
    TypeDefinition,
    Implementation,
    References,
}

/// Navigation service managing multi-tier resolution and jump history.
pub struct NavigationService {
    pub lsp_manager: Arc<LspManager>,
    pub symbol_index: Arc<Mutex<Option<WorkspaceSymbolIndex>>>,
    pub back_stack: Vec<NavHistoryEntry>,
    pub forward_stack: Vec<NavHistoryEntry>,
    pub max_history: usize,
}

impl Default for NavigationService {
    fn default() -> Self {
        Self::new()
    }
}

impl NavigationService {
    pub fn new() -> Self {
        Self {
            lsp_manager: Arc::new(LspManager::new()),
            symbol_index: Arc::new(Mutex::new(None)),
            back_stack: Vec::new(),
            forward_stack: Vec::new(),
            max_history: 128,
        }
    }

    /// Set or update the workspace root for AST symbol indexing in a background thread.
    pub fn set_workspace_root(&mut self, root: &Path) {
        let root = root.to_path_buf();
        let sym_index_lock = self.symbol_index.clone();
        std::thread::Builder::new()
            .name("photonix-symbol-index".into())
            .spawn(move || {
                let mut index = WorkspaceSymbolIndex::new(&root);
                let _ = index.scan_workspace();
                if let Ok(mut lock) = sym_index_lock.lock() {
                    *lock = Some(index);
                }
            })
            .ok();
    }

    /// Update dirty buffer for an active editor tab.
    pub fn update_dirty_buffer(&self, path: &Path, content: &str) {
        let mut lock = self.symbol_index.lock().unwrap();
        if let Some(index) = lock.as_mut() {
            index.update_dirty_buffer(path, content);
        }
    }

    /// Record a file save in AST symbol index.
    pub fn update_saved_file(&self, path: &Path, content: &str) {
        let mut lock = self.symbol_index.lock().unwrap();
        if let Some(index) = lock.as_mut() {
            index.update_file(path, content);
        }
    }

    /// Record a location jump before leaving the current position.
    pub fn push_history(&mut self, entry: NavHistoryEntry) {
        if let Some(top) = self.back_stack.last() {
            if top.path == entry.path && top.line.abs_diff(entry.line) <= 1 {
                return;
            }
        }
        if self.back_stack.len() >= self.max_history {
            self.back_stack.remove(0);
        }
        self.back_stack.push(entry);
        self.forward_stack.clear();
    }

    /// Navigate back to previous location.
    pub fn navigate_back(&mut self, current: NavHistoryEntry) -> Option<NavHistoryEntry> {
        let prev = self.back_stack.pop()?;
        self.forward_stack.push(current);
        Some(prev)
    }

    /// Navigate forward to previously visited location.
    pub fn navigate_forward(&mut self, current: NavHistoryEntry) -> Option<NavHistoryEntry> {
        let next = self.forward_stack.pop()?;
        self.back_stack.push(current);
        Some(next)
    }

    /// Resolve candidates across all 3 tiers.
    pub fn resolve_candidates(
        &self,
        query_kind: NavQueryKind,
        file_path: &Path,
        line: usize,
        col: usize,
        symbol_word: &str,
        lang_id: &str,
        open_buffer_content: Option<&str>,
    ) -> Vec<NavCandidate> {
        let mut candidates = Vec::new();
        let mut seen = HashSet::new();

        // Tier 1: Query LSP (converting char col -> UTF-16 code units per §5.1.4)
        let source_line_raw = get_raw_line(file_path, line, open_buffer_content, file_path);
        let utf16_col = photonix_lsp::char_col_to_utf16_col(&source_line_raw, col);
        let lsp_rx = match query_kind {
            NavQueryKind::Definition => Some(self.lsp_manager.goto_definition(file_path, line, utf16_col, lang_id)),
            NavQueryKind::Declaration => Some(self.lsp_manager.goto_declaration(file_path, line, utf16_col, lang_id)),
            NavQueryKind::TypeDefinition => Some(self.lsp_manager.goto_type_definition(file_path, line, utf16_col, lang_id)),
            NavQueryKind::Implementation => Some(self.lsp_manager.goto_implementation(file_path, line, utf16_col, lang_id)),
            NavQueryKind::References => Some(self.lsp_manager.find_references(file_path, line, utf16_col, lang_id)),
        };

        if let Some(rx) = lsp_rx {
            if let Ok(Ok(locs)) = rx.recv_timeout(Duration::from_millis(1500)) {
                for loc in locs {
                    let target_raw = get_raw_line(&loc.path, loc.line, open_buffer_content, file_path);
                    let char_col = photonix_lsp::utf16_col_to_char_col(&target_raw, loc.character);
                    let end_raw = if loc.end_line == loc.line {
                        target_raw.clone()
                    } else {
                        get_raw_line(&loc.path, loc.end_line, open_buffer_content, file_path)
                    };
                    let end_char_col = photonix_lsp::utf16_col_to_char_col(&end_raw, loc.end_character);
                    let key = (loc.path.clone(), loc.line, char_col);
                    if seen.insert(key) {
                        let preview = target_raw.trim().to_string();
                        candidates.push(NavCandidate {
                            source: NavCandidateSource::Lsp,
                            path: loc.path,
                            line: loc.line,
                            col: char_col,
                            end_line: loc.end_line,
                            end_col: end_char_col,
                            symbol_kind: None,
                            preview_line: preview,
                            container: None,
                        });
                    }
                }
            }
        }

        // Tier 2: Query Tree-sitter Workspace Symbol Index
        if query_kind != NavQueryKind::References || candidates.is_empty() {
            let lock = self.symbol_index.lock().unwrap();
            if let Some(index) = lock.as_ref() {
                let syms = index.find_exact(symbol_word);
                for s in syms {
                    let key = (s.path.clone(), s.line, s.col);
                    if seen.insert(key) {
                        let preview = s.detail.clone().unwrap_or_else(|| {
                            get_line_preview(&s.path, s.line, open_buffer_content, file_path)
                        });
                        candidates.push(NavCandidate {
                            source: NavCandidateSource::SymbolIndex,
                            path: s.path,
                            line: s.line,
                            col: s.col,
                            end_line: s.end_line,
                            end_col: s.end_col,
                            symbol_kind: Some(s.kind),
                            preview_line: preview,
                            container: s.container_name,
                        });
                    }
                }
            } else if let Some(content) = open_buffer_content {
                // Buffer AST fallback: extract symbols directly from active document
                let lang_hint = match lang_id {
                    "rust" => photonix_core::LanguageHint::Rust,
                    "javascript" => photonix_core::LanguageHint::JavaScript,
                    "typescript" => photonix_core::LanguageHint::TypeScript,
                    "python" => photonix_core::LanguageHint::Python,
                    "go" => photonix_core::LanguageHint::Go,
                    "c" => photonix_core::LanguageHint::C,
                    "cpp" => photonix_core::LanguageHint::Cpp,
                    "java" => photonix_core::LanguageHint::Java,
                    "csharp" => photonix_core::LanguageHint::CSharp,
                    "ruby" => photonix_core::LanguageHint::Ruby,
                    "php" => photonix_core::LanguageHint::Php,
                    "shell" => photonix_core::LanguageHint::Shell,
                    "sql" => photonix_core::LanguageHint::Sql,
                    _ => photonix_core::LanguageHint::Plain,
                };
                let syms = photonix_syntax::extract_symbols(file_path, content, lang_hint);
                for s in syms {
                    if s.name == symbol_word {
                        let key = (s.path.clone(), s.line, s.col);
                        if seen.insert(key) {
                            let preview = s.detail.clone().unwrap_or_else(|| {
                                get_line_preview(&s.path, s.line, open_buffer_content, file_path)
                            });
                            candidates.push(NavCandidate {
                                source: NavCandidateSource::SymbolIndex,
                                path: s.path,
                                line: s.line,
                                col: s.col,
                                end_line: s.end_line,
                                end_col: s.end_col,
                                symbol_kind: Some(s.kind),
                                preview_line: preview,
                                container: s.container_name,
                            });
                        }
                    }
                }
            }
        }

        // Tier 3: Text Search Fallback
        if candidates.is_empty() && !symbol_word.is_empty() {
            let matches = self.search_text_symbols(symbol_word, file_path, open_buffer_content);
            for (path, match_line, match_col, preview) in matches {
                let key = (path.clone(), match_line, match_col);
                if seen.insert(key) {
                    candidates.push(NavCandidate {
                        source: NavCandidateSource::TextSearch,
                        path,
                        line: match_line,
                        col: match_col,
                        end_line: match_line,
                        end_col: match_col + symbol_word.chars().count(),
                        symbol_kind: None,
                        preview_line: preview,
                        container: None,
                    });
                }
            }
        }

        candidates
    }

    fn search_text_symbols(
        &self,
        word: &str,
        current_file: &Path,
        current_content: Option<&str>,
    ) -> Vec<(PathBuf, usize, usize, String)> {
        let mut results = Vec::new();

        // Search current buffer
        if let Some(text) = current_content {
            for (line_idx, line) in text.lines().enumerate() {
                if let Some(col) = find_whole_word_in_line(line, word) {
                    results.push((current_file.to_path_buf(), line_idx, col, line.trim().to_string()));
                    if results.len() >= 20 {
                        return results;
                    }
                }
            }
        }

        // Search workspace files
        let lock = self.symbol_index.lock().unwrap();
        let fallback_root = current_file.parent().map(Path::to_path_buf);
        let root = lock
            .as_ref()
            .map(|index| index.workspace_root().to_path_buf())
            .or(fallback_root);
        if let Some(root) = root {
            let ignore = photonix_workspace::IgnoreMatcher::load(&root);
            let files = photonix_workspace::walk_workspace(&root, &ignore);

            for f in files {
                if f == current_file {
                    continue;
                }
                if let Ok(content) = fs::read_to_string(&f) {
                    for (line_idx, line) in content.lines().enumerate() {
                        if let Some(col) = find_whole_word_in_line(line, word) {
                            results.push((f.clone(), line_idx, col, line.trim().to_string()));
                            if results.len() >= 20 {
                                return results;
                            }
                        }
                    }
                }
            }
        }

        results
    }
}

fn find_whole_word_in_line(line: &str, word: &str) -> Option<usize> {
    use unicode_segmentation::UnicodeSegmentation;
    for (byte_offset, token) in line.split_word_bound_indices() {
        if token == word {
            let char_col = line[..byte_offset].chars().count();
            return Some(char_col);
        }
    }
    None
}

fn get_raw_line(
    path: &Path,
    line: usize,
    open_content: Option<&str>,
    current_path: &Path,
) -> String {
    if path == current_path {
        if let Some(text) = open_content {
            if let Some(l) = text.lines().nth(line) {
                return l.to_string();
            }
        }
    }
    if let Ok(content) = fs::read_to_string(path) {
        if let Some(l) = content.lines().nth(line) {
            return l.to_string();
        }
    }
    String::new()
}

fn get_line_preview(
    path: &Path,
    line: usize,
    open_content: Option<&str>,
    current_path: &Path,
) -> String {
    get_raw_line(path, line, open_content, current_path)
        .trim()
        .to_string()
}

impl NavigationService {
    /// Resolve brief definition signature for Ctrl+Hover preview (§5.3.2).
    pub fn resolve_hover_signature(
        &self,
        file_path: &Path,
        line: usize,
        col: usize,
        symbol_word: &str,
        lang_id: &str,
        open_buffer_content: Option<&str>,
    ) -> Option<String> {
        if symbol_word.is_empty() {
            return None;
        }
        // 1. Check AST WorkspaceSymbolIndex or buffer AST symbols for instant signature
        {
            let lock = self.symbol_index.lock().unwrap();
            if let Some(index) = lock.as_ref() {
                let syms = index.find_exact(symbol_word);
                if let Some(s) = syms.first() {
                    let sig = s.detail.clone().unwrap_or_else(|| {
                        get_line_preview(&s.path, s.line, open_buffer_content, file_path)
                    });
                    if !sig.is_empty() {
                        let file_name = s
                            .path
                            .file_name()
                            .map(|n| n.to_string_lossy().to_string())
                            .unwrap_or_default();
                        return Some(format!(
                            "[{}] {} ({}:{})\n{}",
                            s.kind.badge(),
                            s.name,
                            file_name,
                            s.line + 1,
                            sig
                        ));
                    }
                }
            } else if let Some(content) = open_buffer_content {
                let lang_hint = photonix_syntax::language_for_path(file_path);
                let syms = photonix_syntax::extract_symbols(file_path, content, lang_hint);
                if let Some(s) = syms.into_iter().find(|s| s.name == symbol_word) {
                    let sig = s.detail.unwrap_or_else(|| {
                        get_line_preview(&s.path, s.line, open_buffer_content, file_path)
                    });
                    if !sig.is_empty() {
                        return Some(format!(
                            "[{}] {} (L{})\n{}",
                            s.kind.badge(),
                            s.name,
                            s.line + 1,
                            sig
                        ));
                    }
                }
            }
        }

        // 2. Fallback to LSP hover with 250ms budget
        let source_line_raw = get_raw_line(file_path, line, open_buffer_content, file_path);
        let utf16_col = photonix_lsp::char_col_to_utf16_col(&source_line_raw, col);
        let rx = self.lsp_manager.hover(file_path, line, utf16_col, lang_id);
        if let Ok(Ok(Some(hover_text))) = rx.recv_timeout(Duration::from_millis(250)) {
            if !hover_text.trim().is_empty() {
                return Some(hover_text);
            }
        }
        None
    }
}

/// Convert decoded LSP semantic tokens into styled spans overlaid on the document buffer.
pub fn convert_semantic_tokens(
    tokens: &[photonix_lsp::DecodedSemanticToken],
    buffer: &photonix_core::Buffer,
    legend: Option<&photonix_lsp::SemanticTokensLegend>,
) -> Vec<crate::editor::SemanticHighlightSpan> {
    let mut spans = Vec::with_capacity(tokens.len());
    let line_count = buffer.line_count();

    let (deprecated_mask, readonly_mask) = match legend {
        Some(leg) => {
            let dep = leg
                .token_modifiers
                .iter()
                .position(|m| m == "deprecated")
                .map(|pos| 1u32 << pos);
            let ro = leg
                .token_modifiers
                .iter()
                .position(|m| m == "readonly")
                .map(|pos| 1u32 << pos);
            (dep, ro)
        }
        None => (
            Some(photonix_lsp::MODIFIER_DEPRECATED),
            Some(photonix_lsp::MODIFIER_READONLY),
        ),
    };

    for token in tokens {
        if token.line >= line_count {
            continue;
        }
        let line_text = buffer.line_cow(token.line);
        let start_char_col = photonix_lsp::utf16_col_to_char_col(&line_text, token.start_col);
        let end_char_col = photonix_lsp::utf16_col_to_char_col(&line_text, token.start_col + token.length);

        let line_start_char = buffer.line_start_char(token.line);
        let start_char_offset = line_start_char + start_char_col;
        let end_char_offset = line_start_char + end_char_col;

        let start_byte = buffer.char_to_byte(start_char_offset);
        let end_byte = buffer.char_to_byte(end_char_offset);

        if start_byte >= end_byte {
            continue;
        }

        let is_deprecated = deprecated_mask.map_or(false, |mask| (token.modifiers & mask) != 0);
        let is_readonly = readonly_mask.map_or(false, |mask| (token.modifiers & mask) != 0);

        let type_name = legend.and_then(|leg| {
            leg.token_types
                .get(token.token_type_index as usize)
                .map(|s| s.as_str())
        });

        let capture = match type_name {
            Some("type" | "class" | "enum" | "interface" | "struct" | "typeParameter" | "union") => {
                photonix_syntax::SyntaxCapture::Type
            }
            Some("parameter") => photonix_syntax::SyntaxCapture::Parameter,
            Some("variable") => {
                if is_readonly {
                    photonix_syntax::SyntaxCapture::Constant
                } else {
                    photonix_syntax::SyntaxCapture::Text
                }
            }
            Some("property" | "field" | "event") => photonix_syntax::SyntaxCapture::Property,
            Some("enumMember") => photonix_syntax::SyntaxCapture::Constant,
            Some("function" | "method") => photonix_syntax::SyntaxCapture::Function,
            Some("macro") => photonix_syntax::SyntaxCapture::Macro,
            Some("keyword") => photonix_syntax::SyntaxCapture::Keyword,
            Some("modifier") => photonix_syntax::SyntaxCapture::KeywordControl,
            Some("comment") => photonix_syntax::SyntaxCapture::Comment,
            Some("string") => photonix_syntax::SyntaxCapture::String,
            Some("number") => photonix_syntax::SyntaxCapture::Number,
            Some("regexp") => photonix_syntax::SyntaxCapture::StringEscape,
            Some("operator") => photonix_syntax::SyntaxCapture::Operator,
            Some("namespace" | "module") => photonix_syntax::SyntaxCapture::Type,
            Some("decorator" | "attribute") => photonix_syntax::SyntaxCapture::Macro,
            Some(_) => photonix_syntax::SyntaxCapture::Text,
            None => match token.token_type_index {
                0..=5 => photonix_syntax::SyntaxCapture::Type,
                6 => photonix_syntax::SyntaxCapture::Parameter,
                7 => {
                    if is_readonly {
                        photonix_syntax::SyntaxCapture::Constant
                    } else {
                        photonix_syntax::SyntaxCapture::Text
                    }
                }
                8 | 10 => photonix_syntax::SyntaxCapture::Property,
                9 => photonix_syntax::SyntaxCapture::Constant,
                11 | 12 => photonix_syntax::SyntaxCapture::Function,
                13 | 21 => photonix_syntax::SyntaxCapture::Macro,
                14 => photonix_syntax::SyntaxCapture::Keyword,
                15 => photonix_syntax::SyntaxCapture::KeywordControl,
                16 => photonix_syntax::SyntaxCapture::Comment,
                17 => photonix_syntax::SyntaxCapture::String,
                18 => photonix_syntax::SyntaxCapture::Number,
                19 => photonix_syntax::SyntaxCapture::StringEscape,
                20 => photonix_syntax::SyntaxCapture::Operator,
                _ => photonix_syntax::SyntaxCapture::Text,
            },
        };

        spans.push(crate::editor::SemanticHighlightSpan {
            start: start_byte,
            end: end_byte,
            capture,
            is_deprecated,
            is_readonly,
        });
    }

    spans.sort_by_key(|s| s.start);
    spans
}

#[cfg(test)]
mod tests {
    use super::*;
    use photonix_core::Buffer;
    use photonix_lsp::{DecodedSemanticToken, MODIFIER_DEPRECATED, MODIFIER_READONLY};
    use photonix_syntax::SyntaxCapture;

    #[test]
    fn test_candidate_source_badges() {
        assert_eq!(NavCandidateSource::Lsp.badge(), "[语义]");
        assert_eq!(NavCandidateSource::SymbolIndex.badge(), "[语法符号]");
        assert_eq!(NavCandidateSource::TextSearch.badge(), "[文本匹配]");
    }

    #[test]
    fn test_navigation_history_stack() {
        let mut service = NavigationService::new();
        let e1 = NavHistoryEntry {
            path: PathBuf::from("a.rs"),
            line: 10,
            col: 2,
            scroll_line: 5,
        };
        let e2 = NavHistoryEntry {
            path: PathBuf::from("b.rs"),
            line: 20,
            col: 4,
            scroll_line: 10,
        };

        service.push_history(e1.clone());
        service.push_history(e2.clone());

        assert_eq!(service.back_stack.len(), 2);
        let curr = NavHistoryEntry {
            path: PathBuf::from("c.rs"),
            line: 30,
            col: 0,
            scroll_line: 15,
        };
        let back = service.navigate_back(curr.clone()).unwrap();
        assert_eq!(back, e2);
        assert_eq!(service.forward_stack.len(), 1);

        let fwd = service.navigate_forward(back).unwrap();
        assert_eq!(fwd, curr);
    }

    #[test]
    fn test_convert_semantic_tokens_to_spans() {
        let text = "fn compute(val: i32) -> i32 {\n    val + 1\n}";
        let buf = Buffer::from_text(text);

        let tokens = vec![
            DecodedSemanticToken {
                line: 0,
                start_col: 3,
                length: 7, // "compute"
                token_type_index: 11, // function
                modifiers: 0,
            },
            DecodedSemanticToken {
                line: 0,
                start_col: 11,
                length: 3, // "val"
                token_type_index: 6, // parameter
                modifiers: MODIFIER_READONLY,
            },
            DecodedSemanticToken {
                line: 1,
                start_col: 4,
                length: 3, // "val"
                token_type_index: 7, // variable
                modifiers: MODIFIER_DEPRECATED,
            },
        ];

        let spans = convert_semantic_tokens(&tokens, &buf, None);
        assert_eq!(spans.len(), 3);

        assert_eq!(spans[0].capture, SyntaxCapture::Function);
        assert_eq!(spans[0].start, 3);
        assert_eq!(spans[0].end, 10);
        assert!(!spans[0].is_deprecated);

        assert_eq!(spans[1].capture, SyntaxCapture::Parameter);
        assert!(spans[1].is_readonly);

        assert_eq!(spans[2].capture, SyntaxCapture::Text);
        assert!(spans[2].is_deprecated);
    }

    #[test]
    fn test_convert_semantic_tokens_with_rust_analyzer_legend() {
        let text = "flush_frontend_logs();";
        let buf = Buffer::from_text(text);

        // In rust-analyzer 1.97.1:
        // tokenModifiers: ["async", "documentation", "declaration", "static", "defaultLibrary", "deprecated"]
        // index 4 = defaultLibrary (1 << 4), index 5 = deprecated (1 << 5)
        // tokenTypes: [..., "function", ...] at index 4
        let legend = photonix_lsp::SemanticTokensLegend {
            token_types: vec![
                "comment".into(),
                "keyword".into(),
                "string".into(),
                "number".into(),
                "function".into(),
            ],
            token_modifiers: vec![
                "async".into(),          // 0
                "documentation".into(),  // 1
                "declaration".into(),    // 2
                "static".into(),         // 3
                "defaultLibrary".into(), // 4
                "deprecated".into(),     // 5
            ],
        };

        // Token has type 4 ("function") and modifier bit 4 (1 << 4 = defaultLibrary)
        let tokens = vec![DecodedSemanticToken {
            line: 0,
            start_col: 0,
            length: 19,
            token_type_index: 4,
            modifiers: 1 << 4, // defaultLibrary, NOT deprecated!
        }];

        let spans = convert_semantic_tokens(&tokens, &buf, Some(&legend));
        assert_eq!(spans.len(), 1);
        assert_eq!(spans[0].capture, SyntaxCapture::Function);
        // Crucial regression check: defaultLibrary must NOT cause strikethrough (is_deprecated)
        assert!(!spans[0].is_deprecated);

        // When bit 5 is set, is_deprecated must be true
        let dep_tokens = vec![DecodedSemanticToken {
            line: 0,
            start_col: 0,
            length: 19,
            token_type_index: 4,
            modifiers: 1 << 5, // deprecated
        }];
        let dep_spans = convert_semantic_tokens(&dep_tokens, &buf, Some(&legend));
        assert_eq!(dep_spans.len(), 1);
        assert!(dep_spans[0].is_deprecated);
    }

    #[test]
    fn test_convert_semantic_tokens_with_typescript_server_legend_no_deprecated() {
        let text = "sessionStorage.getItem('key');";
        let buf = Buffer::from_text(text);

        // typescript-language-server legend:
        // tokenModifiers: ["declaration", "static", "async", "readonly", "defaultLibrary", "local"]
        // Notice "deprecated" is NOT present in the legend!
        // index 4 = defaultLibrary (1 << 4).
        let legend = photonix_lsp::SemanticTokensLegend {
            token_types: vec![
                "class".into(),
                "enum".into(),
                "interface".into(),
                "namespace".into(),
                "typeParameter".into(),
                "type".into(),
                "parameter".into(),
                "variable".into(),
                "enumMember".into(),
                "property".into(),
                "function".into(),
                "member".into(),
            ],
            token_modifiers: vec![
                "declaration".into(),    // 0
                "static".into(),         // 1
                "async".into(),          // 2
                "readonly".into(),       // 3
                "defaultLibrary".into(), // 4
                "local".into(),          // 5
            ],
        };

        // Token 0: sessionStorage (variable = 7, defaultLibrary = 1 << 4)
        // Token 1: getItem (property = 9, defaultLibrary = 1 << 4)
        let tokens = vec![
            DecodedSemanticToken {
                line: 0,
                start_col: 0,
                length: 14,
                token_type_index: 7, // variable
                modifiers: 1 << 4,  // defaultLibrary
            },
            DecodedSemanticToken {
                line: 0,
                start_col: 15,
                length: 7,
                token_type_index: 9, // property
                modifiers: 1 << 4,  // defaultLibrary
            },
        ];

        let spans = convert_semantic_tokens(&tokens, &buf, Some(&legend));
        assert_eq!(spans.len(), 2);
        // Neither standard library symbol should ever be flagged as deprecated
        assert!(!spans[0].is_deprecated, "sessionStorage must NOT have strikethrough");
        assert!(!spans[1].is_deprecated, "getItem must NOT have strikethrough");
    }
}
