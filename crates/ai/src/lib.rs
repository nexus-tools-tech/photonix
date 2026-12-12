//! AI orchestration, providers, and policy.

mod agent;
mod agent_provider;
mod anthropic;
mod completion;
mod context;
mod http;
mod infill;
mod infill_block;
mod infill_postprocess;
mod mock;
mod mock_agent;
mod ollama;
mod openai_compat;
mod orchestrator;
pub mod patch;
mod permission;
mod policy;
mod provider;
mod skill;
mod sse;
mod tool_stream;
mod tools;
mod url;

pub use agent::{
    agent_message_to_provider_json, build_system_prompt, run_agent_turn, AgentEvent,
    AgentLoopConfig, AgentMessage, AgentPromptContext, AgentRunInput, AgentRunResult,
    AgentSession, AssistantTurn, FinishReason, StopReason, ToolCall, ToolSpec,
};
pub use agent_provider::AgentProvider;
pub use anthropic::{AnthropicConfig, AnthropicProvider};
pub use async_trait::async_trait;
pub use http::{build_http_client, build_local_http_client};
pub use completion::{CompletionLength, CompletionPack, CompletionRequest, CompletionService};
pub use context::ContextPack;
pub use infill::{
    detect_natural_language, infill_text_stats, log_infill_cancel, log_infill_outcome,
    log_infill_ui, InfillChatRequest,
};
pub use infill_block::{
    classify_block, heading_path_before, heading_path_before_cursor, in_fence_at_line,
    in_fence_in_text, in_frontmatter_at_document, in_frontmatter_at_line, max_tokens_for,
    BlockKind, CompletionLengthTier,
};
pub use infill_postprocess::{
    completion_repeats_prefix, fallback_infill, postprocess_infill, sanitize_rewrite_output,
};
pub use mock::MockInfillBackend;
pub use mock::MockProvider;
pub use mock_agent::{MockAgentProvider, MockAgentStep};
pub use ollama::{ConsultMessage, OllamaConfig, OllamaProvider};
pub use openai_compat::OpenAiInfillBackend;
pub use openai_compat::{OpenAiCompatConfig, OpenAiCompatProvider};
pub use orchestrator::{AiOrchestrator, AiPreview, AiProviderKind, RewriteRequest, RewriteResult};
pub use patch::{
    build_inline_preview, build_rewrite_preview, char_in_preview_delete, char_in_preview_insert,
    unified_diff, DiffHunk, DiffKind, InlinePreview,
};
pub use permission::{
    default_ruleset, PermissionAction, PermissionDecision, PermissionError, PermissionGate,
    PermissionRequest, PermissionRule, Ruleset,
};
pub use policy::{assert_in_workspace, filter_paths, PolicyError};
pub use provider::{
    chunk_text, is_retryable_transport_error, rewrite_consult_messages, send_llm_request,
    send_llm_request_timed, AiChunk, AiError, CustomInfillBackend, CustomLlmBackend, Provider,
};
pub use skill::{SkillCatalog, SkillInfo};
pub use tool_stream::{extract_embedded_tool_calls, read_chat_with_tools_sse, StreamingToolCallFilter};
pub use tools::{
    host::{EditMeta, HostError, ToolHost, WriteMeta},
    ToolError, ToolOutput, ToolRegistry, WorkspaceTool,
};
