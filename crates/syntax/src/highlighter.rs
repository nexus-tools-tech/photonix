use std::collections::HashMap;

use photonix_core::LanguageHint;
use photonix_theme::Color;
use streaming_iterator::StreamingIterator;
use tree_sitter::{Language, Parser, Query, QueryCursor};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum SyntaxCapture {
    Keyword = 0,
    KeywordControl = 1,
    Operator = 2,
    Punctuation = 3,
    String = 4,
    StringEscape = 5,
    Comment = 6,
    Number = 7,
    Constant = 8,
    Type = 9,
    TypeBuiltin = 10,
    Function = 11,
    Macro = 12,
    Property = 13,
    Parameter = 14,
    VariableBuiltin = 15,
    Heading = 16,
    Text = 17,
}

impl SyntaxCapture {
    pub const COUNT: usize = 18;
    pub const ALL: [Self; Self::COUNT] = [
        Self::Keyword,
        Self::KeywordControl,
        Self::Operator,
        Self::Punctuation,
        Self::String,
        Self::StringEscape,
        Self::Comment,
        Self::Number,
        Self::Constant,
        Self::Type,
        Self::TypeBuiltin,
        Self::Function,
        Self::Macro,
        Self::Property,
        Self::Parameter,
        Self::VariableBuiltin,
        Self::Heading,
        Self::Text,
    ];

    pub fn palette_index(self) -> usize {
        self as u8 as usize
    }

