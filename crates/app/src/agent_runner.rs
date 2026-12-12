//! Run workspace agent turn from the app layer.

use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};

use photonix_ai::{
    build_system_prompt, default_ruleset, run_agent_turn, AgentEvent, AgentLoopConfig,
    AgentPromptContext, AgentProvider, AgentRunInput, AgentSession, PermissionAction,
    PermissionDecision, PermissionError, PermissionGate, PermissionRequest, SkillCatalog,
    ToolRegistry,
};
use photonix_settings::UserSettings;
use photonix_workspace::{format_for_ai, load_glossary, Workspace};

use crate::agent_doc_bridge::{AgentDocumentBridge, AgentLiveDocs};
use crate::agent_host::WorkspaceToolHost;
use crate::agent_permissions;
use crate::agent_session_store;
use crate::ai_style::chat_system_suffix;

#[derive(Debug, Clone)]
pub enum AgentUiEvent {
    /// Incremental text chunk from the model; append it to the assistant bubble.
    TextDelta {
        text: String,
    },
    ThinkingDelta {
        text: String,
    },
    ThinkingComplete,
    ToolStart {
        id: String,
        name: String,
        args: String,
    },
    ToolEnd {
        id: String,
        title: String,
        output: String,
        ok: bool,
    },
    FileTouched {
        path: String,
    },
    Done {
        text: String,
        file_diffs: Vec<crate::chat_panel::FileDiffStats>,
    },
    Error {
        message: String,
    },
}

pub struct AgentChatContext {
    pub workspace: Workspace,
    pub user_settings: UserSettings,
    /// Workspace-relative or display paths of open documents.
    pub open_files: Vec<String>,
    pub provider: Arc<dyn AgentProvider + Send + Sync>,
    pub session: Arc<Mutex<AgentSession>>,
    pub gate: PermissionGate,
    pub registry: ToolRegistry,
    pub skills: SkillCatalog,
    pub doc_bridge: Arc<Mutex<AgentDocumentBridge>>,
    pub live_docs: Arc<Mutex<AgentLiveDocs>>,
}

fn build_permission_gate(user: &UserSettings, workspace_id: &str) -> PermissionGate {
    let mut base = default_ruleset();
    if !user.ai.agent_auto_allow_read {
        for rule in &mut base {
            if rule.permission == "read" && rule.pattern == "*" {
                rule.action = PermissionAction::Ask;
            }
        }
    }
    let gate = PermissionGate::new(base);
    gate.load_remembered(&agent_permissions::load_for_workspace(workspace_id));
    gate
}

impl AgentChatContext {
    pub fn new(workspace: Workspace, user_settings: UserSettings) -> Self {
        let session = agent_session_store::load_session(&workspace);
        Self::new_with_session(workspace, user_settings, Arc::new(Mutex::new(session)))
    }

    pub fn new_with_session(
        workspace: Workspace,
        user_settings: UserSettings,
        session: Arc<Mutex<AgentSession>>,
    ) -> Self {
        let workspace_id = workspace.id.0.clone();
        let user_skills =
            photonix_settings::user_config_dir().map(|d| d.join("photonix").join("skills"));
        let skills = SkillCatalog::load(
            Some(workspace.root.as_path()),
            user_skills.as_deref().filter(|p| p.is_dir()),
        );
        let provider = crate::ai_config::agent_provider_from_settings().unwrap_or_else(|_| {
            Arc::new(photonix_ai::OpenAiCompatProvider::new(
                photonix_ai::OpenAiCompatConfig {
                    base_url: "mock://".into(),
                    api_key: String::new(),
                    model: "mock".into(),
                },
            ))
        });
        let doc_bridge = AgentDocumentBridge::new_shared();
        let live_docs = Arc::new(Mutex::new(AgentLiveDocs::default()));
        if let Ok(mut bridge) = doc_bridge.lock() {
            bridge.set_live_docs(live_docs.clone());
        }
        Self {
            gate: build_permission_gate(&user_settings, &workspace_id),
            workspace,
            user_settings,
            open_files: Vec::new(),
            provider,
            session,
            registry: ToolRegistry::workspace_default(),
            skills,
            doc_bridge,
            live_docs,
        }
    }

