//! Inline ghost (Tab) completion via FIM infill.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use photonix_core::LanguageHint;

use crate::infill::{infill_messages, log_infill_fail, InfillChatRequest};
use crate::infill_block::BlockKind;
use crate::infill_postprocess::{fallback_infill, postprocess_infill};
use crate::mock::MockInfillBackend;
use crate::openai_compat::{OpenAiCompatConfig, OpenAiInfillBackend};
use crate::provider::{AiError, CustomInfillBackend};

/// Full context for a single infill request.
#[derive(Debug, Clone)]
pub struct CompletionPack {
    pub prefix: String,
    pub suffix: String,
    pub line_prefix: String,
    pub language: LanguageHint,
    pub block_kind: BlockKind,
    pub heading_path: String,
    pub style_suffix: String,
    pub file_hint: String,
    pub max_tokens: u32,
    /// Optional few-shot examples from recent accepts (prefix tail + insert + suffix head).
    pub few_shot: Vec<String>,
    /// Optional related open-file snippets (bounded).
    pub related_snippets: Vec<String>,
    /// When true, user recently rejected this cache key — ask model not to repeat.
    pub recent_reject: bool,
    /// Optional user instruction from the inline Ctrl+K prompt (never logged).
    pub user_instruction: String,
}

/// Legacy request shape kept for tests migrating to `CompletionPack`.
#[derive(Debug, Clone)]
pub struct CompletionRequest {
    pub prefix: String,
    pub language: LanguageHint,
    pub max_lines: usize,
}

enum InfillBackendKind {
    OpenAi(OpenAiInfillBackend),
    Custom(Arc<dyn CustomInfillBackend>),
    Mock(MockInfillBackend),
}

impl InfillBackendKind {
    async fn stream_infill<F>(
        &self,
        request_id: &str,
        req: &InfillChatRequest,
        cancel: &AtomicBool,
        mut on_partial: F,
    ) -> Result<String, AiError>
    where
        F: FnMut(&str) + Send,
    {
        match self {
            Self::OpenAi(b) => b.infill_stream(request_id, req, cancel, on_partial).await,
            Self::Custom(b) => {
                b.infill_stream(request_id, req, cancel, &mut on_partial)
                    .await
            }
            Self::Mock(b) => b.infill_stream(request_id, req, cancel, on_partial).await,
        }
    }
}

pub struct CompletionService {
    backend: InfillBackendKind,
}

impl CompletionService {
    pub fn new(config: OpenAiCompatConfig) -> Self {
        Self {
            backend: InfillBackendKind::OpenAi(OpenAiInfillBackend::new(config)),
        }
    }

    pub fn from_openai_compat(config: OpenAiCompatConfig) -> Self {
        Self::new(config)
    }

    pub fn mock() -> Self {
        Self {
            backend: InfillBackendKind::Mock(MockInfillBackend::new(1)),
        }
    }

    pub fn custom(backend: Arc<dyn CustomInfillBackend>) -> Self {
        Self {
            backend: InfillBackendKind::Custom(backend),
        }
    }

    pub async fn complete_pack<F>(
        &self,
        pack: &CompletionPack,
        cancel: &AtomicBool,
        request_id: &str,
        mut on_partial: F,
    ) -> Result<String, AiError>
    where
        F: FnMut(&str) + Send,
    {
        if cancel.load(Ordering::Relaxed) {
            return Err(AiError::Cancelled);
        }
        let started = std::time::Instant::now();
        photonix_logging::px_info!(
            target: "ai",
            op = "ai.infill",
            phase = "start",
            %request_id,
            block = pack.block_kind.as_str(),
            prefix_chars = pack.prefix.chars().count(),
            suffix_chars = pack.suffix.chars().count(),
            related_n = pack.related_snippets.len(),
            few_shot_n = 0u32,
            max_tokens = pack.max_tokens,
            has_instruction = !pack.user_instruction.trim().is_empty(),
            "infill requested"
        );

        let lang = infill_language_label(pack.language, &pack.prefix);
        let mut extras = String::new();
        // Never inject pack.few_shot: accepted INSERT examples make the model
        // repeat the last Tab result instead of continuing PREFIX.
        if !pack.related_snippets.is_empty() {
            let mut related_n = 0u32;
            extras
                .push_str("Optional related notes (ignore unless they continue PREFIX's topic):\n");
            for snip in &pack.related_snippets {
                if snippet_duplicates_prefix(snip, &pack.prefix) {
                    continue;
                }
                extras.push_str(&format!("--- file {related_n} ---\n{snip}\n"));
                related_n += 1;
            }
            if related_n == 0 {
                extras.clear();
            }
        }
        if pack.recent_reject {
            extras.push_str("Do not repeat the last rejected insertion.\n");
        }
        let messages = infill_messages(
            &lang,
            pack.block_kind.as_str(),
            &pack.heading_path,
            &pack.style_suffix,
            &pack.file_hint,
            &pack.prefix,
            &pack.suffix,
            extras.trim(),
            &pack.user_instruction,
        );

        let req = InfillChatRequest {
            messages,
            temperature: infill_temperature(pack.block_kind),
            max_tokens: pack.max_tokens,
            frequency_penalty: infill_frequency_penalty(pack.block_kind),
        };

        let raw = match self
            .backend
            .stream_infill(request_id, &req, cancel, |partial| {
                if let Some(processed) = postprocess_infill(
                    partial,
                    &pack.prefix,
                    &pack.suffix,
                    pack.block_kind,
                    &pack.line_prefix,
                ) {
                    on_partial(&processed);
                }
            })
            .await
        {
            Ok(t) => t,
            Err(err) => {
                log_infill_fail(request_id, &err);
                return Err(err);
            }
        };

        if cancel.load(Ordering::Relaxed) {
            return Err(AiError::Cancelled);
        }

        let text = match postprocess_infill(
            &raw,
            &pack.prefix,
            &pack.suffix,
            pack.block_kind,
            &pack.line_prefix,
        ) {
            Some(text) => text,
            None => {
                photonix_logging::px_info!(
                    target: "ai",
                    op = "ai.infill",
                    phase = "degrade",
                    %request_id,
                    block = pack.block_kind.as_str(),
                    reason = "empty_after_postprocess",
                    "infill postprocess dropped output; trying fallback"
                );
                match fallback_infill(&raw, &pack.prefix, &pack.suffix) {
                    Some(text) => text,
                    None => {
                        let err = AiError::Failed("empty completion".into());
                        log_infill_fail(request_id, &err);
                        return Err(err);
                    }
                }
            }
        };

        let latency_ms = started.elapsed().as_millis();
        let (chars, lines, first_line_empty) = crate::infill::infill_text_stats(&text);
        photonix_logging::px_info!(
            target: "ai",
            op = "ai.infill",
            phase = "ok",
            %request_id,
            block = pack.block_kind.as_str(),
            latency_ms,
            chars,
            lines,
            first_line_empty,
            "infill complete"
        );

        Ok(text)
    }