    /// Map a tree-sitter capture name onto our palette.
    pub fn from_query_name(name: &str) -> Self {
        match name {
            "keyword.control"
            | "keyword.conditional"
            | "keyword.repeat"
            | "keyword.return"
            | "keyword.exception"
            | "keyword.import"
            | "keyword.coroutine"
            | "conditional"
            | "repeat"
            | "include"
            | "exception" => Self::KeywordControl,

            "keyword.operator" | "operator" => Self::Operator,

            "punctuation"
            | "punctuation.bracket"
            | "punctuation.delimiter"
            | "punctuation.special"
            | "bracket"
            | "delimiter" => Self::Punctuation,

            "string.escape" | "string.regex" | "escape" => Self::StringEscape,

            "string" | "character" | "string.special" | "character.special" => Self::String,

            "comment" | "comment.documentation" | "comment.line" | "comment.block" => Self::Comment,

            "number" | "float" | "boolean" | "integer" => Self::Number,

            "constant.builtin" | "constant.macro" | "constant" => Self::Constant,

            "type.builtin" | "type.primitive" | "primitive" => Self::TypeBuiltin,

            "type" | "type.definition" | "structure" | "storageclass" | "class" | "interface"
            | "trait" | "enum" | "module" | "namespace" => Self::Type,

            "function.macro" | "macro" | "attribute" | "annotation" | "tag" => Self::Macro,

            "function" | "function.call" | "function.method" | "method" | "method.call"
            | "constructor" | "function.builtin" => Self::Function,

            "property" | "field" | "variable.member" | "member" | "label" => Self::Property,

            "variable.parameter" | "parameter" => Self::Parameter,

            "variable.builtin" | "variable.special" => Self::VariableBuiltin,

            "heading" | "title" => Self::Heading,

            _ => {
                let base = name.split('.').next().unwrap_or(name);
                match base {
                    "heading" | "title" => Self::Heading,
                    "markup" if name.contains("heading") => Self::Heading,
                    "string" | "character" => Self::String,
                    "comment" => Self::Comment,
                    "number" | "float" | "boolean" | "integer" => Self::Number,
                    "function" | "method" | "constructor" => Self::Function,
                    "type" => Self::Type,
                    "constant" => Self::Constant,
                    "property" | "field" => Self::Property,
                    "operator" => Self::Operator,
                    "punctuation" => Self::Punctuation,
                    "keyword" | "storageclass" | "tag" => Self::Keyword,
                    _ => Self::Text,
                }
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HighlightSpan {
    pub start: usize,
    pub end: usize,
    pub capture: SyntaxCapture,
}

#[derive(Debug, Clone)]
pub struct RawSpan {
    pub start: usize,
    pub end: usize,
    pub capture: SyntaxCapture,
    pub pattern_index: usize,
}

/// Flattens raw, potentially overlapping/nested Tree-sitter query captures into
/// strictly non-overlapping, contiguous intervals ordered by start offset.
///
/// Priority rule:
/// 1. Narrower AST spans (inner nodes like `@string.escape`, `@type` in paths) beat wider outer spans.
/// 2. For equal-length spans, higher pattern_index (later pattern in query) beats earlier pattern.
/// 3. Adjacent spans with the exact same capture are coalesced.
pub fn flatten_highlight_spans(mut raw: Vec<RawSpan>) -> Vec<HighlightSpan> {
    raw.retain(|s| s.start < s.end && s.capture != SyntaxCapture::Text);
    if raw.is_empty() {
        return Vec::new();
    }
    if raw.len() == 1 {
        let s = raw.remove(0);
        return vec![HighlightSpan {
            start: s.start,
            end: s.end,
            capture: s.capture,
        }];
    }

    let mut boundaries = Vec::with_capacity(raw.len() * 2);
    for s in &raw {
        boundaries.push(s.start);
        boundaries.push(s.end);
    }
    boundaries.sort_unstable();
    boundaries.dedup();

    raw.sort_by(|a, b| {
        a.start
            .cmp(&b.start)
            .then_with(|| (a.end - a.start).cmp(&(b.end - b.start)))
            .then_with(|| b.pattern_index.cmp(&a.pattern_index))
    });

    let mut result: Vec<HighlightSpan> = Vec::new();
    let mut active: Vec<RawSpan> = Vec::new();
    let mut raw_idx = 0;

    for window in boundaries.windows(2) {
        let b_start = window[0];
        let b_end = window[1];
        if b_start >= b_end {
            continue;
        }

        while raw_idx < raw.len() && raw[raw_idx].start <= b_start {
            if raw[raw_idx].end > b_start {
                active.push(raw[raw_idx].clone());
            }
            raw_idx += 1;
        }

        active.retain(|s| s.end > b_start);
        if active.is_empty() {
            continue;
        }

        let mut best: Option<&RawSpan> = None;
        for s in &active {
            if s.end >= b_end {
                match best {
                    None => best = Some(s),
                    Some(cur) => {
                        let cur_len = cur.end - cur.start;
                        let s_len = s.end - s.start;
                        if s_len < cur_len || (s_len == cur_len && s.pattern_index > cur.pattern_index) {
                            best = Some(s);
                        }
                    }
                }
            }
        }

        if let Some(winner) = best {
            if let Some(last) = result.last_mut() {
                if last.end == b_start && last.capture == winner.capture {
                    last.end = b_end;
                    continue;
                }
            }
            result.push(HighlightSpan {
                start: b_start,
                end: b_end,
                capture: winner.capture,
            });
        }
    }

    result
}

const MD_QUERY: &str = r#"
    (atx_heading) @heading
    (setext_heading) @heading
    (fenced_code_block) @string
    (indented_code_block) @string
    (fenced_code_block_delimiter) @punctuation
    (info_string) @label
    (code_fence_content) @string
    (block_quote) @comment
    (list_marker_plus) @punctuation
    (list_marker_minus) @punctuation
    (list_marker_star) @punctuation
    (list_marker_dot) @punctuation
    (list_marker_parenthesis) @punctuation
    (thematic_break) @punctuation
    (link_reference_definition) @link
    (html_block) @tag
"#;

/// Incremental edit descriptor for `SyntaxDocumentCache::apply_edit`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SyntaxEdit {
    pub start_byte: usize,
    pub old_end_byte: usize,
    pub new_end_byte: usize,
    pub start_line: usize,
    pub start_col_byte: usize,
    pub old_end_line: usize,
    pub old_end_col_byte: usize,
    pub new_end_line: usize,
    pub new_end_col_byte: usize,
}

/// Incremental Tree-sitter AST cache per document (§4.2).
pub struct SyntaxDocumentCache {
    pub language: LanguageHint,
    pub version: u64,
    tree: Option<tree_sitter::Tree>,
    parser: Parser,
    query: Option< std::sync::Arc<Query> >,
}

impl SyntaxDocumentCache {
    /// Create a new cache for a given `LanguageHint`.
    pub fn new(language: LanguageHint) -> Self {
        let mut parser = Parser::new();
        let query = if let Some(assets) = builtin_lang_assets(language) {
            let _ = parser.set_language(&assets.language);
            Query::new(&assets.language, assets.query_src)
                .ok()
                .map(std::sync::Arc::new)
        } else {
            None
        };
        Self {
            language,
            version: 0,
            tree: None,
            parser,
            query,
        }
    }

    /// Perform a full parse of `text` (on initial open or language switch).
    pub fn parse_full(&mut self, text: &str, version: u64) {
        self.version = version;
        if self.query.is_some() {
            crate::perf::count_full_parse();
            self.tree = self.parser.parse(text, None);
        } else {
            self.tree = None;
        }
    }

    /// Apply an incremental edit (`InputEdit`) to the cached AST prior to `reparse`.
    pub fn apply_edit(&mut self, edit: &SyntaxEdit) {
        if let Some(tree) = self.tree.as_mut() {
            tree.edit(&tree_sitter::InputEdit {
                start_byte: edit.start_byte,
                old_end_byte: edit.old_end_byte,
                new_end_byte: edit.new_end_byte,
                start_position: tree_sitter::Point::new(edit.start_line, edit.start_col_byte),
                old_end_position: tree_sitter::Point::new(edit.old_end_line, edit.old_end_col_byte),
                new_end_position: tree_sitter::Point::new(edit.new_end_line, edit.new_end_col_byte),
            });
        }
    }

    /// Incrementally reparse `new_text` reusing the edited `tree`.
    pub fn reparse(&mut self, new_text: &str, new_version: u64) {
        self.version = new_version;
        if self.query.is_none() {
            return;
        }
        if let Some(old_tree) = self.tree.as_ref() {
            crate::perf::count_incremental_parse();
            let parsed = self.parser.parse(new_text, Some(old_tree));
            if parsed.is_some() {
                self.tree = parsed;
                return;
            }
        }
        crate::perf::count_full_parse();
        self.tree = self.parser.parse(new_text, None);
    }

    /// Extract flattened highlight spans over `byte_range` (or whole file).
    pub fn highlight_range(
        &self,
        text: &str,
        byte_range: std::ops::Range<usize>,
        custom_keywords: Option<&[String]>,
    ) -> Vec<HighlightSpan> {
        if let (Some(query), Some(tree)) = (self.query.as_ref(), self.tree.as_ref()) {
            run_query_spans_in_range(query, text, tree, Some(byte_range))
        } else {
            stateless_highlight(text, self.language, custom_keywords)
        }
    }
}

pub struct Highlighter {
    md: LangPair,
    langs: HashMap<LanguageHint, LangPair>,
}

/// Parser + query source for a built-in tree-sitter language (session mode,
/// plan Kate §3.2). Returns None for stateless regex-based languages.
pub(crate) struct LangAssets {
    pub language: Language,
    pub query_src: &'static str,
}

use std::sync::LazyLock;

pub static RUST_COMBINED_QUERY: LazyLock<&'static str> = LazyLock::new(|| {
    Box::leak(format!(
        "{}\n{}",
        tree_sitter_rust::HIGHLIGHTS_QUERY,
        r#"
(macro_invocation macro: (scoped_identifier path: (identifier) @module name: (identifier) @function.macro))
(macro_invocation (token_tree (identifier) @function))
"#
    ).into_boxed_str()) as &'static str
});

pub static JS_COMBINED_QUERY: LazyLock<&'static str> = LazyLock::new(|| {
    Box::leak(format!(
        "{}\n{}",
        tree_sitter_javascript::HIGHLIGHT_QUERY,
        tree_sitter_javascript::JSX_HIGHLIGHT_QUERY
    ).into_boxed_str()) as &'static str
});

