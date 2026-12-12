use std::sync::atomic::{AtomicBool, Ordering};

use async_trait::async_trait;
use tokio::time::{sleep, Duration};
use tracing::info;

use crate::infill::{check_cancel, InfillChatRequest};
use crate::provider::{AiChunk, AiError, Provider};

pub struct MockProvider {
    chunk_delay_ms: u64,
}

impl MockProvider {
    pub fn new(chunk_delay_ms: u64) -> Self {
        Self { chunk_delay_ms }
    }

    /// `on_partial` receives the accumulated reply text (snapshot), not a delta.
    pub async fn stream_consult<F>(
        &self,
        request_id: &str,
        last_user_message: &str,
        cancel: &AtomicBool,
        mut on_partial: F,
    ) -> Result<String, AiError>
    where
        F: FnMut(&str),
    {
        info!(target: "ai.provider", %request_id, "mock consult started");
        let reply = format!("[mock] {last_user_message}");
        let chunks = self
            .stream_text(request_id, &reply, cancel, "mock consult")
            .await?;
        let mut assembled = String::new();
        for chunk in chunks {
            if chunk.done {
                break;
            }
            assembled.push_str(&chunk.text);
            on_partial(&assembled);
        }
        Ok(assembled)
    }

    async fn stream_text(
        &self,
        request_id: &str,
        text: &str,
        cancel: &AtomicBool,
        label: &str,
    ) -> Result<Vec<AiChunk>, AiError> {
        let words: Vec<&str> = text.split_whitespace().collect();
        let mut chunks = Vec::new();
        let mut assembled = String::new();
        for (idx, word) in words.iter().enumerate() {
            if cancel.load(Ordering::Relaxed) {
                info!(target: "ai.provider", %request_id, "{label} cancelled");
                return Err(AiError::Cancelled);
            }
            sleep(Duration::from_millis(self.chunk_delay_ms)).await;
            let piece = if idx == 0 {
                (*word).to_string()
            } else {
                format!(" {word}")
            };
            assembled.push_str(&piece);
            chunks.push(AiChunk {
                text: piece,
                done: false,
            });
        }
        if cancel.load(Ordering::Relaxed) {
            return Err(AiError::Cancelled);
        }
        chunks.push(AiChunk {
            text: String::new(),
            done: true,
        });
        info!(target: "ai.provider", %request_id, "{label} finished");
        let _ = assembled;
        Ok(chunks)
    }
}

/// Deterministic infill backend for tests.
pub struct MockInfillBackend {
    chunk_delay_ms: u64,
}

impl MockInfillBackend {
    pub fn new(chunk_delay_ms: u64) -> Self {
        Self { chunk_delay_ms }
    }

    pub async fn infill_stream<F>(
        &self,
        request_id: &str,
        req: &InfillChatRequest,
        cancel: &AtomicBool,
        mut on_partial: F,
    ) -> Result<String, AiError>
    where
        F: FnMut(&str) + Send,
    {
        check_cancel(cancel)?;
        let user = req
            .messages
            .iter()
            .find(|m| m.role == "user")
            .map(|m| m.content.as_str())
            .unwrap_or("");
        let suffix = extract_tag(user, "SUFFIX").unwrap_or_default();
        let completion = if suffix.is_empty() {
            "continued text".into()
        } else {
            format!("inserted before {suffix}")
        };
        let words: Vec<&str> = completion.split_whitespace().collect();
        let mut assembled = String::new();
        for (idx, word) in words.iter().enumerate() {
            check_cancel(cancel)?;
            sleep(Duration::from_millis(self.chunk_delay_ms)).await;
            if idx > 0 {
                assembled.push(' ');
            }
            assembled.push_str(word);
            on_partial(&assembled);
        }
        info!(target: "ai.provider", %request_id, "mock infill finished");
        Ok(assembled)
    }
}

fn extract_tag(text: &str, tag: &str) -> Option<String> {
    let open = format!("<{tag}>");
    let close = format!("</{tag}>");
    let start = text.find(&open)? + open.len();
    let end = text[start..].find(&close)? + start;
    Some(text[start..end].trim().to_string())
}

#[async_trait]
impl Provider for MockProvider {
    async fn stream_rewrite(
        &self,
        request_id: &str,
        selection: &str,
        instruction: &str,
        cancel: &AtomicBool,
    ) -> Result<Vec<AiChunk>, AiError> {
        info!(target: "ai.provider", %request_id, "mock rewrite started");
        let rewritten = format!(
            "[AI:{instruction}] {}",
            selection.split_whitespace().collect::<Vec<_>>().join(" ")
        );
        self.stream_text(request_id, &rewritten, cancel, "mock rewrite")
            .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn streams_multiple_chunks() {
        let provider = MockProvider::new(1);
        let cancel = AtomicBool::new(false);
        let chunks = provider
            .stream_rewrite("id", "hello world", "polish", &cancel)
            .await
            .unwrap();
        assert!(chunks.len() >= 2);
        assert!(chunks.last().unwrap().done);
    }

    #[tokio::test]
    async fn consult_partials_are_full_snapshots() {
        let provider = MockProvider::new(0);
        let cancel = AtomicBool::new(false);
        let mut seen = Vec::new();
        let reply = provider
            .stream_consult("id", "one two", &cancel, |partial| {
                seen.push(partial.to_string());
            })
            .await
            .unwrap();
        assert!(!seen.is_empty());
        assert_eq!(seen.last().unwrap(), &reply);
        for pair in seen.windows(2) {
            assert!(
                pair[1].starts_with(&pair[0]),
                "partial must be a growing snapshot: {:?}",
                pair
            );
        }
    }

    #[tokio::test]
    async fn cancel_stops_stream() {
        use std::sync::Arc;
        let provider = MockProvider::new(50);
        let cancel = Arc::new(AtomicBool::new(false));
        let cancel_flag = cancel.clone();
        let handle = tokio::spawn(async move {
            provider
                .stream_rewrite("id", "one two three four", "x", &cancel_flag)
                .await
        });
        tokio::time::sleep(Duration::from_millis(10)).await;
        cancel.store(true, Ordering::Relaxed);
        assert!(matches!(handle.await.unwrap(), Err(AiError::Cancelled)));
    }
}
