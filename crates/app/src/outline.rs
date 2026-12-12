//! Markdown outline (L2).

pub fn markdown_outline(text: &str) -> Vec<(usize, String)> {
    text.lines()
        .enumerate()
        .filter_map(|(line, content)| {
            let trimmed = content.trim_start();
            if trimmed.starts_with('#') {
                let level = trimmed.chars().take_while(|c| *c == '#').count();
                let title = trimmed[level..].trim();
                Some((line, format!("{} {}", "#".repeat(level), title)))
            } else {
                None
            }
        })
        .collect()
}
