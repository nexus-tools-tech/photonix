use crate::error::Result;
use crate::loader::PdfDocument;
use crate::text::extract_all_page_texts;

#[derive(Debug, Clone)]
pub struct MarkdownExportOptions {
    /// Insert horizontal rule `---` between PDF pages.
    pub include_page_breaks: bool,
    /// Include YAML frontmatter with title, author, and page count.
    pub include_frontmatter: bool,
    /// Attempt to detect headings by outline and line structure.
    pub detect_headings: bool,
    /// Alias for detect_headings.
    pub heading_detection: bool,
    /// Maximum number of pages to export (`None` for all).
    pub max_pages: Option<u32>,
}

pub type MdExportOptions = MarkdownExportOptions;

impl Default for MarkdownExportOptions {
    fn default() -> Self {
        Self {
            include_page_breaks: true,
            include_frontmatter: true,
            detect_headings: true,
            heading_detection: true,
            max_pages: None,
        }
    }
}

/// Convert a PDF document into structured Markdown.
pub fn pdf_to_markdown(doc: &PdfDocument, opts: &MarkdownExportOptions) -> Result<String> {
    let mut out = String::new();

    // 1. Optional Frontmatter
    if opts.include_frontmatter {
        let meta = doc.metadata();
        let fallback_title = doc
            .path()
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("PDF Document");
        let title = meta.title.as_deref().unwrap_or(fallback_title);

        out.push_str("---\n");
        out.push_str(&format!("title: \"{}\"\n", escape_yaml_string(title)));
        if let Some(a) = &meta.author {
            out.push_str(&format!("author: \"{}\"\n", escape_yaml_string(a)));
        }
        out.push_str(&format!("pages: {}\n", doc.page_count()));
        out.push_str("---\n\n");
    }

    // 2. Build outline lookup: page_num -> list of titles
    let mut outline_by_page: std::collections::HashMap<u32, Vec<(usize, String)>> =
        std::collections::HashMap::new();
    if opts.detect_headings || opts.heading_detection {
        for item in doc.outlines() {
            if let Some(page) = item.page {
                outline_by_page
                    .entry(page)
                    .or_default()
                    .push((item.level, item.title.clone()));
            }
        }
    }

    // 3. Extract text from pages
    let all_pages = extract_all_page_texts(doc)?;
    let limit = opts
        .max_pages
        .unwrap_or(doc.page_count())
        .min(all_pages.len() as u32);

    for (idx, page) in all_pages.iter().take(limit as usize).enumerate() {
        let page_num = page.page_number;

        if idx > 0 && opts.include_page_breaks {
            out.push_str("\n\n---\n\n");
        }

        // Emit outline headings for this page if any
        if let Some(headings) = outline_by_page.get(&page_num) {
            for (level, title) in headings {
                let hashes = "#".repeat((*level + 1).min(6));
                out.push_str(&format!("{hashes} {title}\n\n"));
            }
        }

        // Process page text lines
        let page_md = format_page_lines(&page.lines, opts.detect_headings, idx == 0);
        out.push_str(&page_md);
    }

    if !out.ends_with('\n') {
        out.push('\n');
    }

    // Clean up any remaining awkward spacing around punctuation
    Ok(clean_punctuation_spaces(&out))
}

fn preprocess_page_lines(raw_lines: &[String]) -> Vec<String> {
    let raw_filtered: Vec<&str> = raw_lines
        .iter()
        .map(|l| l.trim())
        .filter(|l| !l.is_empty())
        .collect();

    if raw_filtered.is_empty() {
        return Vec::new();
    }

    let mut merged: Vec<String> = Vec::new();
    let mut i = 0;

    while i < raw_filtered.len() {
        let mut curr = raw_filtered[i].to_string();

        // Step 1: Standalone prefix joining
        if is_chapter_prefix(&curr) && i + 1 < raw_filtered.len() {
            let next = raw_filtered[i + 1];
            if !is_chapter_prefix(next)
                && !next.ends_with('。')
                && !next.ends_with('；')
                && next.chars().count() < 60
            {
                curr = format!("{curr} {next}");
                i += 1;
            }
        } else if is_pure_section_number(&curr) && i + 1 < raw_filtered.len() {
            let next = raw_filtered[i + 1];
            if !next.ends_with('。') && !next.ends_with('；') && next.chars().count() < 60 {
                curr = format!("{curr} {next}");
                i += 1;
            }
        } else if is_pure_list_number(&curr) && i + 1 < raw_filtered.len() {
            let next = raw_filtered[i + 1];
            curr = format!("{curr} {next}");
            i += 1;
        }

        // Step 2: Bracket and quotation joining (pull in following parts while unclosed or continuation)
        while i + 1 < raw_filtered.len() {
            let next = raw_filtered[i + 1];
            let ends_with_open = curr.ends_with('(')
                || curr.ends_with('（')
                || curr.ends_with('“')
                || curr.ends_with('《')
                || curr.ends_with('【');
            let next_is_close_or_punct = next == ")"
                || next == "）"
                || next == "”"
                || next == "》"
                || next == "】"
                || next == "。"
                || next == "，"
                || next == "、"
                || next == "；"
                || next.starts_with(')')
                || next.starts_with('）')
                || next.starts_with('”')
                || next.starts_with(':')
                || next.starts_with('：');

            if ends_with_open || next_is_close_or_punct {
                curr.push_str(next);
                i += 1;
            } else {
                break;
            }
        }

        merged.push(curr);
        i += 1;
    }

    merged
}

