use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use photonix_core::{Transaction, TransactionKind};
use tracing::instrument;
use uuid::Uuid;

use crate::anthropic::{AnthropicConfig, AnthropicProvider};
use crate::mock::MockProvider;
use crate::ollama::{ConsultMessage, OllamaConfig, OllamaProvider};
use crate::openai_compat::{OpenAiCompatConfig, OpenAiCompatProvider};
use crate::provider::{rewrite_consult_messages, AiError, CustomLlmBackend, Provider};

#[derive(Debug, Clone)]
pub struct RewriteRequest {
    pub selection: String,
    pub instruction: String,
    /// Outline / surrounding context from `ContextPack` (never logged).
    pub context_prefix: String,
}

#[derive(Debug, Clone)]
pub struct RewriteResult {
    pub request_id: String,
    pub replacement: String,
    pub transaction: Transaction,
}

#[derive(Debug, Clone)]
pub struct AiPreview {
    pub request_id: String,
    pub replacement: String,
    pub range: std::ops::Range<usize>,
    pub transaction: Transaction,
}

#[derive(Clone)]
pub enum AiProviderKind {
    Mock,
    OpenAiCompat(OpenAiCompatConfig),
    Anthropic(AnthropicConfig),
    Local(OllamaConfig),
    Custom(Arc<dyn CustomLlmBackend>),
    Unsupported(String),
}

impl std::fmt::Debug for AiProviderKind {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Mock => f.write_str("Mock"),
            Self::OpenAiCompat(cfg) => f.debug_tuple("OpenAiCompat").field(cfg).finish(),
            Self::Anthropic(cfg) => f.debug_tuple("Anthropic").field(cfg).finish(),
            Self::Local(cfg) => f.debug_tuple("Local").field(cfg).finish(),
            Self::Custom(_) => f.write_str("Custom(<backend>)"),
            Self::Unsupported(msg) => f.debug_tuple("Unsupported").field(msg).finish(),
        }
    }
}

pub struct AiOrchestrator {
    kind: AiProviderKind,
}

impl AiOrchestrator {
    pub fn mock() -> Self {
        Self {
            kind: AiProviderKind::Mock,
        }
    }

    pub fn with_provider(kind: AiProviderKind) -> Self {
        Self { kind }
    }

    pub fn kind(&self) -> &AiProviderKind {
        &self.kind
    }

    async fn call_provider(
        &self,
        request_id: &str,
        selection: &str,
        instruction: &str,
        cancel: &AtomicBool,
    ) -> Result<Vec<crate::provider::AiChunk>, AiError> {
        match &self.kind {
            AiProviderKind::Mock => {
                MockProvider::new(30)
                    .stream_rewrite(request_id, selection, instruction, cancel)
                    .await
            }
            AiProviderKind::OpenAiCompat(cfg) => {
                OpenAiCompatProvider::new(cfg.clone())
                    .stream_rewrite(request_id, selection, instruction, cancel)
                    .await
            }
            AiProviderKind::Anthropic(cfg) => {
                AnthropicProvider::new(cfg.clone())
                    .stream_rewrite(request_id, selection, instruction, cancel)
                    .await
            }
            AiProviderKind::Local(cfg) => {
                OllamaProvider::new(cfg.clone())
                    .stream_rewrite(request_id, selection, instruction, cancel)
                    .await
            }
            AiProviderKind::Custom(backend) => {
                backend
                    .stream_rewrite(request_id, selection, instruction, cancel)
                    .await
            }
            AiProviderKind::Unsupported(name) => {
                Err(AiError::Failed(format!("Unknown AI provider: {name}")))
            }
        }
    }