pub static TSX_COMBINED_QUERY: LazyLock<&'static str> = LazyLock::new(|| {
    Box::leak(format!(
        "{}\n{}\n{}",
        tree_sitter_javascript::HIGHLIGHT_QUERY,
        tree_sitter_javascript::JSX_HIGHLIGHT_QUERY,
        tree_sitter_typescript::HIGHLIGHTS_QUERY
    ).into_boxed_str()) as &'static str
});

pub static CPP_COMBINED_QUERY: LazyLock<&'static str> = LazyLock::new(|| {
    Box::leak(format!(
        "{}\n{}",
        tree_sitter_c::HIGHLIGHT_QUERY,
        tree_sitter_cpp::HIGHLIGHT_QUERY
    ).into_boxed_str()) as &'static str
});

pub(crate) fn builtin_lang_assets(language: LanguageHint) -> Option<LangAssets> {
    let (language, src): (Language, &'static str) = match language {
        LanguageHint::Markdown => (tree_sitter_md::LANGUAGE.into(), MD_QUERY),
        LanguageHint::Rust => (tree_sitter_rust::LANGUAGE.into(), *RUST_COMBINED_QUERY),
        LanguageHint::JavaScript => (
            tree_sitter_javascript::LANGUAGE.into(),
            *JS_COMBINED_QUERY,
        ),
        LanguageHint::TypeScript => (
            tree_sitter_typescript::LANGUAGE_TSX.into(),
            *TSX_COMBINED_QUERY,
        ),
        LanguageHint::Python => (tree_sitter_python::LANGUAGE.into(), tree_sitter_python::HIGHLIGHTS_QUERY),
        LanguageHint::Go => (tree_sitter_go::LANGUAGE.into(), tree_sitter_go::HIGHLIGHTS_QUERY),
        LanguageHint::Json => (tree_sitter_json::LANGUAGE.into(), tree_sitter_json::HIGHLIGHTS_QUERY),
        LanguageHint::Yaml => (tree_sitter_yaml::LANGUAGE.into(), tree_sitter_yaml::HIGHLIGHTS_QUERY),
        LanguageHint::Toml => (tree_sitter_toml_ng::LANGUAGE.into(), tree_sitter_toml_ng::HIGHLIGHTS_QUERY),
        LanguageHint::Html => (tree_sitter_html::LANGUAGE.into(), tree_sitter_html::HIGHLIGHTS_QUERY),
        LanguageHint::Css => (tree_sitter_css::LANGUAGE.into(), tree_sitter_css::HIGHLIGHTS_QUERY),
        LanguageHint::Shell => (tree_sitter_bash::LANGUAGE.into(), tree_sitter_bash::HIGHLIGHT_QUERY),
        LanguageHint::C => (tree_sitter_c::LANGUAGE.into(), tree_sitter_c::HIGHLIGHT_QUERY),
        LanguageHint::Cpp => (tree_sitter_cpp::LANGUAGE.into(), *CPP_COMBINED_QUERY),
        LanguageHint::Java => (tree_sitter_java::LANGUAGE.into(), tree_sitter_java::HIGHLIGHTS_QUERY),
        LanguageHint::CSharp => (tree_sitter_c_sharp::LANGUAGE.into(), tree_sitter_c_sharp::HIGHLIGHTS_QUERY),
        LanguageHint::Ruby => (tree_sitter_ruby::LANGUAGE.into(), tree_sitter_ruby::HIGHLIGHTS_QUERY),
        LanguageHint::Php => (tree_sitter_php::LANGUAGE_PHP.into(), tree_sitter_php::HIGHLIGHTS_QUERY),
        LanguageHint::Sql => (tree_sitter_sequel::LANGUAGE.into(), tree_sitter_sequel::HIGHLIGHTS_QUERY),
        _ => return None,
    };
    Some(LangAssets {
        language,
        query_src: src,
    })
}

/// Stateful-free fallback for languages without a persistent parse tree
/// (Plain / Custom / user grammar packs).
pub(crate) fn stateless_highlight(
    text: &str,
    language: LanguageHint,
    custom_keywords: Option<&[String]>,
) -> Vec<HighlightSpan> {
    match language {
        LanguageHint::Plain => highlight_plain(text),
        LanguageHint::Custom => highlight_custom(text, custom_keywords.unwrap_or(&[])),
        lang => {
            if let Some(spans) = highlight_user_grammar_pack(text, lang) {
                spans
            } else {
                highlight_regex(text, lang)
            }
        }
    }
}

struct LangPair {
    parser: Parser,
    query: Query,
    last_text: std::sync::Arc<str>,
    last_tree: Option<tree_sitter::Tree>,
}