fn format_page_lines(lines: &[String], detect_headings: bool, is_first_page: bool) -> String {
    let mut out = String::new();
    let mut in_code_block = false;
    let mut current_paragraph = String::new();

    let processed_lines = preprocess_page_lines(lines);

    let flush_paragraph = |para: &mut String, dest: &mut String| {
        let cleaned = clean_punctuation_spaces(para.trim());
        let trimmed = cleaned.trim();
        if !trimmed.is_empty() {
            dest.push_str(trimmed);
            dest.push_str("\n\n");
        }
        para.clear();
    };

    // If on first page, check if the first 1-2 lines form the main document title
    let mut start_idx = 0;
    if is_first_page && !processed_lines.is_empty() {
        let first = &processed_lines[0];
        // If first line isn't a heading marker and looks like a title
        if !first.starts_with('#')
            && detect_chinese_heading(first).is_none()
            && first.chars().count() < 80
            && !first.ends_with('。')
        {
            let mut title = first.clone();
            start_idx = 1;
            if processed_lines.len() > 1 {
                let second = &processed_lines[1];
                if detect_chinese_heading(second).is_none()
                    && !second.starts_with('#')
                    && second.chars().count() < 50
                    && !second.ends_with('。')
                {
                    if is_cjk_boundary(&title, second) {
                        title.push_str(second);
                    } else {
                        title.push(' ');
                        title.push_str(second);
                    }
                    start_idx = 2;
                }
            }
            out.push_str(&format!("# {}\n\n", clean_punctuation_spaces(&title)));
        }
    }

    let mut i = start_idx;
    while i < processed_lines.len() {
        let trimmed = processed_lines[i].as_str();

        // Code block toggle (```)
        if trimmed.starts_with("```") {
            flush_paragraph(&mut current_paragraph, &mut out);
            in_code_block = !in_code_block;
            out.push_str(trimmed);
            out.push('\n');
            i += 1;
            continue;
        }

        if in_code_block {
            out.push_str(trimmed);
            out.push('\n');
            i += 1;
            continue;
        }

        // Check if line is a Markdown heading already
        if trimmed.starts_with('#') {
            flush_paragraph(&mut current_paragraph, &mut out);
            out.push_str(trimmed);
            out.push_str("\n\n");
            i += 1;
            continue;
        }

        // Detected Chinese or section heading
        if detect_headings {
            if let Some((lvl, heading_text)) = detect_chinese_heading(trimmed) {
                flush_paragraph(&mut current_paragraph, &mut out);
                let prefix = match lvl {
                    HeadingLevel::H1 => "#",
                    HeadingLevel::H2 => "##",
                    HeadingLevel::H3 => "###",
                };
                let cleaned_h = clean_punctuation_spaces(heading_text);
                out.push_str(&format!("{prefix} {cleaned_h}\n\n"));
                i += 1;
                continue;
            }

            if is_heuristic_heading(trimmed) {
                flush_paragraph(&mut current_paragraph, &mut out);
                let cleaned_h = clean_punctuation_spaces(trimmed);
                out.push_str(&format!("### {cleaned_h}\n\n"));
                i += 1;
                continue;
            }
        }

        // List items: e.g. "- item", "* item", "1. item"
        let is_list = trimmed.starts_with("- ")
            || trimmed.starts_with("* ")
            || trimmed.starts_with("+ ")
            || trimmed.starts_with("• ")
            || trimmed.starts_with("· ")
            || is_numbered_list_item(trimmed);

        if is_list {
            flush_paragraph(&mut current_paragraph, &mut out);
            let normalized_item = if trimmed.starts_with("• ") || trimmed.starts_with("· ") {
                format!(
                    "- {}",
                    &trimmed[trimmed
                        .char_indices()
                        .nth(2)
                        .map(|(idx, _)| idx)
                        .unwrap_or(2)..]
                )
            } else {
                trimmed.to_string()
            };
            out.push_str(&clean_punctuation_spaces(&normalized_item));
            out.push('\n');
            i += 1;
            continue;
        }

        // Append line to current paragraph using CJK-aware boundary joining
        if !current_paragraph.is_empty() {
            let prev_c = current_paragraph.chars().last();
            let next_c = trimmed.chars().next();
            if let (Some(p), Some(n)) = (prev_c, next_c) {
                if p == '-' && !current_paragraph.ends_with("--") {
                    current_paragraph.pop(); // drop hyphenation
                } else if is_cjk_char(p) && is_cjk_char(n) {
                    // Direct concatenation for Chinese text (NO space)
                } else if is_cjk_char(p)
                    && (n == '（' || n == '(' || n == '“' || n == '《' || n == '【')
                {
                    // Direct join
                } else if (p == '）' || p == ')' || p == '”' || p == '》' || p == '】')
                    && is_cjk_char(n)
                {
                    // Direct join
                } else if is_cjk_char(p) && n.is_ascii_punctuation() {
                    // Direct join e.g. 中文: or 中文,
                } else if p.is_ascii_punctuation() && is_cjk_char(n) {
                    // Direct join e.g. :中文 or ,中文
                } else {
                    current_paragraph.push(' ');
                }
            } else {
                current_paragraph.push(' ');
            }
        }
        current_paragraph.push_str(trimmed);

        // If sentence ends with period and next line starts a new topic, flush
        if trimmed.ends_with('。')
            || trimmed.ends_with('！')
            || trimmed.ends_with('？')
            || trimmed.ends_with("。”")
            || trimmed.ends_with("！”")
        {
            flush_paragraph(&mut current_paragraph, &mut out);
        }

        i += 1;
    }

    flush_paragraph(&mut current_paragraph, &mut out);

    out.trim_end().to_string()
}