    pub fn reload_skills(&mut self) {
        let user_skills =
            photonix_settings::user_config_dir().map(|d| d.join("photonix").join("skills"));
        self.skills = SkillCatalog::load(
            Some(self.workspace.root.as_path()),
            user_skills.as_deref().filter(|p| p.is_dir()),
        );
    }

    pub fn refresh_provider(&mut self) {
        if let Ok(p) = crate::ai_config::agent_provider_from_settings() {
            self.provider = p;
        }
    }

    pub fn persist_permissions(&self) {
        agent_permissions::save_gate(&self.workspace.id.0, &self.gate);
    }

    pub fn persist_session(&self) {
        if let Ok(guard) = self.session.lock() {
            agent_session_store::save_session(&self.workspace, &guard);
        }
    }

    pub fn clear_session(&self) {
        if let Ok(mut guard) = self.session.lock() {
            guard.messages.clear();
        }
        agent_session_store::clear_session(&self.workspace);
    }

    pub fn system_prompt_for(
        &self,
        workspace: &Workspace,
        open_files: &[String],
        active_document: Option<&str>,
    ) -> String {
        let glossary = load_glossary(&workspace.root);
        let glossary_text = format_for_ai(&glossary);
        let listing = crate::agent_workspace::top_level_listing(&workspace.root, 48);
        let now = time::OffsetDateTime::now_local()
            .unwrap_or_else(|_| time::OffsetDateTime::now_utc())
            .date()
            .to_string();
        let mut prompt = build_system_prompt(&AgentPromptContext {
            workspace: Some(workspace),
            glossary: if glossary_text.is_empty() {
                None
            } else {
                Some(glossary_text)
            },
            style_suffix: {
                let s = chat_system_suffix(Some(workspace.root.as_path()));
                if s.is_empty() {
                    None
                } else {
                    Some(s)
                }
            },
            skills: &self.skills,
            workspace_listing: if listing.is_empty() {
                None
            } else {
                Some(listing.as_str())
            },
            open_files,
            active_document,
            platform: std::env::consts::OS,
            date: &now,
            tools_enabled: self.user_settings.ai.agent_enabled,
        });
        prompt.push_str("\n\n");
        prompt.push_str(&crate::agent_workspace::agent_ui_locale_hint());
        prompt
    }
}

fn is_mutating_tool(name: &str) -> bool {
    matches!(name, "write" | "edit" | "delete")
}

fn path_from_tool_args(name: &str, args: &serde_json::Value) -> Option<String> {
    if is_mutating_tool(name) {
        return args
            .get("path")
            .or_else(|| args.get("file_path"))
            .or_else(|| args.get("file"))
            .or_else(|| args.get("filepath"))
            .and_then(|v| v.as_str())
            .map(str::to_string);
    }
    None
}

