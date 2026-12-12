use std::ops::Range;

pub fn char_to_byte_offset(text: &str, char_index: usize) -> usize {
    text.chars().take(char_index).map(|c| c.len_utf8()).sum()
}

pub fn byte_to_char_offset(text: &str, byte_index: usize) -> usize {
    let mut b = byte_index.min(text.len());
    while b > 0 && !text.is_char_boundary(b) {
        b -= 1;
    }
    text[..b].chars().count()
}

pub fn char_range_to_byte(text: &str, range: Range<usize>) -> Range<usize> {
    char_to_byte_offset(text, range.start)..char_to_byte_offset(text, range.end)
}

/// Byte offsets of each line start. Built once per buffer scan (O(n)).
#[derive(Debug, Clone)]
pub struct LineIndex {
    line_starts: Vec<usize>,
}

impl LineIndex {
    pub fn new(text: &str) -> Self {
        let mut line_starts = vec![0];
        for (i, b) in text.bytes().enumerate() {
            if b == b'\n' {
                line_starts.push(i + 1);
            }
        }
        Self { line_starts }
    }

    pub fn line_count(&self) -> usize {
        self.line_starts.len()
    }

    pub fn line_start(&self, line: usize) -> usize {
        if line >= self.line_count() {
            return self.line_starts.last().copied().unwrap_or(0);
        }
        self.line_starts[line]
    }

    pub fn line_text_range(&self, text: &str, line: usize) -> Range<usize> {
        let start = self.line_start(line);
        let end = if line + 1 < self.line_count() {
            self.line_starts[line + 1].saturating_sub(1)
        } else {
            text.len()
        };
        start..end.min(text.len())
    }

    pub fn line_column_at_byte(&self, byte_offset: usize) -> (usize, usize) {
        let byte_offset = byte_offset.min(self.text_end());
        let line = self
            .line_starts
            .partition_point(|&start| start <= byte_offset)
            .saturating_sub(1);
        let line_start = self.line_start(line);
        (line, byte_offset.saturating_sub(line_start))
    }

    pub fn line_text_at(&self, text: &str, line: usize) -> String {
        let range = self.line_text_range(text, line);
        trim_line_end(&text[range]).to_string()
    }

    fn text_end(&self) -> usize {
        self.line_starts.last().copied().unwrap_or(0)
    }
}

fn trim_line_end(s: &str) -> &str {
    s.trim_end_matches(['\r', '\n'])
}

/// Slow path for a single lookup. Prefer [`LineIndex`] for batch work.
pub fn line_column_at_byte(text: &str, byte_offset: usize) -> (usize, usize) {
    LineIndex::new(text).line_column_at_byte(byte_offset)
}

/// Slow path for a single lookup. Prefer [`LineIndex`] for batch work.
pub fn line_text_at(text: &str, line: usize) -> String {
    LineIndex::new(text).line_text_at(text, line)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn line_index_lookup() {
        let text = "aa\nbb\ncc";
        let index = LineIndex::new(text);
        assert_eq!(index.line_count(), 3);
        assert_eq!(index.line_column_at_byte(0), (0, 0));
        assert_eq!(index.line_column_at_byte(3), (1, 0));
        assert_eq!(index.line_column_at_byte(5), (1, 2));
        assert_eq!(index.line_text_at(text, 1), "bb");
    }

    #[test]
    fn line_index_many_lines() {
        let text = (0..10_000)
            .map(|i| format!("line{i}\n"))
            .collect::<String>();
        let index = LineIndex::new(&text);
        let (line, col) = index.line_column_at_byte(text.len().saturating_sub(2));
        assert_eq!(line, 9_999);
        assert!(col > 0);
    }
    #[test]
    fn byte_to_char_offset_mid_character_does_not_panic() {
        let text = "你好世界"; // 3 bytes per char
        assert_eq!(byte_to_char_offset(text, 0), 0);
        assert_eq!(byte_to_char_offset(text, 1), 0);
        assert_eq!(byte_to_char_offset(text, 2), 0);
        assert_eq!(byte_to_char_offset(text, 3), 1);
        assert_eq!(byte_to_char_offset(text, 999), 4);
    }
}
