//! Agent message and event types.

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ToolCall {
    pub id: String,
    pub name: String,
    pub arguments: Value,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AgentMessage {
    pub role: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub content: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool_calls: Option<Vec<ToolCall>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool_call_id: Option<String>,
}

impl AgentMessage {
    pub fn system(content: impl Into<String>) -> Self {
        Self {
            role: "system".into(),
            content: Some(content.into()),
            tool_calls: None,
            tool_call_id: None,
        }
    }

    pub fn user(content: impl Into<String>) -> Self {
        Self {
            role: "user".into(),
            content: Some(content.into()),
            tool_calls: None,
            tool_call_id: None,
        }
    }

    pub fn assistant_text(content: impl Into<String>) -> Self {
        Self {
            role: "assistant".into(),
            content: Some(content.into()),
            tool_calls: None,
            tool_call_id: None,
        }
    }

    pub fn assistant_tools(content: Option<String>, tool_calls: Vec<ToolCall>) -> Self {
        Self {
            role: "assistant".into(),
            content,
            tool_calls: Some(tool_calls),
            tool_call_id: None,
        }
    }

    pub fn tool_result(tool_call_id: impl Into<String>, content: impl Into<String>) -> Self {
        Self {
            role: "tool".into(),
            content: Some(content.into()),
            tool_calls: None,
            tool_call_id: Some(tool_call_id.into()),
        }
    }
}

#[derive(Debug, Clone)]
pub struct ToolSpec {
    pub name: String,
    pub description: String,
    pub parameters: Value,
}

#[derive(Debug, Clone)]
pub struct AssistantTurn {
    pub content: Option<String>,
    pub tool_calls: Vec<ToolCall>,
    pub finish_reason: FinishReason,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FinishReason {
    Stop,
    ToolCalls,
    Cancelled,
    Error,
}

#[derive(Debug, Clone)]
pub enum AgentEvent {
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
        args: Value,
    },
    PermissionNeeded {
        request: crate::permission::PermissionRequest,
    },
    ToolEnd {
        id: String,
        title: String,
        output: String,
        ok: bool,
    },
    StepFinished {
        reason: StopReason,
    },
    Error {
        message: String,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StopReason {
    Completed,
    Cancelled,
    MaxSteps,
    ProviderError,
}

#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
pub struct AgentSession {
    pub messages: Vec<AgentMessage>,
}

impl AgentSession {
    pub fn push(&mut self, msg: AgentMessage) {
        self.messages.push(msg);
    }

    /// Replace or insert the system message so workspace context stays current.
    pub fn upsert_system(&mut self, content: impl Into<String>) {
        let msg = AgentMessage::system(content);
        if self.messages.first().is_some_and(|m| m.role == "system") {
            self.messages[0] = msg;
        } else {
            self.messages.insert(0, msg);
        }
    }

    /// Drop broken tool frames (empty/`tool` names) so later turns can serialize.
    /// Also collapses consecutive identical read tool calls so repetition loops do not poison future turns.
    pub fn sanitize_tool_history(&mut self) {
        let mut keep_ids = std::collections::HashSet::new();
        for msg in &mut self.messages {
            if msg.role == "assistant" {
                if let Some(content) = &msg.content {
                    if content.contains("DSML")
                        || content.contains("<tool_call>")
                        || content.contains("<|tool call begin|>")
                        || content.contains("<｜tool call begin｜>")
                    {
                        let (cleaned, embedded) = crate::tool_stream::extract_embedded_tool_calls(content);
                        if !embedded.is_empty() && msg.tool_calls.is_none() {
                            msg.tool_calls = Some(embedded);
                        }
                        if cleaned.is_empty() {
                            msg.content = None;
                        } else {
                            msg.content = Some(cleaned);
                        }
                    }
                }
            }
            if let Some(calls) = &mut msg.tool_calls {
                calls.retain(|c| is_usable_tool_name(&c.name));
                for c in calls.iter() {
                    keep_ids.insert(c.id.clone());
                }
                if calls.is_empty() {
                    msg.tool_calls = None;
                }
            }
        }
        self.messages.retain(|m| {
            if m.role == "tool" {
                m.tool_call_id
                    .as_ref()
                    .is_some_and(|id| keep_ids.contains(id))
            } else {
                true
            }
        });

        // Collapse consecutive identical read calls to prevent repetition loops
        self.collapse_duplicate_reads();
    }

    fn collapse_duplicate_reads(&mut self) {
        if self.messages.len() < 4 {
            return;
        }
        let mut to_remove = std::collections::HashSet::new();
        let mut last_read_key: Option<String> = None;
        let mut i = 0;
        while i < self.messages.len() {
            let msg = &self.messages[i];
            if msg.role == "assistant" {
                if let Some(calls) = &msg.tool_calls {
                    if calls.len() == 1 && calls[0].name == "read" {
                        let key = format!("{}:{}", calls[0].name, calls[0].arguments);
                        if let Some(prev) = &last_read_key {
                            if prev == &key {
                                to_remove.insert(i);
                                if i + 1 < self.messages.len() && self.messages[i + 1].role == "tool" {
                                    to_remove.insert(i + 1);
                                }
                            }
                        } else {
                            last_read_key = Some(key);
                        }
                        i += 1;
                        continue;
                    }
                }
            }
            if msg.role != "tool" {
                last_read_key = None;
            }
            i += 1;
        }
        if !to_remove.is_empty() {
            let mut idx = 0;
            self.messages.retain(|_| {
                let keep = !to_remove.contains(&idx);
                idx += 1;
                keep
            });
        }
    }
}

fn is_usable_tool_name(name: &str) -> bool {
    !name.is_empty() && name != "tool"
}

fn tool_call_arguments_string(args: &Value) -> String {
    if let Some(s) = args.as_str() {
        s.to_string()
    } else {
        args.to_string()
    }
}

/// OpenAI-compatible message JSON for platform / chat-completions backends.
pub fn agent_message_to_provider_json(m: &AgentMessage) -> Value {
    let mut obj = serde_json::Map::new();
    obj.insert("role".into(), json!(m.role));
    if let Some(content) = &m.content {
        obj.insert("content".into(), json!(content));
    }
    if let Some(calls) = &m.tool_calls {
        let arr: Vec<Value> = calls
            .iter()
            .filter(|c| is_usable_tool_name(&c.name))
            .map(|c| {
                json!({
                    "id": c.id,
                    "type": "function",
                    "function": {
                        "name": c.name,
                        "arguments": tool_call_arguments_string(&c.arguments),
                    }
                })
            })
            .collect();
        if !arr.is_empty() {
            obj.insert("tool_calls".into(), Value::Array(arr));
        }
    }
    if let Some(id) = &m.tool_call_id {
        obj.insert("tool_call_id".into(), json!(id));
    }
    Value::Object(obj)
}

#[cfg(test)]
mod session_tests {
    use super::*;

    #[test]
    fn upsert_system_replaces_existing() {
        let mut session = AgentSession::default();
        session.push(AgentMessage::system("old root"));
        session.push(AgentMessage::user("hi"));
        session.upsert_system("new root");
        assert_eq!(session.messages.len(), 2);
        assert_eq!(session.messages[0].content.as_deref(), Some("new root"));
    }

    #[test]
    fn provider_json_tool_calls_include_type_and_function() {
        let msg = AgentMessage::assistant_tools(
            None,
            vec![ToolCall {
                id: "c1".into(),
                name: "edit".into(),
                arguments: json!({"path": "a.md"}),
            }],
        );
        let v = agent_message_to_provider_json(&msg);
        assert_eq!(v["role"], "assistant");
        assert!(v.get("content").is_none());
        assert_eq!(v["tool_calls"][0]["type"], "function");
        assert_eq!(v["tool_calls"][0]["function"]["name"], "edit");
        assert_eq!(
            v["tool_calls"][0]["function"]["arguments"]
                .as_str()
                .unwrap(),
            r#"{"path":"a.md"}"#
        );
        assert!(v.get("tool_call_id").is_none());
    }

    #[test]
    fn provider_json_omits_null_tool_fields_on_tool_result() {
        let msg = AgentMessage::tool_result("c1", "ok");
        let v = agent_message_to_provider_json(&msg);
        assert_eq!(v["role"], "tool");
        assert_eq!(v["content"], "ok");
        assert_eq!(v["tool_call_id"], "c1");
        assert!(v.get("tool_calls").is_none());
    }

    #[test]
    fn sanitize_drops_placeholder_tool_name() {
        let mut session = AgentSession::default();
        session.push(AgentMessage::assistant_tools(
            None,
            vec![
                ToolCall {
                    id: "good".into(),
                    name: "read".into(),
                    arguments: json!({}),
                },
                ToolCall {
                    id: "bad".into(),
                    name: "tool".into(),
                    arguments: json!({}),
                },
            ],
        ));
        session.push(AgentMessage::tool_result("good", "ok"));
        session.push(AgentMessage::tool_result("bad", "fail"));
        session.sanitize_tool_history();
        assert_eq!(session.messages[0].tool_calls.as_ref().unwrap().len(), 1);
        assert_eq!(session.messages.len(), 2);
        assert_eq!(session.messages[1].tool_call_id.as_deref(), Some("good"));
    }

    #[test]
    fn sanitize_collapses_consecutive_identical_read_calls() {
        let mut session = AgentSession::default();
        session.push(AgentMessage::user("summarize"));
        session.push(AgentMessage::assistant_tools(
            None,
            vec![ToolCall {
                id: "c1".into(),
                name: "read".into(),
                arguments: json!({"path": "doc.md", "offset": 1, "limit": 25}),
            }],
        ));
        session.push(AgentMessage::tool_result("c1", "lines 1-25"));
        // Duplicate call 1
        session.push(AgentMessage::assistant_tools(
            None,
            vec![ToolCall {
                id: "c2".into(),
                name: "read".into(),
                arguments: json!({"path": "doc.md", "offset": 1, "limit": 25}),
            }],
        ));
        session.push(AgentMessage::tool_result("c2", "lines 1-25"));
        // Duplicate call 2
        session.push(AgentMessage::assistant_tools(
            None,
            vec![ToolCall {
                id: "c3".into(),
                name: "read".into(),
                arguments: json!({"path": "doc.md", "offset": 1, "limit": 25}),
            }],
        ));
        session.push(AgentMessage::tool_result("c3", "lines 1-25"));

        assert_eq!(session.messages.len(), 7);
        session.sanitize_tool_history();
        // Should collapse down to 3: user + 1 assistant + 1 tool_result
        assert_eq!(session.messages.len(), 3);
        assert_eq!(session.messages[1].tool_calls.as_ref().unwrap()[0].id, "c1");
    }
}
