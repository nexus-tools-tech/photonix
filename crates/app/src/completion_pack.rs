//! Build CompletionPack from editor buffer + user settings.

use std::path::{Path, PathBuf};

use photonix_ai::{
    classify_block, heading_path_before_cursor, in_fence_at_line, in_fence_in_text,
    in_frontmatter_at_document, max_tokens_for, CompletionLengthTier, CompletionPack,
};
use photonix_core::Buffer;

use crate::ai_style::chat_system_suffix_for;

const PREFIX_WINDOW: usize = 1500;
const SUFFIX_WINDOW: usize = 1500;
/// Max lines scanned backward for block classification (Large-file windowization).
const CLASSIFY_LINE_WINDOW: usize = 120;

pub fn build_completion_pack(
    buffer: &Buffer,
    cursor: usize,
    style_suffix: Option<&str>,
    length_tier: CompletionLengthTier,
    few_shot: Vec<String>,
    related_snippets: Vec<String>,
    recent_reject: bool,
) -> CompletionPack {
    let char_len = buffer.len();
    let prefix_start = cursor.saturating_sub(PREFIX_WINDOW);
    let prefix = buffer.slice_chars(prefix_start, cursor.saturating_sub(prefix_start));
    let suffix_end = (cursor + SUFFIX_WINDOW).min(char_len);
    let suffix = buffer.slice_chars(cursor, suffix_end.saturating_sub(cursor));

    let (line, col) = buffer.offset_to_line_col(cursor);
    let line_start = buffer.line_start_char(line);
    let line_prefix = buffer.slice_chars(line_start, col);
    let full_line = buffer.slice_chars(line_start, buffer.line_len_chars(line));
    let line_len = buffer.line_len_chars(line);
    let cursor_at_eol = col >= line_len;

    let classify_start = line.saturating_sub(CLASSIFY_LINE_WINDOW);
    let lines_before: Vec<String> = (classify_start..line)
        .map(|i| {
            let start = buffer.line_start_char(i);
            buffer.slice_chars(start, buffer.line_len_chars(i))
        })
        .collect();
    let line_refs: Vec<&str> = lines_before.iter().map(String::as_str).collect();
    let in_fence = in_fence_at_line(&line_refs) || in_fence_in_text(&prefix);
    let in_frontmatter = line < 200
        && in_frontmatter_at_document(line, |i| {
            let start = buffer.line_start_char(i);
            buffer.slice_chars(start, buffer.line_len_chars(i))
        });
    let block_kind = classify_block(
        &line_prefix,
        &full_line,
        cursor_at_eol,
        in_fence,
        in_frontmatter,
    );
    let heading_path = heading_path_before_cursor(line, |i| {
        let start = buffer.line_start_char(i);
        let len = buffer.line_len_chars(i).min(256);
        buffer.slice_chars(start, len)
    });
    let language = buffer.meta().language;
    let file_hint = buffer
        .meta()
        .path
        .as_ref()
        .and_then(|p| p.file_name())
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();

    let style = style_suffix.map(str::to_string).unwrap_or_default();

    CompletionPack {
        prefix,
        suffix,
        line_prefix,
        language,
        block_kind,
        heading_path,
        style_suffix: style,
        file_hint,
        max_tokens: max_tokens_for(block_kind, length_tier),
        few_shot,
        related_snippets,
        recent_reject,
        user_instruction: String::new(),
    }
}

pub fn style_suffix_for_completion(
    workspace_root: Option<&std::path::Path>,
    file_path: Option<&std::path::Path>,
) -> String {
    match (workspace_root, file_path) {
        (Some(root), Some(path)) if path.starts_with(root) => {
            photonix_settings::with_user_settings(|user| chat_system_suffix_for(user, Some(root)))
        }
        _ => String::new(),
    }
}

pub fn completion_length_tier() -> CompletionLengthTier {
    photonix_settings::with_user_settings(|user| {
        CompletionLengthTier::from_setting(&user.ai.completion_length)
    })
}

