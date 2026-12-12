//! Build AI orchestrator from user settings.

use std::sync::Arc;

use photonix_ai::{
    AgentProvider, AiOrchestrator, AiProviderKind, AnthropicConfig, AnthropicProvider,
    CompletionService, CustomLlmBackend, OllamaConfig, OpenAiCompatConfig, OpenAiCompatProvider,
};
use photonix_settings::{user_config_dir, UserSettings};

use crate::host::app_host;

fn is_cloud_provider(provider: &str) -> bool {
    matches!(
        provider,
        "platform" | "deepseek" | "openai" | "anthropic" | "openai_compat"
    )
}

/// Host cloud LLM takes priority over BYOK keys when an official host backend
/// is registered and has available quota. Only "ollama"/"local"/"mock"/"off"
/// always stay local.
pub fn prefer_host_cloud_llm(provider: &str, user: &UserSettings) -> bool {
    if !is_cloud_provider(provider) {
        return false;
    }
    app_host().build_cloud_llm_backend(user).is_some()
}

fn cloud_provider_blocked_reason_for(user: &UserSettings) -> Option<String> {
    // If the user has a configured BYOK API key for cloud models,
    // commercial host quota / subscription status never blocks direct BYOK requests.
    let mut ai = user.ai.clone();
    ai.normalize();
    if is_cloud_provider(&ai.provider)
        && load_api_key_for_provider(&ai.provider)
            .map(|k| !k.trim().is_empty())
            .unwrap_or(false)
    {
        return None;
    }
    app_host().cloud_blocked_reason(user)
}

pub fn orchestrator_from_settings() -> AiOrchestrator {
    photonix_settings::with_user_settings(orchestrator_from_user)
}

/// Build an agent-capable provider from user settings.
pub fn agent_provider_from_settings(
) -> Result<std::sync::Arc<dyn photonix_ai::AgentProvider + Send + Sync>, photonix_ai::AiError> {
    photonix_settings::with_user_settings(agent_provider_from_user)
}

pub fn agent_provider_from_user(
    user: &UserSettings,
) -> Result<Arc<dyn AgentProvider + Send + Sync>, photonix_ai::AiError> {
    let mut ai = user.ai.clone();
    ai.normalize();
    let custom = if is_cloud_provider(&ai.provider) {
        app_host().build_cloud_agent_provider(user)
    } else {
        None
    };
    agent_provider_from_user_with_custom(user, custom)
}

pub fn agent_provider_from_user_with_custom(
    user: &UserSettings,
    custom: Option<Arc<dyn AgentProvider + Send + Sync>>,
) -> Result<Arc<dyn AgentProvider + Send + Sync>, photonix_ai::AiError> {
    let mut ai = user.ai.clone();
    ai.normalize();
    match ai.provider.as_str() {
        "mock" | "off" => Err(photonix_ai::AiError::ToolsUnsupported(
            "Agent requires a provider with function calling (DeepSeek, OpenAI, or Ollama). \
             Mock/off providers cannot run tools."
                .into(),
        )),
        _ if is_cloud_provider(&ai.provider) => {
            if let Some(provider) = custom {
                return Ok(provider);
            }
            agent_provider_local_or_byok(user, &ai)
        }
        _ => agent_provider_local_or_byok(user, &ai),
    }
}

fn agent_provider_local_or_byok(
    user: &UserSettings,
    ai: &photonix_settings::AiSettings,
) -> Result<std::sync::Arc<dyn photonix_ai::AgentProvider + Send + Sync>, photonix_ai::AiError> {
    match ai.provider.as_str() {
        "ollama" | "local" => Ok(std::sync::Arc::new(OpenAiCompatProvider::new(
            OpenAiCompatConfig {
                base_url: user.ai.local_base_url.clone(),
                api_key: "ollama".into(),
                model: user.ai.local_model.clone(),
            },
        ))),
        "anthropic" => {
            let key = load_api_key_for_provider("anthropic").unwrap_or_default();
            if !key.is_empty() {
                return Ok(std::sync::Arc::new(AnthropicProvider::new(
                    resolve_anthropic_config(user, key),
                )));
            }
            if !user.ai.local_base_url.is_empty() && !user.ai.local_model.is_empty() {
                tracing::info!(
                    target: "ai",
                    "Agent: no BYOK key configured; falling back to local Ollama"
                );
                return Ok(std::sync::Arc::new(OpenAiCompatProvider::new(
                    OpenAiCompatConfig {
                        base_url: user.ai.local_base_url.clone(),
                        api_key: "ollama".into(),
                        model: user.ai.local_model.clone(),
                    },
                )));
            }
            if let Some(reason) = cloud_provider_blocked_reason_for(user) {
                return Err(photonix_ai::AiError::Failed(reason));
            }
            Err(photonix_ai::AiError::Failed(
                "No API key configured for cloud AI provider".into(),
            ))
        }
        "platform" | "deepseek" | "openai" | "openai_compat" => {
            if ai.provider != "platform" {
                let key = load_api_key_for_provider(&ai.provider).unwrap_or_default();
                if !key.is_empty() {
                    return Ok(std::sync::Arc::new(OpenAiCompatProvider::new(
                        resolve_openai_compat_config(user, key),
                    )));
                }
            }
            // No BYOK key — try to fall back to local Ollama if configured.
            if !user.ai.local_base_url.is_empty() && !user.ai.local_model.is_empty() {
                tracing::info!(
                    target: "ai",
                    "Agent: no BYOK key configured; falling back to local Ollama"
                );
                return Ok(std::sync::Arc::new(OpenAiCompatProvider::new(
                    OpenAiCompatConfig {
                        base_url: user.ai.local_base_url.clone(),
                        api_key: "ollama".into(),
                        model: user.ai.local_model.clone(),
                    },
                )));
            }
            if let Some(reason) = cloud_provider_blocked_reason_for(user) {
                return Err(photonix_ai::AiError::Failed(reason));
            }
            Err(photonix_ai::AiError::Failed(
                "No API key configured for cloud AI provider".into(),
            ))
        }
        other => Err(photonix_ai::AiError::Failed(format!(
            "Unsupported AI provider for Agent: {other}"
        ))),
    }
}

