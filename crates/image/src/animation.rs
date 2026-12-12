use image::{codecs::gif::GifDecoder, codecs::webp::WebPDecoder, AnimationDecoder, Frame};
use std::io::Cursor;
use crate::error::{ImageError, ImageResult};
use crate::format::ImageFormat;

#[derive(Debug, Clone)]
pub struct DecodedFrame {
    pub rgba: Vec<u8>,
    pub width: u32,
    pub height: u32,
    pub delay_ms: u32,
}

#[derive(Debug, Clone)]
pub struct AnimationSequence {
    pub frames: Vec<DecodedFrame>,
    pub width: u32,
    pub height: u32,
    pub total_duration_ms: u32,
}

/// Decode all frames of an animated image (GIF, WebP, APNG).
pub fn decode_animation(bytes: &[u8], format: ImageFormat) -> ImageResult<AnimationSequence> {
    let cursor = Cursor::new(bytes);
    let frames: Vec<Frame> = match format {
        ImageFormat::Gif => {
            let decoder = GifDecoder::new(cursor)
                .map_err(|e| ImageError::DecodeFailed(format!("GIF init error: {e}")))?;
            decoder
                .into_frames()
                .collect_frames()
                .map_err(|e| ImageError::DecodeFailed(format!("GIF frame decode error: {e}")))?
        }
        ImageFormat::WebP => {
            let decoder = WebPDecoder::new(cursor)
                .map_err(|e| ImageError::DecodeFailed(format!("WebP init error: {e}")))?;
            if !decoder.has_animation() {
                return Err(ImageError::DecodeFailed("WebP is not animated".into()));
            }
            decoder
                .into_frames()
                .collect_frames()
                .map_err(|e| ImageError::DecodeFailed(format!("WebP frame decode error: {e}")))?
        }
        _ => {
            return Err(ImageError::UnsupportedFormat(format!(
                "Format {:?} does not support animation decoding",
                format
            )));
        }
    };

    if frames.is_empty() {
        return Err(ImageError::DecodeFailed("No frames found in animation".into()));
    }

    let first = &frames[0];
    let width = first.buffer().width();
    let height = first.buffer().height();

    let mut total_duration_ms = 0;
    let mut decoded_frames = Vec::with_capacity(frames.len());

    for frame in frames {
        let (num, denom) = frame.delay().numer_denom_ms();
        let delay_ms = if denom == 0 || num == 0 {
            100 // fallback 10fps
        } else {
            (num / denom).clamp(10, 5000)
        };
        total_duration_ms += delay_ms;

        let buf = frame.into_buffer();
        let w = buf.width();
        let h = buf.height();
        let rgba = buf.into_raw();

        decoded_frames.push(DecodedFrame {
            rgba,
            width: w,
            height: h,
            delay_ms,
        });
    }

    Ok(AnimationSequence {
        frames: decoded_frames,
        width,
        height,
        total_duration_ms,
    })
}
