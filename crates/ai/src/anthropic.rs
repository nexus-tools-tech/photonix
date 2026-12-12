//! Anthropic Messages API streaming client (Chat, Rewrite, Ghost Infill, Agent).

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};

use async_trait::async_trait;
use futures::StreamExt;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::agent::{AgentMessage, AssistantTurn, FinishReason, ToolCall, ToolSpec};
use crate::agent_provider::AgentProvider;
use crate::http::build_http_client;
use crate::infill::{check_cancel, InfillChatRequest};
use crate::ollama::ConsultMessage;
use crate::provider::{
    chunk_text, classify_tools_http_error, rewrite_consult_messages, AiChunk, AiError,
    CustomInfillBackend, Provider,
};

const ANTHROPIC_VERSION: &str = "2023-06-01";
const DEFAULT_MAX_TOKENS: u32 = 4096;

#[derive(Debug, Clone)]
pub struct AnthropicConfig {
    pub base_url: String,
    pub api_key: String,
    pub model: String,
}

impl Default for AnthropicConfig {
    fn default() -> Self {
        Self {
            base_url: "https://api.anthropic.com".into(),
            api_key: String::new(),
            model: "claude-sonnet-4-20250514".into(),
        }
    }
}

pub struct AnthropicProvider {
    config: AnthropicConfig,
    client: reqwest::Client,
}

impl AnthropicProvider {
    pub fn new(config: AnthropicConfig) -> Self {
        Self {
            config,
            client: build_http_client(),
        }
    }

    pub fn config(&self) -> &AnthropicConfig {
        &self.config
    }

    fn messages_url(&self) -> String {
        let trimmed = self.config.base_url.trim().trim_end_matches('/');
        let base = if trimmed.is_empty() {
            "https://api.anthropic.com"
        } else {
            trimmed
        };
        if base.ends_with("/v1/messages") {
            base.to_string()
        } else if base.ends_with("/v1") {
            format!("{base}/messages")
        } else {
            format!("{base}/v1/messages")
        }
    }

    fn build_request(&self, body: &impl Serialize) -> reqwest::RequestBuilder {
        self.client
            .post(self.messages_url())
            .header("x-api-key", &self.config.api_key)
            .header("anthropic-version", ANTHROPIC_VERSION)
            .header("content-type", "application/json")
            .json(body)
    }

    pub async fn consult_stream<F>(
        &self,
        request_id: &str,
        messages: &[ConsultMessage],
        cancel: &AtomicBool,
        mut on_partial: F,
    ) -> Result<String, AiError>
    where
        F: FnMut(&str),
    {
        if cancel.load(Ordering::Relaxed) {
            return Err(AiError::Cancelled);
        }
        if self.config.api_key.trim().is_empty() {
            return Err(AiError::Failed("API key not configured".into()));
        }

        let (system_prompt, chat_messages) = build_consult_payload(messages);
        let body = AnthropicRequest {
            model: &self.config.model,
            max_tokens: DEFAULT_MAX_TOKENS,
            system: system_prompt,
            messages: chat_messages,
            stream: true,
            tools: None,
            temperature: None,
        };
        let resp = self
            .build_request(&body)
            .send()
            .await
            .map_err(|e| AiError::Failed(e.to_string()))?;
        let mut snapshot = String::new();
        let turn = read_anthropic_sse(
            resp,
            cancel,
            |delta| {
                snapshot.push_str(delta);
                on_partial(&snapshot);
            },
            |_| {},
        )
        .await?;
        let text = turn.content.unwrap_or_default();
        if text.trim().is_empty() {
            return Err(AiError::Failed("empty stream reply".into()));
        }
        tracing::debug!(target: "ai.provider", %request_id, "anthropic stream complete");
        Ok(text.trim().to_string())
    }

    pub async fn consult(
        &self,
        request_id: &str,
        messages: &[ConsultMessage],
        cancel: &AtomicBool,
    ) -> Result<String, AiError> {
        self.consult_stream(request_id, messages, cancel, |_| {})
            .await
    }

