//! Workspace AI glossary (.photonix/glossary.toml)

use std::path::Path;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Glossary {
    #[serde(default)]
    pub terms: Vec<GlossaryTerm>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GlossaryTerm {
    pub term: String,
    pub definition: String,
}

pub fn load_glossary(root: &Path) -> Glossary {
    let path = root.join(".photonix").join("glossary.toml");
    if !path.exists() {
        return Glossary::default();
    }
    std::fs::read_to_string(path)
        .ok()
        .and_then(|s| toml::from_str(&s).ok())
        .unwrap_or_default()
}

pub fn format_for_ai(glossary: &Glossary) -> String {
    if glossary.terms.is_empty() {
        return String::new();
    }
    let mut out = String::from("Glossary:\n");
    for t in &glossary.terms {
        out.push_str(&format!("- {}: {}\n", t.term, t.definition));
    }
    out
}

pub fn save_glossary(root: &Path, glossary: &Glossary) -> std::io::Result<()> {
    let dir = root.join(".photonix");
    std::fs::create_dir_all(&dir)?;
    let text = toml::to_string_pretty(glossary).unwrap_or_default();
    std::fs::write(dir.join("glossary.toml"), text)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn roundtrip_glossary() {
        let dir = tempdir().unwrap();
        let g = Glossary {
            terms: vec![GlossaryTerm {
                term: "Photonix".into(),
                definition: "Editor".into(),
            }],
        };
        save_glossary(dir.path(), &g).unwrap();
        let loaded = load_glossary(dir.path());
        assert_eq!(loaded.terms.len(), 1);
    }
}
