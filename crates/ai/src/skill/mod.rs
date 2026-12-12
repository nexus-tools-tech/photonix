//! Skill discovery and catalog.

mod parse;

use std::collections::HashMap;
use std::path::Path;

pub use parse::SkillInfo;

#[derive(Debug, Default)]
pub struct SkillCatalog {
    skills: HashMap<String, SkillInfo>,
}

impl SkillCatalog {
    pub fn load(workspace_root: Option<&Path>, user_skills_dir: Option<&Path>) -> Self {
        let mut catalog = Self::default();
        if let Some(root) = workspace_root {
            let dir = root.join(".photonix").join("skills");
            catalog.scan_dir(&dir);
        }
        if let Some(dir) = user_skills_dir {
            catalog.scan_dir(dir);
        }
        catalog
    }

    fn scan_dir(&mut self, dir: &Path) {
        if !dir.is_dir() {
            return;
        }
        walk_skill_files(dir, &mut |path| {
            if let Ok(info) = parse::parse_skill_file(path) {
                self.skills.insert(info.name.clone(), info);
            }
        });
    }

    pub fn get(&self, name: &str) -> Option<&SkillInfo> {
        self.skills.get(name)
    }

    pub fn names(&self) -> Vec<String> {
        let mut names: Vec<_> = self.skills.keys().cloned().collect();
        names.sort();
        names
    }

    pub fn all(&self) -> Vec<&SkillInfo> {
        let mut v: Vec<_> = self.skills.values().collect();
        v.sort_by(|a, b| a.name.cmp(&b.name));
        v
    }

    pub fn summary_for_prompt(&self) -> String {
        let skills = self.all();
        if skills.is_empty() {
            return String::new();
        }
        let mut out = String::from("Available skills (use the skill tool to load one):\n");
        for s in skills {
            out.push_str(&format!(
                "- {}: {}\n",
                s.name,
                s.description.as_deref().unwrap_or("(no description)")
            ));
        }
        out
    }
}

fn walk_skill_files(dir: &Path, f: &mut dyn FnMut(&Path)) {
    let Ok(read) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in read.flatten() {
        let path = entry.path();
        if path.is_dir() {
            walk_skill_files(&path, f);
        } else if path.file_name().and_then(|n| n.to_str()) == Some("SKILL.md") {
            f(&path);
        }
    }
}
