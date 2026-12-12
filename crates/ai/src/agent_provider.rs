//! Agent-capable provider trait.

use std::sync::atomic::AtomicBool;

use crate::agent::{AgentMessage, AssistantTurn, ToolSpec};
use crate::provider::AiError;

pub trait AgentProvider: Send + Sync {
    fn complete_with_tools<'a>(
        &'a self,
        request_id: &'a str,
        messages: &'a [AgentMessage],
        tools: &'a [ToolSpec],
        cancel: &'a AtomicBool,
        on_text_delta: Box<dyn FnMut(&str) + Send + 'a>,
        on_thought_delta: Box<dyn FnMut(&str) + Send + 'a>,
    ) -> std::pin::Pin<
        Box<dyn std::future::Future<Output = Result<AssistantTurn, AiError>> + Send + 'a>,
    >;
}
