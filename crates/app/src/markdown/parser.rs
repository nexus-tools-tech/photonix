//! Robust Markdown Parser with Byte-Scanning Inline Parsing and Pre-Computed AST Tokens.
//!
//! Aligns with plan §7.3 Phase C:
//! 1. `parse_inlines` scans bytes directly without intermediate `Vec<char>` or full-buffer replacements.
//! 2. `<br>` HTML tags are transformed into newlines inline during scanning.
//! 3. `MarkdownBlock` pre-computes inline spans and source byte ranges during idle parsing.
//! 4. Rendering hot-paths never re-parse markdown or inlines.

use super::ast::{InlineSpan, MarkdownBlock, PreviewLine, PreviewLineKind};

/// Normalizes HTML breaks to real newlines. Kept for backwards compatibility and tests.
pub fn normalize_breaks(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let bytes = text.as_bytes();
    let len = bytes.len();
    let mut i = 0;
    let mut start = 0;

    while i < len {
        if bytes[i] == b'<' {
            if let Some(tag_len) = match_br_tag(&bytes[i..]) {
                out.push_str(&text[start..i]);
                out.push('\n');
                i += tag_len;
                start = i;
                continue;
            }
        }
        i += 1;
    }
    out.push_str(&text[start..len]);
    out
}

#[inline]
fn match_br_tag(slice: &[u8]) -> Option<usize> {
    // Matches <br>, <br/>, <br />, <BR>, <BR/>, <BR />
    if slice.len() < 4 {
        return None;
    }
    if slice[0] != b'<' {
        return None;
    }
    let b1 = slice[1].to_ascii_lowercase();
    let b2 = slice[2].to_ascii_lowercase();
    if b1 != b'b' || b2 != b'r' {
        return None;
    }

    if slice[3] == b'>' {
        return Some(4);
    }
    if slice.len() >= 5 && slice[3] == b'/' && slice[4] == b'>' {
        return Some(5);
    }
    if slice.len() >= 6 && slice[3] == b' ' && slice[4] == b'/' && slice[5] == b'>' {
        return Some(6);
    }
    None
}

