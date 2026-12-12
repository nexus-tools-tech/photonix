//! Binary detection and hex dump formatting.

const BINARY_NULL_THRESHOLD: f64 = 0.01;
const BINARY_CONTROL_THRESHOLD: f64 = 0.30;
const SAMPLE_SIZE: usize = 8192;

/// Check if a byte slice decodes as valid UTF-16 text.
///
/// In valid UTF-16 text:
/// - There are NO surrogate decoding errors.
/// - NUL characters (U+0000) are practically nonexistent (<= 0.2% and <= 1 in sample).
/// - Non-whitespace control characters (< 0x20 except \t, \n, \r, \x0C, \x1B) are rare (< 2%).
pub fn is_valid_utf16_text_sample(slice: &[u8], le: bool) -> bool {
    if slice.is_empty() {
        return true;
    }
    let usable_len = slice.len() - (slice.len() % 2);
    if usable_len == 0 {
        return true;
    }
    let u16_iter = slice[..usable_len].chunks_exact(2).map(|pair| {
        if le {
            u16::from_le_bytes([pair[0], pair[1]])
        } else {
            u16::from_be_bytes([pair[0], pair[1]])
        }
    });

    let mut total_chars = 0usize;
    let mut decode_errors = 0usize;
    let mut nul_chars = 0usize;
    let mut control_chars = 0usize;

    for res in char::decode_utf16(u16_iter) {
        total_chars += 1;
        match res {
            Ok(c) => {
                if c == '\0' {
                    nul_chars += 1;
                } else if (c < '\u{0009}' || (c > '\u{000D}' && c < '\u{0020}')) && c != '\u{001B}' {
                    control_chars += 1;
                }
            }
            Err(_) => {
                decode_errors += 1;
            }
        }
    }

    if total_chars == 0 {
        return true;
    }

    if decode_errors > 0 {
        return false;
    }

    if nul_chars > 1 && (nul_chars as f64 / total_chars as f64) > 0.002 {
        return false;
    }

    if (control_chars as f64 / total_chars as f64) > 0.02 {
        return false;
    }

    true
}

/// Detect whether bytes without BOM follow a UTF-16 LE or BE pattern.
/// Returns Some(true) for UTF-16 LE, Some(false) for UTF-16 BE, or None.
pub fn detect_utf16_without_bom(sample: &[u8]) -> Option<bool> {
    if sample.len() < 16 {
        return None;
    }
    let usable_len = sample.len() - (sample.len() % 2);
    let pairs = usable_len / 2;
    let mut even_nul = 0usize;
    let mut odd_nul = 0usize;

    for chunk in sample[..usable_len].chunks_exact(2) {
        if chunk[0] == 0 {
            even_nul += 1;
        }
        if chunk[1] == 0 {
            odd_nul += 1;
        }
    }

    let odd_ratio = odd_nul as f64 / pairs as f64;
    let even_ratio = even_nul as f64 / pairs as f64;

    // UTF-16 LE with ASCII: odd bytes are frequently 0x00, even bytes are rarely 0x00
    if odd_ratio >= 0.20 && even_ratio < 0.05 {
        if is_valid_utf16_text_sample(sample, true) {
            return Some(true);
        }
    }

    // UTF-16 BE with ASCII: even bytes are frequently 0x00, odd bytes are rarely 0x00
    if even_ratio >= 0.20 && odd_ratio < 0.05 {
        if is_valid_utf16_text_sample(sample, false) {
            return Some(false);
        }
    }

    None
}

/// Heuristic: treat content as binary if it contains many NUL bytes or control chars,
/// while respecting UTF-8 and UTF-16 text encodings.
pub fn is_probably_binary(bytes: &[u8]) -> bool {
    if bytes.is_empty() {
        return false;
    }
    let sample = &bytes[..bytes.len().min(SAMPLE_SIZE)];

    // UTF-8 BOM
    if sample.starts_with(&[0xEF, 0xBB, 0xBF]) {
        let rest = &sample[3..];
        if std::str::from_utf8(rest).is_ok() {
            return false;
        }
        if let Err(err) = std::str::from_utf8(rest) {
            if err.valid_up_to() + 4 >= rest.len() && !rest.contains(&0) {
                return false;
            }
        }
    }

    // UTF-16 LE with BOM
    if sample.starts_with(&[0xFF, 0xFE]) && is_valid_utf16_text_sample(&sample[2..], true) {
        return false;
    }

    // UTF-16 BE with BOM
    if sample.starts_with(&[0xFE, 0xFF]) && is_valid_utf16_text_sample(&sample[2..], false) {
        return false;
    }

    // UTF-16 without BOM (e.g. Windows logs / scripts)
    if detect_utf16_without_bom(sample).is_some() {
        return false;
    }

    // Standard 8-bit text heuristic (UTF-8, GBK, Latin-1, etc.)
    let mut nul = 0usize;
    let mut control = 0usize;
    for &b in sample {
        if b == 0 {
            nul += 1;
        } else if b < 0x09 || (b > 0x0d && b < 0x20) {
            control += 1;
        }
    }
    let len = sample.len() as f64;
    (nul as f64 / len) > BINARY_NULL_THRESHOLD || (control as f64 / len) > BINARY_CONTROL_THRESHOLD
}

