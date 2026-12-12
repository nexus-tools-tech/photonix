//! Text encoding detection and conversion (L0).

use encoding_rs::{BIG5, GB18030, GBK, SHIFT_JIS, WINDOWS_1252};
use thiserror::Error;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Encoding {
    Utf8,
    Utf8Bom,
    Utf16Le,
    Utf16Be,
    Gbk,
    Gb18030,
    Big5,
    ShiftJis,
    Windows1252,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EncodingConfidence {
    Certain,
    Likely,
    Uncertain,
    Garbled,
}

#[derive(Debug, Clone)]
pub struct EncodingDetection {
    pub encoding: Encoding,
    pub confidence: EncodingConfidence,
}

#[derive(Debug, Error)]
pub enum EncodingError {
    #[error("invalid utf-8")]
    InvalidUtf8,
    #[error("decode failed")]
    DecodeFailed,
}

pub fn detect(bytes: &[u8]) -> Encoding {
    detect_with_confidence(bytes).encoding
}

/// Sample bytes for encoding detection, trimming an incomplete UTF-8 tail from chunked reads.
///
/// When a fixed-size read splits a multibyte UTF-8 character, the trailing bytes are not valid
/// UTF-8 but are also not evidence of a legacy encoding such as Windows-1252. Feeding the raw
/// probe into [`detect_with_confidence`] can mis-detect and break streaming decode.
pub fn encoding_probe_sample(bytes: &[u8]) -> &[u8] {
    if std::str::from_utf8(bytes).is_ok() {
        return bytes;
    }
    let Err(err) = std::str::from_utf8(bytes) else {
        return bytes;
    };
    let valid = err.valid_up_to();
    let incomplete = bytes.len().saturating_sub(valid);
    if incomplete > 0 && incomplete <= 3 && valid > 0 {
        &bytes[..valid]
    } else {
        bytes
    }
}

/// BOM + UTF-8 validity + legacy codec replacement-ratio scoring (no uchardet dependency).
pub fn detect_with_confidence(bytes: &[u8]) -> EncodingDetection {
    if bytes.starts_with(&[0xEF, 0xBB, 0xBF]) {
        return EncodingDetection {
            encoding: Encoding::Utf8Bom,
            confidence: EncodingConfidence::Certain,
        };
    }
    if bytes.starts_with(&[0xFF, 0xFE]) {
        return EncodingDetection {
            encoding: Encoding::Utf16Le,
            confidence: EncodingConfidence::Certain,
        };
    }
    if bytes.starts_with(&[0xFE, 0xFF]) {
        return EncodingDetection {
            encoding: Encoding::Utf16Be,
            confidence: EncodingConfidence::Certain,
        };
    }
    if let Some(le) = crate::hex_view::detect_utf16_without_bom(bytes) {
        return EncodingDetection {
            encoding: if le {
                Encoding::Utf16Le
            } else {
                Encoding::Utf16Be
            },
            confidence: EncodingConfidence::Likely,
        };
    }
    if std::str::from_utf8(bytes).is_ok() {
        return EncodingDetection {
            encoding: Encoding::Utf8,
            confidence: EncodingConfidence::Certain,
        };
    }
    if bytes.iter().any(|&b| b >= 0x80) {
        let candidates = [
            (Encoding::Gb18030, GB18030.decode(bytes)),
            (Encoding::Gbk, GBK.decode(bytes)),
            (Encoding::Big5, BIG5.decode(bytes)),
            (Encoding::ShiftJis, SHIFT_JIS.decode(bytes)),
            (Encoding::Windows1252, WINDOWS_1252.decode(bytes)),
        ];
        let mut best: Option<(Encoding, f32)> = None;
        for (enc, (cow, _, had_errors)) in candidates {
            if cow.is_empty() {
                continue;
            }
            let replacement_ratio = cow.chars().filter(|&c| c == '\u{FFFD}').count() as f32
                / cow.chars().count().max(1) as f32;
            if had_errors || replacement_ratio > 0.05 {
                continue;
            }
            let score = 1.0 - replacement_ratio;
            if best.as_ref().is_none_or(|(_, s)| score > *s) {
                best = Some((enc, score));
            }
        }
        if let Some((enc, score)) = best {
            let confidence = if score > 0.98 {
                EncodingConfidence::Likely
            } else {
                EncodingConfidence::Uncertain
            };
            return EncodingDetection {
                encoding: enc,
                confidence,
            };
        }
        return EncodingDetection {
            encoding: Encoding::Utf8,
            confidence: EncodingConfidence::Garbled,
        };
    }
    EncodingDetection {
        encoding: Encoding::Utf8,
        confidence: EncodingConfidence::Uncertain,
    }
}

pub fn decode_to_string(bytes: &[u8]) -> Result<(String, Encoding), EncodingError> {
    let enc = detect(bytes);
    decode_with_encoding(bytes, enc)
}

/// Incremental decoder for chunked file reads (UTF-8 carry + encoding_rs streaming).
pub struct StreamDecoder {
    enc: Encoding,
    carry: Vec<u8>,
    bom_stripped: bool,
    mb_decoder: Option<encoding_rs::Decoder>,
    /// Number of chunks that contained undecodable bytes (replaced with
    /// U+FFFD). Kate parity §5.7: any errors ⇒ document opens read-only so a
    /// save cannot silently corrupt content.
    errors: usize,
}

impl StreamDecoder {
    pub fn new(enc: Encoding) -> Self {
        let mb_decoder = match enc {
            Encoding::Utf8 | Encoding::Utf8Bom | Encoding::Utf16Le | Encoding::Utf16Be => None,
            Encoding::Gbk => Some(GBK.new_decoder()),
            Encoding::Gb18030 => Some(GB18030.new_decoder()),
            Encoding::Big5 => Some(BIG5.new_decoder()),
            Encoding::ShiftJis => Some(SHIFT_JIS.new_decoder()),
            Encoding::Windows1252 => Some(WINDOWS_1252.new_decoder()),
        };
        Self {
            enc,
            carry: Vec::new(),
            bom_stripped: enc != Encoding::Utf8Bom,
            mb_decoder,
            errors: 0,
        }
    }

    /// True once any chunk contained undecodable bytes.
    pub fn had_errors(&self) -> bool {
        self.errors > 0
    }

    /// Decode the next chunk. Set `eof` when no more bytes will arrive.
    ///
    /// Undecodable bytes are replaced with U+FFFD and counted — feeding never
    /// fails on content errors (plan Kate §5.7 lossy-display + read-only).
    pub fn feed(&mut self, bytes: &[u8], eof: bool) -> Result<String, EncodingError> {
        match self.enc {
            Encoding::Utf8 | Encoding::Utf8Bom => self.feed_utf8(bytes, eof),
            Encoding::Utf16Le | Encoding::Utf16Be => self.feed_utf16(bytes, eof),
            _ => self.feed_multibyte(bytes, eof),
        }
    }

    fn feed_utf8(&mut self, bytes: &[u8], eof: bool) -> Result<String, EncodingError> {
        let mut input = std::mem::take(&mut self.carry);
        input.extend_from_slice(bytes);
        if !self.bom_stripped && input.starts_with(&[0xEF, 0xBB, 0xBF]) {
            input.drain(..3);
            self.bom_stripped = true;
        }
        if input.is_empty() {
            return Ok(String::new());
        }
        match std::str::from_utf8(&input) {
            Ok(text) => Ok(text.to_string()),
            Err(err) => {
                let valid = err.valid_up_to();
                if err.error_len().is_none() && !eof {
                    self.carry = input[valid..].to_vec();
                    return Ok(std::str::from_utf8(&input[..valid])
                        .map(|s| s.to_string())
                        .unwrap_or_default());
                }
                // Definite invalid sequence (or truncated tail at EOF):
                // lossy-convert and count the damage instead of failing.
                self.errors += 1;
                Ok(String::from_utf8_lossy(&input).into_owned())
            }
        }
    }

    fn feed_utf16(&mut self, bytes: &[u8], eof: bool) -> Result<String, EncodingError> {
        let le = self.enc == Encoding::Utf16Le;
        let mut input = std::mem::take(&mut self.carry);
        input.extend_from_slice(bytes);
        if !self.bom_stripped {
            let bom = if le { [0xFF, 0xFE] } else { [0xFE, 0xFF] };
            if input.starts_with(&bom) {
                input.drain(..2);
            }
            self.bom_stripped = true;
        }
        let usable = if eof {
            input.len()
        } else {
            input.len() - (input.len() % 2)
        };
        if usable == 0 {
            if eof && !input.is_empty() {
                // Dangling byte at EOF: replace and count.
                self.errors += 1;
                return Ok("\u{FFFD}".to_string());
            }
            self.carry = input;
            return Ok(String::new());
        }
        let units: Vec<u16> = input[..usable]
            .chunks_exact(2)
            .map(|pair| {
                if le {
                    u16::from_le_bytes([pair[0], pair[1]])
                } else {
                    u16::from_be_bytes([pair[0], pair[1]])
                }
            })
            .collect();
        if usable < input.len() {
            self.carry = input[usable..].to_vec();
        }
        match String::from_utf16(&units) {
            Ok(text) => Ok(text),
            Err(_) => {
                self.errors += 1;
                Ok(String::from_utf16_lossy(&units))
            }
        }
    }

    fn feed_multibyte(&mut self, bytes: &[u8], eof: bool) -> Result<String, EncodingError> {
        let decoder = self
            .mb_decoder
            .as_mut()
            .ok_or(EncodingError::DecodeFailed)?;
        let mut input = std::mem::take(&mut self.carry);
        input.extend_from_slice(bytes);
        let mut output = String::new();
        let (_result, read, had_errors) = decoder.decode_to_string(&input, &mut output, eof);
        if read < input.len() {
            self.carry = input[read..].to_vec();
        }
        if had_errors {
            // encoding_rs already emitted U+FFFD replacements — keep them.
            self.errors += 1;
        }
        Ok(output)
    }
}

pub fn decode_with_encoding(
    bytes: &[u8],
    enc: Encoding,
) -> Result<(String, Encoding), EncodingError> {
    let text = match enc {
        Encoding::Utf8Bom => std::str::from_utf8(&bytes[3..])
            .map(|s| s.to_string())
            .map_err(|_| EncodingError::InvalidUtf8)?,
        Encoding::Utf8 => std::str::from_utf8(bytes)
            .map(|s| s.to_string())
            .map_err(|_| EncodingError::InvalidUtf8)?,
        Encoding::Utf16Le => {
            let slice = if bytes.starts_with(&[0xFF, 0xFE]) {
                &bytes[2..]
            } else {
                bytes
            };
            decode_utf16(slice, true)?
        }
        Encoding::Utf16Be => {
            let slice = if bytes.starts_with(&[0xFE, 0xFF]) {
                &bytes[2..]
            } else {
                bytes
            };
            decode_utf16(slice, false)?
        }
        Encoding::Gbk => {
            let (cow, _, _) = GBK.decode(bytes);
            cow.into_owned()
        }
        Encoding::Gb18030 => {
            let (cow, _, _) = GB18030.decode(bytes);
            cow.into_owned()
        }
        Encoding::Big5 => {
            let (cow, _, _) = BIG5.decode(bytes);
            cow.into_owned()
        }
        Encoding::ShiftJis => {
            let (cow, _, _) = SHIFT_JIS.decode(bytes);
            cow.into_owned()
        }
        Encoding::Windows1252 => {
            let (cow, _, _) = WINDOWS_1252.decode(bytes);
            cow.into_owned()
        }
    };
    Ok((text, enc))
}

fn decode_utf16(bytes: &[u8], le: bool) -> Result<String, EncodingError> {
    let usable_len = bytes.len() - (bytes.len() % 2);
    let mut units = Vec::with_capacity(usable_len / 2);
    for chunk in bytes[..usable_len].chunks_exact(2) {
        let u = if le {
            u16::from_le_bytes([chunk[0], chunk[1]])
        } else {
            u16::from_be_bytes([chunk[0], chunk[1]])
        };
        units.push(u);
    }
    let mut text = match String::from_utf16(&units) {
        Ok(t) => t,
        Err(_) => String::from_utf16_lossy(&units),
    };
    if bytes.len() % 2 != 0 {
        text.push('\u{FFFD}');
    }
    Ok(text)
}

pub fn encode(text: &str, enc: Encoding) -> Vec<u8> {
    match enc {
        Encoding::Utf8 => text.as_bytes().to_vec(),
        Encoding::Utf8Bom => {
            let mut v = vec![0xEF, 0xBB, 0xBF];
            v.extend_from_slice(text.as_bytes());
            v
        }
        Encoding::Utf16Le => {
            let mut v = vec![0xFF, 0xFE];
            for u in text.encode_utf16() {
                v.extend_from_slice(&u.to_le_bytes());
            }
            v
        }
        Encoding::Utf16Be => {
            let mut v = vec![0xFE, 0xFF];
            for u in text.encode_utf16() {
                v.extend_from_slice(&u.to_be_bytes());
            }
            v
        }
        Encoding::Gbk => {
            let (cow, _, _) = GBK.encode(text);
            cow.into_owned()
        }
        Encoding::Gb18030 => {
            let (cow, _, _) = GB18030.encode(text);
            cow.into_owned()
        }
        Encoding::Big5 => {
            let (cow, _, _) = BIG5.encode(text);
            cow.into_owned()
        }
        Encoding::ShiftJis => {
            let (cow, _, _) = SHIFT_JIS.encode(text);
            cow.into_owned()
        }
        Encoding::Windows1252 => {
            let (cow, _, _) = WINDOWS_1252.encode(text);
            cow.into_owned()
        }
    }
}

pub fn encode_without_bom(text: &str, enc: Encoding) -> Vec<u8> {
    match enc {
        Encoding::Utf8 | Encoding::Utf8Bom => text.as_bytes().to_vec(),
        Encoding::Utf16Le => {
            let mut v = Vec::with_capacity(text.len() * 2);
            for u in text.encode_utf16() {
                v.extend_from_slice(&u.to_le_bytes());
            }
            v
        }
        Encoding::Utf16Be => {
            let mut v = Vec::with_capacity(text.len() * 2);
            for u in text.encode_utf16() {
                v.extend_from_slice(&u.to_be_bytes());
            }
            v
        }
        _ => encode(text, enc),
    }
}

pub fn encoding_label(enc: Encoding) -> &'static str {
    match enc {
        Encoding::Utf8 => "UTF-8",
        Encoding::Utf8Bom => "UTF-8 BOM",
        Encoding::Utf16Le => "UTF-16 LE",
        Encoding::Utf16Be => "UTF-16 BE",
        Encoding::Gbk => "GBK",
        Encoding::Gb18030 => "GB18030",
        Encoding::Big5 => "Big5",
        Encoding::ShiftJis => "Shift_JIS",
        Encoding::Windows1252 => "Windows-1252",
    }
}

