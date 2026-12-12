//! Post-process infill model output before showing ghost text.

use crate::infill_block::{line_marker, BlockKind};

/// Trim, de-duplicate prefix/suffix overlap, strip fences and meta phrases.
pub fn postprocess_infill(
    raw: &str,
    prefix: &str,
    suffix: &str,
    block_kind: BlockKind,
    line_prefix: &str,
) -> Option<String> {
    let mut text = strip_meta(raw);
    if text.is_empty() {
        return None;
    }
    text = strip_prefix_overlap(&text, prefix);
    text = strip_leading_echoed_sentences(&text, prefix);
    text = strip_suffix_overlap(&text, suffix);
    text = strip_leading_breaks(text, block_kind);
    text = clip_at_block_boundary(&text, block_kind);
    text = inherit_line_marker(text, line_prefix);
    let text = text.trim_end_matches(['\n', '\r']).to_string();
    if text.is_empty() {
        return None;
    }
    if completion_repeats_prefix(&text, prefix) {
        return None;
    }
    if overlaps_suffix_heavily(&text, suffix) {
        return None;
    }
    if language_jump(&text, prefix) {
        return None;
    }
    Some(text)
}

/// Keep insertable text when strict filters would drop a non-empty model reply.
/// Still strips fences and exact prefix/suffix overlap; never logs the body.
pub fn fallback_infill(raw: &str, prefix: &str, suffix: &str) -> Option<String> {
    let mut text = strip_meta(raw);
    if text.is_empty() {
        return None;
    }
    text = strip_prefix_overlap(&text, prefix);
    text = strip_leading_echoed_sentences(&text, prefix);
    text = strip_suffix_overlap(&text, suffix);
    let text = text.trim_end_matches(['\n', '\r']).to_string();
    if text.trim().is_empty() || completion_repeats_prefix(&text, prefix) {
        None
    } else {
        Some(text)
    }
}

/// Strip markdown fences / chat wrapping so rewrite applies as body text.
pub fn sanitize_rewrite_output(raw: &str) -> String {
    let mut s = raw.trim().to_string();
    if s.starts_with("```") {
        s = s.trim_start_matches('`').to_string();
        if let Some((first, rest)) = s.split_once('\n') {
            if first
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
                && first.len() < 24
            {
                s = rest.to_string();
            }
        }
        if let Some(end) = s.rfind("```") {
            s = s[..end].to_string();
        }
    }
    s.trim().to_string()
}

fn strip_meta(raw: &str) -> String {
    let mut s = raw.trim().to_string();
    if s.starts_with("```") {
        if let Some(end) = s.rfind("```") {
            if end > 3 {
                s = s[3..end].trim().to_string();
            }
        }
    }
    for phrase in [
        "续写如下",
        "以下是续写",
        "Sure,",
        "Certainly,",
        "Here is",
        "Here's",
    ] {
        if s.starts_with(phrase) {
            s = s[phrase.len()..]
                .trim_start_matches([':', '，', ',', ' '])
                .to_string();
        }
    }
    s
}

fn strip_prefix_overlap(text: &str, prefix: &str) -> String {
    if prefix.is_empty() || text.is_empty() {
        return text.to_string();
    }
    let prefix_tail: String = prefix
        .chars()
        .rev()
        .take(200)
        .collect::<String>()
        .chars()
        .rev()
        .collect();
    let text_chars: Vec<char> = text.chars().collect();
    let tail_chars: Vec<char> = prefix_tail.chars().collect();
    for overlap in (1..=tail_chars.len().min(text_chars.len())).rev() {
        if tail_chars[tail_chars.len() - overlap..] == text_chars[..overlap] {
            return text_chars[overlap..].iter().collect();
        }
    }
    text.to_string()
}

