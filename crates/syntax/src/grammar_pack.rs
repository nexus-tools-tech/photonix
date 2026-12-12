//! User-installed grammar packs and built-in catalog.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use thiserror::Error;

const BUILTIN_CATALOG: &str = include_str!("../../../grammars/catalog.json");

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct GrammarCatalogEntry {
    pub id: String,
    pub name: String,
    pub version: String,
    pub description: String,
    pub language: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct GrammarManifest {
    pub id: String,
    pub name: String,
    pub version: String,
    pub language: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub extensions: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct UserGrammar {
    pub id: String,
    pub extensions: Vec<String>,
    pub query: String,
}

use parking_lot::RwLock;
use std::sync::OnceLock;

static USER_GRAMMARS: OnceLock<RwLock<Vec<UserGrammar>>> = OnceLock::new();

#[derive(Debug, Error)]
pub enum GrammarPackError {
    #[error("io: {0}")]
    Io(#[from] std::io::Error),
    #[error("toml: {0}")]
    Toml(#[from] toml::de::Error),
    #[error("json: {0}")]
    Json(#[from] serde_json::Error),
    #[error("catalog entry not found: {0}")]
    NotInCatalog(String),
    #[error("already installed: {0}")]
    AlreadyInstalled(String),
}

pub fn grammars_dir(config_dir: &Path) -> PathBuf {
    config_dir.join("grammars")
}

pub fn grammar_pack_dir(config_dir: &Path, id: &str) -> PathBuf {
    grammars_dir(config_dir).join(id)
}

pub fn manifest_path(config_dir: &Path, id: &str) -> PathBuf {
    grammar_pack_dir(config_dir, id).join("manifest.toml")
}

pub fn load_grammar_manifest(
    config_dir: &Path,
    id: &str,
) -> Result<GrammarManifest, GrammarPackError> {
    let path = manifest_path(config_dir, id);
    let raw = std::fs::read_to_string(path)?;
    Ok(toml::from_str(&raw)?)
}

pub fn list_installed_grammar_ids(config_dir: &Path) -> Vec<String> {
    let dir = grammars_dir(config_dir);
    let Ok(read) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    read.filter_map(|e| e.ok())
        .filter(|e| e.path().is_dir())
        .filter_map(|e| {
            let id = e.file_name().to_string_lossy().into_owned();
            let manifest = manifest_path(config_dir, &id);
            manifest.exists().then_some(id)
        })
        .collect()
}

pub fn list_catalog_entries() -> Result<Vec<GrammarCatalogEntry>, GrammarPackError> {
    Ok(serde_json::from_str(BUILTIN_CATALOG)?)
}

pub fn install_from_catalog(
    config_dir: &Path,
    id: &str,
) -> Result<GrammarManifest, GrammarPackError> {
    let entry = list_catalog_entries()?
        .into_iter()
        .find(|e| e.id == id)
        .ok_or_else(|| GrammarPackError::NotInCatalog(id.to_string()))?;
    let dest = grammar_pack_dir(config_dir, id);
    if dest.join("manifest.toml").exists() {
        return Err(GrammarPackError::AlreadyInstalled(id.to_string()));
    }
    std::fs::create_dir_all(&dest)?;
    let manifest = GrammarManifest {
        id: entry.id.clone(),
        name: entry.name.clone(),
        version: entry.version.clone(),
        language: entry.language.clone(),
        description: entry.description.clone(),
        extensions: default_extensions_for(&entry.id),
    };
    let toml = toml::to_string_pretty(&manifest).map_err(|e| {
        GrammarPackError::Io(std::io::Error::new(std::io::ErrorKind::InvalidData, e))
    })?;
    std::fs::write(dest.join("manifest.toml"), toml)?;
    std::fs::write(
        dest.join("highlights.scm"),
        default_highlights_for(&entry.id),
    )?;
    let _ = load_user_grammars(config_dir);
    tracing::info!(target: "syntax", grammar_id = %id, "grammar pack installed");
    Ok(manifest)
}

fn default_extensions_for(id: &str) -> Vec<String> {
    match id {
        "toml" => vec!["toml".into()],
        "yaml" => vec!["yaml".into(), "yml".into()],
        "json" => vec!["json".into()],
        "go" => vec!["go".into()],
        "html" => vec!["html".into(), "htm".into()],
        "css" => vec!["css".into()],
        "shell" => vec!["sh".into(), "bash".into()],
        "sql" => vec!["sql".into()],
        "srt" => vec!["srt".into(), "vtt".into()],
        other => vec![other.into()],
    }
}

fn default_highlights_for(id: &str) -> &'static str {
    match id {
        "json" => "(string) @string\n(pair key: (_) @keyword)",
        "yaml" => "(block_mapping_pair key: (_) @keyword)\n(string_scalar) @string",
        "go" => "(comment) @comment\n(string_literal) @string",
        _ => "(comment) @comment\n(string) @string",
    }
}

pub fn load_user_grammars(config_dir: &Path) -> Vec<UserGrammar> {
    let mut loaded = Vec::new();
    for id in list_installed_grammar_ids(config_dir) {
        let Ok(manifest) = load_grammar_manifest(config_dir, &id) else {
            continue;
        };
        let query_path = grammar_pack_dir(config_dir, &id).join("highlights.scm");
        let query = std::fs::read_to_string(&query_path)
            .unwrap_or_else(|_| default_highlights_for(&id).to_string());
        loaded.push(UserGrammar {
            id: manifest.id,
            extensions: if manifest.extensions.is_empty() {
                default_extensions_for(&id)
            } else {
                manifest.extensions
            },
            query,
        });
    }
    if let Some(slot) = USER_GRAMMARS.get() {
        *slot.write() = loaded.clone();
    } else {
        let _ = USER_GRAMMARS.set(RwLock::new(loaded.clone()));
    }
    loaded
}

pub fn user_grammars() -> Vec<UserGrammar> {
    USER_GRAMMARS
        .get()
        .map(|g| g.read().clone())
        .unwrap_or_default()
}

/// Resolve installed grammar pack language hint for an extension (e.g. `go` → Go).
pub fn language_hint_for_extension(ext: &str) -> Option<photonix_core::LanguageHint> {
    let ext = ext.trim_start_matches('.').to_ascii_lowercase();
    for grammar in user_grammars() {
        if grammar
            .extensions
            .iter()
            .any(|e| e.trim_start_matches('.').eq_ignore_ascii_case(&ext))
        {
            return grammar_id_to_hint(&grammar.id);
        }
    }
    None
}

pub fn grammar_id_to_hint(id: &str) -> Option<photonix_core::LanguageHint> {
    use photonix_core::LanguageHint;
    Some(match id {
        "toml" => LanguageHint::Toml,
        "yaml" => LanguageHint::Yaml,
        "json" => LanguageHint::Json,
        "go" => LanguageHint::Go,
        "html" => LanguageHint::Html,
        "css" => LanguageHint::Css,
        "shell" => LanguageHint::Shell,
        "sql" => LanguageHint::Sql,
        "srt" => LanguageHint::Srt,
        "md" | "markdown" => LanguageHint::Markdown,
        "rust" => LanguageHint::Rust,
        "javascript" | "js" => LanguageHint::JavaScript,
        "typescript" | "ts" => LanguageHint::TypeScript,
        "python" | "py" => LanguageHint::Python,
        _ => LanguageHint::Plain,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loads_builtin_catalog() {
        let entries = list_catalog_entries().unwrap();
        assert!(!entries.is_empty());
    }

    #[test]
    fn installs_catalog_entry() {
        let dir = tempfile::tempdir().unwrap();
        let manifest = install_from_catalog(dir.path(), "toml").unwrap();
        assert_eq!(manifest.id, "toml");
        assert!(manifest_path(dir.path(), "toml").exists());
        assert!(grammar_pack_dir(dir.path(), "toml")
            .join("highlights.scm")
            .exists());
        let loaded = load_user_grammars(dir.path());
        assert!(!loaded.is_empty());
    }

    #[test]
    fn language_hint_for_extension_resolves_installed_pack() {
        let dir = tempfile::tempdir().unwrap();
        install_from_catalog(dir.path(), "toml").unwrap();
        load_user_grammars(dir.path());
        assert_eq!(
            language_hint_for_extension("toml"),
            Some(photonix_core::LanguageHint::Toml)
        );
    }
}
