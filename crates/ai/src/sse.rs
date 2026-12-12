//! OpenAI-compatible SSE stream reader.

use std::sync::atomic::{AtomicBool, Ordering};

use reqwest::Response;
use serde::Deserialize;

use crate::provider::AiError;

#[derive(Deserialize)]
struct StreamChunk {
    choices: Vec<StreamChoice>,
}

#[derive(Deserialize)]
struct StreamChoice {
    delta: StreamDelta,
}

#[derive(Deserialize)]
struct StreamDelta {
    content: Option<String>,
}

/// Read an OpenAI-compatible SSE chat stream.
///
/// `on_delta` receives only the newly arrived text chunk. Callers that expose a
/// public `on_partial` callback are responsible for accumulating snapshots.
pub async fn read_chat_completion_sse(
    resp: Response,
    cancel: &AtomicBool,
    mut on_delta: impl FnMut(&str),
) -> Result<String, AiError> {
    if cancel.load(Ordering::Relaxed) {
        return Err(AiError::Cancelled);
    }
    if !resp.status().is_success() {
        let status = resp.status();
        let body = resp.text().await.unwrap_or_default();
        let body = if body.len() > 256 {
            format!("{}…", body.chars().take(256).collect::<String>())
        } else {
            body
        };
        let body = photonix_logging::redact_message(&body);
        return Err(AiError::Failed(format!("HTTP {status}: {body}")));
    }

    let mut text = String::new();
    let mut stream = resp.bytes_stream();
    let mut buffer = String::new();

    use futures::StreamExt;
    while let Some(chunk) = stream.next().await {
        if cancel.load(Ordering::Relaxed) {
            return Err(AiError::Cancelled);
        }
        let chunk = chunk.map_err(|e| AiError::Failed(e.to_string()))?;
        buffer.push_str(&String::from_utf8_lossy(&chunk));
        drain_sse_buffer(&mut buffer, &mut text, &mut on_delta);
    }

    if !buffer.trim().is_empty() {
        let line = buffer.trim().to_string();
        if let Some(delta) = parse_sse_data_line(&line) {
            text.push_str(&delta);
            on_delta(&delta);
        }
    }

    if text.trim().is_empty() {
        return Err(AiError::Failed("empty stream reply".into()));
    }
    Ok(text.trim().to_string())
}

fn drain_sse_buffer(buffer: &mut String, text: &mut String, on_delta: &mut impl FnMut(&str)) {
    while let Some(pos) = buffer.find('\n') {
        let line = buffer[..pos].trim().to_string();
        buffer.drain(..=pos);
        if let Some(delta) = parse_sse_data_line(&line) {
            text.push_str(&delta);
            on_delta(&delta);
        }
    }
}

fn parse_sse_data_line(line: &str) -> Option<String> {
    let line = line.trim();
    let payload = line.strip_prefix("data:")?.trim();
    if payload == "[DONE]" {
        return None;
    }
    let chunk: StreamChunk = serde_json::from_str(payload).ok()?;
    chunk.choices.first().and_then(|c| c.delta.content.clone())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_data_with_and_without_space() {
        assert_eq!(
            parse_sse_data_line(r#"data: {"choices":[{"delta":{"content":"hi"}}]}"#),
            Some("hi".into())
        );
        assert_eq!(
            parse_sse_data_line(r#"data:{"choices":[{"delta":{"content":"x"}}]}"#),
            Some("x".into())
        );
    }

    #[test]
    fn ignores_done_marker() {
        assert_eq!(parse_sse_data_line("data: [DONE]"), None);
    }
}