fn strip_suffix_overlap(text: &str, suffix: &str) -> String {
    if suffix.is_empty() || text.is_empty() {
        return text.to_string();
    }
    let suffix_head: String = suffix.chars().take(80).collect();
    let text_chars: Vec<char> = text.chars().collect();
    let head_chars: Vec<char> = suffix_head.chars().collect();
    for overlap in (1..=head_chars.len().min(text_chars.len())).rev() {
        if text_chars[text_chars.len() - overlap..] == head_chars[..overlap] {
            return text_chars[..text_chars.len() - overlap].iter().collect();
        }
    }
    text.to_string()
}

fn strip_leading_breaks(text: String, block_kind: BlockKind) -> String {
    match block_kind {
        BlockKind::EmptyGap | BlockKind::ParagraphEnd | BlockKind::Sentence => {
            text.trim_start_matches(['\n', '\r']).to_string()
        }
        _ => text,
    }
}

/// True when the model echoed text already near the end of PREFIX (typical after Tab + Ctrl+.).
pub fn completion_repeats_prefix(text: &str, prefix: &str) -> bool {
    let t = text.trim();
    if t.is_empty() || prefix.is_empty() {
        return false;
    }
    let n = t.chars().count();
    let prefix_tail = prefix_tail(prefix, 500);
    if n >= 6 && prefix_tail.contains(t) {
        return true;
    }
    let compact_t: String = t.chars().filter(|c| !c.is_whitespace()).collect();
    let compact_p: String = prefix_tail.chars().filter(|c| !c.is_whitespace()).collect();
    if compact_t.chars().count() >= 6 && compact_p.contains(&compact_t) {
        return true;
    }
    let head: String = t.chars().take(40).collect();
    if head.chars().count() >= 12 && prefix_tail.contains(&head) {
        return true;
    }
    false
}

fn prefix_tail(prefix: &str, max_chars: usize) -> String {
    prefix
        .chars()
        .rev()
        .take(max_chars)
        .collect::<String>()
        .chars()
        .rev()
        .collect()
}

/// Drop leading sentences that already sit in PREFIX (e.g. last Tab result after a newline).
fn strip_leading_echoed_sentences(text: &str, prefix: &str) -> String {
    if prefix.is_empty() || text.is_empty() {
        return text.to_string();
    }
    let prefix_tail = prefix_tail(prefix, 500);
    let compact_prefix: String = prefix_tail.chars().filter(|c| !c.is_whitespace()).collect();
    let mut out = text.to_string();
    for _ in 0..12 {
        let len = first_sentence_len(&out);
        if len == 0 {
            break;
        }
        let sentence = out[..len].trim();
        if sentence.chars().count() < 6 {
            break;
        }
        let compact_s: String = sentence.chars().filter(|c| !c.is_whitespace()).collect();
        if prefix_tail.contains(sentence) || compact_prefix.contains(&compact_s) {
            out = out[len..].trim_start().to_string();
            continue;
        }
        break;
    }
    out
}

fn first_sentence_len(text: &str) -> usize {
    let t = text.trim_start();
    let lead = text.len() - t.len();
    for (i, ch) in t.char_indices() {
        if matches!(ch, '。' | '！' | '？' | '!' | '?') {
            return lead + i + ch.len_utf8();
        }
        if ch == '.' {
            let after = i + 1;
            let rest = &t[after..];
            if rest.is_empty() || rest.starts_with(|c: char| c.is_whitespace()) {
                return lead + after;
            }
        }
        if ch == '\n' {
            return lead + i + 1;
        }
    }
    0
}

fn count_sentences(text: &str) -> usize {
    let n = text
        .chars()
        .filter(|c| matches!(c, '。' | '！' | '？' | '!' | '?'))
        .count();
    let dots = text
        .char_indices()
        .filter(|(i, c)| {
            if *c != '.' {
                return false;
            }
            let after = i + 1;
            after >= text.len()
                || text[after..]
                    .starts_with(|ch: char| ch.is_whitespace() || ch == '"' || ch == '”')
        })
        .count();
    let total = n + dots;
    if total == 0 && !text.trim().is_empty() {
        1
    } else {
        total
    }
}

