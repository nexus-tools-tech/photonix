//! Mock agent provider with scripted tool-call responses for tests.

use std::sync::atomic::{AtomicBool, Ordering};

use crate::agent::{AgentMessage, AssistantTurn, FinishReason, ToolCall, ToolSpec};
use crate::agent_provider::AgentProvider;
use crate::provider::AiError;

pub struct MockAgentProvider {
    pub steps: Vec<MockAgentStep>,
}

pub enum MockAgentStep {
    ToolCalls {
        content: Option<String>,
        calls: Vec<(String, String, serde_json::Value)>,
    },
    Text(String),
    /// Emit several chunks through the streaming callback while returning the
    /// concatenated content. Used to verify progressive UI forwarding.
    TextChunks(Vec<&'static str>),
}

impl MockAgentProvider {
    pub fn text_only(text: impl Into<String>) -> Self {
        Self {
            steps: vec![MockAgentStep::Text(text.into())],
        }
    }

    pub fn grep_then_text() -> Self {
        Self {
            steps: vec![
                MockAgentStep::ToolCalls {
                    content: None,
                    calls: vec![(
                        "call_1".into(),
                        "grep".into(),
                        serde_json::json!({ "pattern": "hello" }),
                    )],
                },
                MockAgentStep::Text("Found matches and summarized.".into()),
            ],
        }
    }
}

impl AgentProvider for MockAgentProvider {
    fn complete_with_tools<'a>(
        &'a self,
        _request_id: &'a str,
        messages: &'a [AgentMessage],
        _tools: &'a [ToolSpec],
        cancel: &'a AtomicBool,
        mut on_text_delta: Box<dyn FnMut(&str) + Send + 'a>,
        _on_thought_delta: Box<dyn FnMut(&str) + Send + 'a>,
    ) -> std::pin::Pin<
        Box<dyn std::future::Future<Output = Result<AssistantTurn, AiError>> + Send + 'a>,
    > {
        Box::pin(async move {
            if cancel.load(Ordering::Relaxed) {
                return Err(AiError::Cancelled);
            }
            let step_index = messages
                .iter()
                .filter(|m| m.role == "assistant" || m.role == "tool")
                .count()
                .min(self.steps.len().saturating_sub(1));
            match self.steps.get(step_index) {
                Some(MockAgentStep::ToolCalls { content, calls }) => {
                    if let Some(c) = content {
                        on_text_delta(c);
                    }
                    Ok(AssistantTurn {
                        content: content.clone(),
                        tool_calls: calls
                            .iter()
                            .map(|(id, name, args)| ToolCall {
                                id: id.clone(),
                                name: name.clone(),
                                arguments: args.clone(),
                            })
                            .collect(),
                        finish_reason: FinishReason::ToolCalls,
                    })
                }
                Some(MockAgentStep::Text(text)) => {
                    on_text_delta(text);
                    Ok(AssistantTurn {
                        content: Some(text.clone()),
                        tool_calls: vec![],
                        finish_reason: FinishReason::Stop,
                    })
                }
                Some(MockAgentStep::TextChunks(chunks)) => {
                    let mut text = String::new();
                    for chunk in chunks {
                        text.push_str(chunk);
                        on_text_delta(chunk);
                    }
                    Ok(AssistantTurn {
                        content: Some(text),
                        tool_calls: vec![],
                        finish_reason: FinishReason::Stop,
                    })
                }
                None => Err(AiError::Failed("mock agent: no more steps".into())),
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent::AgentSession;
    use crate::permission::PermissionGate;
    use crate::permission::{PermissionError, PermissionRequest};
    use crate::skill::SkillCatalog;
    use crate::tools::host::{HostError, ToolHost};
    use crate::tools::{PermissionDecision, ToolRegistry};
    use std::path::{Path, PathBuf};
    use std::sync::{Arc, Mutex};

    struct TestHost;

    impl ToolHost for TestHost {
        fn peek_text(&self, _path: &Path) -> Result<String, HostError> {
            Ok("line1: hello\n".into())
        }

        fn read_text(
            &self,
            _path: &Path,
            _offset: Option<usize>,
            _limit: Option<usize>,
        ) -> Result<String, HostError> {
            Ok("line1: hello\n".into())
        }
        fn list_dir(&self, _path: &Path) -> Result<Vec<String>, HostError> {
            Ok(vec![])
        }
        fn write_text(
            &self,
            _path: &Path,
            _content: &str,
        ) -> Result<crate::tools::host::WriteMeta, HostError> {
            unimplemented!()
        }
        fn edit_text(
            &self,
            _path: &Path,
            _old: &str,
            _new: &str,
            _replace_all: bool,
        ) -> Result<crate::tools::host::EditMeta, HostError> {
            unimplemented!()
        }
        fn trash(&self, _path: &Path) -> Result<PathBuf, HostError> {
            unimplemented!()
        }
        fn glob(&self, _pattern: &str) -> Result<Vec<PathBuf>, HostError> {
            Ok(vec![])
        }
        fn grep(
            &self,
            _pattern: &str,
            _path: Option<&Path>,
            _glob: Option<&str>,
        ) -> Result<String, HostError> {
            Ok("readme.md:1: hello".into())
        }
    }

    #[tokio::test]
    async fn mock_agent_two_step_loop() {
        let provider = MockAgentProvider::grep_then_text();
        let registry = ToolRegistry::workspace_default();
        let gate = PermissionGate::with_defaults();
        let skills = SkillCatalog::default();
        let host = TestHost;
        let cancel = AtomicBool::new(false);
        let ask: Arc<
            dyn Fn(PermissionRequest) -> Result<PermissionDecision, PermissionError> + Send + Sync,
        > = Arc::new(|_| Ok(PermissionDecision::Once));
        let session = Arc::new(Mutex::new(AgentSession::default()));
        let result = crate::agent::run_agent_turn(
            crate::agent::AgentRunInput {
                user_message: "find hello".into(),
                session: session.clone(),
                system_prompt: "test".into(),
                registry: &registry,
                gate: &gate,
                host: &host,
                skills: &skills,
                provider: &provider,
                cancel: &cancel,
                config: crate::agent::AgentLoopConfig { max_steps: 5 },
                ask: ask.as_ref(),
                workspace_id: None,
            },
            |_| {},
        )
        .await
        .unwrap();
        assert!(result.final_text.contains("summarized"));
    }

    #[tokio::test]
    async fn agent_streams_text_deltas_progressively() {
        let provider = MockAgentProvider {
            steps: vec![MockAgentStep::TextChunks(vec!["Hello ", "world"])],
        };
        let registry = ToolRegistry::workspace_default();
        let gate = PermissionGate::with_defaults();
        let skills = SkillCatalog::default();
        let host = TestHost;
        let cancel = AtomicBool::new(false);
        let ask: Arc<
            dyn Fn(PermissionRequest) -> Result<PermissionDecision, PermissionError> + Send + Sync,
        > = Arc::new(|_| Ok(PermissionDecision::Once));
        let session = Arc::new(Mutex::new(AgentSession::default()));
        let deltas: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
        let sink = deltas.clone();
        let result = crate::agent::run_agent_turn(
            crate::agent::AgentRunInput {
                user_message: "say hello".into(),
                session,
                system_prompt: "test".into(),
                registry: &registry,
                gate: &gate,
                host: &host,
                skills: &skills,
                provider: &provider,
                cancel: &cancel,
                config: crate::agent::AgentLoopConfig { max_steps: 5 },
                ask: ask.as_ref(),
                workspace_id: None,
            },
            |event| {
                if let crate::agent::AgentEvent::TextDelta { text } = event {
                    sink.lock().unwrap().push(text);
                }
            },
        )
        .await
        .unwrap();

        assert_eq!(*deltas.lock().unwrap(), vec!["Hello ", "world"]);
        assert_eq!(result.final_text, "Hello world");
    }

    #[tokio::test]
    async fn agent_cancel_returns_error() {
        let provider = MockAgentProvider::grep_then_text();
        let registry = ToolRegistry::workspace_default();
        let gate = PermissionGate::with_defaults();
        let skills = SkillCatalog::default();
        let host = TestHost;
        let cancel = AtomicBool::new(true);
        let ask: Arc<
            dyn Fn(PermissionRequest) -> Result<PermissionDecision, PermissionError> + Send + Sync,
        > = Arc::new(|_| Ok(PermissionDecision::Once));
        let session = Arc::new(Mutex::new(AgentSession::default()));
        let err = crate::agent::run_agent_turn(
            crate::agent::AgentRunInput {
                user_message: "find hello".into(),
                session,
                system_prompt: "test".into(),
                registry: &registry,
                gate: &gate,
                host: &host,
                skills: &skills,
                provider: &provider,
                cancel: &cancel,
                config: crate::agent::AgentLoopConfig { max_steps: 5 },
                ask: ask.as_ref(),
                workspace_id: None,
            },
            |_| {},
        )
        .await
        .unwrap_err();
        assert!(matches!(err, AiError::Cancelled));
    }

    #[tokio::test]
    async fn agent_max_steps_stops_loop() {
        let provider = MockAgentProvider {
            steps: vec![MockAgentStep::ToolCalls {
                content: None,
                calls: vec![(
                    "call_1".into(),
                    "grep".into(),
                    serde_json::json!({ "pattern": "hello" }),
                )],
            }],
        };
        let registry = ToolRegistry::workspace_default();
        let gate = PermissionGate::with_defaults();
        let skills = SkillCatalog::default();
        let host = TestHost;
        let cancel = AtomicBool::new(false);
        let ask: Arc<
            dyn Fn(PermissionRequest) -> Result<PermissionDecision, PermissionError> + Send + Sync,
        > = Arc::new(|_| Ok(PermissionDecision::Once));
        let session = Arc::new(Mutex::new(AgentSession::default()));
        let result = crate::agent::run_agent_turn(
            crate::agent::AgentRunInput {
                user_message: "keep searching".into(),
                session,
                system_prompt: "test".into(),
                registry: &registry,
                gate: &gate,
                host: &host,
                skills: &skills,
                provider: &provider,
                cancel: &cancel,
                config: crate::agent::AgentLoopConfig { max_steps: 2 },
                ask: ask.as_ref(),
                workspace_id: None,
            },
            |_| {},
        )
        .await
        .unwrap();
        assert!(matches!(result.reason, crate::agent::StopReason::MaxSteps));
    }

    #[tokio::test]
    async fn agent_permission_reject_continues() {
        let provider = MockAgentProvider::grep_then_text();
        let registry = ToolRegistry::workspace_default();
        let gate = PermissionGate::with_defaults();
        let skills = SkillCatalog::default();
        let host = TestHost;
        let cancel = AtomicBool::new(false);
        let ask: Arc<
            dyn Fn(PermissionRequest) -> Result<PermissionDecision, PermissionError> + Send + Sync,
        > = Arc::new(|_| Ok(PermissionDecision::Reject));
        let session = Arc::new(Mutex::new(AgentSession::default()));
        let result = crate::agent::run_agent_turn(
            crate::agent::AgentRunInput {
                user_message: "find hello".into(),
                session,
                system_prompt: "test".into(),
                registry: &registry,
                gate: &gate,
                host: &host,
                skills: &skills,
                provider: &provider,
                cancel: &cancel,
                config: crate::agent::AgentLoopConfig { max_steps: 5 },
                ask: ask.as_ref(),
                workspace_id: None,
            },
            |_| {},
        )
        .await
        .unwrap();
        assert!(result.final_text.contains("summarized"));
    }
}
