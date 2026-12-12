//! User-defined languages from `{config}/Photonix/languages/*.toml`.

use std::collections::HashMap;
use std::path::Path;
use std::sync::{OnceLock, RwLock};

use photonix_settings::user_config_dir;
use serde::Deserialize;

#[derive(Debug, Clone, Deserialize)]
pub struct CustomLangDef {
    pub name: String,
    #[serde(default)]
    pub extensions: Vec<String>,
    #[serde(default)]
    pub keywords: Vec<String>,
    #[serde(default = "default_comment_prefix")]
    pub comment_prefix: String,
    /// Line prefixes that start a foldable region (e.g. `{{`, `# region`).
    #[serde(default)]
    pub fold_start: Vec<String>,
    /// Line prefixes that end a foldable region (e.g. `}}`, `# endregion`).
    #[serde(default)]
    pub fold_end: Vec<String>,
}

fn default_comment_prefix() -> String {
    "# ".into()
}

static REGISTRY: OnceLock<RwLock<CustomLangRegistry>> = OnceLock::new();

#[derive(Debug, Default)]
struct CustomLangRegistry {
    by_extension: HashMap<String, CustomLangDef>,
    by_name: HashMap<String, CustomLangDef>,
}

fn registry() -> &'static RwLock<CustomLangRegistry> {
    REGISTRY.get_or_init(|| RwLock::new(CustomLangRegistry::default()))
}

pub fn load_custom_languages() {
    let mut reg = CustomLangRegistry::default();
    let Some(dir) = user_config_dir() else {
        *registry().write().unwrap() = reg;
        return;
    };
    let lang_dir = dir.join("languages");
    if lang_dir.is_dir() {
        if let Ok(entries) = std::fs::read_dir(&lang_dir) {
            for entry in entries.flatten() {
                let path = entry.path();
                if path.extension().and_then(|e| e.to_str()) != Some("toml") {
                    continue;
                }
                if let Ok(text) = std::fs::read_to_string(&path) {
                    if let Ok(def) = toml::from_str::<CustomLangDef>(&text) {
                        for ext in &def.extensions {
                            reg.by_extension.insert(
                                ext.trim_start_matches('.').to_ascii_lowercase(),
                                def.clone(),
                            );
                        }
                        reg.by_name.insert(def.name.clone(), def);
                    }
                }
            }
        }
    }
    *registry().write().unwrap() = reg;
}

pub fn ensure_loaded() {
    static ONCE: OnceLock<()> = OnceLock::new();
    ONCE.get_or_init(load_custom_languages);
}

pub fn for_path(path: &Path) -> Option<CustomLangDef> {
    ensure_loaded();
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    registry().read().unwrap().by_extension.get(&ext).cloned()
}

pub fn for_name(name: &str) -> Option<CustomLangDef> {
    ensure_loaded();
    registry().read().unwrap().by_name.get(name).cloned()
}

pub fn highlight_keywords(text: &str, keywords: &[String]) -> Vec<(usize, usize)> {
    if keywords.is_empty() {
        return Vec::new();
    }
    let mut spans = Vec::new();
    for (line_start, line) in text.lines().enumerate() {
        let base = text
            .lines()
            .take(line_start)
            .map(|l| l.len() + 1)
            .sum::<usize>();
        for word in line.split(|c: char| !c.is_alphanumeric() && c != '_') {
            if word.is_empty() {
                continue;
            }
            if keywords.iter().any(|k| k == word) {
                if let Some(col) = line.find(word) {
                    spans.push((base + col, base + col + word.len()));
                }
            }
        }
    }
    spans
}

/// Returns `(start_line, end_line)` pairs for configured fold markers.
#[allow(dead_code)]
pub fn fold_regions(text: &str, def: &CustomLangDef) -> Vec<(usize, usize)> {
    if def.fold_start.is_empty() || def.fold_end.is_empty() {
        return Vec::new();
    }
    let mut regions = Vec::new();
    let mut open: Option<usize> = None;
    for (line_idx, line) in text.lines().enumerate() {
        let trimmed = line.trim_start();
        if def.fold_start.iter().any(|m| trimmed.starts_with(m)) {
            open = Some(line_idx);
        } else if open.is_some() && def.fold_end.iter().any(|m| trimmed.starts_with(m)) {
            if let Some(start) = open.take() {
                if line_idx > start {
                    regions.push((start, line_idx));
                }
            }
        }
    }
    regions
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fold_regions_match_markers() {
        let def = CustomLangDef {
            name: "demo".into(),
            extensions: vec![],
            keywords: vec![],
            comment_prefix: "# ".into(),
            fold_start: vec!["{{".into()],
            fold_end: vec!["}}".into()],
        };
        let text = "a\n{{\ninner\n}}\nb";
        let folds = fold_regions(text, &def);
        assert_eq!(folds, vec![(1, 3)]);
    }
}
