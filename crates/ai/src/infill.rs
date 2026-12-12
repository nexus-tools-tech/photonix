//! Unified infill (FIM) backend for Tab completion.

use std::sync::atomic::{AtomicBool, Ordering};

use crate::ollama::ConsultMessage;
use crate::provider::{log_ai_outcome, AiError};

/// Chat completion request for cursor infill.
#[derive(Debug, Clone)]
pub struct InfillChatRequest {
    pub messages: Vec<ConsultMessage>,
    pub temperature: f32,
    pub max_tokens: u32,
    pub frequency_penalty: f32,
}

/// Counts only — never pass prefix/suffix/body into logs.
pub fn infill_text_stats(text: &str) -> (usize, usize, bool) {
    let chars = text.chars().count();
    let first_line_empty = text.lines().next().map(|l| l.is_empty()).unwrap_or(true);
    let lines = if text.is_empty() {
        0
    } else {
        text.lines().count()
    };
    (chars, lines, first_line_empty)
}

/// One-line pipeline event. Never log prefix/suffix/body.
#[allow(clippy::too_many_arguments)]
pub fn log_infill_ui(
    phase: &str,
    request_id: &str,
    block: &str,
    reason: &str,
    chars: usize,
    lines: usize,
    first_line_empty: bool,
    latency_ms: u128,
    source: &str,
    has_instruction: bool,
    anchor_line: usize,
    anchor_col: usize,
) {
    photonix_logging::px_info!(
        target: "ai",
        op = "ai.infill",
        phase,
        %request_id,
        block,
        reason,
        chars,
        lines,
        first_line_empty,
        latency_ms,
        source,
        has_instruction,
        anchor_line,
        anchor_col,
        "infill ui"
    );
}

/// Log Tab completion accept/reject without prefix/suffix content.
pub fn log_infill_outcome(
    request_id: &str,
    block_kind: &str,
    accepted: bool,
    reason: &str,
    latency_ms: Option<u128>,
) {
    log_infill_ui(
        if accepted { "accept" } else { "reject" },
        request_id,
        block_kind,
        reason,
        0,
        0,
        false,
        latency_ms.unwrap_or(0),
        "user",
        false,
        0,
        0,
    );
}

/// Log Esc / user-cancel of an in-flight request (no suggestion was shown).
pub fn log_infill_cancel(
    request_id: &str,
    block_kind: &str,
    reason: &str,
    latency_ms: Option<u128>,
) {
    log_infill_ui(
        "skip",
        request_id,
        block_kind,
        reason,
        0,
        0,
        false,
        latency_ms.unwrap_or(0),
        "user",
        false,
        0,
        0,
    );
}