fn local_ollama_config(user: &UserSettings) -> OllamaConfig {
    OllamaConfig {
        base_url: user.ai.local_base_url.clone(),
        model: user.ai.local_model.clone(),
    }
}

pub fn resolve_anthropic_config(user: &UserSettings, api_key: String) -> AnthropicConfig {
    let base_url = if user.ai.base_url.contains("deepseek.com")
        || user.ai.base_url.contains("openai.com")
        || user.ai.base_url.trim().is_empty()
    {
        "https://api.anthropic.com".into()
    } else {
        user.ai.base_url.clone()
    };
    let model = if user.ai.model.starts_with("deepseek-")
        || user.ai.model.starts_with("gpt-")
        || user.ai.model.is_empty()
    {
        "claude-sonnet-4-20250514".into()
    } else {
        user.ai.model.clone()
    };
    AnthropicConfig {
        base_url,
        api_key,
        model,
    }
}

pub fn resolve_openai_compat_config(user: &UserSettings, api_key: String) -> OpenAiCompatConfig {
    match user.ai.provider.as_str() {
        "deepseek" => {
            let base_url =
                if user.ai.base_url.contains("openai.com") || user.ai.base_url.trim().is_empty() {
                    "https://api.deepseek.com".into()
                } else {
                    user.ai.base_url.clone()
                };
            let model = if user.ai.model.starts_with("gpt-") || user.ai.model.is_empty() {
                "deepseek-chat".into()
            } else {
                user.ai.model.clone()
            };
            OpenAiCompatConfig {
                base_url,
                api_key,
                model,
            }
        }
        "openai" | "openai_compat" => {
            let base_url = if user.ai.base_url.contains("deepseek.com")
                || user.ai.base_url.trim().is_empty()
            {
                "https://api.openai.com".into()
            } else {
                user.ai.base_url.clone()
            };
            let model = if user.ai.model.starts_with("deepseek-") || user.ai.model.is_empty() {
                "gpt-4o-mini".into()
            } else {
                user.ai.model.clone()
            };
            OpenAiCompatConfig {
                base_url,
                api_key,
                model,
            }
        }
        "ollama" | "local" => OpenAiCompatConfig {
            base_url: user.ai.local_base_url.clone(),
            api_key: "ollama".into(),
            model: user.ai.local_model.clone(),
        },
        _ => OpenAiCompatConfig {
            base_url: user.ai.base_url.clone(),
            api_key,
            model: user.ai.model.clone(),
        },
    }
}

pub fn orchestrator_from_user(user: &UserSettings) -> AiOrchestrator {
    let mut ai = user.ai.clone();
    ai.normalize();
    let custom = if ai.enabled && is_cloud_provider(&ai.provider) {
        app_host().build_cloud_llm_backend(user)
    } else {
        None
    };
    orchestrator_from_user_with_custom(user, custom)
}