fn join_chunk(out: &mut String, chunk: &str) {
    if out.is_empty() {
        out.push_str(chunk);
        return;
    }
    let last = out.chars().last();
    let first = chunk.chars().next();
    let need_space = match (last, first) {
        (Some(a), Some(b)) if a.is_ascii_alphanumeric() && b.is_ascii_alphanumeric() => true,
        (Some('.' | '!' | '?' | ','), Some(b)) if b.is_ascii_alphabetic() => true,
        _ => false,
    };
    if need_space {
        out.push(' ');
    }
    out.push_str(chunk);
}

fn clip_until_sentences(text: &str, min_sentences: usize, join_blank_lines: bool) -> String {
    if !join_blank_lines {
        return text
            .split("\n\n")
            .next()
            .unwrap_or(text)
            .trim_end_matches(['\n', '\r'])
            .to_string();
    }
    let chunks: Vec<&str> = text
        .split("\n\n")
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect();
    if chunks.is_empty() {
        return String::new();
    }
    let mut out = String::new();
    for chunk in chunks {
        join_chunk(&mut out, chunk);
        if count_sentences(&out) >= min_sentences {
            break;
        }
    }
    out
}

fn clip_at_block_boundary(text: &str, block_kind: BlockKind) -> String {
    match block_kind {
        BlockKind::WordMid => {
            if let Some(nl) = text.find('\n') {
                text[..nl].to_string()
            } else {
                text.to_string()
            }
        }
        BlockKind::Heading => text.lines().next().unwrap_or(text).trim().to_string(),
        BlockKind::TableRow => text.lines().next().unwrap_or(text).to_string(),
        BlockKind::EmptyGap => clip_until_sentences(text, 4, true),
        BlockKind::ParagraphEnd | BlockKind::Quote => clip_until_sentences(text, 3, true),
        BlockKind::Sentence => clip_until_sentences(text, 2, false),
        BlockKind::Fence => text.to_string(),
        _ => {
            if text.contains("\n\n") {
                text.split("\n\n").next().unwrap_or(text).to_string()
            } else {
                text.to_string()
            }
        }
    }
}

fn inherit_line_marker(mut text: String, line_prefix: &str) -> String {
    let Some(marker) = line_marker(line_prefix) else {
        return text;
    };
    if text.starts_with(&marker) {
        return text;
    }
    if matches!(marker.as_str(), "- " | "* " | "+ " | "> ")
        && !text.starts_with('-')
        && !text.starts_with('*')
        && !text.starts_with('+')
        && !text.starts_with('>')
    {
        text = format!("{marker}{text}");
    }
    text
}

fn overlaps_suffix_heavily(text: &str, suffix: &str) -> bool {
    if suffix.trim().is_empty() {
        return false;
    }
    let head: String = suffix.chars().take(40).collect();
    if head.len() < 4 {
        return false;
    }
    text.contains(head.trim())
}

