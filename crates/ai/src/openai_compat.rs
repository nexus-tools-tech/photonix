//! OpenAI-compatible chat completions (streaming) and agent tool-calling.

use std::sync::atomic::{AtomicBool, Ordering};

use async_trait::async_trait;
use serde::Serialize;
use serde_json::Value;

use crate::agent::{AgentMessage, AssistantTurn, ToolSpec};
use crate::agent_provider::AgentProvider;
use crate::http::build_http_client;
use crate::infill::{check_cancel, InfillChatRequest};
use crate::ollama::ConsultMessage;
use crate::provider::{chunk_text, rewrite_consult_messages, AiChunk, AiError, Provider};
use crate::sse::read_chat_completion_sse;
use crate::tool_stream::read_chat_with_tools_sse;
use crate::url::chat_completions_url;

#[derive(Debug, Clone)]
pub struct OpenAiCompatConfig {
    pub base_url: String,
    pub api_key: String,
    pub model: String,
}

pub struct OpenAiCompatProvider {
    config: OpenAiCompatConfig,
    client: reqwest::Client,
}

async fn sleep_with_cancel(
    duration: std::time::Duration,
    cancel: &AtomicBool,
) -> Result<(), AiError> {
    let step = std::time::Duration::from_millis(100);
    let mut elapsed = std::time::Duration::ZERO;
    while elapsed < duration {
        if cancel.load(Ordering::Relaxed) {
            return Err(AiError::Cancelled);
        }
        let current_step = step.min(duration - elapsed);
        tokio::time::sleep(current_step).await;
        elapsed += current_step;
    }
    if cancel.load(Ordering::Relaxed) {
        return Err(AiError::Cancelled);
    }
    Ok(())
}

impl OpenAiCompatProvider {
    pub fn new(config: OpenAiCompatConfig) -> Self {
        Self {
            config,
            client: build_http_client(),
        }
    }

    pub fn config(&self) -> &OpenAiCompatConfig {
        &self.config
    }

    fn chat_url(&self) -> String {
        chat_completions_url(&self.config.base_url)
    }