    pub async fn infill_stream_impl<F>(
        &self,
        request_id: &str,
        req: &InfillChatRequest,
        cancel: &AtomicBool,
        mut on_partial: F,
    ) -> Result<String, AiError>
    where
        F: FnMut(&str),
    {
        check_cancel(cancel)?;
        if self.config.api_key.trim().is_empty() {
            return Err(AiError::Failed("API key not configured".into()));
        }
        let consult: Vec<ConsultMessage> = req
            .messages
            .iter()
            .map(|m| ConsultMessage {
                role: m.role.clone(),
                content: m.content.clone(),
            })
            .collect();
        let (system_prompt, chat_messages) = build_consult_payload(&consult);
        let body = AnthropicRequest {
            model: &self.config.model,
            max_tokens: req.max_tokens.max(64),
            system: system_prompt,
            messages: chat_messages,
            stream: true,
            tools: None,
            temperature: Some(req.temperature),
        };
        let resp = self
            .build_request(&body)
            .send()
            .await
            .map_err(|e| AiError::Failed(e.to_string()))?;
        let mut snapshot = String::new();
        let turn = read_anthropic_sse(
            resp,
            cancel,
            |delta| {
                snapshot.push_str(delta);
                on_partial(&snapshot);
            },
            |_| {},
        )
        .await?;
        let text = turn.content.unwrap_or_default();
        tracing::debug!(target: "ai.provider", %request_id, "anthropic infill complete");
        Ok(text)
    }
}

#[async_trait]
impl Provider for AnthropicProvider {
    async fn stream_rewrite(
        &self,
        request_id: &str,
        selection: &str,
        instruction: &str,
        cancel: &AtomicBool,
    ) -> Result<Vec<AiChunk>, AiError> {
        if cancel.load(Ordering::Relaxed) {
            return Err(AiError::Cancelled);
        }
        let messages = rewrite_consult_messages(selection, instruction, "");
        let text = self.consult(request_id, &messages, cancel).await?;
        Ok(chunk_text(&text))
    }
}

#[async_trait]
impl CustomInfillBackend for AnthropicProvider {
    async fn infill_stream(
        &self,
        request_id: &str,
        req: &InfillChatRequest,
        cancel: &AtomicBool,
        on_partial: &mut (dyn for<'s> FnMut(&'s str) + Send),
    ) -> Result<String, AiError> {
        self.infill_stream_impl(request_id, req, cancel, |snapshot| {
            on_partial(snapshot);
        })
        .await
    }
}

impl AgentProvider for AnthropicProvider {
    fn complete_with_tools<'a>(
        &'a self,
        request_id: &'a str,
        messages: &'a [AgentMessage],
        tools: &'a [ToolSpec],
        cancel: &'a AtomicBool,
        mut on_text_delta: Box<dyn FnMut(&str) + Send + 'a>,
        mut on_thought_delta: Box<dyn FnMut(&str) + Send + 'a>,
    ) -> std::pin::Pin<
        Box<dyn std::future::Future<Output = Result<AssistantTurn, AiError>> + Send + 'a>,
    > {
        Box::pin(async move {
            if cancel.load(Ordering::Relaxed) {
                return Err(AiError::Cancelled);
            }
            if self.config.api_key.trim().is_empty() {
                return Err(AiError::Failed("API key not configured".into()));
            }
            let (system_prompt, api_messages) = build_agent_payload(messages);
            let api_tools: Vec<AnthropicTool<'_>> = tools
                .iter()
                .map(|t| AnthropicTool {
                    name: &t.name,
                    description: &t.description,
                    input_schema: &t.parameters,
                })
                .collect();
            let body = AnthropicRequest {
                model: &self.config.model,
                max_tokens: DEFAULT_MAX_TOKENS,
                system: system_prompt,
                messages: api_messages,
                stream: true,
                tools: if api_tools.is_empty() {
                    None
                } else {
                    Some(api_tools)
                },
                temperature: None,
            };
            let resp = self
                .build_request(&body)
                .send()
                .await
                .map_err(|e| AiError::Failed(e.to_string()))?;
            let turn = read_anthropic_sse(
                resp,
                cancel,
                |delta| on_text_delta(delta),
                |thought| on_thought_delta(thought),
            )
            .await?;
            tracing::debug!(target: "ai.provider", %request_id, "anthropic agent complete");
            Ok(turn)
        })
    }
}