pub fn orchestrator_from_user_with_custom(
    user: &UserSettings,
    custom: Option<Arc<dyn CustomLlmBackend>>,
) -> AiOrchestrator {
    let mut ai = user.ai.clone();
    ai.normalize();

    if !ai.enabled {
        return AiOrchestrator::with_provider(AiProviderKind::Mock);
    }

    if is_cloud_provider(&ai.provider) {
        if let Some(backend) = custom {
            return AiOrchestrator::with_provider(AiProviderKind::Custom(backend));
        }
    }

    match ai.provider.as_str() {
        "mock" | "off" => AiOrchestrator::with_provider(AiProviderKind::Mock),
        "ollama" | "local" => {
            AiOrchestrator::with_provider(AiProviderKind::Local(local_ollama_config(user)))
        }
        "anthropic" => {
            let key = load_api_key_for_provider("anthropic").unwrap_or_default();
            if !key.is_empty() {
                return AiOrchestrator::with_provider(AiProviderKind::Anthropic(
                    resolve_anthropic_config(user, key),
                ));
            }
            if !user.ai.local_base_url.is_empty() && !user.ai.local_model.is_empty() {
                tracing::info!(
                    target: "ai",
                    "No BYOK key configured; falling back to local Ollama"
                );
                return AiOrchestrator::with_provider(AiProviderKind::Local(
                    local_ollama_config(user),
                ));
            }
            if let Some(reason) = cloud_provider_blocked_reason_for(user) {
                return AiOrchestrator::with_provider(AiProviderKind::Unsupported(reason));
            }
            AiOrchestrator::with_provider(AiProviderKind::Unsupported(
                "No API key configured for cloud AI provider".into(),
            ))
        }
        "platform" | "openai" | "openai_compat" | "deepseek" => {
            if ai.provider != "platform" {
                let key = load_api_key_for_provider(&ai.provider).unwrap_or_default();
                if !key.is_empty() {
                    return AiOrchestrator::with_provider(AiProviderKind::OpenAiCompat(
                        resolve_openai_compat_config(user, key),
                    ));
                }
            }
            if !user.ai.local_base_url.is_empty() && !user.ai.local_model.is_empty() {
                tracing::info!(
                    target: "ai",
                    "No BYOK key configured; falling back to local Ollama"
                );
                return AiOrchestrator::with_provider(AiProviderKind::Local(
                    local_ollama_config(user),
                ));
            }
            if let Some(reason) = cloud_provider_blocked_reason_for(user) {
                return AiOrchestrator::with_provider(AiProviderKind::Unsupported(reason));
            }
            AiOrchestrator::with_provider(AiProviderKind::Unsupported(
                "No API key configured for cloud AI provider".into(),
            ))
        }
        other => AiOrchestrator::with_provider(AiProviderKind::Unsupported(other.to_string())),
    }
}

#[allow(dead_code)]
pub fn completion_from_settings() -> Option<CompletionService> {
    photonix_settings::with_user_settings(completion_from_user)
}

pub fn completion_from_settings_or_explicit() -> Option<CompletionService> {
    photonix_settings::with_user_settings(|user| {
        completion_from_user(user).or_else(|| {
            let mut user_copy = user.clone();
            user_copy.ai.ghost_completion = true;
            completion_from_user(&user_copy)
        })
    })
}

pub fn format_ai_error(err: &photonix_ai::AiError) -> String {
    match err {
        photonix_ai::AiError::CreditsExhausted(code) => {
            if code == "ANONYMOUS_DAILY_QUOTA_EXHAUSTED" {
                photonix_i18n::t_or(
                    "error.ai.anonymous_daily_quota_exhausted",
                    "Cloud AI daily quota exhausted. Use a configured BYOK API key or Ollama.",
                )
            } else if code == "ANONYMOUS_DAYS_EXHAUSTED" {
                photonix_i18n::t_or(
                    "error.ai.anonymous_days_exhausted",
                    "Cloud AI trial days exhausted. Use a configured BYOK API key or Ollama.",
                )
            } else {
                photonix_i18n::t_or(
                    "license.credits_exhausted",
                    "Cloud AI quota exhausted. Local and BYOK providers continue to work normally.",
                )
            }
        }
        photonix_ai::AiError::Cancelled => photonix_i18n::t("status.ai_cancelled"),
        other => format!("{}: {other}", photonix_i18n::t("error.chat_failed")),
    }
}

pub fn format_ai_rewrite_error(err: &photonix_ai::AiError) -> String {
    match err {
        photonix_ai::AiError::CreditsExhausted(_) => photonix_i18n::t_or(
            "license.credits_exhausted",
            "Cloud AI quota exhausted. Local and BYOK providers continue to work normally.",
        ),
        photonix_ai::AiError::Cancelled => photonix_i18n::t("status.ai_cancelled"),
        _ => photonix_i18n::t("error.ai_failed"),
    }
}