impl LangPair {
    fn new(language: Language, query_src: &str) -> Result<Self, SyntaxError> {
        let mut parser = Parser::new();
        parser
            .set_language(&language)
            .map_err(|e| SyntaxError::Setup(e.to_string()))?;
        let query =
            Query::new(&language, query_src).map_err(|e| SyntaxError::Setup(e.to_string()))?;
        Ok(Self {
            parser,
            query,
            last_text: std::sync::Arc::from(""),
            last_tree: None,
        })
    }

    fn highlight(&mut self, text: &str) -> Vec<HighlightSpan> {
        let tree = if let Some(old_tree) = self.last_tree.take() {
            if let Some(edit) = diff_input_edit(self.last_text.as_ref(), text) {
                let mut tree = old_tree;
                tree.edit(&edit);
                crate::perf::count_incremental_parse();
                self.parser.parse(text, Some(&tree))
            } else {
                crate::perf::count_full_parse();
                self.parser.parse(text, None)
            }
        } else {
            crate::perf::count_full_parse();
            self.parser.parse(text, None)
        };
        let Some(tree) = tree else {
            return Vec::new();
        };
        let spans = run_query_spans(&self.query, text, &tree);
        if self.last_text.as_ref() != text {
            self.last_text = std::sync::Arc::from(text);
        }
        self.last_tree = Some(tree);
        spans
    }
}

impl Highlighter {
    pub fn new() -> Result<Self, SyntaxError> {
        Ok(Self {
            md: LangPair::new(tree_sitter_md::LANGUAGE.into(), MD_QUERY)?,
            langs: HashMap::new(),
        })
    }

    fn lang_pair(
        &mut self,
        language: Language,
        query_src: &str,
        hint: LanguageHint,
    ) -> Option<&mut LangPair> {
        if let std::collections::hash_map::Entry::Vacant(e) = self.langs.entry(hint) {
            if let Ok(pair) = LangPair::new(language, query_src) {
                e.insert(pair);
            }
        }
        self.langs.get_mut(&hint)
    }

    pub fn highlight(
        &mut self,
        text: &str,
        language: LanguageHint,
        custom_keywords: Option<&[String]>,
    ) -> Vec<HighlightSpan> {
        match language {
            LanguageHint::Markdown => self.md.highlight(text),
            LanguageHint::Rust => self
                .lang_pair(
                    tree_sitter_rust::LANGUAGE.into(),
                    *RUST_COMBINED_QUERY,
                    LanguageHint::Rust,
                )
                .map(|p| p.highlight(text))
                .unwrap_or_default(),
            LanguageHint::JavaScript => self
                .lang_pair(
                    tree_sitter_javascript::LANGUAGE.into(),
                    *JS_COMBINED_QUERY,
                    LanguageHint::JavaScript,
                )
                .map(|p| p.highlight(text))
                .unwrap_or_default(),
            LanguageHint::TypeScript => self
                .lang_pair(
                    tree_sitter_typescript::LANGUAGE_TSX.into(),
                    *TSX_COMBINED_QUERY,
                    LanguageHint::TypeScript,
                )
                .map(|p| p.highlight(text))
                .unwrap_or_default(),
            LanguageHint::Python => self
                .lang_pair(
                    tree_sitter_python::LANGUAGE.into(),
                    tree_sitter_python::HIGHLIGHTS_QUERY,
                    LanguageHint::Python,
                )
                .map(|p| p.highlight(text))
                .unwrap_or_default(),
            LanguageHint::Go => self
                .lang_pair(
                    tree_sitter_go::LANGUAGE.into(),
                    tree_sitter_go::HIGHLIGHTS_QUERY,
                    LanguageHint::Go,
                )
                .map(|p| p.highlight(text))
                .unwrap_or_default(),
            LanguageHint::Json => self
                .lang_pair(
                    tree_sitter_json::LANGUAGE.into(),
                    tree_sitter_json::HIGHLIGHTS_QUERY,
                    LanguageHint::Json,
                )
                .map(|p| p.highlight(text))
                .unwrap_or_default(),
            LanguageHint::Yaml => self
                .lang_pair(
                    tree_sitter_yaml::LANGUAGE.into(),
                    tree_sitter_yaml::HIGHLIGHTS_QUERY,
                    LanguageHint::Yaml,
                )
                .map(|p| p.highlight(text))
                .unwrap_or_default(),
            LanguageHint::Toml => self
                .lang_pair(
                    tree_sitter_toml_ng::LANGUAGE.into(),
                    tree_sitter_toml_ng::HIGHLIGHTS_QUERY,
                    LanguageHint::Toml,
                )
                .map(|p| p.highlight(text))
                .unwrap_or_default(),
            LanguageHint::Html => self
                .lang_pair(
                    tree_sitter_html::LANGUAGE.into(),
                    tree_sitter_html::HIGHLIGHTS_QUERY,
                    LanguageHint::Html,
                )
                .map(|p| p.highlight(text))
                .unwrap_or_default(),
            LanguageHint::Css => self
                .lang_pair(
                    tree_sitter_css::LANGUAGE.into(),
                    tree_sitter_css::HIGHLIGHTS_QUERY,
                    LanguageHint::Css,
                )
                .map(|p| p.highlight(text))
                .unwrap_or_default(),
            LanguageHint::Shell => self
                .lang_pair(
                    tree_sitter_bash::LANGUAGE.into(),
                    tree_sitter_bash::HIGHLIGHT_QUERY,
                    LanguageHint::Shell,
                )
                .map(|p| p.highlight(text))
                .unwrap_or_default(),
            LanguageHint::C => self
                .lang_pair(
                    tree_sitter_c::LANGUAGE.into(),
                    tree_sitter_c::HIGHLIGHT_QUERY,
                    LanguageHint::C,
                )
                .map(|p| p.highlight(text))
                .unwrap_or_default(),
            LanguageHint::Cpp => self
                .lang_pair(
                    tree_sitter_cpp::LANGUAGE.into(),
                    *CPP_COMBINED_QUERY,
                    LanguageHint::Cpp,
                )
                .map(|p| p.highlight(text))
                .unwrap_or_default(),
            LanguageHint::Java => self
                .lang_pair(
                    tree_sitter_java::LANGUAGE.into(),
                    tree_sitter_java::HIGHLIGHTS_QUERY,
                    LanguageHint::Java,
                )
                .map(|p| p.highlight(text))
                .unwrap_or_default(),
            LanguageHint::CSharp => self
                .lang_pair(
                    tree_sitter_c_sharp::LANGUAGE.into(),
                    tree_sitter_c_sharp::HIGHLIGHTS_QUERY,
                    LanguageHint::CSharp,
                )
                .map(|p| p.highlight(text))
                .unwrap_or_default(),
            LanguageHint::Ruby => self
                .lang_pair(
                    tree_sitter_ruby::LANGUAGE.into(),
                    tree_sitter_ruby::HIGHLIGHTS_QUERY,
                    LanguageHint::Ruby,
                )
                .map(|p| p.highlight(text))
                .unwrap_or_default(),
            LanguageHint::Php => self
                .lang_pair(
                    tree_sitter_php::LANGUAGE_PHP.into(),
                    tree_sitter_php::HIGHLIGHTS_QUERY,
                    LanguageHint::Php,
                )
                .map(|p| p.highlight(text))
                .unwrap_or_default(),
            LanguageHint::Sql => self
                .lang_pair(
                    tree_sitter_sequel::LANGUAGE.into(),
                    tree_sitter_sequel::HIGHLIGHTS_QUERY,
                    LanguageHint::Sql,
                )
                .map(|p| p.highlight(text))
                .unwrap_or_default(),
            LanguageHint::Plain => highlight_plain(text),
            LanguageHint::Custom => highlight_custom(text, custom_keywords.unwrap_or(&[])),
            lang => {
                if let Some(spans) = highlight_user_grammar_pack(text, lang) {
                    spans
                } else {
                    highlight_regex(text, lang)
                }
            }
        }
    }
}

