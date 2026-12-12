//! Tree-sitter based syntax highlighting.

mod adapters;
mod comment;
mod custom_lang;
mod extension_map;
mod grammar_pack;
mod highlighter;
pub mod perf;
mod registry;
mod service;
mod session;
pub mod symbols;
mod worker;

pub use adapters::{format_srt_timestamp, format_vtt_timestamp, parse_srt_timeline, TimelineEntry};
pub use comment::{comment_style, toggle_line_comment, toggle_line_comment_for_path, CommentStyle};
pub use custom_lang::{ensure_loaded, for_name, for_path, load_custom_languages, CustomLangDef};
pub use extension_map::{language_for_extension_ext, REGISTERED_EXTENSION_COUNT};
pub use grammar_pack::{
    grammar_pack_dir, grammars_dir, install_from_catalog, language_hint_for_extension,
    list_catalog_entries, list_installed_grammar_ids, load_grammar_manifest, load_user_grammars,
    user_grammars, GrammarCatalogEntry, GrammarManifest, GrammarPackError, UserGrammar,
};
pub use highlighter::{
    capture_color, color_for_capture, HighlightSpan, Highlighter, SyntaxCapture,
    SyntaxDocumentCache, SyntaxEdit,
};
pub use registry::{language_for_extension, language_for_path, L1_LANGUAGES};
pub use service::{spawn_highlight, LanguageId};
pub use session::builtin_session_language;
pub use symbols::{extract_symbols, SymbolKind, SymbolRecord};
pub use worker::HighlightWorker;
