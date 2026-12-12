//! Persist agent permission "always allow" rules per workspace.

use std::collections::HashMap;
use std::path::PathBuf;

use photonix_ai::PermissionGate;
use photonix_settings::user_config_dir;
use serde::{Deserialize, Serialize};

#[derive(Debug, Default, Serialize, Deserialize)]
struct AgentPermissionsFile {
    #[serde(default)]
    workspaces: HashMap<String, Vec<StoredRule>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct StoredRule {
    permission: String,
    pattern: String,
}

fn store_path() -> Option<PathBuf> {
    user_config_dir().map(|d| d.join("agent-permissions.json"))
}

pub fn clear_for_workspace(workspace_id: &str) {
    let Some(path) = store_path() else {
        return;
    };
    let Ok(bytes) = std::fs::read(&path) else {
        return;
    };
    let Ok(mut file) = serde_json::from_slice::<AgentPermissionsFile>(&bytes) else {
        return;
    };
    file.workspaces.remove(workspace_id);
    if let Ok(json) = serde_json::to_vec_pretty(&file) {
        let _ = std::fs::write(path, json);
    }
}

pub fn load_for_workspace(workspace_id: &str) -> Vec<(String, String)> {
    let Some(path) = store_path() else {
        return Vec::new();
    };
    let Ok(bytes) = std::fs::read(path) else {
        return Vec::new();
    };
    let Ok(file) = serde_json::from_slice::<AgentPermissionsFile>(&bytes) else {
        return Vec::new();
    };
    file.workspaces
        .get(workspace_id)
        .map(|rules| {
            rules
                .iter()
                .map(|r| (r.permission.clone(), r.pattern.clone()))
                .collect()
        })
        .unwrap_or_default()
}

pub fn save_gate(workspace_id: &str, gate: &PermissionGate) {
    let Some(path) = store_path() else {
        return;
    };
    let mut file = if path.exists() {
        std::fs::read(&path)
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default()
    } else {
        AgentPermissionsFile::default()
    };
    file.workspaces.insert(
        workspace_id.to_string(),
        gate.remembered_pairs()
            .into_iter()
            .map(|(permission, pattern)| StoredRule {
                permission,
                pattern,
            })
            .collect(),
    );
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    if let Ok(json) = serde_json::to_vec_pretty(&file) {
        let _ = std::fs::write(path, json);
    }
}
