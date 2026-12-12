//! Agent execution loop.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use tracing::{info, instrument};
use uuid::Uuid;

use crate::agent::{AgentEvent, AgentMessage, AgentSession, StopReason};
use crate::permission::{PermissionError, PermissionGate, PermissionRequest};
use crate::provider::AiError;
use crate::skill::SkillCatalog;
use crate::tools::host::ToolHost;
use crate::tools::{PermissionDecision, ToolCtx, ToolError, ToolRegistry};
use crate::AgentProvider;

pub struct AgentLoopConfig {
    pub max_steps: u32,
}

impl Default for AgentLoopConfig {
    fn default() -> Self {
        Self { max_steps: 24 }
    }
}

pub struct AgentRunInput<'a> {
    pub user_message: String,
    pub session: Arc<Mutex<AgentSession>>,
    pub system_prompt: String,
    pub registry: &'a ToolRegistry,
    pub gate: &'a PermissionGate,
    pub host: &'a dyn ToolHost,
    pub skills: &'a SkillCatalog,
    pub provider: &'a dyn AgentProvider,
    pub cancel: &'a AtomicBool,
    pub config: AgentLoopConfig,
    pub ask: &'a (dyn Fn(PermissionRequest) -> Result<PermissionDecision, PermissionError>
             + Send
             + Sync),
    pub workspace_id: Option<String>,
}

#[derive(Debug)]
pub struct AgentRunResult {
    pub final_text: String,
    pub reason: StopReason,
    pub request_id: String,
}