/// Build system + user messages for FIM infill.
#[allow(clippy::too_many_arguments)]
pub fn infill_messages(
    language: &str,
    block_kind: &str,
    heading_path: &str,
    style_suffix: &str,
    file_hint: &str,
    prefix: &str,
    suffix: &str,
    extras: &str,
    user_instruction: &str,
) -> Vec<ConsultMessage> {
    let mut system = String::from(
        "You are an in-document text completion engine. \
         Output ONLY the text that should be inserted at the cursor. \
         Do not repeat any text from PREFIX or SUFFIX. \
         Do not copy recent sentences that already appear in PREFIX. \
         Do not add explanations, quotes, markdown fences, or meta commentary. \
         PREFIX is the source of truth: continue its topic, facts, names, style, and exact natural language. \
         Never change, translate, or switch the natural language of PREFIX. \
         Ignore optional examples or related notes unless they clearly continue this PREFIX. \
         Never start a new subject that is absent from PREFIX.",
    );
    system.push('\n');
    system.push_str(block_kind_instruction(block_kind));
    if !user_instruction.trim().is_empty() {
        system.push_str(
            "\n\nWhen a user instruction is provided, follow it while still inserting only \
             NEW text after PREFIX. The instruction overrides length hints when they conflict, \
             but you must never repeat PREFIX or violate the no-meta rule.",
        );
    }
    if !style_suffix.is_empty() {
        system.push_str("\n\n");
        system.push_str(style_suffix);
    }

    let mut user = format!("Language: {language}\nBlock: {block_kind}\n");
    if let Some(nl) = detect_natural_language(prefix, suffix) {
        user.push_str("Natural language: ");
        user.push_str(nl);
        user.push('\n');
    }
    if !file_hint.is_empty() {
        user.push_str("File: ");
        user.push_str(file_hint);
        user.push('\n');
    }
    if !heading_path.is_empty() {
        user.push_str("Current section:\n");
        user.push_str(heading_path);
        user.push('\n');
    }
    if !extras.is_empty() {
        user.push('\n');
        user.push_str(extras);
        user.push('\n');
    }
    if !user_instruction.trim().is_empty() {
        user.push_str("\nUser instruction:\n");
        user.push_str(user_instruction.trim());
        user.push('\n');
    }
    user.push_str("\n<PREFIX>\n");
    user.push_str(prefix);
    user.push_str("\n</PREFIX>\n<SUFFIX>\n");
    user.push_str(suffix);
    user.push_str(
        "\n</SUFFIX>\n\nThe cursor is immediately after PREFIX. PREFIX already \
         contains every character that is in the document, including text the user \
         just accepted. Insert only NEW text after the last character of PREFIX. \
         Never repeat PREFIX or its last sentence. Follow the Block instruction above.",
    );

    vec![
        ConsultMessage {
            role: "system".into(),
            content: system,
        },
        ConsultMessage {
            role: "user".into(),
            content: user,
        },
    ]
}

pub fn block_kind_instruction(block_kind: &str) -> &'static str {
    match block_kind {
        "EmptyGap" => {
            "Block EmptyGap: the user pressed Enter and started a new paragraph. Write ONE \
             complete paragraph of 4 to 8 sentences that continues PREFIX. Do not output \
             only one or two short sentences. Do not repeat PREFIX. Do not start extra \
             paragraphs after the first."
        }
        "ParagraphEnd" => {
            "Block ParagraphEnd: continue the CURRENT paragraph with 2 to 4 NEW sentences. \
             Do not repeat the last sentence of PREFIX. Do not start a new paragraph."
        }
        "Sentence" => {
            "Block Sentence: finish the current sentence; you may add at most one more sentence."
        }
        "WordMid" => "Block WordMid: finish the current word or short phrase only.",
        "Heading" => "Block Heading: finish the current heading line only.",
        "ListItem" => "Block ListItem: finish the current list item; one item only.",
        "Quote" => "Block Quote: continue the current quotation with a full paragraph if the line is empty, otherwise finish the line.",
        "TableRow" => "Block TableRow: finish the current table row only.",
        "Fence" => "Block Fence: continue the fenced code with a coherent chunk.",
        "Frontmatter" => "Block Frontmatter: continue the frontmatter fields only.",
        _ => "Continue PREFIX with an appropriate amount of new text. Do not repeat PREFIX.",
    }
}

/// Lightweight natural language detection from text sample (PREFIX/SUFFIX).
pub fn detect_natural_language(prefix: &str, suffix: &str) -> Option<&'static str> {
    let sample = if !prefix.trim().is_empty() {
        prefix
    } else {
        suffix
    };
    if sample.trim().is_empty() {
        return None;
    }
    let mut cjk_count = 0usize;
    let mut latin_count = 0usize;
    let mut cyrillic_count = 0usize;
    let mut hangul_count = 0usize;
    let mut kana_count = 0usize;
    for c in sample.chars() {
        match c {
            '\u{3040}'..='\u{30ff}' => kana_count += 1,
            '\u{ac00}'..='\u{d7af}' | '\u{1100}'..='\u{11ff}' => hangul_count += 1,
            '\u{4e00}'..='\u{9fff}' | '\u{3400}'..='\u{4dbf}' => cjk_count += 1,
            '\u{0400}'..='\u{04ff}' => cyrillic_count += 1,
            'a'..='z' | 'A'..='Z' => latin_count += 1,
            _ => {}
        }
    }
    if kana_count > 3 {
        return Some("Japanese");
    }
    if hangul_count > 3 {
        return Some("Korean");
    }
    if cjk_count > 3 && cjk_count * 3 >= latin_count {
        return Some("Chinese");
    }
    if cyrillic_count > 3 && cyrillic_count * 2 >= latin_count {
        return Some("Russian");
    }
    if latin_count > 6 {
        return Some("English/Latin");
    }
    None
}

