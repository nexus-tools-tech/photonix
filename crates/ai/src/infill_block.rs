//! Block-kind classification for infill completion.

/// Structural context at the cursor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BlockKind {
    WordMid,
    Sentence,
    ParagraphEnd,
    EmptyGap,
    Heading,
    ListItem,
    Quote,
    TableRow,
    Fence,
    Frontmatter,
}

impl BlockKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::WordMid => "WordMid",
            Self::Sentence => "Sentence",
            Self::ParagraphEnd => "ParagraphEnd",
            Self::EmptyGap => "EmptyGap",
            Self::Heading => "Heading",
            Self::ListItem => "ListItem",
            Self::Quote => "Quote",
            Self::TableRow => "TableRow",
            Self::Fence => "Fence",
            Self::Frontmatter => "Frontmatter",
        }
    }

    /// Base max tokens before length-tier multiplier.
    pub fn base_max_tokens(self) -> u32 {
        match self {
            Self::WordMid => 32,
            Self::Sentence => 96,
            Self::ParagraphEnd => 280,
            Self::EmptyGap => 480,
            Self::Heading => 48,
            Self::ListItem => 96,
            Self::Quote => 160,
            Self::TableRow => 64,
            Self::Fence => 200,
            Self::Frontmatter => 96,
        }
    }
}

/// Length tier for completion (settings-driven multiplier).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CompletionLengthTier {
    #[default]
    Medium,
    Short,
    Long,
}

impl CompletionLengthTier {
    pub fn from_setting(s: &str) -> Self {
        match s {
            "short" => Self::Short,
            "long" => Self::Long,
            _ => Self::Medium,
        }
    }

    pub fn multiplier(self) -> f32 {
        match self {
            Self::Short => 0.6,
            Self::Medium => 1.0,
            Self::Long => 1.6,
        }
    }
}

pub fn max_tokens_for(block: BlockKind, tier: CompletionLengthTier) -> u32 {
    let base = block.base_max_tokens() as f32 * tier.multiplier();
    let mut n = base.round().max(16.0) as u32;
    if matches!(block, BlockKind::EmptyGap) {
        n = n.max(320);
    }
    n
}

/// Classify block kind from line prefix, full line, and whether cursor is at EOL.
pub fn classify_block(
    line_prefix: &str,
    full_line: &str,
    cursor_at_eol: bool,
    in_fence: bool,
    in_frontmatter: bool,
) -> BlockKind {
    if in_frontmatter {
        return BlockKind::Frontmatter;
    }
    if in_fence {
        return BlockKind::Fence;
    }
    let trimmed = full_line.trim();
    if trimmed.starts_with('#') {
        return BlockKind::Heading;
    }
    if trimmed.starts_with('>') || line_prefix.trim_start().starts_with('>') {
        return BlockKind::Quote;
    }
    if trimmed.contains('|') && trimmed.starts_with('|') {
        return BlockKind::TableRow;
    }
    let list_re = |s: &str| {
        let t = s.trim_start();
        t.starts_with("- ")
            || t.starts_with("* ")
            || t.starts_with("+ ")
            || (t.len() > 2
                && t.chars()
                    .next()
                    .map(|c| c.is_ascii_digit())
                    .unwrap_or(false)
                && t.contains(". "))
    };
    if list_re(line_prefix) || list_re(full_line) {
        return BlockKind::ListItem;
    }
    if trimmed.is_empty() {
        return BlockKind::EmptyGap;
    }
    if !cursor_at_eol {
        let ends_word = line_prefix
            .chars()
            .last()
            .map(|c| c.is_alphanumeric() || c == '_' || c > '\u{007F}')
            .unwrap_or(false);
        if ends_word {
            return BlockKind::WordMid;
        }
        return BlockKind::Sentence;
    }
    BlockKind::ParagraphEnd
}

/// Detect fenced code block state at cursor line.
pub fn in_fence_at_line(lines_before: &[&str]) -> bool {
    fence_open_after_lines(lines_before)
}

/// Scan arbitrary prefix text (may extend before the classify window) for fence state.
pub fn in_fence_in_text(text: &str) -> bool {
    fence_open_after_lines(&text.lines().collect::<Vec<_>>())
}

fn fence_open_after_lines(lines: &[&str]) -> bool {
    let mut open = false;
    for line in lines {
        let t = line.trim();
        if t.starts_with("```") || t.starts_with("~~~") {
            open = !open;
        }
    }
    open
}

/// Detect YAML frontmatter using document start, not a classify window slice.
pub fn in_frontmatter_at_document<F>(cursor_line: usize, line_at: F) -> bool
where
    F: Fn(usize) -> String,
{
    if cursor_line == 0 {
        return false;
    }
    if line_at(0).trim() != "---" {
        return false;
    }
    for i in 1..cursor_line {
        if line_at(i).trim() == "---" {
            return false;
        }
    }
    true
}

