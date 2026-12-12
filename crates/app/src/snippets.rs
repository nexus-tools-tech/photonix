//! User snippets loader (P1).

use std::collections::HashMap;
use std::sync::OnceLock;

use photonix_settings::user_config_dir;

static SNIPPETS: OnceLock<HashMap<String, String>> = OnceLock::new();

pub fn load_snippets() -> HashMap<String, String> {
    SNIPPETS.get_or_init(load_snippets_from_disk).clone()
}

fn load_snippets_from_disk() -> HashMap<String, String> {
    let Some(dir) = user_config_dir() else {
        return default_snippets();
    };
    let path = dir.join("snippets.json");
    if !path.exists() {
        return default_snippets();
    }
    std::fs::read_to_string(path)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_else(default_snippets)
}

fn default_snippets() -> HashMap<String, String> {
    let mut m = HashMap::new();
    m.insert("todo".into(), "- [ ] ".into());
    m.insert("date".into(), "2026-07-18".into());
    m
}