#[instrument(skip(input, on_event))]
pub async fn run_agent_turn<F>(
    input: AgentRunInput<'_>,
    on_event: F,
) -> Result<AgentRunResult, AiError>
where
    F: FnMut(AgentEvent) + Send,
{
    // The provider callback runs inside a `Send` future, so share the UI sink
    // behind a mutex and forward each delta immediately. This is what makes
    // agent responses appear progressively instead of only after the step ends.
    let on_event = Arc::new(Mutex::new(on_event));
    macro_rules! emit {
        ($event:expr) => {
            if let Ok(mut cb) = on_event.lock() {
                cb($event);
            }
        };
    }
    let request_id = Uuid::new_v4().to_string();
    info!(
        target: "ai.agent",
        op = "ai.agent",
        phase = "start",
        %request_id,
        workspace_id = ?input.workspace_id,
        "agent turn started"
    );

    {
        let mut session = input.session.lock().expect("agent session lock");
        session.upsert_system(input.system_prompt.clone());
        session.sanitize_tool_history();
        session.push(AgentMessage::user(input.user_message));
    }

    let mut final_text = String::new();
    let mut recent_tool_calls: Vec<String> = Vec::new();

    for step in 1..=input.config.max_steps {
        if input.cancel.load(Ordering::Relaxed) {
            emit!(AgentEvent::StepFinished {
                reason: StopReason::Cancelled,
            });
            return Err(AiError::Cancelled);
        }

        let messages = input
            .session
            .lock()
            .expect("agent session lock")
            .messages
            .clone();
        let specs = input.registry.specs();
        let sink = Arc::clone(&on_event);

        let turn = match input
            .provider
            .complete_with_tools(
                &request_id,
                &messages,
                &specs,
                input.cancel,
                Box::new({
                    let sink = Arc::clone(&sink);
                    move |delta| {
                        if let Ok(mut cb) = sink.lock() {
                            cb(AgentEvent::TextDelta {
                                text: delta.to_string(),
                            });
                        }
                    }
                }),
                Box::new({
                    let sink = Arc::clone(&sink);
                    move |thought| {
                        if let Ok(mut cb) = sink.lock() {
                            cb(AgentEvent::ThinkingDelta {
                                text: thought.to_string(),
                            });
                        }
                    }
                }),
            )
            .await
        {
            Ok(turn) => turn,
            Err(err) => {
                tracing::error!(
                    target: "ai.agent",
                    op = "ai.agent",
                    phase = "fail",
                    %request_id,
                    error = %err,
                    "agent provider failed"
                );
                return Err(err);
            }
        };

        if !turn.tool_calls.is_empty() {
            emit!(AgentEvent::ThinkingComplete);
            input
                .session
                .lock()
                .expect("agent session lock")
                .push(AgentMessage::assistant_tools(
                    turn.content.clone(),
                    turn.tool_calls.clone(),
                ));

            for call in &turn.tool_calls {
                info!(
                    target: "ai.agent",
                    %request_id,
                    workspace_id = ?input.workspace_id,
                    tool = %call.name,
                    "tool call"
                );
                emit!(AgentEvent::ToolStart {
                    id: call.id.clone(),
                    name: call.name.clone(),
                    args: call.arguments.clone(),
                });

                let call_sig = format!("{}:{}", call.name, call.arguments);
                let consecutive_repeats = recent_tool_calls
                    .iter()
                    .rev()
                    .take_while(|s| *s == &call_sig)
                    .count();
                recent_tool_calls.push(call_sig.clone());

                // Guard against infinite repetitive tool loops
                if call.name == "read" && consecutive_repeats >= 2 {
                    let msg = "Tool error: Consecutive identical read call detected. You have already read this content in previous steps. Proceed directly to modify the file using the edit or write tool, or summarize your answer for the user.".to_string();
                    emit!(AgentEvent::ToolEnd {
                        id: call.id.clone(),
                        title: call.name.clone(),
                        output: msg.clone(),
                        ok: false,
                    });
                    input
                        .session
                        .lock()
                        .expect("agent session lock")
                        .push(AgentMessage::tool_result(&call.id, msg));
                    continue;
                }

                if consecutive_repeats >= 3 {
                    let msg = format!(
                        "Tool error: Loop detected — identical tool call '{}' repeated {} times consecutively. Halting repetition to allow other tools or final response.",
                        call.name, consecutive_repeats + 1
                    );
                    emit!(AgentEvent::ToolEnd {
                        id: call.id.clone(),
                        title: call.name.clone(),
                        output: msg.clone(),
                        ok: false,
                    });
                    input
                        .session
                        .lock()
                        .expect("agent session lock")
                        .push(AgentMessage::tool_result(&call.id, msg));
                    continue;
                }

                let ctx = ToolCtx {
                    gate: input.gate,
                    host: input.host,
                    skills: input.skills,
                    ask: input.ask,
                };

                let result = input
                    .registry
                    .execute(&call.name, call.arguments.clone(), &ctx)
                    .await;

                match result {
                    Ok(mut out) => {
                        if call.name == "read" && consecutive_repeats == 1 {
                            out.output.push_str("\n\n[Notice: You already read this exact range in the previous step and received this content. Do not repeatedly read the same lines. If you need later sections, advance offset. If you have enough context, proceed to modify the file using the edit or write tool.]");
                        }
                        emit!(AgentEvent::ToolEnd {
                            id: call.id.clone(),
                            title: out.title,
                            output: out.output.clone(),
                            ok: true,
                        });
                        input
                            .session
                            .lock()
                            .expect("agent session lock")
                            .push(AgentMessage::tool_result(&call.id, out.output));
                    }
                    Err(ToolError::Permission(PermissionError::Rejected)) => {
                        let msg = "User rejected this tool call.".to_string();
                        emit!(AgentEvent::ToolEnd {
                            id: call.id.clone(),
                            title: call.name.clone(),
                            output: msg.clone(),
                            ok: false,
                        });
                        input
                            .session
                            .lock()
                            .expect("agent session lock")
                            .push(AgentMessage::tool_result(&call.id, msg));
                    }
                    Err(err) => {
                        let msg = format!("Tool error: {err}");
                        tracing::error!(
                            target: "ai.agent",
                            op = "ai.tool",
                            phase = "fail",
                            %request_id,
                            tool = %call.name,
                            error = %err,
                            "agent tool failed"
                        );
                        emit!(AgentEvent::ToolEnd {
                            id: call.id.clone(),
                            title: call.name.clone(),
                            output: msg.clone(),
                            ok: false,
                        });
                        input
                            .session
                            .lock()
                            .expect("agent session lock")
                            .push(AgentMessage::tool_result(&call.id, msg));
                    }
                }
            }
            let _ = step;
            continue;
        }

        let text = turn.content.unwrap_or_default();
        final_text = text.clone();
        input
            .session
            .lock()
            .expect("agent session lock")
            .push(AgentMessage::assistant_text(&text));
        emit!(AgentEvent::StepFinished {
            reason: StopReason::Completed,
        });
        info!(target: "ai.agent", %request_id, steps = step, "agent turn completed");
        return Ok(AgentRunResult {
            final_text,
            reason: StopReason::Completed,
            request_id,
        });
    }

    emit!(AgentEvent::StepFinished {
        reason: StopReason::MaxSteps,
    });
    tracing::warn!(
        target: "ai.agent",
        op = "ai.agent",
        phase = "degrade",
        %request_id,
        reason = "max_steps",
        "agent turn reached max steps"
    );
    Ok(AgentRunResult {
        final_text,
        reason: StopReason::MaxSteps,
        request_id,
    })
}