#[derive(Serialize)]
struct AnthropicRequest<'a> {
    model: &'a str,
    max_tokens: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    system: Option<String>,
    messages: Vec<AnthropicMessage>,
    stream: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    tools: Option<Vec<AnthropicTool<'a>>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    temperature: Option<f32>,
}

#[derive(Serialize)]
struct AnthropicMessage {
    role: String,
    content: Value,
}

#[derive(Serialize)]
struct AnthropicTool<'a> {
    name: &'a str,
    description: &'a str,
    input_schema: &'a Value,
}

fn build_consult_payload(messages: &[ConsultMessage]) -> (Option<String>, Vec<AnthropicMessage>) {
    let mut system_parts = Vec::new();
    let mut out = Vec::new();
    for m in messages {
        if m.role == "system" {
            if !m.content.trim().is_empty() {
                system_parts.push(m.content.clone());
            }
        } else {
            let role = if m.role == "assistant" {
                "assistant"
            } else {
                "user"
            };
            out.push(AnthropicMessage {
                role: role.to_string(),
                content: Value::String(m.content.clone()),
            });
        }
    }
    if out.is_empty() {
        out.push(AnthropicMessage {
            role: "user".to_string(),
            content: Value::String(String::new()),
        });
    }
    let system = if system_parts.is_empty() {
        None
    } else {
        Some(system_parts.join("\n\n"))
    };
    (system, out)
}

fn build_agent_payload(messages: &[AgentMessage]) -> (Option<String>, Vec<AnthropicMessage>) {
    let mut system_parts = Vec::new();
    let mut out: Vec<AnthropicMessage> = Vec::new();

    for m in messages {
        if m.role == "system" {
            if let Some(c) = m.content.as_deref().filter(|s| !s.trim().is_empty()) {
                system_parts.push(c.to_string());
            }
            continue;
        }
        if m.role == "tool" {
            let id = m.tool_call_id.clone().unwrap_or_default();
            let block = json!({
                "type": "tool_result",
                "tool_use_id": id,
                "content": m.content.clone().unwrap_or_default(),
            });
            if let Some(last) = out.last_mut().filter(|msg| msg.role == "user") {
                if let Some(arr) = last.content.as_array_mut() {
                    arr.push(block);
                    continue;
                }
            }
            out.push(AnthropicMessage {
                role: "user".into(),
                content: Value::Array(vec![block]),
            });
            continue;
        }
        if m.role == "assistant" {
            let mut blocks = Vec::new();
            if let Some(text) = m.content.as_deref().filter(|s| !s.is_empty()) {
                blocks.push(json!({ "type": "text", "text": text }));
            }
            if let Some(calls) = &m.tool_calls {
                for call in calls {
                    blocks.push(json!({
                        "type": "tool_use",
                        "id": call.id,
                        "name": call.name,
                        "input": call.arguments,
                    }));
                }
            }
            if !blocks.is_empty() {
                out.push(AnthropicMessage {
                    role: "assistant".into(),
                    content: Value::Array(blocks),
                });
            }
            continue;
        }
        out.push(AnthropicMessage {
            role: "user".into(),
            content: Value::String(m.content.clone().unwrap_or_default()),
        });
    }

    let system = if system_parts.is_empty() {
        None
    } else {
        Some(system_parts.join("\n\n"))
    };
    (system, out)
}