    fn build_request(&self, body: &impl Serialize) -> reqwest::RequestBuilder {
        let mut req = self.client.post(self.chat_url()).json(body);
        if !self.config.api_key.is_empty() {
            req = req.bearer_auth(&self.config.api_key);
        }
        req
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
        if self.config.api_key.is_empty() && !self.config.base_url.starts_with("mock://") {
            return Err(AiError::Failed("API key not configured".into()));
        }
        let body = ChatRequest {
            model: &self.config.model,
            messages: messages
                .iter()
                .map(|m| SimpleMessage {
                    role: &m.role,
                    content: Some(&m.content),
                    tool_calls: None,
                    tool_call_id: None,
                })
                .collect(),
            stream: true,
            tools: None,
            tool_choice: None,
        };
        let mut attempts = 0usize;
        const MAX_RETRIES: usize = 3;
        let text = loop {
            if cancel.load(Ordering::Relaxed) {
                return Err(AiError::Cancelled);
            }
            attempts += 1;
            let resp = match self.build_request(&body).send().await {
                Ok(r) => r,
                Err(_e) if attempts <= MAX_RETRIES => {
                    let delay = std::time::Duration::from_millis(500 * (1 << (attempts - 1)));
                    sleep_with_cancel(delay, cancel).await?;
                    continue;
                }
                Err(e) => return Err(AiError::Failed(e.to_string())),
            };
            let status = resp.status();
            if (status.as_u16() == 429 || status.is_server_error()) && attempts <= MAX_RETRIES {
                let retry_after_secs = resp
                    .headers()
                    .get(reqwest::header::RETRY_AFTER)
                    .and_then(|v| v.to_str().ok())
                    .and_then(|v| v.parse::<u64>().ok())
                    .unwrap_or(attempts as u64);
                let wait = std::time::Duration::from_millis(
                    (retry_after_secs * 1000).max(1000 * (1 << (attempts - 1))),
                );
                tracing::warn!(
                    target: "ai.provider",
                    status = status.as_u16(),
                    attempt = attempts,
                    wait_ms = wait.as_millis(),
                    "rate limited or server error, backing off before retry"
                );
                sleep_with_cancel(wait, cancel).await?;
                continue;
            }
            if cancel.load(Ordering::Relaxed) {
                return Err(AiError::Cancelled);
            }
            // `on_partial` contract: emit the full reply accumulated so far,
            // never the bare delta (the UI renders snapshots directly).
            let mut snapshot = String::new();
            break read_chat_completion_sse(resp, cancel, |delta| {
                snapshot.push_str(delta);
                on_partial(&snapshot);
            })
            .await?;
        };
        tracing::debug!(target: "ai.provider", %request_id, "openai stream complete");
        Ok(text)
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

    pub async fn infill_stream<F>(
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
        if self.config.base_url.starts_with("mock://") {
            return Err(AiError::Failed(
                "mock infill must use CompletionService::mock()".into(),
            ));
        }
        if self.config.api_key.is_empty() {
            return Err(AiError::Failed("API key not configured".into()));
        }
        let body = InfillChatRequestBody {
            model: &self.config.model,
            messages: req
                .messages
                .iter()
                .map(|m| SimpleMessage {
                    role: &m.role,
                    content: Some(&m.content),
                    tool_calls: None,
                    tool_call_id: None,
                })
                .collect(),
            stream: true,
            temperature: Some(req.temperature),
            max_tokens: Some(req.max_tokens),
            frequency_penalty: Some(req.frequency_penalty),
        };
        let resp = self
            .build_request(&body)
            .send()
            .await
            .map_err(|e| AiError::Failed(e.to_string()))?;
        check_cancel(cancel)?;
        let mut snapshot = String::new();
        let text = read_chat_completion_sse(resp, cancel, |delta| {
            snapshot.push_str(delta);
            on_partial(&snapshot);
        })
        .await?;
        tracing::debug!(target: "ai.provider", %request_id, "openai infill complete");
        Ok(text)
    }
}

/// OpenAI-compatible infill backend (cloud + Ollama via same adapter).
pub struct OpenAiInfillBackend {
    inner: OpenAiCompatProvider,
}

impl OpenAiInfillBackend {
    pub fn new(config: OpenAiCompatConfig) -> Self {
        Self {
            inner: OpenAiCompatProvider::new(config),
        }
    }