    #[instrument(skip(self, messages, cancel, on_partial))]
    /// Show a chat reply progressively.
    ///
    /// `on_partial` is always called with the **full text accumulated so far**
    /// (a snapshot), never with a bare delta. UI layers can therefore replace
    /// their bubble contents with each value without losing earlier lines.
    pub async fn consult_stream<F>(
        &self,
        messages: &[ConsultMessage],
        cancel: &AtomicBool,
        mut on_partial: F,
    ) -> Result<String, AiError>
    where
        F: FnMut(&str) + Send,
    {
        let request_id = Uuid::new_v4().to_string();
        photonix_logging::px_debug!(
            target: "ai",
            op = "ai.consult",
            phase = "start",
            %request_id,
            "consult stream started"
        );
        let reply = match &self.kind {
            AiProviderKind::Mock => {
                let last = messages.last().map(|m| m.content.as_str()).unwrap_or("");
                MockProvider::new(30)
                    .stream_consult(&request_id, last, cancel, &mut on_partial)
                    .await
            }
            AiProviderKind::OpenAiCompat(cfg) => {
                OpenAiCompatProvider::new(cfg.clone())
                    .consult_stream(&request_id, messages, cancel, &mut on_partial)
                    .await
            }
            AiProviderKind::Anthropic(cfg) => {
                AnthropicProvider::new(cfg.clone())
                    .consult_stream(&request_id, messages, cancel, &mut on_partial)
                    .await
            }
            AiProviderKind::Local(cfg) => {
                OllamaProvider::new(cfg.clone())
                    .consult_stream(&request_id, messages, cancel, &mut on_partial)
                    .await
            }
            AiProviderKind::Custom(backend) => {
                backend
                    .consult_stream(&request_id, messages, cancel, &mut on_partial)
                    .await
            }
            AiProviderKind::Unsupported(name) => {
                Err(AiError::Failed(format!("Unknown AI provider: {name}")))
            }
        };
        match reply {
            Ok(reply) => {
                if cancel.load(Ordering::Relaxed) {
                    let err = AiError::Cancelled;
                    crate::provider::log_ai_outcome("ai.consult", &request_id, &err);
                    return Err(err);
                }
                if reply.is_empty() {
                    let err = AiError::Failed("empty consult reply".into());
                    crate::provider::log_ai_outcome("ai.consult", &request_id, &err);
                    return Err(err);
                }
                photonix_logging::px_info!(
                    target: "ai",
                    op = "ai.consult",
                    phase = "ok",
                    %request_id,
                    bytes = reply.len(),
                    "consult stream complete"
                );
                Ok(reply)
            }
            Err(err) => {
                crate::provider::log_ai_outcome("ai.consult", &request_id, &err);
                Err(err)
            }
        }
    }

    #[instrument(skip(self, messages, cancel))]
    pub async fn consult(
        &self,
        messages: &[ConsultMessage],
        cancel: &AtomicBool,
    ) -> Result<String, AiError> {
        self.consult_stream(messages, cancel, |_| {}).await
    }

    #[instrument(skip(self, request, cancel))]
    pub async fn rewrite_selection(
        &self,
        request: RewriteRequest,
        range: std::ops::Range<usize>,
        cancel: &AtomicBool,
    ) -> Result<RewriteResult, AiError> {
        let request_id = Uuid::new_v4().to_string();
        photonix_logging::px_debug!(
            target: "ai",
            op = "ai.rewrite",
            phase = "start",
            %request_id,
            "rewrite started"
        );
        let chunks = self
            .call_provider(
                &request_id,
                &request.selection,
                &request.instruction,
                cancel,
            )
            .await?;
        if cancel.load(Ordering::Relaxed) {
            let err = AiError::Cancelled;
            crate::provider::log_ai_outcome("ai.rewrite", &request_id, &err);
            return Err(err);
        }
        let replacement = chunks
            .into_iter()
            .filter(|c| !c.done || !c.text.is_empty())
            .map(|c| c.text)
            .collect::<String>()
            .trim()
            .to_string();
        let replacement = crate::sanitize_rewrite_output(&replacement);
        if replacement.is_empty() {
            let err = AiError::Failed("empty rewrite".into());
            crate::provider::log_ai_outcome("ai.rewrite", &request_id, &err);
            return Err(err);
        }
        let transaction = Transaction {
            kind: TransactionKind::Ai,
            label: Some("ai rewrite".into()),
            edits: vec![photonix_core::Edit {
                range: range.clone(),
                new_text: photonix_core::EditText::from_text(&replacement),
            }],
        };
        photonix_logging::px_info!(
            target: "ai",
            op = "ai.rewrite",
            phase = "ok",
            %request_id,
            bytes = replacement.len(),
            "rewrite complete"
        );
        Ok(RewriteResult {
            request_id,
            replacement,
            transaction,
        })
    }

