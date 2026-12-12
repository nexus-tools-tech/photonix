//! Subscription / entitlement gates backed by the active HostExtension.

use std::sync::Mutex;

use photonix_host_api::FeatureVerdict;
use photonix_settings::UserSettings;

use crate::ai_config::load_api_key_for_provider;
use crate::host::app_host;

/// Result of a quota check for a billable action.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum QuotaVerdict {
    Allowed,
    Denied { reason: String },
    PurchaseRequired { feature: String },
    LicensePending,
}

impl QuotaVerdict {
    pub fn is_allowed(&self) -> bool {
        matches!(self, QuotaVerdict::Allowed)
    }
}

/// UI action queued from editor threads that cannot open GPUI modals themselves.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PendingLicenseUi {
    Purchase { feature: String },
    Auth { reason: String },
    StatusPending,
}

static PENDING_LICENSE_UI: Mutex<Option<PendingLicenseUi>> = Mutex::new(None);

pub fn take_pending_license_ui() -> Option<PendingLicenseUi> {
    PENDING_LICENSE_UI
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .take()
}

pub fn queue_license_ui(verdict: &QuotaVerdict) {
    let pending = match verdict {
        QuotaVerdict::Allowed => None,
        QuotaVerdict::PurchaseRequired { feature } => Some(PendingLicenseUi::Purchase {
            feature: feature.clone(),
        }),
        QuotaVerdict::Denied { reason } => Some(PendingLicenseUi::Auth {
            reason: reason.clone(),
        }),
        QuotaVerdict::LicensePending => Some(PendingLicenseUi::StatusPending),
    };
    if let Some(pending) = pending {
        *PENDING_LICENSE_UI.lock().unwrap_or_else(|e| e.into_inner()) = Some(pending);
    }
}

/// Allow the action, or queue Auth/Purchase UI for the next frame.
pub fn allow_or_queue_cloud_feature(feature_id: &str) -> bool {
    let verdict = gate_cloud_ai_feature(feature_id);
    if verdict.is_allowed() {
        true
    } else {
        queue_license_ui(&verdict);
        false
    }
}

pub fn allow_or_queue_feature(feature_id: &str) -> bool {
    let verdict = can_use_feature_gate(feature_id);
    if verdict.is_allowed() {
        true
    } else {
        queue_license_ui(&verdict);
        false
    }
}

pub fn check_ai_quota(action: &str) -> QuotaVerdict {
    gate_cloud_ai_feature(action)
}

impl From<FeatureVerdict> for QuotaVerdict {
    fn from(v: FeatureVerdict) -> Self {
        match v {
            FeatureVerdict::Allowed => Self::Allowed,
            FeatureVerdict::Denied { reason } => Self::Denied { reason },
            FeatureVerdict::PurchaseRequired { feature } => Self::PurchaseRequired { feature },
            FeatureVerdict::Pending => Self::LicensePending,
        }
    }
}

pub fn can_use_feature_gate(feature_id: &str) -> QuotaVerdict {
    app_host().check_feature(feature_id).into()
}

pub fn is_local_ai_provider(provider: &str) -> bool {
    matches!(provider, "ollama" | "local" | "mock" | "off")
}

pub fn effective_ai_provider(user: &UserSettings, feature_id: &str) -> String {
    let mut ai = user.ai.clone();
    ai.normalize();
    if feature_id == "ai.ghost.cloud"
        && !ai.completion_follow_main
        && !ai.completion_provider.is_empty()
    {
        ai.completion_provider
    } else {
        ai.provider
    }
}

pub fn has_byok_key(provider: &str) -> bool {
    if is_local_ai_provider(provider) {
        return true;
    }
    load_api_key_for_provider(provider)
        .map(|k| !k.is_empty())
        .unwrap_or(false)
}

