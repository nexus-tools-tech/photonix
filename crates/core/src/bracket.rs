//! Bracket matching for cursor assistance.

const PAIRS: &[(char, char)] = &[('(', ')'), ('[', ']'), ('{', '}'), ('<', '>')];

pub fn matching_bracket(text: &str, byte_offset: usize) -> Option<(usize, usize)> {
    let bytes = text.as_bytes();
    if byte_offset >= bytes.len() {
        return None;
    }
    let ch = text[byte_offset..].chars().next()?;
    for &(open, close) in PAIRS {
        if ch == open {
            return find_closing(text, byte_offset, open, close).map(|end| (byte_offset, end));
        }
        if ch == close {
            return find_opening(text, byte_offset, open, close).map(|start| (start, byte_offset));
        }
    }
    if byte_offset > 0 {
        let prev = text[..byte_offset].chars().last()?;
        for &(open, close) in PAIRS {
            if prev == open {
                return find_closing(text, byte_offset - prev.len_utf8(), open, close)
                    .map(|end| (byte_offset - prev.len_utf8(), end));
            }
            if prev == close {
                return find_opening(text, byte_offset - prev.len_utf8(), open, close)
                    .map(|start| (start, byte_offset - prev.len_utf8()));
            }
        }
    }
    None
}

fn find_closing(text: &str, start_byte: usize, open: char, close: char) -> Option<usize> {
    let mut depth = 0i32;
    let mut byte = start_byte;
    while byte < text.len() {
        let ch = text[byte..].chars().next()?;
        let len = ch.len_utf8();
        if ch == open {
            depth += 1;
        } else if ch == close {
            depth -= 1;
            if depth == 0 {
                return Some(byte);
            }
        }
        byte += len;
    }
    None
}

fn find_opening(text: &str, end_byte: usize, open: char, close: char) -> Option<usize> {
    let mut depth = 0i32;
    let mut byte = end_byte;
    while byte > 0 {
        let ch = text[..byte].chars().last()?;
        let len = ch.len_utf8();
        byte -= len;
        if ch == close {
            depth += 1;
        } else if ch == open {
            depth -= 1;
            if depth == 0 {
                return Some(byte);
            }
        }
    }
    None
}

pub fn bracket_char_range(text: &str, byte_offset: usize) -> Option<(usize, usize)> {
    matching_bracket(text, byte_offset).map(|(start_byte, end_byte)| {
        let start_char = text[..start_byte].chars().count();
        let end_char = text[..=end_byte].chars().count();
        (start_char, end_char.saturating_add(1))
    })
}

pub fn select_between_brackets(text: &str, byte_offset: usize) -> Option<std::ops::Range<usize>> {
    let (start_byte, end_byte) = matching_bracket(text, byte_offset)?;
    let start_char = text[..start_byte].chars().count();
    let end_char = text[..=end_byte].chars().count();
    Some(start_char..end_char.saturating_add(1))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_parens() {
        let text = "fn main() {";
        let open = text.find('(').unwrap();
        assert!(matching_bracket(text, open).is_some());
    }
}
