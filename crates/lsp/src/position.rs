//! Coordinate conversions between Buffer (Unicode scalar chars), UTF-8 bytes, and LSP (UTF-16 code units).

/// Convert line-relative Unicode scalar `char` offset (0-based) to LSP UTF-16 code unit offset (0-based).
pub fn char_col_to_utf16_col(line_text: &str, char_col: usize) -> usize {
    line_text.chars().take(char_col).map(|c| c.len_utf16()).sum()
}

/// Convert line-relative LSP UTF-16 code unit offset (0-based) to Unicode scalar `char` offset (0-based).
pub fn utf16_col_to_char_col(line_text: &str, utf16_col: usize) -> usize {
    let mut acc_utf16 = 0;
    let mut char_idx = 0;
    for c in line_text.chars() {
        if acc_utf16 >= utf16_col {
            break;
        }
        acc_utf16 += c.len_utf16();
        char_idx += 1;
    }
    char_idx
}

/// Convert line-relative UTF-8 byte offset (0-based) to Unicode scalar `char` offset (0-based).
pub fn byte_col_to_char_col(line_text: &str, byte_col: usize) -> usize {
    let bound = byte_col.min(line_text.len());
    line_text[..bound].chars().count()
}

/// Convert line-relative Unicode scalar `char` offset (0-based) to UTF-8 byte offset (0-based).
pub fn char_col_to_byte_col(line_text: &str, char_col: usize) -> usize {
    line_text.chars().take(char_col).map(|c| c.len_utf8()).sum()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ascii_positions_match() {
        let text = "let x = 123;";
        assert_eq!(char_col_to_utf16_col(text, 4), 4);
        assert_eq!(utf16_col_to_char_col(text, 4), 4);
    }

    #[test]
    fn multibyte_positions() {
        let text = "你好 world";
        assert_eq!(char_col_to_utf16_col(text, 2), 2);
        assert_eq!(utf16_col_to_char_col(text, 2), 2);

        let text2 = "𝄞 note";
        assert_eq!(char_col_to_utf16_col(text2, 1), 2);
        assert_eq!(utf16_col_to_char_col(text2, 2), 1);
    }
}
