//! High-performance, zero-lag image decoding and processing engine for Photonix.
//!
//! Provides zero-copy mmap loading, SIMD-accelerated JPEG decoding, SVG vector rasterization,
//! EXIF orientation auto-correction, embedded RAW preview extraction, animation decoding,
//! and full format coverage (PNG, JPEG, WebP, GIF, BMP, ICO, TIFF, TGA, DDS, HDR, EXR, QOI,
//! PNM, PSD, JXL, Camera RAW).

pub mod animation;
pub mod decoder;
pub mod error;
pub mod exif_util;
pub mod format;
pub mod resize;

pub use animation::{decode_animation, AnimationSequence, DecodedFrame};
pub use decoder::{
    decode_camera_raw, decode_generic_raster, decode_image_bytes, decode_jpeg_fast, decode_jxl,
    decode_psd, decode_svg, load_image_from_path, DecodedImage,
};
pub use error::{ImageError, ImageResult};
pub use exif_util::{parse_exif, ExifMetadata, ExifOrientation};
pub use format::{ImageFormat, RawFormat};
pub use resize::{fit_to_safe_gpu_bounds, resize_rgba8, MAX_GPU_TEXTURE_DIM};

#[cfg(test)]
mod tests;

pub fn version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}