pub async fn run_agent_chat(
    ctx: &AgentChatContext,
    workspace: &photonix_workspace::Workspace,
    open_files: &[String],
    active_document: Option<String>,
    user_message: String,
    cancel: &AtomicBool,
    mut on_ui: impl FnMut(AgentUiEvent) + Send,
    ask: &(dyn Fn(PermissionRequest) -> Result<PermissionDecision, PermissionError> + Send + Sync),
) -> Result<String, photonix_ai::AiError> {
    let mut provider = crate::ai_config::agent_provider_from_settings()?;
    let host = WorkspaceToolHost::with_doc_bridge(workspace.clone(), ctx.doc_bridge.clone());
    let max_steps = ctx.user_settings.ai.agent_max_steps;
    let system_prompt = ctx.system_prompt_for(workspace, open_files, active_document.as_deref());
    let workspace_id = workspace.id.0.clone();
    let user_message = crate::agent_workspace::enrich_user_message_for_agent(
        &user_message,
        &workspace.root,
        active_document.as_deref(),
    );

    // Always supply ctx.registry so that workspace tools (read, edit, write, etc.)
    // are recognized and executed properly without failing with "unknown tool".
    let registry = &ctx.registry;

    let mut attempt = 0;
    let result = loop {
        let res = run_agent_turn(
            AgentRunInput {
                user_message: user_message.clone(),
                session: ctx.session.clone(),
                system_prompt: system_prompt.clone(),
                registry,
                gate: &ctx.gate,
                host: &host,
                skills: &ctx.skills,
                provider: provider.as_ref(),
                cancel,
                config: AgentLoopConfig { max_steps },
                ask,
                workspace_id: Some(workspace_id.clone()),
            },
            |ev| match ev {
                AgentEvent::TextDelta { text } => on_ui(AgentUiEvent::TextDelta { text }),
                AgentEvent::ThinkingDelta { text } => on_ui(AgentUiEvent::ThinkingDelta { text }),
                AgentEvent::ThinkingComplete => on_ui(AgentUiEvent::ThinkingComplete),
                AgentEvent::ToolStart { id, name, args, .. } => {
                    let args_str = args.to_string();
                    if let Some(path) = path_from_tool_args(&name, &args) {
                        on_ui(AgentUiEvent::FileTouched { path });
                    }
                    on_ui(AgentUiEvent::ToolStart {
                        id,
                        name,
                        args: args_str,
                    });
                }
                AgentEvent::ToolEnd {
                    id,
                    title,
                    output,
                    ok,
                    ..
                } => on_ui(AgentUiEvent::ToolEnd {
                    id,
                    title,
                    output,
                    ok,
                }),
                AgentEvent::PermissionNeeded { .. }
                | AgentEvent::StepFinished { .. }
                | AgentEvent::Error { .. } => {}
            },
        )
        .await;

        if let Err(ref e) = res {
            let err_str = e.to_string();
            let is_401 = err_str.contains("HTTP 401") || err_str.contains("Authentication required");
            let is_credits = matches!(e, photonix_ai::AiError::CreditsExhausted(_))
                || err_str.contains("credits exhausted")
                || err_str.contains("QUOTA_EXHAUSTED");

            if is_401 && attempt < 2 {
                attempt += 1;
                tracing::warn!(
                    target: "agent_runner",
                    attempt,
                    "Authentication 401 encountered, refreshing session and retrying agent turn..."
                );
                let refreshed = crate::host::app_host().refresh_session_on_401();
                if !refreshed {
                    break res;
                }
                if let Ok(mut s) = ctx.session.lock() {
                    if s.messages.last().map(|m| m.role == "user" && m.content.as_deref() == Some(&user_message)).unwrap_or(false) {
                        s.messages.pop();
                    }
                }
                if let Ok(new_provider) = crate::ai_config::agent_provider_from_settings() {
                    provider = new_provider;
                    continue;
                }
            } else if is_credits && attempt < 2 {
                attempt += 1;
                let code = match e {
                    photonix_ai::AiError::CreditsExhausted(c) => c.as_str(),
                    _ => "ANONYMOUS_DAILY_QUOTA_EXHAUSTED",
                };
                tracing::warn!(
                    target: "agent_runner",
                    attempt,
                    code,
                    "Platform credits exhausted, marking quota exhausted and checking BYOK fallback..."
                );
                crate::host::app_host().mark_quota_exhausted(code);
                let has_fallback = photonix_settings::with_user_settings(|user| {
                    let mut ai = user.ai.clone();
                    ai.normalize();
                    crate::ai_config::load_api_key_for_provider(&ai.provider)
                        .map(|k| !k.trim().is_empty())
                        .unwrap_or(false)
                        || (!user.ai.local_base_url.is_empty() && !user.ai.local_model.is_empty())
                });
                if has_fallback {
                    if let Ok(mut s) = ctx.session.lock() {
                        if s.messages.last().map(|m| m.role == "user" && m.content.as_deref() == Some(&user_message)).unwrap_or(false) {
                            s.messages.pop();
                        }
                    }
                    if let Ok(new_provider) = crate::ai_config::agent_provider_from_settings() {
                        provider = new_provider;
                        continue;
                    }
                }
            }
        }
        break res;
    };

    let turn_diffs = host.calculate_turn_cumulative_diffs();
    match result {
        Ok(r) => {
            on_ui(AgentUiEvent::Done {
                text: r.final_text.clone(),
                file_diffs: turn_diffs,
            });
            Ok(r.final_text)
        }
        Err(e) => {
            on_ui(AgentUiEvent::Error {
                message: crate::ai_config::format_ai_error(&e),
            });
            Err(e)
        }
    }
}