#[derive(Default)]
struct AnthropicStreamState {
    text: String,
    tools: BTreeMap<usize, (String, String, String)>,
    stop_reason: Option<String>,
}

impl AnthropicStreamState {
    fn apply_event(
        &mut self,
        payload: &str,
        on_text: &mut impl FnMut(&str),
        on_thought: &mut impl FnMut(&str),
    ) -> Result<(), AiError> {
        let ev: AnthropicSseEvent = match serde_json::from_str(payload) {
            Ok(v) => v,
            Err(_) => return Ok(()),
        };
        match ev.r#type.as_str() {
            "error" => {
                let msg = ev
                    .error
                    .map(|e| format!("{}: {}", e.r#type, e.message))
                    .unwrap_or_else(|| "Anthropic stream error".into());
                return Err(AiError::Failed(msg));
            }
            "content_block_start" => {
                if let (Some(idx), Some(block)) = (ev.index, ev.content_block) {
                    if block.r#type == "tool_use" {
                        let id = block.id.unwrap_or_default();
                        let name = block.name.unwrap_or_default();
                        self.tools.insert(idx, (id, name, String::new()));
                    }
                }
            }
            "content_block_delta" => {
                if let (Some(idx), Some(delta)) = (ev.index, ev.delta) {
                    match delta.r#type.as_deref() {
                        Some("text_delta") => {
                            if let Some(t) = delta.text {
                                self.text.push_str(&t);
                                on_text(&t);
                            }
                        }
                        Some("thinking_delta") => {
                            if let Some(t) = delta.thinking {
                                on_thought(&t);
                            }
                        }
                        Some("input_json_delta") => {
                            if let (Some(partial), Some(entry)) =
                                (delta.partial_json, self.tools.get_mut(&idx))
                            {
                                entry.2.push_str(&partial);
                            }
                        }
                        _ => {}
                    }
                }
            }
            "message_delta" => {
                if let Some(delta) = ev.delta {
                    if let Some(sr) = delta.stop_reason {
                        self.stop_reason = Some(sr);
                    }
                }
            }
            _ => {}
        }
        Ok(())
    }

    fn into_turn(self) -> AssistantTurn {
        let mut tool_calls = Vec::new();
        for (_, (id, name, raw_args)) in self.tools {
            let args = if raw_args.trim().is_empty() {
                json!({})
            } else {
                serde_json::from_str(&raw_args).unwrap_or_else(|_| json!({ "_raw": raw_args }))
            };
            tool_calls.push(ToolCall {
                id,
                name,
                arguments: args,
            });
        }
        let finish_reason = if !tool_calls.is_empty() || self.stop_reason.as_deref() == Some("tool_use") {
            FinishReason::ToolCalls
        } else {
            FinishReason::Stop
        };
        let content = if self.text.is_empty() {
            None
        } else {
            Some(self.text)
        };
        AssistantTurn {
            content,
            tool_calls,
            finish_reason,
        }
    }
}

#[derive(Deserialize)]
struct AnthropicSseEvent {
    #[serde(rename = "type")]
    r#type: String,
    index: Option<usize>,
    content_block: Option<AnthropicBlock>,
    delta: Option<AnthropicDelta>,
    error: Option<AnthropicErrorDetail>,
}

#[derive(Deserialize)]
struct AnthropicBlock {
    #[serde(rename = "type")]
    r#type: String,
    id: Option<String>,
    name: Option<String>,
}

#[derive(Deserialize)]
struct AnthropicDelta {
    #[serde(rename = "type")]
    r#type: Option<String>,
    text: Option<String>,
    thinking: Option<String>,
    partial_json: Option<String>,
    stop_reason: Option<String>,
}

#[derive(Deserialize)]
struct AnthropicErrorDetail {
    #[serde(rename = "type")]
    r#type: String,
    message: String,
}

