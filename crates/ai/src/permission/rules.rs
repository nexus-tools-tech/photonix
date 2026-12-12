//! Permission rule evaluation.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PermissionAction {
    Allow,
    Deny,
    Ask,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PermissionRule {
    pub permission: String,
    pub pattern: String,
    pub action: PermissionAction,
}

pub type Ruleset = Vec<PermissionRule>;

pub fn default_ruleset() -> Ruleset {
    vec![
        PermissionRule {
            permission: "read".into(),
            pattern: "*".into(),
            action: PermissionAction::Allow,
        },
        PermissionRule {
            permission: "read".into(),
            pattern: "*.env".into(),
            action: PermissionAction::Ask,
        },
        PermissionRule {
            permission: "read".into(),
            pattern: "*.env.*".into(),
            action: PermissionAction::Ask,
        },
        PermissionRule {
            permission: "read".into(),
            pattern: "*.env.example".into(),
            action: PermissionAction::Allow,
        },
        PermissionRule {
            permission: "edit".into(),
            pattern: "*".into(),
            action: PermissionAction::Allow,
        },
        PermissionRule {
            permission: "delete".into(),
            pattern: "*".into(),
            action: PermissionAction::Ask,
        },
        PermissionRule {
            permission: "skill".into(),
            pattern: "*".into(),
            action: PermissionAction::Allow,
        },
    ]
}

fn wildcard_match(pattern: &str, text: &str) -> bool {
    if pattern == "*" {
        return true;
    }
    if let Some(suffix) = pattern.strip_prefix('*') {
        return text.ends_with(suffix);
    }
    if let Some(prefix) = pattern.strip_suffix('*') {
        return text.starts_with(prefix);
    }
    pattern == text
}

pub fn evaluate(permission: &str, pattern: &str, rulesets: &[&Ruleset]) -> PermissionAction {
    let mut rules: Vec<&PermissionRule> = Vec::new();
    for rs in rulesets {
        rules.extend(rs.iter());
    }
    for rule in rules.iter().rev() {
        if wildcard_match(&rule.permission, permission) && wildcard_match(&rule.pattern, pattern) {
            return rule.action;
        }
    }
    PermissionAction::Ask
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn env_files_ask() {
        let rs = default_ruleset();
        assert_eq!(
            evaluate("read", "secrets.env", &[&rs]),
            PermissionAction::Ask
        );
        assert_eq!(
            evaluate("read", "readme.md", &[&rs]),
            PermissionAction::Allow
        );
    }

    #[test]
    fn edit_defaults_to_allow() {
        let rs = default_ruleset();
        assert_eq!(evaluate("edit", "foo.md", &[&rs]), PermissionAction::Allow);
    }
}
