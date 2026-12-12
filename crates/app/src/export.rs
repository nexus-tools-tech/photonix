//! Markdown → HTML export (enhanced preview / export).

const PREVIEW_CSS_TEMPLATE: &str = r#"
body {{ font-family: system-ui, sans-serif; line-height: 1.6; max-width: 720px; margin: 2rem auto; padding: 0 1rem; color: {fg}; background: {bg}; }}
h1,h2,h3 {{ line-height: 1.25; margin-top: 1.5em; }}
h1 {{ font-size: 1.75rem; border-bottom: 1px solid {border}; padding-bottom: .3em; }}
h2 {{ font-size: 1.35rem; }}
h3 {{ font-size: 1.1rem; }}
a {{ color: {accent}; text-decoration: none; }}
a:hover {{ text-decoration: underline; }}
code {{ background: {code_bg}; padding: .1em .35em; border-radius: 4px; font-size: .9em; }}
pre {{ background: {pre_bg}; color: {pre_fg}; padding: 1em; border-radius: 8px; overflow-x: auto; }}
pre code {{ background: none; padding: 0; color: inherit; }}
ul,ol {{ padding-left: 1.5em; }}
blockquote {{ border-left: 4px solid {border}; margin: 0; padding-left: 1em; color: {muted}; }}
hr {{ border: none; border-top: 1px solid {border}; margin: 2em 0; }}
p {{ margin: .75em 0; }}
"#;

fn preview_css() -> String {
    let bg = photonix_theme::color("editor.bg").to_hex();
    let fg = photonix_theme::color("fg.primary").to_hex();
    let border = photonix_theme::color("chrome.border").to_hex();
    let muted = photonix_theme::color("chrome.muted").to_hex();
    let accent = photonix_theme::color("sem.ai").to_hex();
    let code_bg = photonix_theme::color("chrome.bar").to_hex();
    let pre_bg = photonix_theme::color("editor.bg").to_hex();
    let pre_fg = photonix_theme::color("editor.fg").to_hex();
    PREVIEW_CSS_TEMPLATE
        .replace("{bg}", &bg)
        .replace("{fg}", &fg)
        .replace("{border}", &border)
        .replace("{muted}", &muted)
        .replace("{accent}", &accent)
        .replace("{code_bg}", &code_bg)
        .replace("{pre_bg}", &pre_bg)
        .replace("{pre_fg}", &pre_fg)
}

pub fn markdown_to_html(md: &str) -> String {
    let lang = photonix_i18n::current_locale().tag();
    let title = photonix_i18n::t("export.html");
    let body = render_body(md);
    let css = preview_css();
    format!(
        "<!DOCTYPE html><html lang=\"{lang}\"><head><meta charset=\"utf-8\"><title>{title}</title><style>{css}</style></head><body>\n{body}\n</body></html>"
    )
}

fn render_body(md: &str) -> String {
    let blocks = parse_blocks(md);
    let mut html = String::new();
    let mut list_open: Option<ListKind> = None;

    for block in blocks {
        match block {
            Block::Heading(level, text) => {
                close_list(&mut html, &mut list_open);
                html.push_str(&format!("<h{level}>{}</h{level}>\n", inline_html(&text)));
            }
            Block::Paragraph(text) => {
                close_list(&mut html, &mut list_open);
                if !text.trim().is_empty() {
                    html.push_str(&format!("<p>{}</p>\n", inline_html(&text)));
                }
            }
            Block::FencedCode(lang, code) => {
                close_list(&mut html, &mut list_open);
                let lang_attr = if lang.is_empty() {
                    String::new()
                } else {
                    format!(" class=\"language-{lang}\"")
                };
                html.push_str(&format!(
                    "<pre><code{lang_attr}>{}</code></pre>\n",
                    escape_html(&code)
                ));
            }
            Block::ListItem(kind, text) => {
                if list_open != Some(kind) {
                    close_list(&mut html, &mut list_open);
                    html.push_str(match kind {
                        ListKind::Unordered => "<ul>\n",
                        ListKind::Ordered => "<ol>\n",
                    });
                    list_open = Some(kind);
                }
                html.push_str(&format!("<li>{}</li>\n", inline_html(&text)));
            }
            Block::HorizontalRule => {
                close_list(&mut html, &mut list_open);
                html.push_str("<hr/>\n");
            }
            Block::Quote(text) => {
                close_list(&mut html, &mut list_open);
                html.push_str(&format!(
                    "<blockquote><p>{}</p></blockquote>\n",
                    inline_html(&text)
                ));
            }
        }
    }
    close_list(&mut html, &mut list_open);
    html
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ListKind {
    Unordered,
    Ordered,
}

enum Block {
    Heading(u8, String),
    Paragraph(String),
    FencedCode(String, String),
    ListItem(ListKind, String),
    HorizontalRule,
    Quote(String),
}

fn close_list(html: &mut String, open: &mut Option<ListKind>) {
    if let Some(kind) = open.take() {
        html.push_str(match kind {
            ListKind::Unordered => "</ul>\n",
            ListKind::Ordered => "</ol>\n",
        });
    }
}

fn parse_blocks(md: &str) -> Vec<Block> {
    let lines: Vec<&str> = md.lines().collect();
    let mut blocks = Vec::new();
    let mut i = 0;
    while i < lines.len() {
        let line = lines[i];
        if line.trim().is_empty() {
            i += 1;
            continue;
        }
        if line.starts_with("```") {
            let lang = line.trim_start_matches('`').trim().to_string();
            i += 1;
            let mut code = String::new();
            while i < lines.len() && !lines[i].starts_with("```") {
                if !code.is_empty() {
                    code.push('\n');
                }
                code.push_str(lines[i]);
                i += 1;
            }
            if i < lines.len() {
                i += 1;
            }
            blocks.push(Block::FencedCode(lang, code));
            continue;
        }
        if line.starts_with('#') {
            let level = line.chars().take_while(|c| *c == '#').count().min(6) as u8;
            let text = line[level as usize..].trim().to_string();
            blocks.push(Block::Heading(level.max(1), text));
            i += 1;
            continue;
        }
        if line.trim() == "---" || line.trim() == "***" {
            blocks.push(Block::HorizontalRule);
            i += 1;
            continue;
        }
        if line.starts_with("> ") || line == ">" {
            let mut text = line.trim_start_matches('>').trim_start().to_string();
            i += 1;
            while i < lines.len() && (lines[i].starts_with("> ") || lines[i] == ">") {
                text.push(' ');
                text.push_str(lines[i].trim_start_matches('>').trim_start());
                i += 1;
            }
            blocks.push(Block::Quote(text));
            continue;
        }
        if let Some(rest) = line.strip_prefix("- ") {
            blocks.push(Block::ListItem(ListKind::Unordered, rest.to_string()));
            i += 1;
            continue;
        }
        if let Some(rest) = line.strip_prefix("* ") {
            blocks.push(Block::ListItem(ListKind::Unordered, rest.to_string()));
            i += 1;
            continue;
        }
        if let Some((_, rest)) = line.split_once(". ") {
            if line.chars().next().is_some_and(|c| c.is_ascii_digit()) {
                blocks.push(Block::ListItem(ListKind::Ordered, rest.to_string()));
                i += 1;
                continue;
            }
        }
        let mut para = line.to_string();
        i += 1;
        while i < lines.len() && !lines[i].trim().is_empty() && !is_block_start(lines[i]) {
            para.push(' ');
            para.push_str(lines[i].trim());
            i += 1;
        }
        blocks.push(Block::Paragraph(para));
    }
    blocks
}

fn is_block_start(line: &str) -> bool {
    line.starts_with('#')
        || line.starts_with("```")
        || line.starts_with("- ")
        || line.starts_with("* ")
        || line.starts_with("> ")
        || line == ">"
        || line.trim() == "---"
        || line
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_digit() && line.contains(". "))
}