    pub async fn stream_rewrite_selection<F>(
        &self,
        request: RewriteRequest,
        range: std::ops::Range<usize>,
        cancel: &AtomicBool,
        mut on_partial: F,
    ) -> Result<RewriteResult, AiError>
    where
        F: FnMut(&str) + Send,
    {
        let request_id = Uuid::new_v4().to_string();
        photonix_logging::px_debug!(
            target: "ai",
            op = "ai.rewrite",
            phase = "start",
            %request_id,
            stream = true,
            "stream rewrite started"
        );
        let messages = rewrite_consult_messages(
            &request.selection,
            &request.instruction,
            &request.context_prefix,
        );
        let replacement = match &self.kind {
            AiProviderKind::Mock => {
                let chunks = self
                    .call_provider(
                        &request_id,
                        &request.selection,
                        &request.instruction,
                        cancel,
                    )
                    .await?;
                if cancel.load(Ordering::Relaxed) {
                    return Err(AiError::Cancelled);
                }
                let mut replacement = String::new();
                for chunk in chunks {
                    if cancel.load(Ordering::Relaxed) {
                        return Err(AiError::Cancelled);
                    }
                    if chunk.done {
                        break;
                    }
                    replacement.push_str(&chunk.text);
                    on_partial(&replacement);
                }
                replacement.trim().to_string()
            }
            AiProviderKind::OpenAiCompat(cfg) => {
                OpenAiCompatProvider::new(cfg.clone())
                    .consult_stream(&request_id, &messages, cancel, |partial| {
                        on_partial(partial);
                    })
                    .await?
            }
            AiProviderKind::Anthropic(cfg) => {
                AnthropicProvider::new(cfg.clone())
                    .consult_stream(&request_id, &messages, cancel, |partial| {
                        on_partial(partial);
                    })
                    .await?
            }
            AiProviderKind::Local(cfg) => {
                OllamaProvider::new(cfg.clone())
                    .consult_stream(&request_id, &messages, cancel, |partial| {
                        on_partial(partial);
                    })
                    .await?
            }
            AiProviderKind::Custom(backend) => {
                backend
                    .consult_stream(&request_id, &messages, cancel, &mut |partial| {
                        on_partial(partial);
                    })
                    .await?
            }
            AiProviderKind::Unsupported(name) => {
                let err = AiError::Failed(format!("Unknown AI provider: {name}"));
                crate::provider::log_ai_outcome("ai.rewrite", &request_id, &err);
                return Err(err);
            }
        };
        if cancel.load(Ordering::Relaxed) {
            let err = AiError::Cancelled;
            crate::provider::log_ai_outcome("ai.rewrite", &request_id, &err);
            return Err(err);
        }
        let replacement = replacement.trim().to_string();
        let replacement = crate::sanitize_rewrite_output(&replacement);
        if replacement.is_empty() {
            let err = AiError::Failed("empty rewrite".into());
            crate::provider::log_ai_outcome("ai.rewrite", &request_id, &err);
            return Err(err);
        }
        let transaction = Transaction {
            kind: TransactionKind::Ai,
            label: Some("ai rewrite".into()),
            edits: vec![photonix_core::Edit {
                range: range.clone(),
                new_text: photonix_core::EditText::from_text(&replacement),
            }],
        };
        photonix_logging::px_info!(
            target: "ai",
            op = "ai.rewrite",
            phase = "ok",
            %request_id,
            bytes = replacement.len(),
            "stream rewrite complete"
        );
        Ok(RewriteResult {
            request_id,
            replacement,
            transaction,
        })
    }

    pub async fn preview_rewrite(
        &self,
        request: RewriteRequest,
        range: std::ops::Range<usize>,
        cancel: &AtomicBool,
    ) -> Result<AiPreview, AiError> {
        let result = self
            .rewrite_selection(request, range.clone(), cancel)
            .await?;
        Ok(AiPreview {
            request_id: result.request_id,
            replacement: result.replacement,
            range,
            transaction: result.transaction,
        })
    }
}

impl Default for AiOrchestrator {
    fn default() -> Self {
        Self::mock()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicBool;

    #[tokio::test]
    async fn unsupported_provider_returns_error() {
        let ai = AiOrchestrator::with_provider(AiProviderKind::Unsupported("bogus".into()));
        let cancel = AtomicBool::new(false);
        let err = ai.consult(&[], &cancel).await.unwrap_err();
        assert!(matches!(err, AiError::Failed(_)));
    }

    #[tokio::test]
    async fn mock_rewrite_returns_transaction() {
        let ai = AiOrchestrator::mock();
        let cancel = AtomicBool::new(false);
        let result = ai
            .rewrite_selection(
                RewriteRequest {
                    selection: "hello world".into(),
                    instruction: "polish".into(),
                    context_prefix: String::new(),
                },
                0..11,
                &cancel,
            )
            .await
            .unwrap();
        assert!(!result.replacement.is_empty());
        assert!(matches!(result.transaction.kind, TransactionKind::Ai));
    }

    #[tokio::test]
    async fn mock_consult_cancel_returns_cancelled() {
        use std::sync::Arc;
        use std::time::Duration;

        let ai = AiOrchestrator::mock();
        let cancel = Arc::new(AtomicBool::new(false));
        let flag = cancel.clone();
        let handle = tokio::spawn(async move {
            ai.consult(
                &[ConsultMessage {
                    role: "user".into(),
                    content: "hello there friend".into(),
                }],
                &flag,
            )
            .await
        });
        tokio::time::sleep(Duration::from_millis(10)).await;
        cancel.store(true, Ordering::Relaxed);
        assert!(matches!(handle.await.unwrap(), Err(AiError::Cancelled)));
    }
}