/// Format a viewport of hex lines. `bytes` is the raw slice starting at `file_offset`.
pub fn format_hex_dump_window(bytes: &[u8], file_offset: usize, line_count: usize) -> String {
    const BYTES_PER_LINE: usize = 16;
    let mut out = String::new();
    for (line_idx, chunk) in bytes.chunks(BYTES_PER_LINE).take(line_count).enumerate() {
        let offset = file_offset + line_idx * BYTES_PER_LINE;
        out.push_str(&format!("{offset:08X}  "));
        for i in 0..BYTES_PER_LINE {
            if i < chunk.len() {
                out.push_str(&format!("{:02X} ", chunk[i]));
            } else {
                out.push_str("   ");
            }
            if i == 7 {
                out.push(' ');
            }
        }
        out.push(' ');
        for &b in chunk {
            let ch = if (0x20..=0x7e).contains(&b) {
                b as char
            } else {
                '.'
            };
            out.push(ch);
        }
        out.push('\n');
    }
    out
}

/// Read a byte slice from a file for hex viewport formatting (disk streaming).
pub fn read_hex_bytes_from_path(
    path: &std::path::Path,
    start_byte: usize,
    byte_count: usize,
) -> std::io::Result<Vec<u8>> {
    use std::io::{Read, Seek, SeekFrom};
    let mut file = std::fs::File::open(path)?;
    file.seek(SeekFrom::Start(start_byte as u64))?;
    let mut buf = vec![0u8; byte_count];
    let n = file.read(&mut buf)?;
    buf.truncate(n);
    Ok(buf)
}

/// Cap binary hex view in-memory sampling for small files.
pub const HEX_VIEW_MAX_BYTES: usize = 4 * 1024 * 1024;

/// Hex viewport streaming window: lines (of 16 bytes each) formatted at once.
/// 4096 lines × 16 bytes = 64 KiB of raw bytes per window (~400 KiB of text).
pub const HEX_VIEWPORT_WINDOW_LINES: usize = 4096;

#[cfg(test)]
mod tests {
    use super::*;

    /// Legacy full-sample helper — production uses `format_hex_dump_window` only.
    fn format_hex_dump(bytes: &[u8]) -> String {
        format_hex_dump_window(bytes, 0, bytes.len().min(HEX_VIEW_MAX_BYTES).div_ceil(16))
    }

    #[test]
    fn detects_binary_with_nuls() {
        let mut data = vec![0u8; 200];
        data[10] = b'a';
        assert!(is_probably_binary(&data));
    }

    #[test]
    fn text_is_not_binary() {
        assert!(!is_probably_binary(b"hello world\n"));
    }

    #[test]
    fn hex_dump_has_offset() {
        let dump = format_hex_dump(b"AB");
        assert!(dump.starts_with("00000000"));
        assert!(dump.contains("41 42"));
    }

    #[test]
    fn detects_utf16_le_with_bom_as_text() {
        let text = "《War in the East 2》\r\nHello World";
        let mut bytes = vec![0xFF, 0xFE];
        for u in text.encode_utf16() {
            bytes.extend_from_slice(&u.to_le_bytes());
        }
        assert!(!is_probably_binary(&bytes));
    }

    #[test]
    fn detects_utf16_be_with_bom_as_text() {
        let text = "《War in the East 2》\r\nHello World";
        let mut bytes = vec![0xFE, 0xFF];
        for u in text.encode_utf16() {
            bytes.extend_from_slice(&u.to_be_bytes());
        }
        assert!(!is_probably_binary(&bytes));
    }

    #[test]
    fn detects_utf16_le_without_bom_as_text() {
        let text = "This is a UTF-16 LE file without BOM with typical text.";
        let mut bytes = Vec::new();
        for u in text.encode_utf16() {
            bytes.extend_from_slice(&u.to_le_bytes());
        }
        assert!(!is_probably_binary(&bytes));
    }

    #[test]
    fn detects_utf8_bom_as_text() {
        let mut bytes = vec![0xEF, 0xBB, 0xBF];
        bytes.extend_from_slice(b"hello world\n");
        assert!(!is_probably_binary(&bytes));
    }

    #[test]
    fn detects_binary_with_fake_utf16_bom() {
        let mut bytes = vec![0xFF, 0xFE];
        bytes.extend_from_slice(&vec![0u8; 200]);
        assert!(is_probably_binary(&bytes));
    }
}