    pub async fn infill_stream<F>(
        &self,
        request_id: &str,
        req: &InfillChatRequest,
        cancel: &AtomicBool,
        on_partial: F,
    ) -> Result<String, AiError>
    where
        F: FnMut(&str) + Send,
    {
        self.inner
            .infill_stream(request_id, req, cancel, on_partial)
            .await
    }
}

impl AgentProvider for OpenAiCompatProvider {
    fn complete_with_tools<'a>(
        &'a self,
        request_id: &'a str,
        messages: &'a [AgentMessage],
        tools: &'a [ToolSpec],
        cancel: &'a AtomicBool,
        mut on_text_delta: Box<dyn FnMut(&str) + Send + 'a>,
        mut on_thought_delta: Box<dyn FnMut(&str) + Send + 'a>,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<AssistantTurn, AiError>> + Send + 'a>>
    {
        Box::pin(async move {
            if cancel.load(Ordering::Relaxed) {
                return Err(AiError::Cancelled);
            }
            if self.config.api_key.is_empty() && !self.config.base_url.starts_with("mock://") {
                return Err(AiError::Failed("API key not configured".into()));
            }
            let api_tools: Vec<ApiTool> = tools
                .iter()
                .map(|t| ApiTool {
                    r#type: "function",
                    function: ApiFunction {
                        name: &t.name,
                        description: &t.description,
                        parameters: &t.parameters,
                    },
                })
                .collect();
            let body = ChatRequest {
                model: &self.config.model,
                messages: messages.iter().map(agent_message_to_api).collect(),
                stream: true,
                tools: Some(api_tools),
                tool_choice: Some("auto"),
            };
            let mut attempts = 0usize;
            const MAX_RETRIES: usize = 3;
            let turn = loop {
                if cancel.load(Ordering::Relaxed) {
                    return Err(AiError::Cancelled);
                }
                attempts += 1;
                let resp = match self.build_request(&body).send().await {
                    Ok(r) => r,
                    Err(_e) if attempts <= MAX_RETRIES => {
                        let delay = std::time::Duration::from_millis(500 * (1 << (attempts - 1)));
                        sleep_with_cancel(delay, cancel).await?;
                        continue;
                    }
                    Err(e) => return Err(AiError::Failed(e.to_string())),
                };

                let status = resp.status();
                if (status.as_u16() == 429 || status.is_server_error()) && attempts <= MAX_RETRIES {
                    let retry_after_secs = resp
                        .headers()
                        .get(reqwest::header::RETRY_AFTER)
                        .and_then(|v| v.to_str().ok())
                        .and_then(|v| v.parse::<u64>().ok())
                        .unwrap_or(attempts as u64);
                    let wait = std::time::Duration::from_millis(
                        (retry_after_secs * 1000).max(1000 * (1 << (attempts - 1))),
                    );
                    tracing::warn!(
                        target: "ai.provider",
                        status = status.as_u16(),
                        attempt = attempts,
                        wait_ms = wait.as_millis(),
                        "rate limited or server error, backing off before retry"
                    );
                    sleep_with_cancel(wait, cancel).await?;
                    continue;
                }

                if cancel.load(Ordering::Relaxed) {
                    return Err(AiError::Cancelled);
                }
                break read_chat_with_tools_sse(
                    resp,
                    cancel,
                    |delta| {
                        on_text_delta(delta);
                    },
                    |thought| {
                        on_thought_delta(thought);
                    },
                )
                .await?;
            };
            tracing::debug!(target: "ai.provider", %request_id, "openai agent stream complete");
            Ok(turn)
        })
    }
}

fn agent_message_to_api(m: &AgentMessage) -> SimpleMessage<'_> {
    let tool_calls = m.tool_calls.as_ref().map(|calls| {
        calls
            .iter()
            .map(|c| ApiToolCall {
                id: &c.id,
                r#type: "function",
                function: ApiFunctionCall {
                    name: &c.name,
                    arguments: c.arguments.to_string(),
                },
            })
            .collect()
    });
    SimpleMessage {
        role: &m.role,
        content: m.content.as_deref(),
        tool_calls,
        tool_call_id: m.tool_call_id.as_deref(),
    }
}

#[derive(Serialize)]
struct ChatRequest<'a> {
    model: &'a str,
    messages: Vec<SimpleMessage<'a>>,
    stream: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    tools: Option<Vec<ApiTool<'a>>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    tool_choice: Option<&'a str>,
}

#[derive(Serialize)]
struct InfillChatRequestBody<'a> {
    model: &'a str,
    messages: Vec<SimpleMessage<'a>>,
    stream: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    temperature: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    max_tokens: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    frequency_penalty: Option<f32>,
}

#[derive(Serialize)]
struct SimpleMessage<'a> {
    role: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    content: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    tool_calls: Option<Vec<ApiToolCall<'a>>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    tool_call_id: Option<&'a str>,
}

#[derive(Serialize)]
struct ApiTool<'a> {
    r#type: &'a str,
    function: ApiFunction<'a>,
}

#[derive(Serialize)]
struct ApiFunction<'a> {
    name: &'a str,
    description: &'a str,
    parameters: &'a Value,
}

#[derive(Serialize)]
struct ApiToolCall<'a> {
    id: &'a str,
    r#type: &'a str,
    function: ApiFunctionCall<'a>,
}

#[derive(Serialize)]
struct ApiFunctionCall<'a> {
    name: &'a str,
    arguments: String,
}

#[async_trait]
impl Provider for OpenAiCompatProvider {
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
        if self.config.base_url.starts_with("mock://") {
            tracing::debug!(target: "ai.provider", %request_id, "mock openai completion");
            return Ok(chunk_text("println!(\"Hello\");"));
        }
        let messages = rewrite_consult_messages(selection, instruction, "");
        let text = self.consult(request_id, &messages, cancel).await?;
        Ok(chunk_text(&text))
    }
}
