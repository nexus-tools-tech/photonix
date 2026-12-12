//! Permission prompt for agent tool calls.

use photonix_ai::PermissionRequest;
use photonix_i18n::t;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PermissionReply {
    Once,
    Always,
    Reject,
}

#[derive(Debug, Clone)]
pub struct PermissionPromptState {
    pub request: PermissionRequest,
    pub diff_preview: Option<String>,
    pub reply_tx: std::sync::mpsc::SyncSender<PermissionReply>,
}

impl PermissionPromptState {
    pub fn title(&self) -> String {
        t("agent.permission.title")
    }

    pub fn summary(&self) -> String {
        format!(
            "{} · {} · {}",
            self.request.tool_name,
            self.request.permission,
            self.request.patterns.join(", ")
        )
    }

    pub fn hint(&self) -> String {
        t("agent.permission.hint")
    }

    pub fn reply(&self, decision: PermissionReply) {
        let _ = self.reply_tx.send(decision);
    }
}