/// Parses inline formatting into a vector of styled tokens via single-pass byte scanning (plan §7.3).
/// Supports `**bold**`, `__bold__`, `` `code` ``, `*italic*`, `<br>`, and `[link](url)`.
pub fn parse_inlines(raw_text: &str) -> Vec<InlineSpan> {
    let bytes = raw_text.as_bytes();
    let len = bytes.len();
    let mut spans = Vec::new();
    let mut i = 0;
    let mut cur_text = String::new();

    let flush_text = |cur: &mut String, out: &mut Vec<InlineSpan>| {
        if !cur.is_empty() {
            out.push(InlineSpan::Text(std::mem::take(cur)));
        }
    };

    while i < len {
        let b = bytes[i];

        // 1. Line break tags: <br>, <br/>, <br />
        if b == b'<' {
            if let Some(tag_len) = match_br_tag(&bytes[i..]) {
                cur_text.push('\n');
                i += tag_len;
                continue;
            }
        }

        // 2. Inline code: `code`
        if b == b'`' {
            if let Some(end) = find_closing_byte(bytes, i + 1, b'`') {
                flush_text(&mut cur_text, &mut spans);
                let code_content = &raw_text[i + 1..end];
                spans.push(InlineSpan::InlineCode(code_content.to_string()));
                i = end + 1;
                continue;
            }
        }

        // 3. Bold: **text** or __text__
        if i + 1 < len && ((b == b'*' && bytes[i + 1] == b'*') || (b == b'_' && bytes[i + 1] == b'_')) {
            let marker = b;
            let mut can_open = true;

            // Opening delimiter cannot be followed by whitespace or the marker itself
            if i + 2 >= len || is_whitespace_byte(bytes[i + 2]) || bytes[i + 2] == marker {
                can_open = false;
            }

            // For '__', cannot be preceded by an alphanumeric character, '_', or ':'
            if marker == b'_' && i > 0 {
                let prev = bytes[i - 1];
                if is_ident_or_word_byte(prev) {
                    can_open = false;
                }
            }

            if can_open {
                if let Some(end) = find_closing_bold(bytes, i + 2, marker) {
                    flush_text(&mut cur_text, &mut spans);
                    let bold_content = &raw_text[i + 2..end];
                    spans.push(InlineSpan::Bold(bold_content.to_string()));
                    i = end + 2;
                    continue;
                }
            }
        }

        // 4. Link: [label](url)
        if b == b'[' {
            if let Some(label_end) = find_closing_byte(bytes, i + 1, b']') {
                if label_end + 1 < len && bytes[label_end + 1] == b'(' {
                    if let Some(url_end) = find_closing_byte(bytes, label_end + 2, b')') {
                        flush_text(&mut cur_text, &mut spans);
                        let label = &raw_text[i + 1..label_end];
                        let url = &raw_text[label_end + 2..url_end];
                        spans.push(InlineSpan::Link {
                            label: label.to_string(),
                            url: url.to_string(),
                        });
                        i = url_end + 1;
                        continue;
                    }
                }
            }
        }

        // 5. Italic: *text* (single asterisk, not followed by whitespace or asterisk)
        if b == b'*' && i + 1 < len && bytes[i + 1] != b'*' && !is_whitespace_byte(bytes[i + 1]) {
            if let Some(end) = find_closing_italic(bytes, i + 1) {
                flush_text(&mut cur_text, &mut spans);
                let italic_content = &raw_text[i + 1..end];
                spans.push(InlineSpan::Italic(italic_content.to_string()));
                i = end + 1;
                continue;
            }
        }

        // 6. Regular character / UTF-8 continuation
        // If it's an ASCII byte, push directly. If multibyte, find char boundary.
        let char_len = std::str::from_utf8(&bytes[i..])
            .map(|s| s.chars().next().map_or(1, |c| c.len_utf8()))
            .unwrap_or(1);
        if let Ok(s) = std::str::from_utf8(&bytes[i..i + char_len]) {
            cur_text.push_str(s);
        }
        i += char_len;
    }

    flush_text(&mut cur_text, &mut spans);
    if spans.is_empty() && !raw_text.is_empty() {
        spans.push(InlineSpan::Text(raw_text.to_string()));
    }
    spans
}

#[inline]
fn is_whitespace_byte(b: u8) -> bool {
    b == b' ' || b == b'\t' || b == b'\n' || b == b'\r'
}

#[inline]
fn is_ident_or_word_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_' || b == b':'
}

#[inline]
fn find_closing_byte(bytes: &[u8], start: usize, target: u8) -> Option<usize> {
    let mut i = start;
    while i < bytes.len() {
        if bytes[i] == target {
            return Some(i);
        }
        if bytes[i] == b'\n' && i + 1 < bytes.len() && bytes[i + 1] == b'\n' {
            return None;
        }
        i += 1;
    }
    None
}

#[inline]
fn find_closing_bold(bytes: &[u8], start: usize, marker: u8) -> Option<usize> {
    let mut i = start;
    let len = bytes.len();
    let mut newlines = 0;
    while i + 1 < len {
        let b = bytes[i];
        if b == b'\n' {
            newlines += 1;
            // '__' must never cross newlines; '**' can cross at most 1 soft wrap line
            if marker == b'_' || newlines > 1 {
                return None;
            }
        }
        if b == marker && bytes[i + 1] == marker {
            if i == start {
                return None;
            }
            let prev = bytes[i - 1];
            if is_whitespace_byte(prev) || prev == marker {
                i += 1;
                continue;
            }
            if marker == b'_' && i + 2 < len {
                let next = bytes[i + 2];
                if next.is_ascii_alphanumeric() || next == b'_' {
                    i += 1;
                    continue;
                }
            }
            if marker == b'*' && i + 2 < len && bytes[i + 2] == b'*' {
                i += 1;
                continue;
            }
            return Some(i);
        }
        i += 1;
    }
    None
}