fn highlight_user_grammar_pack(text: &str, language: LanguageHint) -> Option<Vec<HighlightSpan>> {
    use crate::grammar_pack::{grammar_id_to_hint, user_grammars};
    let ext = language_hint_to_extension(language)?;
    for grammar in user_grammars() {
        if grammar
            .extensions
            .iter()
            .any(|e| e.trim_start_matches('.').eq_ignore_ascii_case(ext))
        {
            if let Some(hint) = grammar_id_to_hint(&grammar.id) {
                if hint != LanguageHint::Plain {
                    return Some(self_or_regex(text, hint));
                }
            }
            return Some(apply_scm_query(text, &grammar.query));
        }
    }
    None
}

fn self_or_regex(text: &str, hint: LanguageHint) -> Vec<HighlightSpan> {
    let mut hl = match Highlighter::new() {
        Ok(h) => Some(h),
        Err(err) => {
            tracing::error!(
                target: "syntax",
                op = "syntax.highlight",
                phase = "fail",
                error = %err,
                "Highlighter::new failed"
            );
            None
        }
    };
    if let Some(ref mut highlighter) = hl {
        let spans = highlighter.highlight(text, hint, None);
        if !spans.is_empty() {
            return spans;
        }
    }
    highlight_regex(text, hint)
}

fn language_hint_to_extension(hint: LanguageHint) -> Option<&'static str> {
    Some(match hint {
        LanguageHint::Go => "go",
        LanguageHint::Json => "json",
        LanguageHint::Yaml => "yaml",
        LanguageHint::Toml => "toml",
        LanguageHint::Html => "html",
        LanguageHint::Css => "css",
        LanguageHint::Shell => "sh",
        LanguageHint::Sql => "sql",
        LanguageHint::Srt => "srt",
        _ => return None,
    })
}

fn apply_scm_query(text: &str, query: &str) -> Vec<HighlightSpan> {
    let mut spans = Vec::new();
    for line in query.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with(';') {
            continue;
        }
        let Some((pattern, capture)) = line.split_once(')') else {
            continue;
        };
        let pattern = pattern.trim_start_matches('(').trim();
        let capture = capture.trim().trim_start_matches('@').trim();
        let kind = SyntaxCapture::from_query_name(capture);
        if pattern == "comment" || pattern == "line_comment" || pattern == "block_comment" {
            let mut offset = 0usize;
            for line_text in text.lines() {
                if line_text.trim_start().starts_with("//")
                    || line_text.trim_start().starts_with('#')
                    || line_text.trim_start().starts_with("--")
                {
                    spans.push(HighlightSpan {
                        start: offset,
                        end: offset + line_text.len(),
                        capture: SyntaxCapture::Comment,
                    });
                }
                offset += line_text.len() + 1;
            }
        } else if pattern.contains("string") {
            for (i, _) in text.match_indices('"') {
                if let Some(end) = text[i + 1..].find('"') {
                    spans.push(HighlightSpan {
                        start: i,
                        end: i + 1 + end + 1,
                        capture: SyntaxCapture::String,
                    });
                }
            }
        } else if kind == SyntaxCapture::Keyword || kind == SyntaxCapture::KeywordControl {
            for word in [
                "func", "package", "import", "type", "struct", "select", "from", "where",
            ] {
                for (idx, _) in text.match_indices(word) {
                    spans.push(HighlightSpan {
                        start: idx,
                        end: idx + word.len(),
                        capture: SyntaxCapture::Keyword,
                    });
                }
            }
        }
    }
    spans.sort_by_key(|s| s.start);
    spans
}