fn inline_html(text: &str) -> String {
    let mut out = String::new();
    let mut i = 0;
    let chars: Vec<char> = text.chars().collect();
    while i < chars.len() {
        if chars[i] == '`' {
            if let Some(end) = chars[i + 1..].iter().position(|&c| c == '`') {
                let code: String = chars[i + 1..i + 1 + end].iter().collect();
                out.push_str(&format!("<code>{}</code>", escape_html(&code)));
                i += end + 2;
                continue;
            }
        }
        if i + 1 < chars.len() && chars[i] == '*' && chars[i + 1] == '*' {
            if let Some(end) = find_delim(&chars, i + 2, "**") {
                let inner: String = chars[i + 2..end].iter().collect();
                out.push_str(&format!("<strong>{}</strong>", escape_html(&inner)));
                i = end + 2;
                continue;
            }
        }
        if chars[i] == '*' {
            if let Some(end) = find_delim(&chars, i + 1, "*") {
                let inner: String = chars[i + 1..end].iter().collect();
                out.push_str(&format!("<em>{}</em>", escape_html(&inner)));
                i = end + 1;
                continue;
            }
        }
        if chars[i] == '[' {
            if let Some((label, url, next)) = parse_link(&chars, i) {
                out.push_str(&format!(
                    "<a href=\"{}\">{}</a>",
                    escape_html(&url),
                    escape_html(&label)
                ));
                i = next;
                continue;
            }
        }
        out.push_str(&escape_html(&chars[i].to_string()));
        i += 1;
    }
    out
}

fn find_delim(chars: &[char], start: usize, delim: &str) -> Option<usize> {
    let d: Vec<char> = delim.chars().collect();
    for j in start..chars.len().saturating_sub(d.len() - 1) {
        if chars[j..j + d.len()] == d[..] {
            return Some(j);
        }
    }
    None
}

fn parse_link(chars: &[char], start: usize) -> Option<(String, String, usize)> {
    let mut i = start + 1;
    let label_start = i;
    while i < chars.len() && chars[i] != ']' {
        i += 1;
    }
    if i >= chars.len() {
        return None;
    }
    let label: String = chars[label_start..i].iter().collect();
    i += 1;
    if i >= chars.len() || chars[i] != '(' {
        return None;
    }
    i += 1;
    let url_start = i;
    while i < chars.len() && chars[i] != ')' {
        i += 1;
    }
    if i >= chars.len() {
        return None;
    }
    let url: String = chars[url_start..i].iter().collect();
    Some((label, url, i + 1))
}

fn escape_html(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_code_block_and_list() {
        let md = "# Title\n\n- one\n- two\n\n```rust\nfn main() {}\n```\n";
        let html = markdown_to_html(md);
        assert!(html.contains("<h1>Title</h1>"));
        assert!(html.contains("<li>one</li>"));
        assert!(html.contains("language-rust"));
        assert!(html.contains("fn main()"));
    }

    #[test]
    fn renders_link_and_bold() {
        let md = "Hello **world** and [link](https://example.com)";
        let html = markdown_to_html(md);
        assert!(html.contains("<strong>world</strong>"));
        assert!(html.contains("href=\"https://example.com\""));
    }
}
