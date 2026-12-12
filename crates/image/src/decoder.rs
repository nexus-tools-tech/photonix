use std::fs::File;
use std::io::Cursor;
use std::path::Path;

use memmap2::Mmap;
use resvg::{tiny_skia, usvg};
use zune_jpeg::zune_core::colorspace::ColorSpace;
use zune_jpeg::JpegDecoder;

use crate::animation::{decode_animation, AnimationSequence};
use crate::error::{ImageError, ImageResult};
use crate::exif_util::{parse_exif, ExifMetadata, ExifOrientation};
use crate::format::ImageFormat;
use crate::resize::{fit_to_safe_gpu_bounds, resize_rgba8};

#[derive(Debug, Clone)]
pub struct DecodedImage {
    pub format: ImageFormat,
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
    pub is_preview: bool,
    pub exif: ExifMetadata,
    pub animation: Option<AnimationSequence>,
    pub file_size: u64,
}

impl DecodedImage {
    /// Return dimensions as (width, height)
    pub fn dimensions(&self) -> (u32, u32) {
        (self.width, self.height)
    }

    /// Pixel at (x, y) -> [r, g, b, a]
    pub fn get_pixel(&self, x: u32, y: u32) -> Option<[u8; 4]> {
        if x >= self.width || y >= self.height {
            return None;
        }
        let idx = ((y * self.width + x) * 4) as usize;
        if idx + 4 <= self.rgba.len() {
            Some([
                self.rgba[idx],
                self.rgba[idx + 1],
                self.rgba[idx + 2],
                self.rgba[idx + 3],
            ])
        } else {
            None
        }
    }
}

/// Load and decode an image from path with zero-copy mmap, progressive preview, and format routing.
pub fn load_image_from_path(path: &Path) -> ImageResult<DecodedImage> {
    let file = File::open(path)?;
    let metadata = file.metadata()?;
    let file_size = metadata.len();

    if file_size == 0 {
        return Err(ImageError::DecodeFailed("File is empty".into()));
    }

    // Zero-copy mmap for files >= 32KB
    if file_size >= 32 * 1024 {
        // SAFETY: File is opened read-only and mapped for decoding
        let mmap = unsafe { Mmap::map(&file)? };
        decode_image_bytes(&mmap, Some(path), file_size)
    } else {
        let bytes = std::fs::read(path)?;
        decode_image_bytes(&bytes, Some(path), file_size)
    }
}

/// Decode raw bytes from memory.
pub fn decode_image_bytes(
    bytes: &[u8],
    hint_path: Option<&Path>,
    file_size: u64,
) -> ImageResult<DecodedImage> {
    // 1. Sniff format
    let mut format = ImageFormat::sniff(bytes);
    if format == ImageFormat::Unknown {
        if let Some(path) = hint_path {
            format = ImageFormat::from_path(path);
        }
    }

    // 2. Parse EXIF
    let (exif, embedded_thumb) = parse_exif(bytes);

    // 3. Progressive fast path: If this is a huge camera RAW and we have an embedded preview JPEG,
    // we can return the preview immediately for instantaneous display!
    if format.is_camera_raw() {
        if let Some(thumb_bytes) = embedded_thumb {
            if let Ok(mut preview) = decode_jpeg_fast(thumb_bytes) {
                preview.format = format;
                preview.is_preview = true;
                preview.file_size = file_size;
                preview.exif = exif;
                return Ok(preview);
            }
        }
    }

    // 4. Format-specific decoder dispatch
    let mut decoded = match format {
        ImageFormat::Svg => decode_svg(bytes, 1.0)?,
        ImageFormat::Psd => decode_psd(bytes)?,
        ImageFormat::Jxl => decode_jxl(bytes)?,
        ImageFormat::Jpeg => {
            // Try SIMD zune-jpeg first, then fallback to image-rs
            decode_jpeg_fast(bytes).or_else(|_| decode_generic_raster(bytes))?
        }
        ImageFormat::CameraRaw(_) => {
            // Decode embedded preview JPEG or uncompressed TIFF/DNG raster without copyleft deps
            decode_camera_raw(bytes, embedded_thumb)?
        }
        ImageFormat::Gif | ImageFormat::WebP => {
            // Check for animation first
            let anim = decode_animation(bytes, format).ok();
            let mut img = decode_generic_raster(bytes)?;
            img.animation = anim;
            img
        }
        _ => decode_generic_raster(bytes)?,
    };

    // 5. Correct EXIF orientation
    if exif.orientation != ExifOrientation::Normal {
        apply_orientation(&mut decoded.rgba, &mut decoded.width, &mut decoded.height, exif.orientation);
    }

    // 6. Safe GPU texture boundary clamping
    let (safe_w, safe_h) = fit_to_safe_gpu_bounds(decoded.width, decoded.height);
    if safe_w != decoded.width || safe_h != decoded.height {
        if let Ok(resized) = resize_rgba8(&decoded.rgba, decoded.width, decoded.height, safe_w, safe_h) {
            decoded.rgba = resized;
            decoded.width = safe_w;
            decoded.height = safe_h;
        }
    }

    decoded.format = format;
    decoded.file_size = file_size;
    decoded.exif = exif;

    Ok(decoded)
}

