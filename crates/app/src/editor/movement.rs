//! Caret navigation offsets (char indices) for the editor buffer.

use photonix_core::{Buffer, Selection};

pub fn offset_left(buffer: &Buffer, offset: usize) -> usize {
    offset.min(buffer.len()).saturating_sub(1)
}

pub fn offset_right(buffer: &Buffer, offset: usize) -> usize {
    (offset + 1).min(buffer.len())
}

pub fn offset_line_start(buffer: &Buffer, offset: usize) -> usize {
    let (line, _) = buffer.offset_to_line_col(offset.min(buffer.len()));
    buffer.line_start_char(line)
}

pub fn offset_line_end(buffer: &Buffer, offset: usize) -> usize {
    let (line, _) = buffer.offset_to_line_col(offset.min(buffer.len()));
    buffer.line_col_to_offset(line, buffer.line_len_chars(line))
}

pub fn offset_doc_start(_buffer: &Buffer) -> usize {
    0
}

pub fn offset_doc_end(buffer: &Buffer) -> usize {
    buffer.len()
}

pub fn offset_word_left(buffer: &Buffer, offset: usize) -> usize {
    let mut pos = offset.min(buffer.len());
    if pos == 0 {
        return 0;
    }
    loop {
        let (line, col) = buffer.offset_to_line_col(pos);
        let chars: Vec<char> = buffer.line_cow(line).chars().collect();
        let mut i = col.min(chars.len());
        if i == 0 {
            if line == 0 {
                return 0;
            }
            pos = buffer.line_col_to_offset(line - 1, buffer.line_len_chars(line - 1));
            continue;
        }
        while i > 0 && !is_word_char(chars[i - 1]) {
            i -= 1;
        }
        while i > 0 && is_word_char(chars[i - 1]) {
            i -= 1;
        }
        return buffer.line_col_to_offset(line, i);
    }
}

pub fn offset_word_right(buffer: &Buffer, offset: usize) -> usize {
    let mut pos = offset.min(buffer.len());
    let len = buffer.len();
    if pos >= len {
        return len;
    }
    loop {
        let (line, col) = buffer.offset_to_line_col(pos);
        let chars: Vec<char> = buffer.line_cow(line).chars().collect();
        let line_len = chars.len();
        let mut i = col.min(line_len);
        if i >= line_len {
            if line + 1 >= buffer.line_count() {
                return len;
            }
            pos = buffer.line_start_char(line + 1);
            continue;
        }
        if is_word_char(chars[i]) {
            while i < line_len && is_word_char(chars[i]) {
                i += 1;
            }
        } else {
            while i < line_len && !is_word_char(chars[i]) {
                i += 1;
            }
            while i < line_len && is_word_char(chars[i]) {
                i += 1;
            }
        }
        return buffer.line_col_to_offset(line, i);
    }
}

/// Left/Right without Shift: collapse a range, otherwise step one character.
pub fn move_left_target(buffer: &Buffer, sel: Selection) -> usize {
    if sel.is_empty() {
        offset_left(buffer, sel.head())
    } else {
        sel.range().start
    }
}

pub fn move_right_target(buffer: &Buffer, sel: Selection) -> usize {
    if sel.is_empty() {
        offset_right(buffer, sel.head())
    } else {
        sel.range().end
    }
}

fn is_word_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

#[cfg(test)]
mod tests {
    use super::*;
    use photonix_core::{Buffer, Selection};

    fn buf(text: &str) -> Buffer {
        Buffer::from_text(text)
    }

    #[test]
    fn left_right_cross_newline() {
        let b = buf("ab\ncd");
        assert_eq!(offset_right(&b, 2), 3);
        assert_eq!(offset_left(&b, 3), 2);
        assert_eq!(offset_left(&b, 0), 0);
        assert_eq!(offset_right(&b, 5), 5);
    }

    #[test]
    fn line_home_end() {
        let b = buf("hello\nworld");
        assert_eq!(offset_line_start(&b, 8), 6);
        assert_eq!(offset_line_end(&b, 8), 11);
        assert_eq!(offset_line_end(&b, 2), 5);
        assert_eq!(offset_line_start(&b, 2), 0);
    }

    #[test]
    fn word_jumps() {
        let b = buf("foo_bar  baz");
        assert_eq!(offset_word_right(&b, 0), 7);
        assert_eq!(offset_word_right(&b, 7), 12);
        assert_eq!(offset_word_left(&b, 12), 9);
        assert_eq!(offset_word_left(&b, 9), 0);
    }

    #[test]
    fn word_left_from_next_line() {
        let b = buf("alpha\nbeta");
        assert_eq!(offset_word_left(&b, 6), 0);
    }

    #[test]
    fn collapse_selection_without_extra_step() {
        let b = buf("abcdef");
        let sel = Selection::new(2, 5);
        assert_eq!(move_left_target(&b, sel), 2);
        assert_eq!(move_right_target(&b, sel), 5);
        let caret = Selection::cursor(2);
        assert_eq!(move_left_target(&b, caret), 1);
        assert_eq!(move_right_target(&b, caret), 3);
    }

    #[test]
    fn cjk_steps_one_char() {
        let b = buf("你好");
        assert_eq!(offset_right(&b, 0), 1);
        assert_eq!(offset_left(&b, 2), 1);
    }
}