/// pub(crate): shared with highlight sessions (plan Kate §3.2).
pub(crate) fn run_query_spans(
    query: &Query,
    text: &str,
    tree: &tree_sitter::Tree,
) -> Vec<HighlightSpan> {
    run_query_spans_in_range(query, text, tree, None)
}

pub(crate) fn run_query_spans_in_range(
    query: &Query,
    text: &str,
    tree: &tree_sitter::Tree,
    byte_range: Option<std::ops::Range<usize>>,
) -> Vec<HighlightSpan> {
    let mut cursor = QueryCursor::new();
    if let Some(range) = byte_range {
        cursor.set_byte_range(range);
    }
    let mut matches = cursor.matches(query, tree.root_node(), text.as_bytes());
    let mut raw_spans = Vec::new();
    while let Some(m) = matches.next() {
        let pattern_index = m.pattern_index;
        for cap in m.captures {
            let name = query.capture_names()[cap.index as usize];
            let capture_kind = SyntaxCapture::from_query_name(name);
            let node = cap.node;
            raw_spans.push(RawSpan {
                start: node.start_byte(),
                end: node.end_byte(),
                capture: capture_kind,
                pattern_index,
            });
        }
    }
    flatten_highlight_spans(raw_spans)
}

fn diff_input_edit(old: &str, new: &str) -> Option<tree_sitter::InputEdit> {
    if old == new {
        return None;
    }
    let prefix = old
        .chars()
        .zip(new.chars())
        .take_while(|(a, b)| a == b)
        .count();
    let old_chars = old.chars().count();
    let new_chars = new.chars().count();
    let old_suffix = old_chars.saturating_sub(prefix);
    let new_suffix = new_chars.saturating_sub(prefix);
    let start_byte = old.char_indices().nth(prefix).map(|(i, _)| i).unwrap_or(0);
    let old_end_byte = old
        .char_indices()
        .nth(prefix + old_suffix)
        .map(|(i, _)| i)
        .unwrap_or(old.len());
    let new_end_byte = new
        .char_indices()
        .nth(prefix + new_suffix)
        .map(|(i, _)| i)
        .unwrap_or(new.len());
    Some(tree_sitter::InputEdit {
        start_byte,
        old_end_byte,
        new_end_byte,
        start_position: ts_point_at(old, start_byte),
        old_end_position: ts_point_at(old, old_end_byte),
        new_end_position: ts_point_at(new, new_end_byte),
    })
}

fn ts_point_at(text: &str, byte: usize) -> tree_sitter::Point {
    let bound = byte.min(text.len());
    let slice = &text.as_bytes()[..bound];
    let mut row = 0usize;
    let mut line_start = 0usize;
    for (i, b) in slice.iter().enumerate() {
        if *b == b'\n' {
            row += 1;
            line_start = i + 1;
        }
    }
    tree_sitter::Point::new(row, bound.saturating_sub(line_start))
}

fn highlight_custom(text: &str, keywords: &[String]) -> Vec<HighlightSpan> {
    let mut spans = Vec::new();
    for (start, end) in crate::custom_lang::highlight_keywords(text, keywords) {
        spans.push(HighlightSpan {
            start,
            end,
            capture: SyntaxCapture::Keyword,
        });
    }
    spans
}

fn highlight_plain(text: &str) -> Vec<HighlightSpan> {
    let mut spans = highlight_regex(text, LanguageHint::Plain);
    let mut offset = 0usize;
    for line in text.lines() {
        if line.trim_start().starts_with("/*") {
            spans.push(HighlightSpan {
                start: offset,
                end: offset + line.len(),
                capture: SyntaxCapture::Comment,
            });
        }
        for kw in [
            "class",
            "def",
            "function",
            "interface",
            "struct",
            "enum",
            "import",
            "export",
            "return",
            "if",
            "else",
            "for",
            "while",
            "switch",
            "case",
            "public",
            "private",
        ] {
            for (idx, _) in line.match_indices(kw) {
                let before = line.get(idx.saturating_sub(1)..idx);
                let after = line.get(idx + kw.len()..idx + kw.len() + 1);
                if before
                    .map(|c| {
                        c.chars()
                            .next()
                            .is_some_and(|ch| ch.is_alphanumeric() || ch == '_')
                    })
                    .unwrap_or(false)
                    || after
                        .map(|c| {
                            c.chars()
                                .next()
                                .is_some_and(|ch| ch.is_alphanumeric() || ch == '_')
                        })
                        .unwrap_or(false)
                {
                    continue;
                }
                spans.push(HighlightSpan {
                    start: offset + idx,
                    end: offset + idx + kw.len(),
                    capture: SyntaxCapture::Keyword,
                });
            }
        }
        offset += line.len() + 1;
    }
    spans.sort_by_key(|s| s.start);
    spans
}