/// Decode JPEG using SIMD accelerated zune-jpeg.
pub fn decode_jpeg_fast(bytes: &[u8]) -> ImageResult<DecodedImage> {
    let mut decoder = JpegDecoder::new(Cursor::new(bytes));
    let options = decoder.options().jpeg_set_out_colorspace(ColorSpace::RGBA);
    decoder.set_options(options);
    let pixels = decoder
        .decode()
        .map_err(|e| ImageError::DecodeFailed(format!("zune-jpeg error: {e:?}")))?;

    let info = decoder
        .dimensions()
        .ok_or_else(|| ImageError::DecodeFailed("Missing JPEG dimensions".into()))?;
    let (width, height) = (info.0 as u32, info.1 as u32);

    Ok(DecodedImage {
        format: ImageFormat::Jpeg,
        width,
        height,
        rgba: pixels,
        is_preview: false,
        exif: ExifMetadata::default(),
        animation: None,
        file_size: bytes.len() as u64,
    })
}

/// Decode SVG vector file using usvg + resvg.
pub fn decode_svg(bytes: &[u8], scale: f32) -> ImageResult<DecodedImage> {
    let opt = usvg::Options::default();
    let tree = usvg::Tree::from_data(bytes, &opt)
        .map_err(|e| ImageError::DecodeFailed(format!("SVG parse error: {e}")))?;

    let size = tree.size();
    let eff_scale = scale.clamp(0.1, 10.0);
    let target_w = ((size.width() * eff_scale).ceil() as u32).max(1);
    let target_h = ((size.height() * eff_scale).ceil() as u32).max(1);

    let (safe_w, safe_h) = fit_to_safe_gpu_bounds(target_w, target_h);

    let mut pixmap = tiny_skia::Pixmap::new(safe_w, safe_h)
        .ok_or_else(|| ImageError::InvalidDimensions(safe_w, safe_h))?;

    let transform = tiny_skia::Transform::from_scale(
        safe_w as f32 / size.width(),
        safe_h as f32 / size.height(),
    );

    resvg::render(&tree, transform, &mut pixmap.as_mut());

    Ok(DecodedImage {
        format: ImageFormat::Svg,
        width: safe_w,
        height: safe_h,
        rgba: pixmap.take(),
        is_preview: false,
        exif: ExifMetadata::default(),
        animation: None,
        file_size: bytes.len() as u64,
    })
}

/// Decode Adobe Photoshop PSD files.
pub fn decode_psd(bytes: &[u8]) -> ImageResult<DecodedImage> {
    let psd = psd::Psd::from_bytes(bytes)
        .map_err(|e| ImageError::DecodeFailed(format!("PSD decode error: {e:?}")))?;

    let width = psd.width();
    let height = psd.height();
    let rgba = psd.rgba();

    Ok(DecodedImage {
        format: ImageFormat::Psd,
        width,
        height,
        rgba,
        is_preview: false,
        exif: ExifMetadata::default(),
        animation: None,
        file_size: bytes.len() as u64,
    })
}

