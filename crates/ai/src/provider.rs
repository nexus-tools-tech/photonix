use std::sync::atomic::AtomicBool;
use std::time::Duration;

use async_trait::async_trait;

use crate::infill::InfillChatRequest;
use crate::ollama::ConsultMessage;

#[allow(dead_code)]
const LLM_HEADERS_TIMEOUT: Duration = Duration::from_secs(30);

/// Wait for HTTP response headers without bounding the subsequent SSE stream.
#[allow(dead_code)]
pub async fn send_llm_request(req: reqwest::RequestBuilder) -> Result<reqwest::Response, AiError> {
    send_llm_request_timed(req, LLM_HEADERS_TIMEOUT).await
}

pub async fn send_llm_request_timed(
    req: reqwest::RequestBuilder,
    timeout: Duration,
) -> Result<reqwest::Response, AiError> {
    match tokio::time::timeout(timeout, req.send()).await {
        Ok(Ok(resp)) => Ok(resp),
        Ok(Err(e)) => Err(AiError::Failed(e.to_string())),
        Err(_) => Err(AiError::Failed(
            "timed out waiting for LLM response headers".into(),
        )),
    }
}

pub fn is_retryable_transport_error(err: &AiError) -> bool {
    let msg = err.to_string().to_lowercase();
    msg.contains("error sending request")
        || msg.contains("timed out")
        || msg.contains("connection")
        || msg.contains("error decoding response")
        || msg.contains("unexpected eof")
}

#[derive(Debug, thiserror::Error)]
pub enum AiError {
    #[error("provider cancelled")]
    Cancelled,
    #[error("model does not support tool/function calling: {0}")]
    ToolsUnsupported(String),
    #[error("credits exhausted: {0}")]
    CreditsExhausted(String),
    #[error("provider failed: {0}")]
    Failed(String),
}

/// Classify HTTP errors from tool-calling chat completion requests.
pub fn classify_tools_http_error(status: u16, body: &str) -> AiError {
    let lower = body.to_lowercase();
    let tools_related =
        lower.contains("tool") || lower.contains("function") || lower.contains("functions");
    let unsupported = lower.contains("not support")
        || lower.contains("unsupported")
        || lower.contains("unknown field")
        || lower.contains("invalid parameter");
    if tools_related && unsupported {
        return AiError::ToolsUnsupported(format!("HTTP {status}: {body}"));
    }
    if status == 404 && lower.contains("chat/completions") {
        return AiError::ToolsUnsupported(format!(
            "HTTP {status}: endpoint not found — for Ollama use an OpenAI-compatible base URL (e.g. http://127.0.0.1:11434)"
        ));
    }
    if status == 429 {
        return AiError::Failed(format!(
            "Request rate limit or concurrency limit exceeded (HTTP 429): {body}"
        ));
    }
    AiError::Failed(format!("HTTP {status}: {body}"))
}

#[derive(Debug, Clone)]
pub struct AiChunk {
    pub text: String,
    pub done: bool,
}

pub fn chunk_text(text: &str) -> Vec<AiChunk> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return vec![AiChunk {
            text: String::new(),
            done: true,
        }];
    }
    let words: Vec<&str> = trimmed.split_whitespace().collect();
    let mut chunks = Vec::new();
    for (idx, word) in words.iter().enumerate() {
        let piece = if idx == 0 {
            (*word).to_string()
        } else {
            format!(" {word}")
        };
        chunks.push(AiChunk {
            text: piece,
            done: false,
        });
    }
    chunks.push(AiChunk {
        text: String::new(),
        done: true,
    });
    chunks
}