fn highlight_regex(text: &str, language: LanguageHint) -> Vec<HighlightSpan> {
    let mut spans = Vec::new();
    let mut offset = 0usize;
    for line in text.lines() {
        if line.trim_start().starts_with("//")
            || (matches!(language, LanguageHint::Python | LanguageHint::Shell)
                && line.trim_start().starts_with('#'))
        {
            spans.push(HighlightSpan {
                start: offset,
                end: offset + line.len(),
                capture: SyntaxCapture::Comment,
            });
            offset += line.len() + 1;
            continue;
        }
        for (i, word) in line.split_whitespace().enumerate() {
            if i == 0 && is_keyword(word, language) {
                let start = offset + line.find(word).unwrap_or(0);
                spans.push(HighlightSpan {
                    start,
                    end: start + word.len(),
                    capture: SyntaxCapture::Keyword,
                });
            }
            if (word.starts_with('"') && word.ends_with('"'))
                || (word.starts_with('\'') && word.ends_with('\''))
            {
                if let Some(pos) = line.find(word) {
                    spans.push(HighlightSpan {
                        start: offset + pos,
                        end: offset + pos + word.len(),
                        capture: SyntaxCapture::String,
                    });
                }
            }
        }
        offset += line.len() + 1;
    }
    spans
}

fn is_keyword(word: &str, language: LanguageHint) -> bool {
    match language {
        LanguageHint::Rust => matches!(
            word,
            "fn" | "let" | "mut" | "pub" | "struct" | "enum" | "impl" | "use" | "mod"
        ),
        LanguageHint::JavaScript | LanguageHint::TypeScript => {
            matches!(
                word,
                "function" | "const" | "let" | "var" | "import" | "export" | "class"
            )
        }
        LanguageHint::Python => matches!(word, "def" | "class" | "import" | "from" | "return"),
        LanguageHint::Go => matches!(word, "func" | "package" | "import" | "type" | "struct"),
        LanguageHint::Sql => matches!(word, "SELECT" | "FROM" | "WHERE" | "INSERT" | "UPDATE"),
        _ => false,
    }
}

impl Default for Highlighter {
    fn default() -> Self {
        Self::new().expect("markdown highlighter")
    }
}

pub fn capture_color(capture: SyntaxCapture) -> &'static str {
    match capture {
        SyntaxCapture::Keyword => "syntax.keyword",
        SyntaxCapture::KeywordControl => "syntax.keyword.control",
        SyntaxCapture::Operator => "syntax.operator",
        SyntaxCapture::Punctuation => "syntax.punctuation",
        SyntaxCapture::String => "syntax.string",
        SyntaxCapture::StringEscape => "syntax.string.escape",
        SyntaxCapture::Comment => "syntax.comment",
        SyntaxCapture::Number => "syntax.number",
        SyntaxCapture::Constant => "syntax.constant",
        SyntaxCapture::Type => "syntax.type",
        SyntaxCapture::TypeBuiltin => "syntax.type.builtin",
        SyntaxCapture::Function => "syntax.function",
        SyntaxCapture::Macro => "syntax.macro",
        SyntaxCapture::Property => "syntax.property",
        SyntaxCapture::Parameter => "syntax.parameter",
        SyntaxCapture::VariableBuiltin => "syntax.variable.builtin",
        SyntaxCapture::Heading => "syntax.heading",
        SyntaxCapture::Text => "editor.fg",
    }
}

pub fn color_for_capture(capture: SyntaxCapture) -> Color {
    photonix_theme::color(capture_color(capture))
}

#[derive(Debug, thiserror::Error)]
pub enum SyntaxError {
    #[error("syntax setup failed: {0}")]
    Setup(String),
}

#[cfg(test)]
mod tests {
    use super::*;
    use photonix_core::LanguageHint;

    #[test]
    fn highlights_markdown_heading() {
        let mut hl = Highlighter::new().unwrap();
        let text = "# Title\n\nbody";
        let spans = hl.highlight(text, LanguageHint::Markdown, None);
        assert!(!spans.is_empty());
    }

    #[test]
    fn highlights_go_code() {
        let mut hl = Highlighter::new().unwrap();
        let text = "package main\n\n// comment\nfunc main() {}";
        let spans = hl.highlight(text, LanguageHint::Go, None);
        assert!(!spans.is_empty());
        assert!(spans.iter().any(|s| s.capture == SyntaxCapture::Comment));
    }

    #[test]
    fn highlights_rust_code() {
        let mut hl = Highlighter::new().unwrap();
        let text = "pub fn add(x: i32) -> i32 {\n    // comment\n    x + 1\n}";
        let spans = hl.highlight(text, LanguageHint::Rust, None);
        assert!(!spans.is_empty());
        assert!(spans.iter().any(|s| s.capture == SyntaxCapture::Keyword));
        assert!(spans.iter().any(|s| s.capture == SyntaxCapture::Function));
    }

    #[test]
    fn highlights_toml_key_value() {
        let mut hl = Highlighter::new().unwrap();
        let text = "[package]\nname = \"photonix\"\nversion = \"0.1.0\"";
        let spans = hl.highlight(text, LanguageHint::Toml, None);
        assert!(!spans.is_empty());
    }

    #[test]
    fn highlights_sql_select() {
        let mut hl = Highlighter::new().unwrap();
        let text = "SELECT id, name FROM users WHERE active = true;";
        let spans = hl.highlight(text, LanguageHint::Sql, None);
        assert!(!spans.is_empty());
    }