pub fn format_ghost_error(err: &photonix_ai::AiError) -> String {
    match err {
        photonix_ai::AiError::CreditsExhausted(_) => photonix_i18n::t_or(
            "license.credits_exhausted",
            "Cloud AI quota exhausted. Local and BYOK providers continue to work normally.",
        ),
        photonix_ai::AiError::Cancelled => photonix_i18n::t("status.ghost_cancelled"),
        _ => photonix_i18n::t("status.ghost_failed"),
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CompletionRoute {
    None,
    Mock,
    Local,
    HostCloud,
    Byok,
}

pub fn resolve_completion_route(
    provider: &str,
    follow_main_disabled: bool,
    host_cloud_available: bool,
    cloud_blocked: bool,
    has_api_key: bool,
) -> CompletionRoute {
    if host_cloud_available && !matches!(provider, "mock" | "off") {
        return CompletionRoute::HostCloud;
    }
    match provider {
        "mock" => CompletionRoute::Mock,
        "ollama" | "local" => CompletionRoute::Local,
        "deepseek" | "openai" | "anthropic" | "openai_compat" => {
            if follow_main_disabled {
                return CompletionRoute::None;
            }
            if cloud_blocked || !has_api_key {
                return CompletionRoute::None;
            }
            CompletionRoute::Byok
        }
        _ => CompletionRoute::None,
    }
}

pub fn completion_from_user(user: &UserSettings) -> Option<CompletionService> {
    if !user.ai.ghost_completion {
        return None;
    }
    match completion_route_from_user(user) {
        CompletionRoute::None => None,
        CompletionRoute::Mock => Some(CompletionService::mock()),
        CompletionRoute::HostCloud => app_host()
            .build_cloud_infill_backend(user)
            .map(CompletionService::custom),
        CompletionRoute::Local | CompletionRoute::Byok => {
            let mut ai = user.ai.clone();
            ai.normalize();
            let provider = if ai.completion_follow_main || ai.completion_provider.is_empty() {
                ai.provider.clone()
            } else {
                ai.completion_provider.clone()
            };
            if provider == "anthropic" {
                let key = load_api_key_for_provider("anthropic")?;
                if key.is_empty() {
                    return None;
                }
                let cfg = if ai.completion_follow_main {
                    resolve_anthropic_config(user, key)
                } else {
                    AnthropicConfig {
                        base_url: if ai.completion_base_url.trim().is_empty() {
                            "https://api.anthropic.com".into()
                        } else {
                            ai.completion_base_url.clone()
                        },
                        api_key: key,
                        model: if ai.completion_model.trim().is_empty() {
                            "claude-sonnet-4-20250514".into()
                        } else {
                            ai.completion_model.clone()
                        },
                    }
                };
                return Some(CompletionService::custom(Arc::new(AnthropicProvider::new(
                    cfg,
                ))));
            }
            let config = completion_endpoint_from_user(user)?;
            if config.base_url.starts_with("mock://") || config.model == "mock" {
                Some(CompletionService::mock())
            } else {
                Some(CompletionService::new(config))
            }
        }
    }
}

fn completion_route_from_user(user: &UserSettings) -> CompletionRoute {
    let mut ai = user.ai.clone();
    ai.normalize();
    let provider = if ai.completion_follow_main || ai.completion_provider.is_empty() {
        ai.provider.clone()
    } else {
        ai.completion_provider.clone()
    };
    let follow_main_disabled = ai.completion_follow_main && !ai.enabled;
    let key = load_api_key_for_provider(&provider).unwrap_or_default();
    resolve_completion_route(
        &provider,
        follow_main_disabled,
        app_host().build_cloud_infill_backend(user).is_some(),
        cloud_provider_blocked_reason_for(user).is_some(),
        !key.is_empty(),
    )
}

/// Resolve OpenAI-compatible config for Tab completion (independent of chat when configured).
/// When the user is subscribed this returns `None` — callers must use Platform infill instead.
pub fn completion_endpoint_from_user(user: &UserSettings) -> Option<OpenAiCompatConfig> {
    let mut ai = user.ai.clone();
    ai.normalize();

    let provider = if ai.completion_follow_main || ai.completion_provider.is_empty() {
        ai.provider.clone()
    } else {
        ai.completion_provider.clone()
    };

    match provider.as_str() {
        "mock" => Some(OpenAiCompatConfig {
            base_url: "mock://".into(),
            api_key: String::new(),
            model: "mock".into(),
        }),
        "ollama" | "local" => {
            let base_url = if ai.completion_follow_main || ai.completion_base_url.is_empty() {
                ai.local_base_url.clone()
            } else {
                ai.completion_base_url.clone()
            };
            let model = if ai.completion_follow_main || ai.completion_model.is_empty() {
                ai.local_model.clone()
            } else {
                ai.completion_model.clone()
            };
            Some(OpenAiCompatConfig {
                base_url,
                api_key: "ollama".into(),
                model,
            })
        }
        "deepseek" | "openai" | "openai_compat" => {
            if ai.completion_follow_main && !ai.enabled {
                return None;
            }
            if cloud_provider_blocked_reason_for(user).is_some() {
                return None;
            }
            let key = load_api_key_for_provider(&provider)?;
            if key.is_empty() {
                return None;
            }
            Some(resolve_completion_openai_config(user, &provider, &ai, key))
        }
        _ => None,
    }
}

fn resolve_completion_openai_config(
    user: &UserSettings,
    provider: &str,
    ai: &photonix_settings::AiSettings,
    api_key: String,
) -> OpenAiCompatConfig {
    if ai.completion_follow_main {
        return resolve_openai_compat_config(user, api_key);
    }
    let base_url = if ai.completion_base_url.is_empty() {
        match provider {
            "deepseek" => "https://api.deepseek.com".into(),
            _ => "https://api.openai.com".into(),
        }
    } else {
        ai.completion_base_url.clone()
    };
    let model = if ai.completion_model.is_empty() {
        match provider {
            "deepseek" => "deepseek-chat".into(),
            _ => "gpt-4o-mini".into(),
        }
    } else {
        ai.completion_model.clone()
    };
    OpenAiCompatConfig {
        base_url,
        api_key,
        model,
    }
}

pub fn save_api_key_for_provider(provider: &str, key: &str) -> Result<(), std::io::Error> {
    let dir = user_config_dir()
        .ok_or_else(|| std::io::Error::new(std::io::ErrorKind::NotFound, "config dir missing"))?;
    std::fs::create_dir_all(&dir)?;
    let path = dir.join("secrets.toml");
    let mut table: toml::Table = if path.exists() {
        std::fs::read_to_string(&path)
            .ok()
            .and_then(|t| t.parse().ok())
            .unwrap_or_default()
    } else {
        toml::Table::new()
    };
    let field = match provider {
        "openai" | "openai_compat" => "openai_api_key",
        "anthropic" => "anthropic_api_key",
        _ => "deepseek_api_key",
    };
    table.insert(field.into(), toml::Value::String(key.trim().to_string()));
    let mut out = String::new();
    for (k, v) in &table {
        if let Some(s) = v.as_str() {
            out.push_str(&format!("{k} = {s:?}\n"));
        }
    }
    std::fs::write(path, out)
}

pub fn masked_api_key_for(provider: &str, pending: Option<&str>) -> String {
    let key = pending
        .filter(|k| !k.is_empty())
        .map(str::to_string)
        .or_else(|| load_api_key_for_provider(provider));
    match key {
        Some(k) if !k.is_empty() => {
            let visible = k.len().min(4);
            format!("{}***", &k[k.len().saturating_sub(visible)..])
        }
        _ => String::new(),
    }
}

pub fn load_api_key_for_provider(provider: &str) -> Option<String> {
    if provider == "deepseek" {
        if provider == "anthropic" {
        if let Ok(key) = std::env::var("ANTHROPIC_API_KEY") {
            if !key.is_empty() {
                return Some(key);
            }
        }
    }
    if let Ok(key) = std::env::var("DEEPSEEK_API_KEY") {
            if !key.is_empty() {
                return Some(key);
            }
        }
    }
    if provider == "openai" || provider == "openai_compat" {
        if let Ok(key) = std::env::var("OPENAI_API_KEY") {
            if !key.is_empty() {
                return Some(key);
            }
        }
    }
    if provider == "anthropic" {
        if let Ok(key) = std::env::var("ANTHROPIC_API_KEY") {
            if !key.is_empty() {
                return Some(key);
            }
        }
    }
    if let Ok(key) = std::env::var("DEEPSEEK_API_KEY") {
        if !key.is_empty() {
            return Some(key);
        }
    }
    if let Ok(key) = std::env::var("OPENAI_API_KEY") {
        if !key.is_empty() {
            return Some(key);
        }
    }
    let dir = user_config_dir()?;
    let path = dir.join("secrets.toml");
    let text = std::fs::read_to_string(&path)
        .or_else(|_| -> Result<String, std::io::Error> {
            let bak = dir.join("secrets.toml.bak");
            let content = std::fs::read_to_string(&bak)?;
            let _ = std::fs::write(&path, &content);
            Ok(content)
        })
        .ok()?;
    let table: toml::Table = text.parse().ok()?;
    let field = match provider {
        "openai" | "openai_compat" => "openai_api_key",
        "anthropic" => "anthropic_api_key",
        _ => "deepseek_api_key",
    };
    table
        .get(field)
        .and_then(|v| v.as_str())
        .map(str::to_string)
        .or_else(|| {
            if provider == "anthropic" {
                return None;
            }
            table
                .get("deepseek_api_key")
                .or_else(|| table.get("openai_api_key"))
                .and_then(|v| v.as_str())
                .map(str::to_string)
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use photonix_settings::UserSettings;
    use std::sync::{Mutex, MutexGuard};

    static ENV_LOCK: Mutex<()> = Mutex::new(());

    fn env_lock() -> MutexGuard<'static, ()> {
        ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner())
    }

    #[test]
    fn masked_api_key_for_pending_keeps_suffix() {
        assert_eq!(masked_api_key_for("deepseek", Some("abcd1234")), "1234***");
    }

    struct EnvGuard {
        key: &'static str,
        prior: Option<String>,
    }

    impl EnvGuard {
        fn set(key: &'static str, value: impl AsRef<str>) -> Self {
            let prior = std::env::var(key).ok();
            std::env::set_var(key, value.as_ref());
            Self { key, prior }
        }

        fn unset(key: &'static str) -> Self {
            let prior = std::env::var(key).ok();
            std::env::remove_var(key);
            Self { key, prior }
        }
    }

    impl Drop for EnvGuard {
        fn drop(&mut self) {
            match &self.prior {
                Some(v) => std::env::set_var(self.key, v),
                None => std::env::remove_var(self.key),
            }
        }
    }

    #[test]
    fn deepseek_mismatched_openai_url_is_corrected() {
        let mut user = UserSettings::default();
        user.ai.provider = "deepseek".into();
        user.ai.base_url = "https://api.openai.com".into();
        user.ai.model = "gpt-4o-mini".into();
        let cfg = resolve_openai_compat_config(&user, "sk-test".into());
        assert_eq!(cfg.base_url, "https://api.deepseek.com");
        assert_eq!(cfg.model, "deepseek-chat");
    }

    #[test]
    fn completion_disabled_when_ghost_off_even_if_ai_enabled() {
        let mut user = UserSettings::default();
        user.ai.enabled = true;
        user.ai.ghost_completion = false;
        assert!(completion_from_user(&user).is_none());
    }

    #[test]
    fn completion_enabled_when_ghost_on_without_main_ai() {
        let mut user = UserSettings::default();
        user.ai.enabled = false;
        user.ai.ghost_completion = true;
        user.ai.provider = "ollama".into();
        assert!(completion_from_user(&user).is_some());
    }

    #[test]
    fn completion_separate_ollama_when_follow_main_off() {
        let mut user = UserSettings::default();
        user.ai.ghost_completion = true;
        user.ai.provider = "deepseek".into();
        user.ai.completion_follow_main = false;
        user.ai.completion_provider = "ollama".into();
        user.ai.completion_model = "qwen2.5".into();
        let cfg = completion_endpoint_from_user(&user).unwrap();
        assert_eq!(cfg.model, "qwen2.5");
        assert_eq!(cfg.api_key, "ollama");
    }

    #[test]
    fn completion_enabled_for_local_ollama() {
        let mut user = UserSettings::default();
        user.ai.enabled = true;
        user.ai.ghost_completion = true;
        user.ai.provider = "ollama".into();
        assert!(completion_from_user(&user).is_some());
    }

    #[test]
    fn mock_provider_rejects_agent_tools() {
        let mut user = UserSettings::default();
        user.ai.provider = "mock".into();
        match agent_provider_from_user(&user) {
            Err(photonix_ai::AiError::ToolsUnsupported(_)) => {}
            Err(other) => panic!("unexpected error: {other}"),
            Ok(_) => panic!("mock cannot run agent"),
        }
    }

    #[test]
    fn unknown_provider_is_unsupported_not_mock() {
        let mut user = UserSettings::default();
        user.ai.enabled = true;
        user.ai.provider = "bogus".into();
        let orch = orchestrator_from_user(&user);
        let rt = tokio::runtime::Runtime::new().unwrap();
        let cancel = std::sync::atomic::AtomicBool::new(false);
        let err = rt
            .block_on(orch.consult(&[], &cancel))
            .expect_err("bogus provider should fail");
        assert!(matches!(err, photonix_ai::AiError::Failed(_)));
    }

    #[test]
    fn legacy_local_enabled_normalizes_to_ollama_provider() {
        let mut user = UserSettings::default();
        user.ai.local_enabled = true;
        user.ai.provider = "deepseek".into();
        user.ai.normalize();
        assert_eq!(user.ai.provider, "ollama");
        assert!(!user.ai.local_enabled);
        assert!(user.ai.uses_local());
    }

    #[test]
    fn completion_enabled_for_deepseek_with_api_key() {
        let _lock = env_lock();
        let _key = EnvGuard::set("DEEPSEEK_API_KEY", "test-key");
        let mut user = UserSettings::default();
        user.ai.enabled = true;
        user.ai.ghost_completion = true;
        user.ai.provider = "deepseek".into();
        assert!(completion_from_user(&user).is_some());
    }

    #[test]
    fn save_api_key_for_provider_merges_both_keys() {
        let _lock = env_lock();
        let temp = tempfile::tempdir().unwrap();
        let _portable = EnvGuard::set("PHOTONIX_PORTABLE", temp.path().to_string_lossy().as_ref());
        let _deepseek_env = EnvGuard::unset("DEEPSEEK_API_KEY");
        let _openai_env = EnvGuard::unset("OPENAI_API_KEY");
        let dir = user_config_dir().expect("portable config dir");
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("secrets.toml");
        save_api_key_for_provider("deepseek", "sk-deepseek-test").unwrap();
        save_api_key_for_provider("openai", "sk-openai-test").unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains("deepseek_api_key"));
        assert!(text.contains("openai_api_key"));
        assert!(
            load_api_key_for_provider("deepseek")
                .unwrap()
                .contains("deepseek"),
            "secrets.toml must win when DEEPSEEK_API_KEY is unset"
        );
        assert!(
            load_api_key_for_provider("openai")
                .unwrap()
                .contains("openai"),
            "secrets.toml must win when OPENAI_API_KEY is unset"
        );
    }

    #[test]
    fn ghost_off_still_allows_rewrite() {
        use photonix_ai::RewriteRequest;

        let mut user = UserSettings::default();
        user.ai.enabled = true;
        user.ai.ghost_completion = false;
        user.ai.provider = "mock".into();
        assert!(completion_from_user(&user).is_none());
        let orch = orchestrator_from_user(&user);
        let rt = tokio::runtime::Runtime::new().unwrap();
        let cancel = std::sync::atomic::AtomicBool::new(false);
        let partials = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let partials_clone = partials.clone();
        let result = rt.block_on(orch.stream_rewrite_selection(
            RewriteRequest {
                selection: "hello world".into(),
                instruction: "polish".into(),
                context_prefix: String::new(),
            },
            0..5,
            &cancel,
            move |p| partials_clone.lock().unwrap().push(p.to_string()),
        ));
        let rewrite = result.expect("mock rewrite should succeed");
        assert!(!rewrite.replacement.is_empty());
        assert!(!partials.lock().unwrap().is_empty());
    }

    #[test]
    fn completion_mock_uses_mock_backend() {
        let mut user = UserSettings::default();
        user.ai.ghost_completion = true;
        user.ai.provider = "mock".into();
        let service = completion_from_user(&user).expect("mock completion");
        let rt = tokio::runtime::Runtime::new().unwrap();
        let cancel = std::sync::atomic::AtomicBool::new(false);
        let pack = photonix_ai::CompletionPack {
            prefix: "say ".into(),
            suffix: " tail".into(),
            line_prefix: String::new(),
            language: photonix_core::LanguageHint::Plain,
            block_kind: photonix_ai::BlockKind::Sentence,
            heading_path: String::new(),
            style_suffix: String::new(),
            file_hint: String::new(),
            max_tokens: 32,
            few_shot: vec![],
            related_snippets: vec![],
            recent_reject: false,
            user_instruction: String::new(),
        };
        let partials = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let partials_clone = partials.clone();
        let text = rt
            .block_on(service.complete_pack(&pack, &cancel, "test", move |p| {
                partials_clone.lock().unwrap().push(p.to_string());
            }))
            .expect("mock infill");
        assert!(!text.is_empty());
        assert!(!partials.lock().unwrap().is_empty());
    }

    #[test]
    fn host_cloud_completion_route_overrides_vendor_key() {
        assert_eq!(
            resolve_completion_route("deepseek", false, true, false, true),
            CompletionRoute::HostCloud
        );
        assert_eq!(
            resolve_completion_route("openai", false, true, true, false),
            CompletionRoute::HostCloud
        );
        assert_eq!(
            resolve_completion_route("ollama", false, true, false, false),
            CompletionRoute::HostCloud
        );
    }

    #[test]
    fn unsubscribed_completion_uses_byok_or_none() {
        assert_eq!(
            resolve_completion_route("deepseek", false, false, false, true),
            CompletionRoute::Byok
        );
        assert_eq!(
            resolve_completion_route("deepseek", false, false, false, false),
            CompletionRoute::None
        );
        assert_eq!(
            resolve_completion_route("deepseek", false, false, true, true),
            CompletionRoute::None
        );
    }

    #[test]
    fn local_completion_route_without_subscription_stays_local() {
        assert_eq!(
            resolve_completion_route("ollama", false, false, false, false),
            CompletionRoute::Local
        );
    }

    #[test]
    fn local_and_mock_providers_never_prefer_host_cloud() {
        let user = UserSettings::default();
        assert!(!prefer_host_cloud_llm("ollama", &user));
        assert!(!prefer_host_cloud_llm("local", &user));
        assert!(!prefer_host_cloud_llm("mock", &user));
        assert!(!prefer_host_cloud_llm("off", &user));
        assert!(!prefer_host_cloud_llm("deepseek", &user));
    }

    struct DummyCustomBackend;
    #[photonix_ai::async_trait]
    impl photonix_ai::CustomLlmBackend for DummyCustomBackend {
        async fn stream_rewrite(
            &self,
            _request_id: &str,
            _selection: &str,
            _instruction: &str,
            _cancel: &std::sync::atomic::AtomicBool,
        ) -> Result<Vec<photonix_ai::AiChunk>, photonix_ai::AiError> {
            Ok(Vec::new())
        }

        async fn consult_stream(
            &self,
            _request_id: &str,
            _messages: &[photonix_ai::ConsultMessage],
            _cancel: &std::sync::atomic::AtomicBool,
            _on_partial: &mut (dyn for<'s> FnMut(&'s str) + Send),
        ) -> Result<String, photonix_ai::AiError> {
            Ok(String::new())
        }
    }

    #[test]
    fn orchestrator_prefers_custom_host_over_byok_when_available() {
        let _lock = env_lock();
        let temp = tempfile::tempdir().unwrap();
        let _portable = EnvGuard::set("PHOTONIX_PORTABLE", temp.path().to_string_lossy().as_ref());
        let _deepseek_env = EnvGuard::set("DEEPSEEK_API_KEY", "sk-my-byok-key");

        let mut user = UserSettings::default();
        user.ai.enabled = true;
        user.ai.provider = "deepseek".into();
        let orch = orchestrator_from_user_with_custom(&user, Some(Arc::new(DummyCustomBackend)));
        assert!(
            matches!(orch.kind(), photonix_ai::AiProviderKind::Custom(_)),
            "expected Custom host provider over BYOK, got {:?}",
            orch.kind()
        );
    }

    #[test]
    fn orchestrator_deepseek_with_local_ollama_fallback_when_no_key() {
        let _lock = env_lock();
        let temp = tempfile::tempdir().unwrap();
        let _portable = EnvGuard::set("PHOTONIX_PORTABLE", temp.path().to_string_lossy().as_ref());
        let _deepseek_env = EnvGuard::unset("DEEPSEEK_API_KEY");
        let _openai_env = EnvGuard::unset("OPENAI_API_KEY");

        let mut user = UserSettings::default();
        user.ai.enabled = true;
        user.ai.provider = "deepseek".into();
        user.ai.local_base_url = "http://localhost:11434".into();
        user.ai.local_model = "qwen2.5:7b".into();
        let orch = orchestrator_from_user_with_custom(&user, None);
        match orch.kind() {
            photonix_ai::AiProviderKind::Local(cfg) => {
                assert_eq!(cfg.base_url, "http://localhost:11434");
                assert_eq!(cfg.model, "qwen2.5:7b");
            }
            other => panic!("expected Local provider, got {:?}", other),
        }
    }

    #[test]
    fn orchestrator_deepseek_falls_back_to_byok_key_when_present() {
        let _lock = env_lock();
        let temp = tempfile::tempdir().unwrap();
        let _portable = EnvGuard::set("PHOTONIX_PORTABLE", temp.path().to_string_lossy().as_ref());
        let _deepseek_env = EnvGuard::set("DEEPSEEK_API_KEY", "sk-my-byok-key");

        let mut user = UserSettings::default();
        user.ai.enabled = true;
        user.ai.provider = "deepseek".into();
        // Even if local Ollama is configured, BYOK key takes precedence over Ollama!
        user.ai.local_base_url = "http://localhost:11434".into();
        user.ai.local_model = "qwen2.5:7b".into();
        let orch = orchestrator_from_user_with_custom(&user, None);
        match orch.kind() {
            photonix_ai::AiProviderKind::OpenAiCompat(cfg) => {
                assert_eq!(cfg.api_key, "sk-my-byok-key");
            }
            other => panic!("expected OpenAiCompat provider, got {:?}", other),
        }
    }

    #[test]
    fn orchestrator_deepseek_unsupported_when_neither_key_nor_ollama() {
        let _lock = env_lock();
        let temp = tempfile::tempdir().unwrap();
        let _portable = EnvGuard::set("PHOTONIX_PORTABLE", temp.path().to_string_lossy().as_ref());
        let _deepseek_env = EnvGuard::unset("DEEPSEEK_API_KEY");
        let _openai_env = EnvGuard::unset("OPENAI_API_KEY");

        let mut user = UserSettings::default();
        user.ai.enabled = true;
        user.ai.provider = "deepseek".into();
        user.ai.local_base_url = String::new();
        user.ai.local_model = String::new();
        let orch = orchestrator_from_user_with_custom(&user, None);
        match orch.kind() {
            photonix_ai::AiProviderKind::Unsupported(reason) => {
                assert!(
                    reason.contains("quota exhausted")
                        || reason.contains("API key")
                        || reason.contains("LICENSE")
                        || reason.contains("额度"),
                    "unexpected reason: {reason}"
                );
            }
            other => panic!("expected Unsupported provider, got {:?}", other),
        }
    }

    #[test]
    fn agent_provider_deepseek_with_local_ollama_fallback() {
        let _lock = env_lock();
        let temp = tempfile::tempdir().unwrap();
        let _portable = EnvGuard::set("PHOTONIX_PORTABLE", temp.path().to_string_lossy().as_ref());
        let _deepseek_env = EnvGuard::unset("DEEPSEEK_API_KEY");
        let _openai_env = EnvGuard::unset("OPENAI_API_KEY");

        let mut user = UserSettings::default();
        user.ai.enabled = true;
        user.ai.provider = "deepseek".into();
        user.ai.local_base_url = "http://localhost:11434".into();
        user.ai.local_model = "qwen2.5:7b".into();
        let agent = agent_provider_from_user_with_custom(&user, None);
        assert!(agent.is_ok(), "agent provider should succeed with local ollama fallback");
    }
}