async fn read_anthropic_sse(
    resp: reqwest::Response,
    cancel: &AtomicBool,
    mut on_text: impl FnMut(&str),
    mut on_thought: impl FnMut(&str),
) -> Result<AssistantTurn, AiError> {
    if cancel.load(Ordering::Relaxed) {
        return Err(AiError::Cancelled);
    }
    if !resp.status().is_success() {
        let status = resp.status();
        let body = resp.text().await.unwrap_or_default();
        let redacted = photonix_logging::redact_message(&body);
        return Err(classify_tools_http_error(status.as_u16(), &redacted));
    }

    let mut state = AnthropicStreamState::default();
    let mut buffer = String::new();
    let mut stream = resp.bytes_stream();

    while let Some(chunk) = stream.next().await {
        if cancel.load(Ordering::Relaxed) {
            return Err(AiError::Cancelled);
        }
        let chunk = chunk.map_err(|e| AiError::Failed(e.to_string()))?;
        buffer.push_str(&String::from_utf8_lossy(&chunk));
        while let Some(pos) = buffer.find('\n') {
            let line = buffer[..pos].trim().to_string();
            buffer.drain(..=pos);
            if let Some(payload) = line.strip_prefix("data:").map(str::trim) {
                if !payload.is_empty() {
                    state.apply_event(payload, &mut on_text, &mut on_thought)?;
                }
            }
        }
    }

    if let Some(payload) = buffer.trim().strip_prefix("data:").map(str::trim) {
        if !payload.is_empty() {
            state.apply_event(payload, &mut on_text, &mut on_thought)?;
        }
    }

    Ok(state.into_turn())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_text_and_tool_use_sse_events() {
        let mut state = AnthropicStreamState::default();
        let mut collected = String::new();
        let mut thought = String::new();

        state
            .apply_event(
                r#"{"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":"Hello "}}"#,
                &mut |d| collected.push_str(d),
                &mut |t| thought.push_str(t),
            )
            .unwrap();
        state
            .apply_event(
                r#"{"type":"content_block_start","index":1,"content_block":{"type":"tool_use","id":"toolu_1","name":"read_file"}}"#,
                &mut |d| collected.push_str(d),
                &mut |t| thought.push_str(t),
            )
            .unwrap();
        state
            .apply_event(
                r#"{"type":"content_block_delta","index":1,"delta":{"type":"input_json_delta","partial_json":"{\"path\":\"a.txt\"}"}}"#,
                &mut |d| collected.push_str(d),
                &mut |t| thought.push_str(t),
            )
            .unwrap();
        state
            .apply_event(
                r#"{"type":"message_delta","delta":{"stop_reason":"tool_use"}}"#,
                &mut |d| collected.push_str(d),
                &mut |t| thought.push_str(t),
            )
            .unwrap();

        let turn = state.into_turn();
        assert_eq!(collected, "Hello ");
        assert_eq!(turn.content.as_deref(), Some("Hello "));
        assert_eq!(turn.finish_reason, FinishReason::ToolCalls);
        assert_eq!(turn.tool_calls.len(), 1);
        assert_eq!(turn.tool_calls[0].name, "read_file");
        assert_eq!(turn.tool_calls[0].arguments["path"], "a.txt");
    }

    #[test]
    fn builds_messages_url_variants() {
        let p = AnthropicProvider::new(AnthropicConfig {
            base_url: "https://api.anthropic.com".into(),
            api_key: "sk-ant".into(),
            model: "claude-sonnet-4-20250514".into(),
        });
        assert_eq!(p.messages_url(), "https://api.anthropic.com/v1/messages");

        let p_v1 = AnthropicProvider::new(AnthropicConfig {
            base_url: "https://proxy.example/v1/".into(),
            api_key: "sk-ant".into(),
            model: "claude-sonnet-4-20250514".into(),
        });
        assert_eq!(p_v1.messages_url(), "https://proxy.example/v1/messages");
    }
}