#[derive(Clone, Copy, Debug, PartialEq)]
#[allow(dead_code)]
enum HeadingLevel {
    H1,
    H2,
    H3,
}

fn is_chapter_prefix(s: &str) -> bool {
    let trimmed = s.trim();
    if trimmed.starts_with('第') {
        let cjk_units = ["章", "节", "篇", "部分", "单元", "回"];
        if cjk_units.iter().any(|u| trimmed.ends_with(u)) && trimmed.chars().count() <= 8 {
            return true;
        }
    }
    false
}

fn is_pure_section_number(s: &str) -> bool {
    let trimmed = s.trim();
    if trimmed.is_empty() || !trimmed.starts_with(|c: char| c.is_ascii_digit()) {
        return false;
    }
    let dot_count = trimmed.chars().filter(|&c| c == '.').count();
    let is_num_dot = trimmed.chars().all(|c| c.is_ascii_digit() || c == '.');
    dot_count >= 1 && is_num_dot && trimmed.chars().count() <= 10
}

fn is_pure_list_number(s: &str) -> bool {
    let trimmed = s.trim();
    if trimmed.ends_with('.') {
        let stem = trimmed.trim_end_matches('.');
        return !stem.is_empty() && stem.chars().all(|c| c.is_ascii_digit()) && trimmed.len() <= 4;
    }
    false
}

fn detect_chinese_heading(s: &str) -> Option<(HeadingLevel, &str)> {
    let trimmed = s.trim();
    if trimmed.is_empty() || trimmed.chars().count() > 80 {
        return None;
    }
    // Don't treat lines ending in sentence punctuation as headings
    if trimmed.ends_with('。')
        || trimmed.ends_with('；')
        || trimmed.ends_with('，')
        || trimmed.ends_with(',')
    {
        return None;
    }

    // Top-level chapter headings: "第一章 ...", "第1章 ...", "第X篇", "第X节"
    if trimmed.starts_with('第')
        && (trimmed.contains('章') || trimmed.contains('篇') || trimmed.contains("部分"))
    {
        return Some((HeadingLevel::H2, trimmed));
    }

    // Common landmark headings
    let landmarks = [
        "执行摘要", "前言", "引言", "序言", "导言", "摘要", "概述", "结论", "结语", "总结", "参考文献", "致谢", "附录",
        "Executive Summary", "Abstract", "Introduction", "Conclusion", "References", "Appendix",
    ];
    for &lm in &landmarks {
        if trimmed == lm
            || (trimmed.starts_with(lm) && trimmed.chars().count() <= lm.chars().count() + 15)
        {
            return Some((HeadingLevel::H2, trimmed));
        }
    }

    // Numbered sections: "1.1 ", "1.2 ", "2.1 ", "2.2.1 "
    if is_section_number_heading(trimmed) {
        return Some((HeadingLevel::H3, trimmed));
    }

    // "一、", "二、", "三、", "四、"
    let cjk_nums = [
        "一、", "二、", "三、", "四、", "五、", "六、", "七、", "八、", "九、", "十、",
    ];
    if cjk_nums.iter().any(|p| trimmed.starts_with(p)) {
        return Some((HeadingLevel::H2, trimmed));
    }

    None
}

