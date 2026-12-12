use std::io::Cursor;
use exif::{In, Reader, Tag, Value};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ExifOrientation {
    #[default]
    Normal = 1,          // 1 = 0 deg
    FlipHorizontal = 2,  // 2
    Rotate180 = 3,       // 3 = 180 deg
    FlipVertical = 4,    // 4
    Transpose = 5,       // 5
    Rotate90Cw = 6,      // 6 = 90 deg clockwise
    Transverse = 7,      // 7
    Rotate270Cw = 8,     // 8 = 270 deg clockwise (90 deg CCW)
}

impl ExifOrientation {
    pub fn from_u32(val: u32) -> Self {
        match val {
            1 => Self::Normal,
            2 => Self::FlipHorizontal,
            3 => Self::Rotate180,
            4 => Self::FlipVertical,
            5 => Self::Transpose,
            6 => Self::Rotate90Cw,
            7 => Self::Transverse,
            8 => Self::Rotate270Cw,
            _ => Self::Normal,
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct ExifMetadata {
    pub orientation: ExifOrientation,
    pub camera_make: Option<String>,
    pub camera_model: Option<String>,
    pub lens_model: Option<String>,
    pub iso: Option<u32>,
    pub f_number: Option<f32>,
    pub exposure_time: Option<String>,
    pub focal_length: Option<f32>,
    pub date_time: Option<String>,
    pub software: Option<String>,
}

/// Extract EXIF metadata and orientation from raw image bytes.
pub fn parse_exif(bytes: &[u8]) -> (ExifMetadata, Option<&[u8]>) {
    let mut meta = ExifMetadata::default();
    let mut embedded_thumb = None;

    let mut cursor = Cursor::new(bytes);
    let reader = Reader::new();
    let exif_data = reader.read_from_container(&mut cursor);

    if let Ok(exif) = exif_data {
        // 1. Orientation
        if let Some(field) = exif.get_field(Tag::Orientation, In::PRIMARY) {
            if let Some(val) = field.value.get_uint(0) {
                meta.orientation = ExifOrientation::from_u32(val);
            }
        }

        // 2. Camera Make / Model
        if let Some(field) = exif.get_field(Tag::Make, In::PRIMARY) {
            meta.camera_make = Some(field.display_value().to_string().trim().to_string());
        }
        if let Some(field) = exif.get_field(Tag::Model, In::PRIMARY) {
            meta.camera_model = Some(field.display_value().to_string().trim().to_string());
        }
        if let Some(field) = exif.get_field(Tag::LensModel, In::PRIMARY) {
            meta.lens_model = Some(field.display_value().to_string().trim().to_string());
        }

        // 3. Exposure params
        if let Some(field) = exif.get_field(Tag::PhotographicSensitivity, In::PRIMARY) {
            if let Some(iso) = field.value.get_uint(0) {
                meta.iso = Some(iso);
            }
        }
        if let Some(field) = exif.get_field(Tag::FNumber, In::PRIMARY) {
            if let Value::Rational(ref rats) = field.value {
                if let Some(r) = rats.first() {
                    if r.denom != 0 {
                        meta.f_number = Some(r.num as f32 / r.denom as f32);
                    }
                }
            }
        }
        if let Some(field) = exif.get_field(Tag::ExposureTime, In::PRIMARY) {
            meta.exposure_time = Some(field.display_value().to_string());
        }
        if let Some(field) = exif.get_field(Tag::FocalLength, In::PRIMARY) {
            if let Value::Rational(ref rats) = field.value {
                if let Some(r) = rats.first() {
                    if r.denom != 0 {
                        meta.focal_length = Some(r.num as f32 / r.denom as f32);
                    }
                }
            }
        }
        if let Some(field) = exif.get_field(Tag::DateTimeOriginal, In::PRIMARY)
            .or_else(|| exif.get_field(Tag::DateTime, In::PRIMARY))
        {
            meta.date_time = Some(field.display_value().to_string());
        }
        if let Some(field) = exif.get_field(Tag::Software, In::PRIMARY) {
            meta.software = Some(field.display_value().to_string().trim().to_string());
        }

        // 4. Check for embedded JPEG thumbnail in EXIF / IFD1
        if let (Some(offset_field), Some(len_field)) = (
            exif.get_field(Tag::JPEGInterchangeFormat, In::THUMBNAIL),
            exif.get_field(Tag::JPEGInterchangeFormatLength, In::THUMBNAIL),
        ) {
            if let (Some(offset), Some(len)) = (offset_field.value.get_uint(0), len_field.value.get_uint(0)) {
                let start = offset as usize;
                let end = start + len as usize;
                if end <= bytes.len() && len > 512 {
                    embedded_thumb = Some(&bytes[start..end]);
                }
            }
        }
    }

    // Fallback: fast byte pattern search for embedded JPEG preview in RAW / TIFF files
    if embedded_thumb.is_none() && bytes.len() > 65536 {
        embedded_thumb = find_embedded_jpeg_stream(bytes);
    }

    (meta, embedded_thumb)
}

/// Fast search for an embedded JPEG stream within a file (used for RAW formats like CR2, DNG, NEF).
/// Looks for `\xFF\xD8\xFF` (SOI) and `\xFF\xD9` (EOI) with reasonable preview size (>64KB).
fn find_embedded_jpeg_stream(bytes: &[u8]) -> Option<&[u8]> {
    // Only search if file is large (> 256KB)
    if bytes.len() < 256 * 1024 {
        return None;
    }

    let mut idx = 16;
    let limit = (bytes.len() / 2).min(8 * 1024 * 1024); // search first 8MB
    while idx + 3 < limit {
        if bytes[idx] == 0xFF && bytes[idx + 1] == 0xD8 && bytes[idx + 2] == 0xFF {
            // Found start of JPEG! Now find ending SOI/EOI
            let jpeg_start = idx;
            // Scan for EOI (0xFF 0xD9)
            let mut search_end = jpeg_start + 65536; // min 64KB for a good preview
            while search_end + 1 < bytes.len() {
                if bytes[search_end] == 0xFF && bytes[search_end + 1] == 0xD9 {
                    let len = search_end + 2 - jpeg_start;
                    if len >= 64 * 1024 {
                        return Some(&bytes[jpeg_start..search_end + 2]);
                    }
                }
                search_end += 1;
                if search_end - jpeg_start > 12 * 1024 * 1024 {
                    break;
                }
            }
            idx += 4;
        } else {
            idx += 1;
        }
    }

    None
}
