//! Permission gate for agent tool execution.

pub mod rules;

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

pub use rules::{default_ruleset, evaluate, PermissionAction, PermissionRule, Ruleset};

use serde::{Deserialize, Serialize};
use serde_json::Value;
use uuid::Uuid;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PermissionRequest {
    pub id: String,
    pub permission: String,
    pub patterns: Vec<String>,
    pub tool_name: String,
    pub call_id: String,
    #[serde(default)]
    pub metadata: Value,
}

impl PermissionRequest {
    pub fn new(
        permission: impl Into<String>,
        patterns: Vec<String>,
        tool_name: impl Into<String>,
        call_id: impl Into<String>,
        metadata: Value,
    ) -> Self {
        Self {
            id: Uuid::new_v4().to_string(),
            permission: permission.into(),
            patterns,
            tool_name: tool_name.into(),
            call_id: call_id.into(),
            metadata,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PermissionDecision {
    Once,
    Always,
    Reject,
}

#[derive(Debug, thiserror::Error)]
pub enum PermissionError {
    #[error("permission denied by user")]
    Rejected,
    #[error("permission denied by rule")]
    Denied,
}

pub struct PermissionGate {
    base: Ruleset,
    remembered: Arc<Mutex<HashMap<String, PermissionAction>>>,
}

impl PermissionGate {
    pub fn new(base: Ruleset) -> Self {
        Self {
            base,
            remembered: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    pub fn with_defaults() -> Self {
        Self::new(default_ruleset())
    }

    pub fn remember_always(&self, permission: &str, pattern: &str) {
        let key = format!("{permission}:{pattern}");
        if let Ok(mut map) = self.remembered.lock() {
            map.insert(key, PermissionAction::Allow);
        }
    }

    pub fn load_remembered(&self, rules: &[(String, String)]) {
        for (permission, pattern) in rules {
            self.remember_always(permission, pattern);
        }
    }

    pub fn remembered_pairs(&self) -> Vec<(String, String)> {
        self.remembered
            .lock()
            .ok()
            .map(|map| {
                map.keys()
                    .filter_map(|k| {
                        k.split_once(':')
                            .map(|(p, pat)| (p.to_string(), pat.to_string()))
                    })
                    .collect()
            })
            .unwrap_or_default()
    }

    fn remembered_ruleset(&self) -> Ruleset {
        let map = self.remembered.lock().ok();
        map.map(|m| {
            m.iter()
                .map(|(k, action)| {
                    let (permission, pattern) = k.split_once(':').unwrap_or((k.as_str(), "*"));
                    PermissionRule {
                        permission: permission.to_string(),
                        pattern: pattern.to_string(),
                        action: *action,
                    }
                })
                .collect()
        })
        .unwrap_or_default()
    }

    pub fn evaluate_action(&self, permission: &str, pattern: &str) -> PermissionAction {
        let remembered = self.remembered_ruleset();
        evaluate(permission, pattern, &[&remembered, &self.base])
    }

    pub fn check_or_need_ask(
        &self,
        permission: &str,
        patterns: &[String],
    ) -> Result<(), PermissionAction> {
        for pattern in patterns {
            match self.evaluate_action(permission, pattern) {
                PermissionAction::Allow => continue,
                PermissionAction::Deny => return Err(PermissionAction::Deny),
                PermissionAction::Ask => return Err(PermissionAction::Ask),
            }
        }
        Ok(())
    }
}