fn is_section_number_heading(s: &str) -> bool {
    let trimmed = s.trim();
    let bytes = trimmed.as_bytes();
    if bytes.is_empty() || !bytes[0].is_ascii_digit() {
        return false;
    }
    let mut num_segments = 0;
    let mut idx = 0;
    while idx < bytes.len() {
        if bytes[idx].is_ascii_digit() {
            while idx < bytes.len() && bytes[idx].is_ascii_digit() {
                idx += 1;
            }
            num_segments += 1;
            if idx < bytes.len() && bytes[idx] == b'.' {
                idx += 1;
            } else {
                break;
            }
        } else {
            break;
        }
    }
    // Section numbers must have at least 2 segments (e.g. "1.1", "2.3.1"), not just "1."
    if num_segments >= 2 && idx <= bytes.len() {
        if idx == bytes.len() {
            return true;
        }
        return bytes[idx] == b' '
            || bytes[idx] == b'\t'
            || bytes[idx] > 127
            || bytes[idx] == b'"'
            || bytes[idx] == b'\'';
    }
    false
}

fn is_cjk_char(c: char) -> bool {
    matches!(c,
        '\u{4E00}'..='\u{9FFF}' |   // CJK Unified Ideographs
        '\u{3400}'..='\u{4DBF}' |   // CJK Extension A
        '\u{3000}'..='\u{303F}' |   // CJK Symbols & Punctuation
        '\u{FF01}'..='\u{FF60}'     // Fullwidth Forms
    )
}

fn is_cjk_boundary(a: &str, b: &str) -> bool {
    let last = a.chars().last();
    let first = b.chars().next();
    matches!((last, first), (Some(p), Some(n)) if is_cjk_char(p) && is_cjk_char(n))
}

fn is_numbered_list_item(s: &str) -> bool {
    let mut chars = s.chars();
    let mut found_digit = false;
    while let Some(c) = chars.next() {
        if c.is_ascii_digit() {
            found_digit = true;
        } else if (c == '.' || c == ')') && found_digit {
            return chars.next() == Some(' ');
        } else {
            return false;
        }
    }
    false
}

fn is_heuristic_heading(s: &str) -> bool {
    if s.len() < 3 || s.chars().count() > 70 {
        return false;
    }
    if s.ends_with('.') || s.ends_with(',') || s.ends_with(';') {
        return false;
    }

    // Numbered section e.g. "Chapter 1"
    if s.starts_with("Chapter ") || s.starts_with("Section ") {
        return true;
    }

    // ALL UPPERCASE with at least 4 letters
    let letter_count = s.chars().filter(|c| c.is_alphabetic()).count();
    if letter_count >= 4 && s.chars().all(|c| !c.is_alphabetic() || c.is_uppercase()) {
        return true;
    }

    false
}

fn clean_punctuation_spaces(s: &str) -> String {
    let mut text = s.to_string();
    text = text.replace("“ ", "“").replace(" ”", "”");
    text = text.replace("‘ ", "‘").replace(" ’", "’");
    text = text.replace("( ", "(").replace(" )", ")");
    text = text.replace("（ ", "（").replace(" ）", "）");
    text = text.replace("《 ", "《").replace(" 》", "》");
    text = text.replace("【 ", "【").replace(" 】", "】");
    text = text.replace(" · ", "·").replace(" ·", "·").replace("· ", "·");
    text = text.replace(" 。", "。").replace(" ，", "，").replace(" 、", "、");
    text = text.replace(" ；", "；").replace(" ：", "：");
    text = text.replace(" ！", "！").replace(" ？", "？");
    text
}

fn escape_yaml_string(s: &str) -> String {
    s.replace('\\', "\\\\").replace('"', "\\\"")
}