    #[test]
    fn test_sweep_line_flattening_nested() {
        let raw = vec![
            RawSpan {
                start: 10,
                end: 50,
                capture: SyntaxCapture::Keyword,
                pattern_index: 0,
            },
            RawSpan {
                start: 20,
                end: 30,
                capture: SyntaxCapture::Function,
                pattern_index: 1,
            },
        ];
        let flat = flatten_highlight_spans(raw);
        assert_eq!(flat.len(), 3);
        assert_eq!(flat[0].start, 10);
        assert_eq!(flat[0].end, 20);
        assert_eq!(flat[0].capture, SyntaxCapture::Keyword);

        assert_eq!(flat[1].start, 20);
        assert_eq!(flat[1].end, 30);
        assert_eq!(flat[1].capture, SyntaxCapture::Function);

        assert_eq!(flat[2].start, 30);
        assert_eq!(flat[2].end, 50);
        assert_eq!(flat[2].capture, SyntaxCapture::Keyword);
    }

    #[test]
    fn palette_index_matches_enum_discriminant() {
        assert_eq!(SyntaxCapture::Keyword.palette_index(), 0);
        assert_eq!(
            SyntaxCapture::Text.palette_index(),
            SyntaxCapture::COUNT - 1
        );
        assert_eq!(SyntaxCapture::COUNT, 18);
    }

    #[test]
    fn test_all_18_languages_query_and_highlight() {
        let mut hl = Highlighter::new().unwrap();
        let cases: &[(LanguageHint, &str)] = &[
            (LanguageHint::Rust, "fn hello() -> i32 { 42 }"),
            (LanguageHint::JavaScript, "function test() { const x = 1; }"),
            (LanguageHint::TypeScript, "function test(x: number): string { return 'ok'; }"),
            (LanguageHint::Python, "def foo(x):\n    return x + 1\n"),
            (LanguageHint::Go, "package main\nfunc Add(a, b int) int { return a + b }"),
            (LanguageHint::C, "int main() { return 0; }"),
            (LanguageHint::Cpp, "namespace std { class Foo { public: int x; }; }"),
            (LanguageHint::Java, "public class Main { public static void main(String[] args) {} }"),
            (LanguageHint::CSharp, "public class Program { public static void Main() {} }"),
            (LanguageHint::Ruby, "def greet(name)\n  puts \"Hello #{name}\"\nend"),
            (LanguageHint::Php, "<?php function foo($x) { return $x * 2; }"),
            (LanguageHint::Json, "{\n  \"name\": \"photonix\",\n  \"version\": 1\n}"),
            (LanguageHint::Yaml, "key: value\nlist:\n  - item1\n  - item2\n"),
            (LanguageHint::Toml, "[package]\nname = \"photonix\"\nversion = \"0.1.0\"\n"),
            (LanguageHint::Html, "<!DOCTYPE html><html><body><h1>Title</h1></body></html>"),
            (LanguageHint::Css, "body { background-color: #fff; margin: 0; }"),
            (LanguageHint::Shell, "#!/bin/bash\necho \"hello world\"\nexit 0\n"),
            (LanguageHint::Sql, "SELECT id, name FROM users WHERE active = 1;"),
            (LanguageHint::Markdown, "# Hello\n\nThis is a **bold** paragraph.\n"),
        ];

        for &(lang, code) in cases {
            let spans = hl.highlight(code, lang, None);
            assert!(
                !spans.is_empty(),
                "Language {:?} failed to produce highlight spans on snippet:\n{}",
                lang,
                code
            );
        }
    }

    #[test]
    fn test_tsx_component_and_jsx_highlighting() {
        let mut hl = Highlighter::new().unwrap();
        let tsx_code = r#"
import React, { useState } from 'react';

export const App: React.FC = () => {
    const [count, setCount] = useState<number>(0);
    return (
        <div className="container">
            <h1>Count: {count}</h1>
            <button onClick={() => setCount(count + 1)}>Increment</button>
        </div>
    );
};
"#;
        let spans = hl.highlight(tsx_code, LanguageHint::TypeScript, None);
        assert!(!spans.is_empty());
        // Verify we captured keywords (import, export, const, return), types (React, FC, number), and strings
        let has_keyword = spans.iter().any(|s| matches!(s.capture, SyntaxCapture::Keyword | SyntaxCapture::KeywordControl));
        let has_type = spans.iter().any(|s| matches!(s.capture, SyntaxCapture::Type | SyntaxCapture::TypeBuiltin));
        let has_string = spans.iter().any(|s| s.capture == SyntaxCapture::String);
        assert!(has_keyword, "TSX should highlight keywords like import/export/const/return");
        assert!(has_type, "TSX should highlight types like React.FC/number");
        assert!(has_string, "TSX should highlight string literals");
    }

    #[test]
    fn test_rust_macro_highlight() {
        let mut hl = Highlighter::new().unwrap();
        let code = "tauri::generate_handler![get_analysis_config, save_analysis_config];";
        let spans = hl.highlight(code, LanguageHint::Rust, None);
        assert!(spans.iter().any(|s| &code[s.start..s.end] == "tauri" && s.capture == SyntaxCapture::Type));
        assert!(spans.iter().any(|s| &code[s.start..s.end] == "generate_handler" && s.capture == SyntaxCapture::Macro));
        assert!(spans.iter().any(|s| &code[s.start..s.end] == "get_analysis_config" && s.capture == SyntaxCapture::Function));
        assert!(spans.iter().any(|s| &code[s.start..s.end] == "save_analysis_config" && s.capture == SyntaxCapture::Function));
    }

    #[test]
    fn test_tsx_import_type() {
        let mut hl = Highlighter::new().unwrap();
        let code = "import type {\n  MarketingContextType,\n  Product,\n  ViewState,\n} from '../types';";
        let spans = hl.highlight(code, LanguageHint::TypeScript, None);
        for s in &spans {
            println!("span: {:?} {:?}", &code[s.start..s.end], s.capture);
        }
    }
}