/// Decode JPEG XL (.jxl) files.
pub fn decode_jxl(bytes: &[u8]) -> ImageResult<DecodedImage> {
    let image = jxl_oxide::JxlImage::builder()
        .read(Cursor::new(bytes))
        .map_err(|e| ImageError::DecodeFailed(format!("JXL open error: {e:?}")))?;

    let render = image
        .render_frame(0)
        .map_err(|e| ImageError::DecodeFailed(format!("JXL render frame error: {e:?}")))?;

    let width = image.width();
    let height = image.height();
    let channels = render.color_channels();
    let extra = render.extra_channels();

    let mut rgba = Vec::with_capacity((width * height * 4) as usize);

    let r_grid = channels
        .first()
        .and_then(|c| c.as_float())
        .ok_or_else(|| ImageError::DecodeFailed("Missing JXL red channel".into()))?;
    let r_buf = r_grid.buf();
    let g_buf = channels
        .get(1)
        .and_then(|c| c.as_float())
        .map(|g| g.buf())
        .unwrap_or(r_buf);
    let b_buf = channels
        .get(2)
        .and_then(|c| c.as_float())
        .map(|g| g.buf())
        .unwrap_or(r_buf);
    let a_buf = extra.1.first().and_then(|c| c.as_float()).map(|g| g.buf());

    for i in 0..(width * height) as usize {
        let r = (r_buf[i].clamp(0.0, 1.0) * 255.0).round() as u8;
        let g = (g_buf[i].clamp(0.0, 1.0) * 255.0).round() as u8;
        let b = (b_buf[i].clamp(0.0, 1.0) * 255.0).round() as u8;
        let a = a_buf
            .map(|buf| (buf[i].clamp(0.0, 1.0) * 255.0).round() as u8)
            .unwrap_or(255);
        rgba.extend_from_slice(&[r, g, b, a]);
    }

    Ok(DecodedImage {
        format: ImageFormat::Jxl,
        width,
        height,
        rgba,
        is_preview: false,
        exif: ExifMetadata::default(),
        animation: None,
        file_size: bytes.len() as u64,
    })
}

/// Extract embedded JPEG streams (SOI .. EOI) from camera RAW containers.
///
/// Most CR2, CR3, NEF, ARW, DNG, RAF, ORF, and RW2 files embed a full-resolution or
/// medium-resolution JPEG preview image alongside sensor data. Decoding the largest
/// valid JPEG stream gives accurate white balance and tone-mapped output under pure
/// permissive licenses (Apache-2.0 / MIT).
fn find_largest_embedded_jpeg(bytes: &[u8]) -> Option<DecodedImage> {
    const MAX_CANDIDATES: usize = 64;
    let mut best: Option<(u64, DecodedImage)> = None;
    let mut pos = 0usize;
    let mut candidates = 0usize;

    while pos + 4 <= bytes.len() && candidates < MAX_CANDIDATES {
        if bytes[pos] == 0xFF
            && bytes[pos + 1] == 0xD8
            && bytes[pos + 2] == 0xFF
            && matches!(bytes[pos + 3], 0xDB | 0xC0 | 0xC2 | 0xC4 | 0xE0..=0xEF)
        {
            candidates += 1;
            if let Ok(decoded) = decode_jpeg_fast(&bytes[pos..]) {
                let area = decoded.width as u64 * decoded.height as u64;
                let replace = best.as_ref().map(|(best_area, _)| area > *best_area).unwrap_or(true);
                if replace {
                    best = Some((area, decoded));
                }
            }
            pos += 3;
        } else {
            pos += 1;
        }
    }

    best.map(|(_, img)| img)
}