/// Detect obvious language/script mismatch between prefix context and completion.
pub fn language_jump(text: &str, prefix: &str) -> bool {
    let prefix_tail: String = prefix
        .chars()
        .rev()
        .take(120)
        .collect::<String>()
        .chars()
        .rev()
        .collect();
    let ctx = format!("{prefix_tail}{text}");
    if ctx.chars().count() < 8 {
        return false;
    }
    let cjk = |c: char| {
        matches!(
            c,
            '\u{4E00}'..='\u{9FFF}'
                | '\u{3400}'..='\u{4DBF}'
                | '\u{3040}'..='\u{30FF}'
                | '\u{AC00}'..='\u{D7AF}'
        )
    };
    let cjk_ratio = |s: &str| {
        let chars: Vec<char> = s
            .chars()
            .filter(|c| c.is_alphanumeric() || cjk(*c))
            .collect();
        if chars.is_empty() {
            return 0.0;
        }
        let cjk_count = chars.iter().filter(|c| cjk(**c)).count();
        cjk_count as f32 / chars.len() as f32
    };
    let prefix_ratio = cjk_ratio(&prefix_tail);
    let text_ratio = cjk_ratio(text);
    if prefix_ratio > 0.35
        && text_ratio < 0.05
        && text.chars().filter(|c| c.is_ascii_alphabetic()).count() > 12
    {
        return true;
    }
    if prefix_ratio < 0.05 && text_ratio > 0.35 && text.chars().filter(|c| cjk(*c)).count() > 4 {
        return true;
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_prefix_overlap() {
        let out = postprocess_infill("world today", "hello world ", "", BlockKind::Sentence, "");
        assert_eq!(out.as_deref(), Some("today"));
    }

    #[test]
    fn strips_suffix_overlap() {
        let out = postprocess_infill("hello world", "say ", "world!", BlockKind::Sentence, "");
        assert_eq!(out.as_deref(), Some("hello "));
    }

    #[test]
    fn strips_fence() {
        let out = postprocess_infill("```\nfoo\n```", "", "", BlockKind::ParagraphEnd, "");
        assert_eq!(out.as_deref(), Some("foo"));
    }

    #[test]
    fn sanitize_rewrite_strips_fenced_body() {
        assert_eq!(
            sanitize_rewrite_output("```markdown\nexpanded paragraph\n```"),
            "expanded paragraph"
        );
        assert_eq!(sanitize_rewrite_output("  just text  "), "just text");
    }

    #[test]
    fn empty_after_strip_returns_none() {
        assert!(postprocess_infill("   ", "x", "", BlockKind::WordMid, "").is_none());
        assert!(fallback_infill("   ", "x", "").is_none());
    }

    #[test]
    fn fallback_keeps_text_when_language_jump_would_drop() {
        let raw = "This is a long English completion sentence.";
        let prefix = "这是一段中文正文，光标在这里";
        assert!(postprocess_infill(raw, prefix, "", BlockKind::ParagraphEnd, "").is_none());
        assert_eq!(fallback_infill(raw, prefix, "").as_deref(), Some(raw));
    }

    #[test]
    fn rejects_language_jump() {
        assert!(language_jump(
            "This is a long English completion sentence.",
            "这是一段中文正文，光标在这里"
        ));
        assert!(!language_jump("继续写下去", "这是一段中文正文"));
    }

    #[test]
    fn drops_completion_already_in_prefix() {
        let prefix = "8月26日发生泥石流。救援正在进行。";
        assert!(completion_repeats_prefix("救援正在进行。", prefix));
        assert!(
            postprocess_infill("救援正在进行。", prefix, "", BlockKind::EmptyGap, "",).is_none()
        );
        assert!(fallback_infill("救援正在进行。", prefix, "").is_none());
        assert_eq!(
            postprocess_infill("下一步转移群众。", prefix, "", BlockKind::EmptyGap, "").as_deref(),
            Some("下一步转移群众。")
        );
    }

    #[test]
    fn empty_gap_strips_leading_blank_line() {
        let out = postprocess_infill(
            "\n第一句。第二句。第三句。",
            "上文结束。",
            "",
            BlockKind::EmptyGap,
            "",
        );
        assert_eq!(out.as_deref(), Some("第一句。第二句。第三句。"));
    }

    #[test]
    fn strips_echoed_sentence_after_newline() {
        let prefix = "8月26日发生泥石流。救援正在进行。\n";
        assert!(
            postprocess_infill("救援正在进行。", prefix, "", BlockKind::EmptyGap, "",).is_none()
        );
        assert_eq!(
            postprocess_infill(
                "救援正在进行。下一步转移群众。伤员已送医。现场仍在搜救。通讯正在恢复。",
                prefix,
                "",
                BlockKind::EmptyGap,
                "",
            )
            .as_deref(),
            Some("下一步转移群众。伤员已送医。现场仍在搜救。通讯正在恢复。")
        );
    }

    #[test]
    fn empty_gap_keeps_several_sentences_across_blank_lines() {
        let out = postprocess_infill(
            "第一句。\n\n第二句。第三句。第四句。",
            "上文结束。",
            "",
            BlockKind::EmptyGap,
            "",
        );
        let text = out.expect("kept paragraph");
        assert!(text.contains("第一句"));
        assert!(text.contains("第四句"));
        assert!(!text.contains("\n\n"));
    }
}