    /// Legacy API: builds a minimal pack from prefix-only request.
    pub async fn complete(
        &self,
        req: CompletionRequest,
        cancel: &AtomicBool,
    ) -> Result<String, AiError> {
        let pack = CompletionPack {
            prefix: req.prefix.clone(),
            suffix: String::new(),
            line_prefix: String::new(),
            language: req.language,
            block_kind: BlockKind::ParagraphEnd,
            heading_path: String::new(),
            style_suffix: String::new(),
            file_hint: String::new(),
            max_tokens: (req.max_lines as u32).saturating_mul(40).max(48),
            few_shot: Vec::new(),
            related_snippets: Vec::new(),
            recent_reject: false,
            user_instruction: String::new(),
        };
        self.complete_pack(&pack, cancel, "legacy", |_| {}).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use photonix_core::LanguageHint;

    #[tokio::test]
    async fn recent_reject_adds_prompt_hint() {
        let service = CompletionService::mock();
        let cancel = std::sync::atomic::AtomicBool::new(false);
        let pack = CompletionPack {
            prefix: "before".into(),
            suffix: "after".into(),
            line_prefix: String::new(),
            language: LanguageHint::Plain,
            block_kind: BlockKind::Sentence,
            heading_path: String::new(),
            style_suffix: String::new(),
            file_hint: String::new(),
            max_tokens: 32,
            few_shot: vec![],
            related_snippets: vec![],
            recent_reject: true,
            user_instruction: String::new(),
        };
        let _ = service
            .complete_pack(&pack, &cancel, "test", |_| {})
            .await
            .expect("mock completion");
    }
}

pub use crate::infill_block::CompletionLengthTier as CompletionLength;

fn infill_temperature(block: BlockKind) -> f32 {
    match block {
        BlockKind::EmptyGap | BlockKind::ParagraphEnd | BlockKind::Quote => 0.55,
        _ => 0.3,
    }
}

fn infill_frequency_penalty(block: BlockKind) -> f32 {
    match block {
        BlockKind::EmptyGap | BlockKind::ParagraphEnd => 0.4,
        _ => 0.25,
    }
}

fn snippet_duplicates_prefix(snip: &str, prefix: &str) -> bool {
    let t = snip.trim();
    if t.is_empty() {
        return true;
    }
    if crate::infill_postprocess::completion_repeats_prefix(t, prefix) {
        return true;
    }
    let head: String = t.chars().take(24).collect();
    head.chars().count() >= 12 && prefix.contains(&head)
}

fn infill_language_label(hint: LanguageHint, prefix: &str) -> String {
    let cjk = prefix
        .chars()
        .filter(|c| {
            matches!(
                *c,
                '\u{4E00}'..='\u{9FFF}'
                    | '\u{3400}'..='\u{4DBF}'
                    | '\u{3040}'..='\u{30FF}'
                    | '\u{AC00}'..='\u{D7AF}'
            )
        })
        .count();
    let letters = prefix
        .chars()
        .filter(|c| c.is_alphanumeric())
        .count()
        .max(1);
    if cjk * 5 >= letters {
        return "Chinese".into();
    }
    format!("{hint:?}")
}

#[cfg(test)]
mod language_label_tests {
    use super::*;

    #[test]
    fn chinese_prefix_is_labeled_chinese() {
        assert_eq!(
            infill_language_label(LanguageHint::Plain, "8月26日，尼泊尔北部发生泥石流灾害"),
            "Chinese"
        );
    }

    #[test]
    fn english_prefix_keeps_hint() {
        assert_eq!(
            infill_language_label(LanguageHint::Plain, "fn main() { println!("),
            "Plain"
        );
    }
}