/// Decode Camera RAW files (CR2, CR3, NEF, ARW, DNG, RAF, etc.) using permissive pure-Rust decoders.
pub fn decode_camera_raw(
    bytes: &[u8],
    embedded_thumb: Option<&[u8]>,
) -> ImageResult<DecodedImage> {
    // 1. Try EXIF IFD1 thumbnail first when caller requested fast preview
    if let Some(thumb) = embedded_thumb {
        if let Ok(mut dec) = decode_jpeg_fast(thumb) {
            dec.is_preview = true;
            return Ok(dec);
        }
    }

    // 2. Extract the highest-resolution embedded JPEG preview inside the RAW container
    if let Some(mut preview) = find_largest_embedded_jpeg(bytes) {
        preview.format = ImageFormat::CameraRaw(crate::format::RawFormat::Other);
        preview.is_preview = false;
        preview.file_size = bytes.len() as u64;
        return Ok(preview);
    }

    // 3. Fallback to pure-Rust TIFF decoder for linear/uncompressed DNG or TIFF-container RAW files
    if let Ok(mut raster) = decode_generic_raster(bytes) {
        raster.format = ImageFormat::CameraRaw(crate::format::RawFormat::Dng);
        raster.is_preview = false;
        raster.file_size = bytes.len() as u64;
        return Ok(raster);
    }

    Err(ImageError::DecodeFailed(
        "Camera RAW file has no readable embedded JPEG preview or standard TIFF raster image".into(),
    ))
}

/// Universal fallback decoder for standard raster formats (PNG, WebP, BMP, TIFF, ICO, TGA, etc.).
pub fn decode_generic_raster(bytes: &[u8]) -> ImageResult<DecodedImage> {
    let img = image::load_from_memory(bytes)
        .map_err(|e| ImageError::DecodeFailed(format!("image-rs error: {e}")))?;

    let width = img.width();
    let height = img.height();
    let rgba = img.to_rgba8().into_raw();

    Ok(DecodedImage {
        format: ImageFormat::Unknown,
        width,
        height,
        rgba,
        is_preview: false,
        exif: ExifMetadata::default(),
        animation: None,
        file_size: bytes.len() as u64,
    })
}

/// Rotate / flip pixel buffer in-place or via permutation according to EXIF orientation.
fn apply_orientation(rgba: &mut Vec<u8>, width: &mut u32, height: &mut u32, orientation: ExifOrientation) {
    let w = *width as usize;
    let h = *height as usize;
    if w * h * 4 != rgba.len() {
        return;
    }

    match orientation {
        ExifOrientation::Normal => {}
        ExifOrientation::FlipHorizontal => {
            for y in 0..h {
                for x in 0..(w / 2) {
                    let idx1 = (y * w + x) * 4;
                    let idx2 = (y * w + (w - 1 - x)) * 4;
                    for c in 0..4 {
                        rgba.swap(idx1 + c, idx2 + c);
                    }
                }
            }
        }
        ExifOrientation::Rotate180 => {
            let total = w * h;
            for i in 0..(total / 2) {
                let idx1 = i * 4;
                let idx2 = (total - 1 - i) * 4;
                for c in 0..4 {
                    rgba.swap(idx1 + c, idx2 + c);
                }
            }
        }
        ExifOrientation::FlipVertical => {
            for y in 0..(h / 2) {
                for x in 0..w {
                    let idx1 = (y * w + x) * 4;
                    let idx2 = ((h - 1 - y) * w + x) * 4;
                    for c in 0..4 {
                        rgba.swap(idx1 + c, idx2 + c);
                    }
                }
            }
        }
        ExifOrientation::Rotate90Cw => {
            // New dimensions: (h, w)
            let mut new_rgba = vec![0u8; rgba.len()];
            for y in 0..h {
                for x in 0..w {
                    let old_idx = (y * w + x) * 4;
                    let new_x = h - 1 - y;
                    let new_y = x;
                    let new_idx = (new_y * h + new_x) * 4;
                    new_rgba[new_idx..new_idx + 4].copy_from_slice(&rgba[old_idx..old_idx + 4]);
                }
            }
            *rgba = new_rgba;
            *width = h as u32;
            *height = w as u32;
        }
        ExifOrientation::Rotate270Cw => {
            // New dimensions: (h, w)
            let mut new_rgba = vec![0u8; rgba.len()];
            for y in 0..h {
                for x in 0..w {
                    let old_idx = (y * w + x) * 4;
                    let new_x = y;
                    let new_y = w - 1 - x;
                    let new_idx = (new_y * h + new_x) * 4;
                    new_rgba[new_idx..new_idx + 4].copy_from_slice(&rgba[old_idx..old_idx + 4]);
                }
            }
            *rgba = new_rgba;
            *width = h as u32;
            *height = w as u32;
        }
        _ => {}
    }
}