/// Collect scored excerpts from other open buffers within the workspace.
pub fn gather_related_snippets(
    active_path: Option<&Path>,
    workspace_root: Option<&Path>,
    others: impl Iterator<Item = (Option<PathBuf>, String)>,
    hint: &str,
    max_files: usize,
    excerpt_chars: usize,
) -> Vec<String> {
    let hint_lower = hint.to_lowercase();
    let hint_words: Vec<&str> = hint_lower
        .split_whitespace()
        .filter(|w| w.len() >= 3)
        .collect();

    let mut scored: Vec<(i32, String)> = others
        .filter_map(|(path, text)| {
            if active_path.is_some() && path.as_deref() == active_path {
                return None;
            }
            let path = path?;
            if let Some(root) = workspace_root {
                if !path.starts_with(root) {
                    return None;
                }
            }
            if text.trim().is_empty() {
                return None;
            }
            let label = path
                .file_name()
                .map(|s| s.to_string_lossy().to_string())
                .unwrap_or_else(|| "untitled".into());

            let mut best_score = 0i32;
            let mut best_line_idx = 0usize;
            let line_list: Vec<&str> = text.lines().collect();
            for (idx, line) in line_list.iter().map(|l| l.trim()).enumerate() {
                if line.is_empty() {
                    continue;
                }
                let mut score = 0i32;
                let line_lower = line.to_lowercase();
                for w in &hint_words {
                    if line_lower.contains(w) {
                        score += 3;
                    }
                }
                if label.to_lowercase().contains(&hint_lower) {
                    score += 2;
                }
                if line.starts_with('#') {
                    score += 1;
                }
                if score > best_score {
                    best_score = score;
                    best_line_idx = idx;
                }
            }
            let mut best_excerpt = String::new();
            if best_score > 0 {
                for line in &line_list[best_line_idx..] {
                    let trimmed = line.trim();
                    if best_excerpt.is_empty() && trimmed.is_empty() {
                        continue;
                    }
                    if !best_excerpt.is_empty() && trimmed.is_empty() {
                        break;
                    }
                    if !best_excerpt.is_empty() {
                        best_excerpt.push(' ');
                    }
                    best_excerpt.push_str(trimmed);
                    if best_excerpt.chars().count() >= excerpt_chars {
                        break;
                    }
                }
                best_excerpt = best_excerpt.chars().take(excerpt_chars).collect();
            }
            if best_excerpt.is_empty() || best_score <= 0 {
                return None;
            }
            Some((best_score, format!("From {label}: {best_excerpt}")))
        })
        .collect();

    scored.sort_by_key(|item| std::cmp::Reverse(item.0));
    scored.into_iter().take(max_files).map(|(_, s)| s).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use photonix_ai::BlockKind;
    use photonix_core::Buffer;

    #[test]
    fn pack_includes_suffix_at_cursor() {
        let mut buf = Buffer::from_text("hello world");
        buf.selections_mut()
            .set_primary(photonix_core::Selection::cursor(5));
        let pack = build_completion_pack(
            &buf,
            5,
            None,
            CompletionLengthTier::Medium,
            vec![],
            vec![],
            false,
        );
        assert_eq!(pack.prefix, "hello");
        assert!(pack.suffix.starts_with(" world"));
    }

    #[test]
    fn line_prefix_on_second_line() {
        let buf = Buffer::from_text("first\n- item ");
        let cursor = buf.line_col_to_offset(1, 7);
        let pack = build_completion_pack(
            &buf,
            cursor,
            None,
            CompletionLengthTier::Medium,
            vec![],
            vec![],
            false,
        );
        assert_eq!(pack.line_prefix, "- item ");
        assert_eq!(pack.block_kind, BlockKind::ListItem);
    }

    #[test]
    fn gather_related_snippets_skips_active_file() {
        let active = std::path::Path::new("a.md");
        let others = vec![
            (
                Some(std::path::PathBuf::from("b.md")),
                "hello world from other file".into(),
            ),
            (Some(std::path::PathBuf::from("a.md")), "should skip".into()),
        ];
        let snippets =
            gather_related_snippets(Some(active), None, others.into_iter(), "world", 3, 80);
        assert_eq!(snippets.len(), 1);
        assert!(snippets[0].contains("b.md"));
    }

    #[test]
    fn gather_related_snippets_respects_workspace_root() {
        let root = std::path::Path::new("/ws");
        let others = vec![
            (
                Some(std::path::PathBuf::from("/ws/inside.md")),
                "matching keyword here".into(),
            ),
            (
                Some(std::path::PathBuf::from("/outside/other.md")),
                "matching keyword here".into(),
            ),
        ];
        let snippets =
            gather_related_snippets(None, Some(root), others.into_iter(), "keyword", 3, 80);
        assert_eq!(snippets.len(), 1);
        assert!(snippets[0].contains("inside"));
    }

    #[test]
    fn gather_related_snippets_skips_untitled_buffers() {
        let others = vec![(None, "keyword matching untitled buffer".into())];
        let snippets = gather_related_snippets(None, None, others.into_iter(), "keyword", 3, 80);
        assert!(snippets.is_empty());
    }

    #[test]
    fn gather_related_snippets_skips_unrelated_files() {
        let others = vec![(
            Some(std::path::PathBuf::from("other.md")),
            "新的问题怎么样解决？\n撒大苏打".into(),
        )];
        let snippets = gather_related_snippets(
            None,
            None,
            others.into_iter(),
            "8月26日尼泊尔北部泥石流灾害造成人员伤亡",
            3,
            80,
        );
        assert!(snippets.is_empty());
    }

    #[test]
    fn gather_related_snippets_prefers_keyword_match() {
        let others = vec![(
            Some(std::path::PathBuf::from("b.md")),
            "unrelated line\nalpha beta keyword gamma".into(),
        )];
        let snippets = gather_related_snippets(None, None, others.into_iter(), "keyword", 3, 80);
        assert_eq!(snippets.len(), 1);
        assert!(snippets[0].contains("keyword"));
    }

    #[test]
    fn gather_related_snippets_collects_paragraph() {
        let others = vec![(
            Some(std::path::PathBuf::from("b.md")),
            "intro\nalpha beta keyword\nsecond line of paragraph\n\nnext section".into(),
        )];
        let snippets = gather_related_snippets(None, None, others.into_iter(), "keyword", 3, 200);
        assert_eq!(snippets.len(), 1);
        assert!(snippets[0].contains("second line"));
        assert!(!snippets[0].contains("next section"));
    }

    #[test]
    fn fence_in_prefix_classifies_block() {
        let mut prefix = String::from("```rust\nfn main() {\n");
        for _ in 0..130 {
            prefix.push_str("line\n");
        }
        prefix.push_str("let x = ");
        let mut buf = Buffer::from_text(&prefix);
        let cursor = buf.len();
        buf.selections_mut()
            .set_primary(photonix_core::Selection::cursor(cursor));
        let pack = build_completion_pack(
            &buf,
            cursor,
            None,
            CompletionLengthTier::Medium,
            vec![],
            vec![],
            false,
        );
        assert_eq!(pack.block_kind, BlockKind::Fence);
    }

    #[test]
    fn new_paragraph_is_empty_gap_with_paragraph_budget() {
        let buf = Buffer::from_text("第一段已经写完。\n");
        let cursor = buf.len();
        let pack = build_completion_pack(
            &buf,
            cursor,
            None,
            CompletionLengthTier::Medium,
            vec![],
            vec![],
            false,
        );
        assert_eq!(pack.block_kind, BlockKind::EmptyGap);
        assert!(
            pack.max_tokens >= 400,
            "EmptyGap tokens={}",
            pack.max_tokens
        );
    }

    #[test]
    fn paragraph_end_keeps_a_continuation_budget() {
        let buf = Buffer::from_text("第一段还没写完");
        let cursor = buf.len();
        let pack = build_completion_pack(
            &buf,
            cursor,
            None,
            CompletionLengthTier::Medium,
            vec![],
            vec![],
            false,
        );
        assert_eq!(pack.block_kind, BlockKind::ParagraphEnd);
        assert!(
            pack.max_tokens >= 240,
            "ParagraphEnd tokens={}",
            pack.max_tokens
        );
    }

    #[test]
    fn after_first_insert_same_line_continues_paragraph() {
        let buf = Buffer::from_text("第一段已经写完。救援正在进行。");
        let cursor = buf.len();
        let pack = build_completion_pack(
            &buf,
            cursor,
            None,
            CompletionLengthTier::Medium,
            vec![],
            vec![],
            false,
        );
        assert_eq!(pack.block_kind, BlockKind::ParagraphEnd);
    }
}
