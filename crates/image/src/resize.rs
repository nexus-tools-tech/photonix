use fast_image_resize::images::{Image, ImageRef};
use fast_image_resize::{PixelType, Resizer};
use crate::error::{ImageError, ImageResult};

/// High-speed SIMD downsampling or resizing of RGBA8 pixel buffers.
pub fn resize_rgba8(
    src_pixels: &[u8],
    src_width: u32,
    src_height: u32,
    dst_width: u32,
    dst_height: u32,
) -> ImageResult<Vec<u8>> {
    if src_width == 0 || src_height == 0 || dst_width == 0 || dst_height == 0 {
        return Err(ImageError::InvalidDimensions(dst_width, dst_height));
    }
    if src_pixels.len() < (src_width as usize) * (src_height as usize) * 4 {
        return Err(ImageError::CorruptData("Pixel buffer too small for dimensions".into()));
    }

    let src_image = ImageRef::new(
        src_width,
        src_height,
        src_pixels,
        PixelType::U8x4,
    ).map_err(|e| ImageError::DecodeFailed(format!("Resize source creation error: {e}")))?;

    let mut dst_image = Image::new(dst_width, dst_height, PixelType::U8x4);
    let mut resizer = Resizer::new();

    resizer
        .resize(&src_image, &mut dst_image, None)
        .map_err(|e| ImageError::DecodeFailed(format!("SIMD resize failed: {e}")))?;

    Ok(dst_image.into_vec())
}

/// Clamp image dimensions if they exceed the GPU texture limit (e.g., 8192px).
pub const MAX_GPU_TEXTURE_DIM: u32 = 8192;

pub fn fit_to_safe_gpu_bounds(width: u32, height: u32) -> (u32, u32) {
    if width <= MAX_GPU_TEXTURE_DIM && height <= MAX_GPU_TEXTURE_DIM {
        return (width, height);
    }

    let aspect = width as f64 / height as f64;
    if width > height {
        let new_w = MAX_GPU_TEXTURE_DIM;
        let new_h = (MAX_GPU_TEXTURE_DIM as f64 / aspect).round().max(1.0) as u32;
        (new_w, new_h)
    } else {
        let new_h = MAX_GPU_TEXTURE_DIM;
        let new_w = (MAX_GPU_TEXTURE_DIM as f64 * aspect).round().max(1.0) as u32;
        (new_w, new_h)
    }
}