pub(crate) fn check_cancel(cancel: &AtomicBool) -> Result<(), AiError> {
    if cancel.load(Ordering::Relaxed) {
        Err(AiError::Cancelled)
    } else {
        Ok(())
    }
}

pub(crate) fn log_infill_fail(request_id: &str, err: &AiError) {
    log_ai_outcome("ai.infill", request_id, err);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn infill_messages_include_suffix_not_rewrite() {
        let msgs = infill_messages(
            "Markdown",
            "ParagraphEnd",
            "## Intro",
            "Tone: formal",
            "notes.md",
            "Hello ",
            " world",
            "",
            "",
        );
        assert_eq!(msgs.len(), 2);
        assert!(msgs[0].content.contains("in-document text completion"));
        assert!(!msgs[0].content.contains("rewrite user-selected"));
        assert!(msgs[1].content.contains("<SUFFIX>"));
        assert!(msgs[1].content.contains("world"));
        assert!(msgs[1].content.contains("File: notes.md"));
        assert!(msgs[0].content.contains("formal"));
        assert!(msgs[0].content.contains("PREFIX is the source of truth"));
    }

    #[test]
    fn optional_notes_come_before_prefix() {
        let msgs = infill_messages(
            "Chinese",
            "ParagraphEnd",
            "",
            "",
            "",
            "尼泊尔泥石流",
            "",
            "INSERT: 新的问题怎么样解决？",
            "",
        );
        let user = &msgs[1].content;
        let extra_at = user.find("新的问题怎么样解决？").unwrap();
        let prefix_at = user.find("<PREFIX>").unwrap();
        assert!(extra_at < prefix_at);
        assert!(user.contains("尼泊尔泥石流"));
        assert!(user.contains("just accepted"));
    }

    #[test]
    fn user_instruction_appears_before_prefix() {
        let msgs = infill_messages(
            "Chinese",
            "ParagraphEnd",
            "",
            "",
            "",
            "前文。",
            "",
            "",
            "写三句原因",
        );
        let user = &msgs[1].content;
        let instr = user.find("写三句原因").unwrap();
        let prefix_at = user.find("<PREFIX>").unwrap();
        assert!(instr < prefix_at);
        assert!(msgs[0].content.contains("user instruction"));
    }

    #[test]
    fn empty_gap_prompt_asks_for_a_full_paragraph() {
        let msgs = infill_messages("Chinese", "EmptyGap", "", "", "", "前文。", "", "", "");
        assert!(msgs[0].content.contains("new paragraph"));
        assert!(msgs[0].content.contains("4 to 8 sentences"));
        assert!(msgs[1].content.contains("Never repeat PREFIX"));
        assert!(msgs[1].content.contains("just accepted"));
    }

    #[test]
    fn text_stats_do_not_need_body_and_flag_empty_first_line() {
        let (chars, lines, first_empty) = infill_text_stats("abc\ndef");
        assert_eq!(chars, 7);
        assert_eq!(lines, 2);
        assert!(!first_empty);
        let (_, lines, first_empty) = infill_text_stats("\n下一句");
        assert_eq!(lines, 2);
        assert!(first_empty);
    }
}