/// Log structured outcome for AI operations (orchestrator + providers).
pub fn log_ai_outcome(op: &str, request_id: &str, err: &AiError) {
    match err {
        AiError::Cancelled => {
            photonix_logging::px_info!(
                target: "ai",
                op = op,
                phase = "skip",
                %request_id,
                reason = "cancelled",
                "ai request cancelled"
            );
        }
        AiError::ToolsUnsupported(msg) => {
            let msg = photonix_logging::redact_message(msg);
            photonix_logging::px_warn!(
                target: "ai",
                op = op,
                phase = "degrade",
                %request_id,
                error = %msg,
                "ai tools unsupported"
            );
        }
        AiError::CreditsExhausted(msg) => {
            let msg = photonix_logging::redact_message(msg);
            photonix_logging::px_warn!(
                target: "ai",
                op = op,
                phase = "fail",
                %request_id,
                reason = "credits_exhausted",
                error = %msg,
                "platform credits exhausted"
            );
        }
        AiError::Failed(msg) => {
            let msg = photonix_logging::redact_message(msg);
            let reason = if msg.to_lowercase().contains("api key") {
                "no_api_key"
            } else {
                "failed"
            };
            photonix_logging::px_error!(
                target: "ai",
                op = op,
                phase = "fail",
                %request_id,
                reason = reason,
                error = %msg,
                "ai request failed"
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classify_tools_http_error_detects_unsupported() {
        let err = classify_tools_http_error(400, "tools not supported by this model");
        assert!(matches!(err, AiError::ToolsUnsupported(_)));
    }
}

pub fn rewrite_consult_messages(
    selection: &str,
    instruction: &str,
    context_prefix: &str,
) -> Vec<ConsultMessage> {
    let mut user = format!("Instruction: {instruction}\n\n");
    if !context_prefix.trim().is_empty() {
        user.push_str(context_prefix.trim());
        user.push_str("\n\n");
    }
    user.push_str("Selected text to rewrite:\n");
    user.push_str(selection);
    vec![
        ConsultMessage {
            role: "system".into(),
            content: "You rewrite user-selected text in place. \
                      Strictly preserve the original language and tone of the selected text unless the user instruction explicitly requests translation. \
                      Even if the user instruction is in English (e.g. 'polish', 'simplify', 'make concise'), the rewritten text MUST remain in the language of the selected text. \
                      Reply with only the rewritten text — no explanations, quotes, or markdown fences."
                .into(),
        },
        ConsultMessage {
            role: "user".into(),
            content: user,
        },
    ]
}

#[cfg(test)]
mod rewrite_message_tests {
    use super::*;

    #[test]
    fn rewrite_messages_include_context_and_instruction() {
        let msgs =
            rewrite_consult_messages("原文段落。", "写短一点", "Surrounding context:\n前文。\n");
        assert!(msgs[0].content.contains("rewritten text"));
        assert!(msgs[1].content.contains("写短一点"));
        assert!(msgs[1].content.contains("Surrounding context"));
        assert!(msgs[1].content.contains("原文段落"));
        assert!(!msgs[0].content.contains("PREFIX"));
    }

    #[test]
    fn rewrite_messages_work_without_context_prefix() {
        let msgs = rewrite_consult_messages("hello", "polish", "");
        assert!(msgs[1].content.contains("Selected text to rewrite"));
        assert!(msgs[1].content.contains("hello"));
    }
}

#[async_trait]
pub trait Provider: Send + Sync {
    async fn stream_rewrite(
        &self,
        request_id: &str,
        selection: &str,
        instruction: &str,
        cancel: &AtomicBool,
    ) -> Result<Vec<AiChunk>, AiError>;
}

/// Extensible backend trait for custom / host-managed LLM streams (chat & rewrite).
#[async_trait]
pub trait CustomLlmBackend: Send + Sync {
    async fn stream_rewrite(
        &self,
        request_id: &str,
        selection: &str,
        instruction: &str,
        cancel: &AtomicBool,
    ) -> Result<Vec<AiChunk>, AiError>;

    async fn consult_stream(
        &self,
        request_id: &str,
        messages: &[ConsultMessage],
        cancel: &AtomicBool,
        on_partial: &mut (dyn for<'s> FnMut(&'s str) + Send),
    ) -> Result<String, AiError>;
}

/// Extensible backend trait for custom / host-managed inline Tab completion.
#[async_trait]
pub trait CustomInfillBackend: Send + Sync {
    async fn infill_stream(
        &self,
        request_id: &str,
        req: &InfillChatRequest,
        cancel: &AtomicBool,
        on_partial: &mut (dyn for<'s> FnMut(&'s str) + Send),
    ) -> Result<String, AiError>;
}