/// Heading path from document start through `cursor_line` (not window-limited).
pub fn heading_path_before_cursor<F>(cursor_line: usize, line_at: F) -> String
where
    F: Fn(usize) -> String,
{
    let mut stack: Vec<(usize, String)> = Vec::new();
    for i in 0..cursor_line {
        let t = line_at(i);
        let trimmed = t.trim();
        if let Some(level) = heading_level(trimmed) {
            while stack.last().map(|(l, _)| *l >= level).unwrap_or(false) {
                stack.pop();
            }
            let title = trimmed.trim_start_matches('#').trim();
            stack.push((level, title.to_string()));
        }
    }
    stack
        .into_iter()
        .map(|(_, t)| format!("- {t}"))
        .collect::<Vec<_>>()
        .join("\n")
}

/// Detect YAML frontmatter (between first two `---` lines at doc start).
pub fn in_frontmatter_at_line(lines_before: &[&str], line_index: usize) -> bool {
    if line_index == 0 {
        return false;
    }
    if lines_before.first().map(|l| l.trim()) != Some("---") {
        return false;
    }
    let mut closed = false;
    for (i, line) in lines_before.iter().enumerate() {
        if i > 0 && line.trim() == "---" {
            closed = true;
            break;
        }
    }
    !closed
}

/// Extract markdown heading path up to cursor line.
pub fn heading_path_before(lines: &[&str], cursor_line: usize) -> String {
    let mut stack: Vec<(usize, String)> = Vec::new();
    for (i, line) in lines.iter().enumerate() {
        if i >= cursor_line {
            break;
        }
        let t = line.trim();
        if let Some(level) = heading_level(t) {
            while stack.last().map(|(l, _)| *l >= level).unwrap_or(false) {
                stack.pop();
            }
            let title = t.trim_start_matches('#').trim();
            stack.push((level, title.to_string()));
        }
    }
    stack
        .into_iter()
        .map(|(_, t)| format!("- {t}"))
        .collect::<Vec<_>>()
        .join("\n")
}

fn heading_level(line: &str) -> Option<usize> {
    let t = line.trim();
    if !t.starts_with('#') {
        return None;
    }
    let hashes = t.chars().take_while(|c| *c == '#').count();
    if hashes == 0 || hashes > 6 {
        return None;
    }
    let rest = t[hashes..].trim();
    if rest.is_empty() {
        return None;
    }
    Some(hashes)
}

/// List/quote marker from line prefix (for postprocess inheritance).
pub fn line_marker(line_prefix: &str) -> Option<String> {
    let t = line_prefix.trim_start();
    if t.starts_with("> ") {
        return Some("> ".into());
    }
    if t.starts_with("- ") {
        return Some("- ".into());
    }
    if t.starts_with("* ") {
        return Some("* ".into());
    }
    if t.starts_with("+ ") {
        return Some("+ ".into());
    }
    if let Some(dot) = t.find(". ") {
        let num = &t[..dot + 1];
        if num.chars().all(|c| c.is_ascii_digit() || c == '.') {
            return Some(format!("{} ", num));
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_list_item() {
        assert_eq!(
            classify_block("- item ", "- item ", true, false, false),
            BlockKind::ListItem
        );
    }

    #[test]
    fn classifies_empty_gap() {
        assert_eq!(
            classify_block("", "", true, false, false),
            BlockKind::EmptyGap
        );
    }

    #[test]
    fn classifies_fence() {
        assert_eq!(
            classify_block("  ", "  ", true, true, false),
            BlockKind::Fence
        );
    }

    #[test]
    fn heading_path_tracks_levels() {
        let lines = ["# Doc", "## Intro", "text", "### Detail"];
        let path = heading_path_before(&lines, 4);
        assert!(path.contains("Doc"));
        assert!(path.contains("Intro"));
        assert!(path.contains("Detail"));
    }

    #[test]
    fn length_tier_scales_tokens() {
        let short = max_tokens_for(BlockKind::ParagraphEnd, CompletionLengthTier::Short);
        let long = max_tokens_for(BlockKind::ParagraphEnd, CompletionLengthTier::Long);
        assert!(short < long);
        assert!(max_tokens_for(BlockKind::EmptyGap, CompletionLengthTier::Short) >= 320);
        assert!(max_tokens_for(BlockKind::EmptyGap, CompletionLengthTier::Medium) >= 400);
    }

    #[test]
    fn fence_in_prefix_extends_window() {
        let window = ["plain paragraph"];
        assert!(!in_fence_at_line(&window));
        let prefix = "intro\n```rust\nfn main() {\n";
        assert!(in_fence_in_text(prefix));
    }

    #[test]
    fn frontmatter_uses_document_start() {
        let lines = ["---", "title: x", "body"];
        assert!(in_frontmatter_at_document(3, |i| lines[i].to_string()));
        let window_only = vec!["title: x"];
        assert!(!in_frontmatter_at_line(&window_only, 1));
    }

    #[test]
    fn heading_path_scans_from_document_start() {
        let doc = ["# Doc", "text", "## Section", "more", "### Detail"];
        let path = heading_path_before_cursor(5, |i| doc[i].to_string());
        assert!(path.contains("Doc"));
        assert!(path.contains("Section"));
        assert!(path.contains("Detail"));
    }
}