#[inline]
fn find_closing_italic(bytes: &[u8], start: usize) -> Option<usize> {
    let mut i = start;
    let len = bytes.len();
    let mut newlines = 0;
    while i < len {
        let b = bytes[i];
        if b == b'\n' {
            newlines += 1;
            if newlines > 1 {
                return None;
            }
        }
        if b == b'*' {
            if i == start {
                return None;
            }
            let prev = bytes[i - 1];
            if is_whitespace_byte(prev) || prev == b'*' {
                i += 1;
                continue;
            }
            if i + 1 < len && bytes[i + 1] == b'*' {
                i += 2;
                continue;
            }
            return Some(i);
        }
        i += 1;
    }
    None
}

/// Parses raw Markdown text into block-level AST nodes with pre-computed inline tokens and byte ranges.
pub fn parse_markdown_blocks(md: &str) -> Vec<MarkdownBlock> {
    parse_markdown_blocks_with_cancel(md, None).unwrap_or_default()
}

/// Parses raw Markdown text with cancellation support for off-thread background parsing.
pub fn parse_markdown_blocks_with_cancel(
    md: &str,
    cancel: Option<&std::sync::atomic::AtomicBool>,
) -> Option<Vec<MarkdownBlock>> {
    crate::perf_counters::count_preview_parse_call();

    let mut line_ranges: Vec<(&str, usize, usize)> = Vec::new();
    let mut offset = 0;
    for line in md.split('\n') {
        let line_len = line.len();
        let end = offset + line_len;
        line_ranges.push((line, offset, end));
        offset = end + 1; // +1 for the '\n'
    }

    let mut blocks = Vec::new();
    let mut i = 0;
    let n = line_ranges.len();

    while i < n {
        if i % 64 == 0 {
            if let Some(c) = cancel {
                if c.load(std::sync::atomic::Ordering::Relaxed) {
                    return None;
                }
            }
        }
        let (line, start_offset, _) = line_ranges[i];
        let trimmed = line.trim();

        // 1. Skip completely empty lines
        if trimmed.is_empty() {
            i += 1;
            continue;
        }

        // 2. Fenced code block (```lang ... ```)
        if trimmed.starts_with("```") {
            let lang = trimmed.trim_start_matches('`').trim().to_string();
            i += 1;
            let mut code = String::new();
            let mut block_end = line_ranges[i - 1].2;
            while i < n && !line_ranges[i].0.trim().starts_with("```") {
                if !code.is_empty() {
                    code.push('\n');
                }
                code.push_str(line_ranges[i].0);
                block_end = line_ranges[i].2;
                i += 1;
            }
            if i < n {
                block_end = line_ranges[i].2;
                i += 1; // Consume closing ```
            }
            blocks.push(MarkdownBlock::CodeBlock {
                lang,
                code,
                range: start_offset..block_end,
            });
            continue;
        }

        // 3. Table (| a | b | ...)
        if is_table_row(trimmed) {
            let mut rows = Vec::new();
            let mut block_end = line_ranges[i].2;
            while i < n && is_table_row(line_ranges[i].0.trim()) {
                let row_str = line_ranges[i].0.trim();
                block_end = line_ranges[i].2;
                if !is_table_separator(row_str) {
                    rows.push(parse_table_row(row_str));
                }
                i += 1;
            }
            if !rows.is_empty() {
                let row_inlines = rows
                    .iter()
                    .map(|row| {
                        row.iter()
                            .map(|cell| {
                                cell.split('\n')
                                    .map(|sub| parse_inlines(sub))
                                    .collect::<Vec<_>>()
                            })
                            .collect::<Vec<_>>()
                    })
                    .collect::<Vec<_>>();

                blocks.push(MarkdownBlock::Table {
                    rows,
                    row_inlines,
                    range: start_offset..block_end,
                });
            }
            continue;
        }

        // 4. ATX Heading (# Heading)
        if trimmed.starts_with('#') {
            let level = trimmed.chars().take_while(|c| *c == '#').count().min(6) as u8;
            let text = trimmed[level as usize..].trim().to_string();
            let inlines = parse_inlines(&text);
            let block_end = line_ranges[i].2;
            blocks.push(MarkdownBlock::Heading {
                level: level.max(1),
                text,
                inlines,
                range: start_offset..block_end,
            });
            i += 1;
            continue;
        }

        // 5. Horizontal rule (--- or *** or ___)
        if trimmed == "---" || trimmed == "***" || trimmed == "___" {
            let block_end = line_ranges[i].2;
            blocks.push(MarkdownBlock::HorizontalRule {
                range: start_offset..block_end,
            });
            i += 1;
            continue;
        }

        // 6. Blockquote (> ...)
        if trimmed.starts_with('>') {
            let mut text = strip_blockquote_marker(trimmed).to_string();
            let mut block_end = line_ranges[i].2;
            i += 1;
            while i < n {
                let next_trim = line_ranges[i].0.trim();
                if next_trim.starts_with('>') {
                    text.push('\n');
                    text.push_str(strip_blockquote_marker(next_trim));
                    block_end = line_ranges[i].2;
                    i += 1;
                } else if !next_trim.is_empty() && !is_block_start(line_ranges[i].0) {
                    text.push('\n');
                    text.push_str(next_trim);
                    block_end = line_ranges[i].2;
                    i += 1;
                } else {
                    break;
                }
            }
            let inlines = parse_inlines(&text);
            blocks.push(MarkdownBlock::Blockquote {
                text,
                inlines,
                range: start_offset..block_end,
            });
            continue;
        }

        // 7. Unordered list item (- item, * item, + item, indented list items)
        if let Some(rest) = strip_unordered_bullet(trimmed) {
            let text = rest.to_string();
            let inlines = parse_inlines(&text);
            let block_end = line_ranges[i].2;
            blocks.push(MarkdownBlock::ListItem {
                text,
                inlines,
                range: start_offset..block_end,
            });
            i += 1;
            continue;
        }

        // 8. Ordered list item (1. item)
        if let Some((num, rest)) = parse_ordered_bullet(trimmed) {
            let text = rest.to_string();
            let inlines = parse_inlines(&text);
            let block_end = line_ranges[i].2;
            blocks.push(MarkdownBlock::OrderedItem {
                num,
                text,
                inlines,
                range: start_offset..block_end,
            });
            i += 1;
            continue;
        }

        // 9. Paragraph
        let mut para = trimmed.to_string();
        let mut block_end = line_ranges[i].2;
        i += 1;
        while i < n {
            let next_line = line_ranges[i].0;
            let next_trim = next_line.trim();
            if next_trim.is_empty() || is_block_start(next_line) {
                break;
            }
            para.push('\n');
            para.push_str(next_trim);
            block_end = line_ranges[i].2;
            i += 1;
        }
        let inlines = parse_inlines(&para);
        blocks.push(MarkdownBlock::Paragraph {
            text: para,
            inlines,
            range: start_offset..block_end,
        });
    }

    Some(blocks)
}

