//! Scope confirmation before agent touches workspace files (product §5.6).

use photonix_i18n::t;

#[derive(Debug, Clone)]
pub struct AgentScopeConfirmState {
    pub workspace_root: String,
    /// Files the agent may read or modify (open tabs + paths mentioned in the user message).
    pub in_scope_files: Vec<String>,
    pub touched_so_far: Vec<String>,
}

impl AgentScopeConfirmState {
    pub fn title(&self) -> String {
        t("agent.scope.title")
    }

    pub fn hint(&self) -> String {
        t("agent.scope.hint")
    }

    pub fn workspace_label(&self) -> String {
        format!("{}: {}", t("agent.scope.workspace"), self.workspace_root)
    }

    pub fn in_scope_label(&self) -> String {
        t("agent.scope.in_scope")
    }

    pub fn touched_label(&self) -> String {
        t("agent.scope.touched")
    }
}

/// Build the file list shown before the first agent turn (§5.6).
pub fn predict_in_scope_files(user_message: &str, open_files: &[String]) -> Vec<String> {
    let mut paths: Vec<String> = open_files.to_vec();
    for token in extract_path_like_tokens(user_message) {
        if !paths.iter().any(|p| p == &token) {
            paths.push(token);
        }
    }
    paths.sort();
    paths.dedup();
    paths
}

fn extract_path_like_tokens(message: &str) -> Vec<String> {
    let mut out = Vec::new();
    for token in message.split_whitespace() {
        let token = token.trim_matches(|c: char| {
            matches!(
                c,
                '"' | '\'' | '`' | '(' | ')' | '[' | ']' | '{' | '}' | ',' | ';' | ':'
            )
        });
        if looks_like_workspace_path(token) {
            out.push(token.replace('\\', "/"));
        }
    }
    for segment in message.split('`') {
        if looks_like_workspace_path(segment.trim()) {
            out.push(segment.trim().replace('\\', "/"));
        }
    }
    out
}

fn looks_like_workspace_path(token: &str) -> bool {
    if token.is_empty() || token.contains("://") {
        return false;
    }
    let lower = token.to_lowercase();
    const EXTS: &[&str] = &[
        "md", "txt", "rs", "toml", "json", "yaml", "yml", "js", "ts", "tsx", "jsx", "py", "go",
        "java", "c", "cpp", "h", "css", "html", "xml", "sql", "sh", "bat", "ps1",
    ];
    if let Some(ext) = lower.rsplit('.').next() {
        if EXTS.contains(&ext) {
            return !token.starts_with('.')
                || token.starts_with("./")
                || token.starts_with(".photonix/");
        }
    }
    token.contains('/') || token.contains('\\')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn predict_merges_open_and_message_paths() {
        let open = vec!["open.md".into()];
        let msg = "Please update src/lib.rs and notes.md";
        let files = predict_in_scope_files(msg, &open);
        assert!(files.contains(&"open.md".to_string()));
        assert!(files.contains(&"src/lib.rs".to_string()));
        assert!(files.contains(&"notes.md".to_string()));
    }

    #[test]
    fn extract_backtick_paths() {
        let files = predict_in_scope_files("edit `docs/AI-Agent.md` please", &[]);
        assert_eq!(files, vec!["docs/AI-Agent.md".to_string()]);
    }
}
