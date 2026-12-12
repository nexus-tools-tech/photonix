//! Ollama local model via OpenAI-compatible API.

use std::sync::atomic::{AtomicBool, Ordering};

use async_trait::async_trait;
use serde::Serialize;

use crate::http::build_local_http_client;
use crate::provider::{chunk_text, rewrite_consult_messages, AiChunk, AiError, Provider};
use crate::url::chat_completions_url;

#[derive(Debug, Clone)]
pub struct OllamaConfig {
    pub base_url: String,
    pub model: String,
}

impl Default for OllamaConfig {
    fn default() -> Self {
        Self {
            base_url: "http://127.0.0.1:11434/v1".into(),
            model: "llama3.2".into(),
        }
    }
}

pub struct OllamaProvider {
    config: OllamaConfig,
    client: reqwest::Client,
}

impl OllamaProvider {
    pub fn new(config: OllamaConfig) -> Self {
        Self {
            config,
            client: build_local_http_client(),
        }
    }

    fn chat_url(&self) -> String {
        chat_completions_url(&self.config.base_url)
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
        let body = ChatRequest {
            model: &self.config.model,
            messages: messages
                .iter()
                .map(|m| Message {
                    role: &m.role,
                    content: &m.content,
                })
                .collect(),
            stream: true,
        };
        let resp = self
            .client
            .post(self.chat_url())
            .json(&body)
            .send()
            .await
            .map_err(|e| AiError::Failed(e.to_string()))?;
        if cancel.load(Ordering::Relaxed) {
            return Err(AiError::Cancelled);
        }
        // `on_partial` contract: emit the full reply accumulated so far.
        let mut snapshot = String::new();
        let text = crate::sse::read_chat_completion_sse(resp, cancel, |delta| {
            snapshot.push_str(delta);
            on_partial(&snapshot);
        })
        .await?;
        tracing::debug!(target: "ai.provider", %request_id, "ollama stream complete");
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
}

#[derive(Debug, Clone)]
pub struct ConsultMessage {
    pub role: String,
    pub content: String,
}

#[derive(Serialize)]
struct ChatRequest<'a> {
    model: &'a str,
    messages: Vec<Message<'a>>,
    stream: bool,
}

#[derive(Serialize)]
struct Message<'a> {
    role: &'a str,
    content: &'a str,
}

#[async_trait]
impl Provider for OllamaProvider {
    async fn stream_rewrite(
        &self,
        request_id: &str,
        selection: &str,
        instruction: &str,
        cancel: &AtomicBool,
    ) -> Result<Vec<AiChunk>, AiError> {
        let messages = rewrite_consult_messages(selection, instruction, "");
        let text = self.consult(request_id, &messages, cancel).await?;
        Ok(chunk_text(&text))
    }
}
