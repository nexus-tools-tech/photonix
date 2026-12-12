use std::path::Path;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ImageFormat {
    Png,
    Jpeg,
    Gif,
    WebP,
    Bmp,
    Ico,
    Tiff,
    Tga,
    Dds,
    Hdr,
    OpenExr,
    Qoi,
    Pnm,
    Svg,
    Psd,
    Jxl,
    CameraRaw(RawFormat),
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RawFormat {
    Canon, // CR2, CR3
    Nikon, // NEF, NRW
    Sony,  // ARW
    Dng,   // Adobe DNG
    Fuji,  // RAF
    Other,
}

impl ImageFormat {
    /// Detect format by looking at the initial bytes of the file/stream.
    pub fn sniff(bytes: &[u8]) -> Self {
        if bytes.len() >= 8 && &bytes[0..8] == b"\x89PNG\r\n\x1a\n" {
            return Self::Png;
        }
        if bytes.len() >= 3 && &bytes[0..3] == b"\xFF\xD8\xFF" {
            return Self::Jpeg;
        }
        if bytes.len() >= 6 && (&bytes[0..6] == b"GIF87a" || &bytes[0..6] == b"GIF89a") {
            return Self::Gif;
        }
        if bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
            return Self::WebP;
        }
        if bytes.len() >= 2 && &bytes[0..2] == b"BM" {
            return Self::Bmp;
        }
        if bytes.len() >= 4 && &bytes[0..4] == b"\x00\x00\x01\x00" {
            return Self::Ico;
        }
        if bytes.len() >= 4 && (&bytes[0..4] == b"II*\x00" || &bytes[0..4] == b"MM\x00*") {
            // Check for Canon CR2 signature (CR2 has \x10\x00\x00\x00CR at offset 8..14)
            if bytes.len() >= 14 && &bytes[8..10] == b"CR" {
                return Self::CameraRaw(RawFormat::Canon);
            }
            return Self::Tiff;
        }
        if bytes.len() >= 4 && &bytes[0..4] == b"8BPS" {
            return Self::Psd;
        }
        if bytes.len() >= 4 && &bytes[0..4] == b"qoif" {
            return Self::Qoi;
        }
        if bytes.len() >= 4 && &bytes[0..4] == b"\x76\x2F\x31\x01" {
            return Self::OpenExr;
        }
        if bytes.len() >= 11 && (&bytes[0..10] == b"#?RADIANCE" || &bytes[0..6] == b"#?RGBE") {
            return Self::Hdr;
        }
        if bytes.len() >= 4 && &bytes[0..4] == b"DDS " {
            return Self::Dds;
        }
        // JXL: Bare codestream (0xFF0A) or ISOBMFF container (0x0000000C 4A584C20 0D0A870A)
        if bytes.len() >= 2 && bytes[0] == 0xFF && bytes[1] == 0x0A {
            return Self::Jxl;
        }
        if bytes.len() >= 12 && &bytes[4..8] == b"JXL " {
            return Self::Jxl;
        }
        // Canon CR3 container (ftypcrx )
        if bytes.len() >= 12 && &bytes[4..12] == b"ftypcrx " {
            return Self::CameraRaw(RawFormat::Canon);
        }
        // SVG heuristic: check first 512 bytes for `<svg`
        let check_len = bytes.len().min(512);
        if let Ok(head_str) = std::str::from_utf8(&bytes[..check_len]) {
            let lower = head_str.to_ascii_lowercase();
            if lower.contains("<svg") {
                return Self::Svg;
            }
        }

        Self::Unknown
    }

    /// Match format from file extension.
    pub fn from_path(path: &Path) -> Self {
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .map(|s| s.to_ascii_lowercase())
            .unwrap_or_default();

        match ext.as_str() {
            "png" => Self::Png,
            "jpg" | "jpeg" | "jpe" => Self::Jpeg,
            "gif" => Self::Gif,
            "webp" => Self::WebP,
            "bmp" | "dib" => Self::Bmp,
            "ico" => Self::Ico,
            "tiff" | "tif" => Self::Tiff,
            "tga" | "icb" | "vda" | "vst" => Self::Tga,
            "dds" => Self::Dds,
            "hdr" => Self::Hdr,
            "exr" => Self::OpenExr,
            "qoi" => Self::Qoi,
            "pnm" | "pbm" | "pgm" | "ppm" | "pam" => Self::Pnm,
            "svg" | "svgz" => Self::Svg,
            "psd" => Self::Psd,
            "jxl" => Self::Jxl,
            "cr2" | "cr3" => Self::CameraRaw(RawFormat::Canon),
            "nef" | "nrw" => Self::CameraRaw(RawFormat::Nikon),
            "arw" | "srf" | "sr2" => Self::CameraRaw(RawFormat::Sony),
            "dng" => Self::CameraRaw(RawFormat::Dng),
            "raf" => Self::CameraRaw(RawFormat::Fuji),
            "raw" | "rw2" | "pef" | "orf" => Self::CameraRaw(RawFormat::Other),
            _ => Self::Unknown,
        }
    }

    pub fn display_name(&self) -> &'static str {
        match self {
            Self::Png => "PNG",
            Self::Jpeg => "JPEG",
            Self::Gif => "GIF",
            Self::WebP => "WebP",
            Self::Bmp => "BMP",
            Self::Ico => "ICO",
            Self::Tiff => "TIFF",
            Self::Tga => "TGA",
            Self::Dds => "DDS",
            Self::Hdr => "Radiance HDR",
            Self::OpenExr => "OpenEXR",
            Self::Qoi => "QOI",
            Self::Pnm => "PNM",
            Self::Svg => "SVG (Vector)",
            Self::Psd => "Photoshop PSD",
            Self::Jxl => "JPEG XL",
            Self::CameraRaw(r) => match r {
                RawFormat::Canon => "Canon RAW (CR2/CR3)",
                RawFormat::Nikon => "Nikon RAW (NEF)",
                RawFormat::Sony => "Sony RAW (ARW)",
                RawFormat::Dng => "Digital Negative (DNG)",
                RawFormat::Fuji => "Fujifilm RAW (RAF)",
                RawFormat::Other => "Camera RAW",
            },
            Self::Unknown => "Image",
        }
    }

    pub fn is_vector(&self) -> bool {
        matches!(self, Self::Svg)
    }

    pub fn is_animated_candidate(&self) -> bool {
        matches!(self, Self::Gif | Self::WebP | Self::Png)
    }

    pub fn is_camera_raw(&self) -> bool {
        matches!(self, Self::CameraRaw(_))
    }
}
