//! Incremental text diff for LSP `textDocument/didChange`.

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextEdit {
    pub start_byte: usize,
    pub end_byte: usize,
    pub new_text: String,
}

/// Smallest single contiguous edit between `old` and `new` (UTF-8 safe).
pub fn diff_text(old: &str, new: &str) -> TextEdit {
    if old == new {
        return TextEdit {
            start_byte: 0,
            end_byte: 0,
            new_text: String::new(),
        };
    }
    let old_bytes = old.as_bytes();
    let new_bytes = new.as_bytes();
    let mut prefix = 0usize;
    while prefix < old_bytes.len()
        && prefix < new_bytes.len()
        && old_bytes[prefix] == new_bytes[prefix]
    {
        prefix += 1;
    }
    while prefix > 0 && !old.is_char_boundary(prefix) {
        prefix -= 1;
    }

    let mut old_end = old_bytes.len();
    let mut new_end = new_bytes.len();
    while old_end > prefix && new_end > prefix && old_bytes[old_end - 1] == new_bytes[new_end - 1] {
        old_end -= 1;
        new_end -= 1;
    }
    while old_end < old_bytes.len() && !old.is_char_boundary(old_end) {
        old_end += 1;
    }

    TextEdit {
        start_byte: prefix,
        end_byte: old_end,
        new_text: new[prefix..new_end].to_string(),
    }
}

#[cfg(test)]
fn byte_offset_to_position(text: &str, byte_offset: usize) -> (usize, usize) {
    let byte_offset = byte_offset.min(text.len());
    if byte_offset == 0 {
        return (0, 0);
    }
    let mut line = 0usize;
    let mut line_start_utf16 = 0usize;
    let mut i = 0usize;
    while i < byte_offset {
        let b = text.as_bytes()[i];
        if b == b'\n' {
            line += 1;
            line_start_utf16 = 0;
            i += 1;
        } else if b < 0x80 {
            line_start_utf16 += 1;
            i += 1;
        } else {
            let ch = text[i..].chars().next().unwrap();
            line_start_utf16 += ch.len_utf16();
            i += ch.len_utf8();
        }
    }
    (line, line_start_utf16)
}

pub fn utf16_len(text: &str) -> usize {
    text.chars().map(|c| c.len_utf16()).sum()
}

pub fn replaced_old_slice<'a>(text: &'a str, edit: &TextEdit) -> &'a str {
    &text[edit.start_byte..edit.end_byte.min(text.len())]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn diff_single_insert() {
        let edit = diff_text("hello", "hello!");
        assert_eq!(edit.start_byte, 5);
        assert_eq!(edit.end_byte, 5);
        assert_eq!(edit.new_text, "!");
    }

    #[test]
    fn diff_utf8_safe() {
        let old = "你好世界";
        let new = "你好新世界";
        let edit = diff_text(old, new);
        assert!(old.is_char_boundary(edit.start_byte));
        assert!(old.is_char_boundary(edit.end_byte));
        assert_eq!(edit.new_text, "新");
    }

    #[test]
    fn position_counts_utf16() {
        let text = "a\n你";
        assert_eq!(byte_offset_to_position(text, text.len()), (1, 1));
    }

    #[test]
    fn identical_is_noop() {
        let edit = diff_text("same", "same");
        assert_eq!(edit.new_text, "");
    }
}
