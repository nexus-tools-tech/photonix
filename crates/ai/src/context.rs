//! Context assembly for AI requests.

use std::path::Path;

#[derive(Debug, Clone, Default)]
pub struct ContextPack {
    pub selection: String,
    pub surrounding: String,
    pub outline: String,
    pub extra_files: Vec<(String, String)>,
}

impl ContextPack {
    /// `sel_range` uses **character** offsets (consistent with editor selections).
    pub fn build(selection: &str, full_text: &str, sel_range: std::ops::Range<usize>) -> Self {
        Self::build_bounded(selection, full_text, full_text.chars().count(), sel_range)
    }

    /// Bounded variant: caller supplies `char_len` so large buffers need not be scanned.
    pub fn build_bounded(
        selection: &str,
        text: &str,
        char_len: usize,
        sel_range: std::ops::Range<usize>,
    ) -> Self {
        let window = 400;
        let start = sel_range.start.saturating_sub(window);
        let end = (sel_range.end + window).min(char_len);
        let surrounding = slice_chars(text, start..end);
        let outline = extract_markdown_outline(text);
        Self {
            selection: selection.to_string(),
            surrounding,
            outline,
            extra_files: Vec::new(),
        }
    }

    pub fn with_workspace_files(
        mut self,
        workspace_root: &Path,
        files: &[(&Path, String)],
    ) -> Self {
        for (path, snippet) in files {
            let label = path
                .strip_prefix(workspace_root)
                .unwrap_or(path)
                .display()
                .to_string();
            self.extra_files.push((label, snippet.clone()));
        }
        self
    }

    pub fn to_instruction_prefix(&self) -> String {
        let mut out = String::new();
        if !self.outline.is_empty() {
            out.push_str("Document outline:\n");
            out.push_str(&self.outline);
            out.push('\n');
        }
        if !self.extra_files.is_empty() {
            out.push_str("Workspace context:\n");
            for (label, snippet) in &self.extra_files {
                out.push_str(&format!("--- {label} ---\n{snippet}\n"));
            }
        }
        if !self.surrounding.is_empty() && self.surrounding.len() > self.selection.len() {
            out.push_str("Surrounding context:\n");
            out.push_str(&self.surrounding);
            out.push('\n');
        }
        out
    }
}

fn slice_chars(text: &str, range: std::ops::Range<usize>) -> String {
    text.chars()
        .skip(range.start)
        .take(range.end.saturating_sub(range.start))
        .collect()
}

fn extract_markdown_outline(text: &str) -> String {
    text.lines()
        .filter(|l| l.starts_with('#'))
        .take(32)
        .collect::<Vec<_>>()
        .join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn build_surrounding_respects_utf8_char_boundaries() {
        let text = "第一章 产品愿景与战略定位\n\n## 背景\n";
        let char_len = text.chars().count();
        let pack = ContextPack::build(text, text, 0..char_len);
        assert!(pack.surrounding.contains("产品愿景"));
        assert!(pack.selection.contains("第一章"));
    }

    #[test]
    fn workspace_files_in_prefix() {
        let pack = ContextPack::default().with_workspace_files(
            Path::new("/ws"),
            &[(&PathBuf::from("/ws/a.md"), "hello".into())],
        );
        let prefix = pack.to_instruction_prefix();
        assert!(prefix.contains("a.md"));
        assert!(prefix.contains("hello"));
    }
}
