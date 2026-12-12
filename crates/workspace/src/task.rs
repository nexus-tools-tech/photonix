//! Workspace task metadata (.photonix/task.toml)

use serde::{Deserialize, Serialize};
use std::path::Path;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct TaskMeta {
    pub title: String,
    #[serde(default)]
    pub notes: String,
    #[serde(default)]
    pub checklist: Vec<CheckItem>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CheckItem {
    pub text: String,
    #[serde(default)]
    pub done: bool,
}

pub fn load_task(root: &Path) -> TaskMeta {
    let path = root.join(".photonix").join("task.toml");
    if !path.exists() {
        return TaskMeta::default();
    }
    std::fs::read_to_string(path)
        .ok()
        .and_then(|s| toml::from_str(&s).ok())
        .unwrap_or_default()
}

pub fn save_task(root: &Path, task: &TaskMeta) -> std::io::Result<()> {
    let dir = root.join(".photonix");
    std::fs::create_dir_all(&dir)?;
    let text = toml::to_string_pretty(task).unwrap_or_default();
    std::fs::write(dir.join("task.toml"), text)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn roundtrip_task() {
        let dir = tempdir().unwrap();
        let task = TaskMeta {
            title: "Draft".into(),
            notes: "notes".into(),
            checklist: vec![CheckItem {
                text: "item".into(),
                done: false,
            }],
        };
        save_task(dir.path(), &task).unwrap();
        let loaded = load_task(dir.path());
        assert_eq!(loaded.title, "Draft");
    }
}