/// Pure access decision for cloud AI features (chat/agent/rewrite/ghost).
///
/// - Local / mock / Ollama without a subscription: always allowed (`ai.local`).
/// - Subscribed: ignore vendor keys and local APIs; platform LLM is the default.
/// - Unsubscribed + BYOK key: allowed (`ai.byok`).
/// - Unsubscribed + no key: purchase or sign-in.
pub fn cloud_ai_access(
    provider: &str,
    has_byok: bool,
    license_pending: bool,
    subscribed: bool,
    _can_use_cloud_feature: bool,
    logged_in: bool,
    feature_id: &str,
) -> QuotaVerdict {
    if is_local_ai_provider(provider) {
        return QuotaVerdict::Allowed;
    }
    if license_pending {
        return QuotaVerdict::LicensePending;
    }
    if subscribed || has_byok {
        return QuotaVerdict::Allowed;
    }
    if logged_in {
        QuotaVerdict::PurchaseRequired {
            feature: feature_id.to_string(),
        }
    } else {
        QuotaVerdict::Denied {
            reason: photonix_i18n::t_or(
                "error.ai.login_required_for_llm",
                "Configure an API key in Settings -> AI to use this feature.",
            ),
        }
    }
}

pub fn gate_cloud_ai_feature(feature_id: &str) -> QuotaVerdict {
    photonix_settings::with_user_settings(|user| gate_cloud_ai_feature_for_user(user, feature_id))
}

pub fn gate_cloud_ai_feature_for_user(user: &UserSettings, feature_id: &str) -> QuotaVerdict {
    let provider = effective_ai_provider(user, feature_id);
    if is_local_ai_provider(&provider) || has_byok_key(&provider) {
        return QuotaVerdict::Allowed;
    }
    app_host().check_cloud_ai(user, feature_id).into()
}

pub fn ghost_runtime_allowed() -> bool {
    gate_cloud_ai_feature("ai.ghost.cloud").is_allowed()
}

pub fn subscription_enabled() -> bool {
    app_host().has_account_ui()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quota_verdict_mapping_works() {
        assert_eq!(QuotaVerdict::from(FeatureVerdict::Allowed), QuotaVerdict::Allowed);
        assert_eq!(QuotaVerdict::from(FeatureVerdict::Pending), QuotaVerdict::LicensePending);
    }

    #[test]
    fn local_ollama_chat_is_never_purchase_gated() {
        let verdict = cloud_ai_access("ollama", false, false, false, false, false, "ai.chat.cloud");
        assert_eq!(verdict, QuotaVerdict::Allowed);
    }

    #[test]
    fn mock_and_off_providers_are_local() {
        assert!(is_local_ai_provider("mock"));
        assert!(is_local_ai_provider("off"));
        assert!(is_local_ai_provider("local"));
        assert!(!is_local_ai_provider("deepseek"));
    }

    #[test]
    fn unsubscribed_byok_is_allowed() {
        let verdict = cloud_ai_access("deepseek", true, false, false, false, true, "ai.chat.cloud");
        assert_eq!(verdict, QuotaVerdict::Allowed);
    }

    #[test]
    fn unsubscribed_cloud_without_key_requires_purchase_when_logged_in() {
        let verdict = cloud_ai_access("openai", false, false, false, false, true, "ai.agent.cloud");
        assert_eq!(
            verdict,
            QuotaVerdict::PurchaseRequired {
                feature: "ai.agent.cloud".into()
            }
        );
    }

    #[test]
    fn unsubscribed_cloud_without_key_requires_login_when_anonymous() {
        let verdict = cloud_ai_access(
            "deepseek",
            false,
            false,
            false,
            false,
            false,
            "ai.rewrite.cloud",
        );
        assert!(matches!(verdict, QuotaVerdict::Denied { .. }));
    }

    #[test]
    fn subscribed_uses_platform_even_without_feature_or_local_key() {
        let allowed = cloud_ai_access("deepseek", true, false, true, true, true, "ai.ghost.cloud");
        assert_eq!(allowed, QuotaVerdict::Allowed);
        let still_allowed =
            cloud_ai_access("deepseek", true, false, true, false, true, "ai.ghost.cloud");
        assert_eq!(still_allowed, QuotaVerdict::Allowed);
        let ollama_subscribed =
            cloud_ai_access("ollama", false, false, true, false, true, "ai.chat.cloud");
        assert_eq!(ollama_subscribed, QuotaVerdict::Allowed);
    }

    #[test]
    fn license_pending_blocks_cloud_not_local() {
        assert_eq!(
            cloud_ai_access("deepseek", true, true, false, false, true, "ai.chat.cloud"),
            QuotaVerdict::LicensePending
        );
        assert_eq!(
            cloud_ai_access("ollama", false, true, false, false, true, "ai.chat.cloud"),
            QuotaVerdict::Allowed
        );
    }
}