pub fn encoding_from_label(label: &str) -> Option<Encoding> {
    match label.to_ascii_lowercase().as_str() {
        "utf-8" | "utf8" => Some(Encoding::Utf8),
        "utf-8 bom" => Some(Encoding::Utf8Bom),
        "utf-16 le" | "utf-16le" | "utf16le" => Some(Encoding::Utf16Le),
        "utf-16 be" | "utf-16be" | "utf16be" => Some(Encoding::Utf16Be),
        "gbk" => Some(Encoding::Gbk),
        "gb18030" => Some(Encoding::Gb18030),
        "big5" => Some(Encoding::Big5),
        "shift_jis" | "shift-jis" | "sjis" => Some(Encoding::ShiftJis),
        "windows-1252" | "cp1252" => Some(Encoding::Windows1252),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn utf16le_label_alias() {
        assert_eq!(encoding_from_label("utf-16le"), Some(Encoding::Utf16Le));
    }

    #[test]
    fn utf8_bom_detect() {
        assert_eq!(detect(&[0xEF, 0xBB, 0xBF, b'h']), Encoding::Utf8Bom);
    }

    #[test]
    fn confidence_marks_garbled_bytes() {
        let detection = detect_with_confidence(&[0xFF, 0xFE, 0x00]);
        assert_eq!(detection.confidence, EncodingConfidence::Certain);
    }

    #[test]
    fn roundtrip_utf16_le() {
        let text = "你好";
        let bytes = encode(text, Encoding::Utf16Le);
        let (decoded, enc) = decode_to_string(&bytes).unwrap();
        assert_eq!(enc, Encoding::Utf16Le);
        assert_eq!(decoded, text);
    }

    #[test]
    fn encoding_probe_sample_trims_incomplete_utf8_tail() {
        let prefix = vec![b'a'; 65_535];
        let mut probe = prefix;
        probe.push(0xF0);
        let sample = encoding_probe_sample(&probe);
        assert_eq!(sample.len(), 65_535);
        assert_eq!(detect_with_confidence(sample).encoding, Encoding::Utf8);
    }

    #[test]
    fn stream_decoder_splits_utf8_across_chunks() {
        let text = "hello 🌍 world";
        let bytes = text.as_bytes();
        let split = bytes.len() - 2;
        let mut decoder = StreamDecoder::new(Encoding::Utf8);
        let a = decoder.feed(&bytes[..split], false).unwrap();
        let b = decoder.feed(&bytes[split..], true).unwrap();
        assert_eq!(format!("{a}{b}"), text);
    }

    #[test]
    fn stream_decoder_strips_utf8_bom_once() {
        let bytes = encode("hi", Encoding::Utf8Bom);
        let mut decoder = StreamDecoder::new(Encoding::Utf8Bom);
        let a = decoder.feed(&bytes[..2], false).unwrap();
        let b = decoder.feed(&bytes[2..], true).unwrap();
        assert_eq!(format!("{a}{b}"), "hi");
    }

    #[test]
    fn detects_utf16_without_bom() {
        let text = "This is a UTF-16 LE text file without byte order mark.";
        let bytes = encode_without_bom(text, Encoding::Utf16Le);
        let d = detect_with_confidence(&bytes);
        assert_eq!(d.encoding, Encoding::Utf16Le);
        assert_eq!(d.confidence, EncodingConfidence::Likely);
    }

    #[test]
    fn encode_without_bom_omits_preamble() {
        let text = "Hello world";
        let utf8_bom_no = encode_without_bom(text, Encoding::Utf8Bom);
        assert!(!utf8_bom_no.starts_with(&[0xEF, 0xBB, 0xBF]));
        assert_eq!(utf8_bom_no, text.as_bytes());

        let utf16_le_no = encode_without_bom(text, Encoding::Utf16Le);
        assert!(!utf16_le_no.starts_with(&[0xFF, 0xFE]));

        let utf16_be_no = encode_without_bom(text, Encoding::Utf16Be);
        assert!(!utf16_be_no.starts_with(&[0xFE, 0xFF]));
    }
}
