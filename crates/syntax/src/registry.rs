//! Extension → language mapping (L1 registry).

use std::path::Path;

use photonix_core::LanguageHint;

use crate::custom_lang;
use crate::extension_map::language_for_extension_ext;

pub fn language_for_path(path: &Path) -> LanguageHint {
    if custom_lang::for_path(path).is_some() {
        return LanguageHint::Custom;
    }
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    language_for_extension(&ext)
}

pub fn language_for_extension(ext: &str) -> LanguageHint {
    if let Some(hint) = crate::grammar_pack::language_hint_for_extension(ext) {
        return hint;
    }
    language_for_extension_ext(ext)
}

pub const L1_LANGUAGES: &[LanguageHint] = &[
    LanguageHint::Plain,
    LanguageHint::Markdown,
    LanguageHint::Rust,
    LanguageHint::JavaScript,
    LanguageHint::TypeScript,
    LanguageHint::Python,
    LanguageHint::Go,
    LanguageHint::Json,
    LanguageHint::Yaml,
    LanguageHint::Toml,
    LanguageHint::Html,
    LanguageHint::Css,
    LanguageHint::Shell,
    LanguageHint::Sql,
    LanguageHint::Srt,
    LanguageHint::C,
    LanguageHint::Cpp,
    LanguageHint::Java,
    LanguageHint::CSharp,
    LanguageHint::Ruby,
    LanguageHint::Php,
    LanguageHint::Custom,
];