fn strip_unordered_bullet(trimmed: &str) -> Option<&str> {
    if let Some(rest) = trimmed.strip_prefix("- ") {
        Some(rest.trim_start())
    } else if let Some(rest) = trimmed.strip_prefix("* ") {
        Some(rest.trim_start())
    } else if let Some(rest) = trimmed.strip_prefix("+ ") {
        Some(rest.trim_start())
    } else {
        None
    }
}

fn parse_ordered_bullet(trimmed: &str) -> Option<(usize, &str)> {
    let mut dot_idx = None;
    for (idx, ch) in trimmed.char_indices() {
        if ch == '.' {
            dot_idx = Some(idx);
            break;
        } else if !ch.is_ascii_digit() {
            return None;
        }
    }
    let dot = dot_idx?;
    if dot == 0 || dot > 8 {
        return None;
    }
    let rest = trimmed[dot + 1..].strip_prefix(' ')?;
    let num = trimmed[..dot].parse::<usize>().ok()?;
    Some((num, rest.trim_start()))
}

fn strip_blockquote_marker(trimmed: &str) -> &str {
    let mut s = trimmed;
    while let Some(rest) = s.strip_prefix('>') {
        s = rest.trim_start();
    }
    s
}

fn is_table_row(line: &str) -> bool {
    let trimmed = line.trim();
    trimmed.starts_with('|') && trimmed.chars().filter(|&c| c == '|').count() >= 2
}

