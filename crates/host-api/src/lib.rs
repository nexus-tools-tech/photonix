//! Abstract host extension contract for Photonix (UI-free).
//!
//! Open-source builds use `OssHost` where all local & BYOK capabilities are
//! unconditionally enabled and zero cloud/account/telemetry hooks are attached.
//! Commercial official builds inject an `OfficialHost` implementation at startup.

use std::any::Any;
use std::sync::Arc;

use photonix_ai::{AgentProvider, CustomInfillBackend, CustomLlmBackend};
use photonix_settings::UserSettings;

/// Result of checking a host-managed feature or cloud AI quota.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FeatureVerdict {
    Allowed,
    Denied { reason: String },
    PurchaseRequired { feature: String },
    Pending,
}

impl FeatureVerdict {
    pub fn is_allowed(&self) -> bool {
        matches!(self, FeatureVerdict::Allowed)
    }
}

/// Optional host-provided chat model entry shown alongside BYOK/Ollama models.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostChatModel {
    pub id: String,
    pub display_name: String,
    pub label: String,
    pub provider: String,
    pub is_online: bool,
    pub is_disabled: bool,
    pub disabled_reason: Option<String>,
}

/// Optional status-bar credits/quota chip provided by a commercial host.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostCreditsChip {
    pub label: String,
    pub is_low: bool,
}

/// Extension trait implemented by `OssHost` (open source) or a commercial host overlay.
pub trait HostExtension: Send + Sync + 'static {
    fn edition(&self) -> &'static str {
        "oss"
    }

    /// True if this host exposes account/subscription UI (Account menu, Settings Account tab, etc.).
    fn has_account_ui(&self) -> bool {
        false
    }

    /// Optional custom URL to open for "Website" / Help links.
    fn website_url(&self) -> &'static str {
        "https://github.com/nexus-tools-tech/photonix"
    }

    /// Called once on background thread after app startup.
    fn on_startup(&self) {}

    /// Build a host-managed cloud LLM backend (e.g., hosted gateway) if available for the current session.
    fn build_cloud_llm_backend(&self, _user: &UserSettings) -> Option<Arc<dyn CustomLlmBackend>> {
        None
    }

    /// Build a host-managed AgentProvider if available for the current session.
    fn build_cloud_agent_provider(
        &self,
        _user: &UserSettings,
    ) -> Option<Arc<dyn AgentProvider + Send + Sync>> {
        None
    }

    /// Build a host-managed Tab-completion Infill backend if available.
    fn build_cloud_infill_backend(
        &self,
        _user: &UserSettings,
    ) -> Option<Arc<dyn CustomInfillBackend>> {
        None
    }

    /// Optional error message explaining why a cloud provider cannot be used when no BYOK/Ollama is set.
    fn cloud_blocked_reason(&self, _user: &UserSettings) -> Option<String> {
        None
    }

    /// Notify the host that a cloud backend returned a quota-exhausted error.
    fn mark_quota_exhausted(&self, _code: &str) {}

    /// Check whether a gated feature is allowed (OSS host always allows all local features).
    fn check_feature(&self, _feature_id: &str) -> FeatureVerdict {
        FeatureVerdict::Allowed
    }

    /// Check whether a cloud AI feature is allowed given the user settings.
    fn check_cloud_ai(&self, _user: &UserSettings, _feature_id: &str) -> FeatureVerdict {
        FeatureVerdict::Allowed
    }

    /// Handle a deep-link argument (e.g. SSO callback). Returns true if handled.
    fn handle_deeplink(&self, _arg: &str) -> bool {
        false
    }

    /// Return true if a startup or IPC URL argument should be routed as an auth deep link.
    fn accept_deeplink_url(&self, _url: &str) -> bool {
        false
    }

    /// Attempt to refresh cloud auth session after an HTTP 401. Returns true if caller should retry.
    fn refresh_session_on_401(&self) -> bool {
        false
    }

    /// List host-managed chat models to display in the model selector.
    fn host_chat_models(&self) -> Vec<HostChatModel> {
        Vec::new()
    }

    /// Whether the host-managed cloud quota is exhausted.
    fn is_cloud_quota_exhausted(&self) -> bool {
        false
    }

    /// Status-bar credits chip snapshot, if any.
    fn credits_chip(&self) -> Option<HostCreditsChip> {
        None
    }

    /// Optional telemetry DSN override (OSS returns None).
    fn default_telemetry_dsn(&self) -> Option<String> {
        None
    }

    /// Whether auto-update is enabled/supported by this distribution.
    fn updater_enabled(&self) -> bool {
        false
    }

    /// Optional opaque handle carrying a GPUI UI bridge registered by commercial overlays.
    fn ui_bridge(&self) -> Option<Arc<dyn Any + Send + Sync>> {
        None
    }
}

/// Default open-source host: zero network calls, zero telemetry, 100% local & BYOK features unlocked.
#[derive(Debug, Default)]
pub struct OssHost;

impl HostExtension for OssHost {}