fn is_table_separator(line: &str) -> bool {
    let trimmed = line.trim();
    trimmed.contains('|')
        && trimmed
            .chars()
            .all(|c| c == '|' || c == '-' || c == ':' || c.is_whitespace())
}

fn parse_table_row(line: &str) -> Vec<String> {
    line.trim()
        .trim_start_matches('|')
        .trim_end_matches('|')
        .split('|')
        .map(|cell| normalize_breaks(cell.trim()))
        .collect()
}

fn is_block_start(line: &str) -> bool {
    let trimmed = line.trim();
    trimmed.starts_with('#')
        || trimmed.starts_with("```")
        || strip_unordered_bullet(trimmed).is_some()
        || parse_ordered_bullet(trimmed).is_some()
        || trimmed.starts_with('>')
        || trimmed == "---"
        || trimmed == "***"
        || is_table_row(trimmed)
}

/// Convert parsed blocks into selectable display lines (backward compatibility).
pub fn blocks_to_lines(blocks: &[MarkdownBlock]) -> Vec<PreviewLine> {
    let mut out = Vec::new();
    let mut prev_was_text = false;

    for block in blocks {
        let mut push_gap = || {
            if prev_was_text {
                out.push(PreviewLine {
                    text: String::new(),
                    kind: PreviewLineKind::Spacer,
                });
            }
            prev_was_text = true;
        };

        match block {
            MarkdownBlock::Heading { level, text, .. } => {
                push_gap();
                out.push(PreviewLine {
                    text: text.clone(),
                    kind: PreviewLineKind::Heading(*level),
                });
            }
            MarkdownBlock::Paragraph { text, .. } => {
                push_gap();
                for line in text.split('\n') {
                    out.push(PreviewLine {
                        text: line.to_string(),
                        kind: PreviewLineKind::Paragraph,
                    });
                }
            }
            MarkdownBlock::CodeBlock { code, .. } => {
                push_gap();
                for line in code.split('\n') {
                    out.push(PreviewLine {
                        text: line.to_string(),
                        kind: PreviewLineKind::Code,
                    });
                }
            }
            MarkdownBlock::ListItem { text, .. } => {
                push_gap();
                out.push(PreviewLine {
                    text: format!("- {text}"),
                    kind: PreviewLineKind::ListItem,
                });
            }
            MarkdownBlock::OrderedItem { num, text, .. } => {
                push_gap();
                out.push(PreviewLine {
                    text: format!("{num}. {text}"),
                    kind: PreviewLineKind::OrderedItem(*num),
                });
            }
            MarkdownBlock::Blockquote { text, .. } => {
                push_gap();
                for line in text.split('\n') {
                    out.push(PreviewLine {
                        text: line.to_string(),
                        kind: PreviewLineKind::Blockquote,
                    });
                }
            }
            MarkdownBlock::HorizontalRule { .. } => {
                push_gap();
                out.push(PreviewLine {
                    text: String::new(),
                    kind: PreviewLineKind::Rule,
                });
            }
            MarkdownBlock::Table { rows, .. } => {
                push_gap();
                for (i, row) in rows.iter().enumerate() {
                    let kind = if i == 0 {
                        PreviewLineKind::TableHeader
                    } else {
                        PreviewLineKind::TableCell
                    };
                    out.push(PreviewLine {
                        text: row.join(" | "),
                        kind,
                    });
                }
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_indented_list_item() {
        let md = "  * Item with two spaces\n    - Item with four spaces";
        let blocks = parse_markdown_blocks(md);
        assert_eq!(blocks.len(), 2);
        assert!(matches!(&blocks[0], MarkdownBlock::ListItem { text, .. } if text == "Item with two spaces"));
        assert!(matches!(&blocks[1], MarkdownBlock::ListItem { text, .. } if text == "Item with four spaces"));
    }

    #[test]
    fn parses_ordered_list() {
        let md = "1. First step\n2. Second step";
        let blocks = parse_markdown_blocks(md);
        assert_eq!(blocks.len(), 2);
        assert!(matches!(&blocks[0], MarkdownBlock::OrderedItem { num: 1, text, .. } if text == "First step"));
        assert!(matches!(&blocks[1], MarkdownBlock::OrderedItem { num: 2, text, .. } if text == "Second step"));
    }

    #[test]
    fn parses_inlines_bold_and_code() {
        let spans = parse_inlines("Normal **bold text** and `code span` end.");
        assert_eq!(spans.len(), 5);
        assert_eq!(spans[0], InlineSpan::Text("Normal ".into()));
        assert_eq!(spans[1], InlineSpan::Bold("bold text".into()));
        assert_eq!(spans[2], InlineSpan::Text(" and ".into()));
        assert_eq!(spans[3], InlineSpan::InlineCode("code span".into()));
        assert_eq!(spans[4], InlineSpan::Text(" end.".into()));
    }

    #[test]
    fn converts_br_tags_in_table() {
        let md = "| Col1 | Col2 |\n|---|---|\n| A<br>B | C<br />D |";
        let blocks = parse_markdown_blocks(md);
        if let MarkdownBlock::Table { rows, .. } = &blocks[0] {
            assert_eq!(rows[1][0], "A\nB");
            assert_eq!(rows[1][1], "C\nD");
        } else {
            panic!("Expected table");
        }
    }

    #[test]
    fn parses_table_with_formatting_and_alignment() {
        let md = "| 编号 | 审核项 | 解决状态 |\n|---|---|:---:|\n| **1** | 界面命令 | ✅ 已解决 |";
        let blocks = parse_markdown_blocks(md);
        assert_eq!(blocks.len(), 1);
        if let MarkdownBlock::Table { rows, row_inlines, .. } = &blocks[0] {
            assert_eq!(rows.len(), 2);
            assert_eq!(rows[0], vec!["编号", "审核项", "解决状态"]);
            assert_eq!(rows[1], vec!["**1**", "界面命令", "✅ 已解决"]);
            assert_eq!(row_inlines[1][0][0], vec![InlineSpan::Bold("1".into())]);
        } else {
            panic!("Expected Table block");
        }
    }

    #[test]
    fn test_parse_counts_perf_call() {
        let before = crate::perf_counters::preview_parse_calls();
        let _ = parse_markdown_blocks("# Test heading\n\nParagraph with **bold**.");
        assert!(crate::perf_counters::preview_parse_calls() >= before + 1);
    }

    #[test]
    fn test_parse_large_document_off_thread() {
        crate::async_util::init();
        let mut large_doc = String::with_capacity(200_000);
        for i in 0..500 {
            use std::fmt::Write;
            let _ = writeln!(large_doc, "# Section {}\n\nThis is paragraph {} with **bold** text and `code` span.\n", i, i);
            large_doc.push_str("| Col A | Col B |\n|---|---|\n| val 1 | val 2 |\n\n");
            large_doc.push_str("```rust\nfn test() { println!(\"hello\"); }\n```\n\n");
        }
        assert!(large_doc.len() > 64_000);

        let blocks = crate::async_util::runtime().block_on(async {
            crate::async_util::run_blocking(move || {
                parse_markdown_blocks(&large_doc)
            }).await
        });

        assert!(!blocks.is_empty());
        assert!(blocks.len() > 1000);
    }

    #[test]
    fn test_parse_markdown_blocks_cancellation() {
        let mut large_doc = String::with_capacity(100_000);
        for i in 0..1000 {
            use std::fmt::Write;
            let _ = writeln!(large_doc, "Line {i}: Some text with **bold** words");
        }

        let cancel = std::sync::atomic::AtomicBool::new(true);
        let result = parse_markdown_blocks_with_cancel(&large_doc, Some(&cancel));
        assert!(result.is_none(), "Cancelled parse must return None immediately");

        let not_cancelled = std::sync::atomic::AtomicBool::new(false);
        let ok_result = parse_markdown_blocks_with_cancel(&large_doc, Some(&not_cancelled));
        assert!(ok_result.is_some(), "Uncancelled parse must succeed");
    }
    #[test]
    fn test_rust_backtrace_with_underscores_does_not_trigger_bold() {
        let backtrace = "   14:     0x7ff7fd41d1ff - std::sys::backtrace::__rust_end_short_backtrace<std::panicking::panic_handler::closure_env$0,never$>
                               at /rustc/59807616e1fa2540724bfbac14d7976d7e4a3860/library/std/src/sys/backtrace.rs:182
   15:     0x7ff7fd42034e - std::panicking::panic_handler
                               at /rustc/59807616e1fa2540724bfbac14d7976d7e4a3860/library/std/src/panicking.rs:689
   16:     0x7ff7fd610167 - core::panicking::panic_nounwind_fmt
                               at /rustc/59807616e1fa2540724bfbac14d7976d7e4a3860/library/core/src/intrinsics/mod.rs:2447
   17:     0x7ff7fd6100e1 - core::panicking::panic_nounwind
                               at /rustc/59807616e1fa2540724bfbac14d7976d7e4a3860/library/core/src/panicking.rs:225
   18:     0x7ff7fd610296 - core::panicking::panic_cannot_unwind
                               at /rustc/59807616e1fa2540724bfbac14d7976d7e4a3860/library/core/src/panicking.rs:337
   19:     0x7ff7fb8f22c6 - gpui::platform::windows::window::window_procedure
                               at D:/Data/Rust/.cargo/registry/src/index.crates.io-1949cf8c6b5b557f/gpui-0.2.2/src/platform/windows/window.rs:1165
   20:     0x7fff011a0430 - _CxxFrameHandler3
   21:     0x7fff01193acd - is_exception_typeof
   32:     0x7ff7fd41d1ff - panic_unwind::__rust_start_panic";

        let inlines = parse_inlines(backtrace);
        for span in &inlines {
            assert!(!matches!(span, InlineSpan::Bold(_)), "Backtrace must NOT contain bold spans: {:?}", span);
        }

        let blocks = parse_markdown_blocks(backtrace);
        for b in &blocks {
            if let MarkdownBlock::Paragraph { inlines, .. } = b {
                for span in inlines {
                    assert!(!matches!(span, InlineSpan::Bold(_)), "Paragraph must NOT contain bold spans: {:?}", span);
                }
            }
        }
    }

    #[test]
    fn test_intraword_and_scoped_underscores_do_not_bold() {
        let text = "Check foo__bar__baz and std::sys::backtrace::__rust_end here.";
        let inlines = parse_inlines(text);
        for span in &inlines {
            assert!(!matches!(span, InlineSpan::Bold(_)), "Intra-word/scoped underscores must NOT bold: {:?}", span);
        }
    }

    #[test]
    fn test_bold_syntax_valid_and_invalid_delimiters() {
        // Valid bold
        let spans1 = parse_inlines("Normal **bold 1** and __bold 2__ end.");
        assert!(matches!(&spans1[1], InlineSpan::Bold(s) if s == "bold 1"));
        assert!(matches!(&spans1[3], InlineSpan::Bold(s) if s == "bold 2"));

        // Invalid: whitespace after opening or before closing
        let spans2 = parse_inlines("Not ** bold** and not **bold ** either.");
        for span in &spans2 {
            assert!(!matches!(span, InlineSpan::Bold(_)));
        }

        // Invalid: empty bold
        let spans3 = parse_inlines("Empty **** and ____ here.");
        for span in &spans3 {
            assert!(!matches!(span, InlineSpan::Bold(_)));
        }

        // Invalid: __ across multiple lines
        let spans4 = parse_inlines("__line one\nline two__");
        for span in &spans4 {
            assert!(!matches!(span, InlineSpan::Bold(_)));
        }
    }
}
