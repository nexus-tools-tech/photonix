#[cfg(test)]
mod tests {
    use crate::*;
    use image::{ImageBuffer, Rgb, Rgba};
    use std::io::Cursor;

    #[test]
    fn test_sniff_png() {
        let png_header = b"\x89PNG\r\n\x1a\n\x00\x00\x00\rIHDR";
        assert_eq!(ImageFormat::sniff(png_header), ImageFormat::Png);
    }

    #[test]
    fn test_sniff_jpeg() {
        let jpeg_header = b"\xFF\xD8\xFF\xE0\x00\x10JFIF";
        assert_eq!(ImageFormat::sniff(jpeg_header), ImageFormat::Jpeg);
    }

    #[test]
    fn test_sniff_gif() {
        let gif_header = b"GIF89a\x10\x00\x10\x00";
        assert_eq!(ImageFormat::sniff(gif_header), ImageFormat::Gif);
    }

    #[test]
    fn test_sniff_svg() {
        let svg_data = b"<svg width=\"100\" height=\"100\"><circle cx=\"50\" cy=\"50\" r=\"40\"/></svg>";
        assert_eq!(ImageFormat::sniff(svg_data), ImageFormat::Svg);
    }

    #[test]
    fn test_sniff_webp() {
        let mut webp_header = vec![0u8; 16];
        webp_header[0..4].copy_from_slice(b"RIFF");
        webp_header[8..12].copy_from_slice(b"WEBP");
        assert_eq!(ImageFormat::sniff(&webp_header), ImageFormat::WebP);
    }

    #[test]
    fn test_sniff_bmp() {
        let bmp_header = b"BM\x36\x00\x00\x00";
        assert_eq!(ImageFormat::sniff(bmp_header), ImageFormat::Bmp);
    }

    #[test]
    fn test_sniff_qoi() {
        let qoi_header = b"qoif\x00\x00\x00\x10\x00\x00\x00\x10\x04\x00";
        assert_eq!(ImageFormat::sniff(qoi_header), ImageFormat::Qoi);
    }

    #[test]
    fn test_sniff_psd() {
        let psd_header = b"8BPS\x00\x01\x00\x00";
        assert_eq!(ImageFormat::sniff(psd_header), ImageFormat::Psd);
    }

    #[test]
    fn test_decode_svg() {
        let svg_data = b"<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"20\" height=\"20\"><rect width=\"20\" height=\"20\" fill=\"red\"/></svg>";
        let img = decode_svg(svg_data, 1.0).expect("decode svg failed");
        assert_eq!(img.width, 20);
        assert_eq!(img.height, 20);
        assert_eq!(img.rgba.len(), 20 * 20 * 4);
        assert_eq!(img.rgba[0], 255); // R
        assert_eq!(img.rgba[1], 0);   // G
        assert_eq!(img.rgba[2], 0);   // B
        assert_eq!(img.rgba[3], 255); // A
    }

    #[test]
    fn test_decode_png_roundtrip() {
        let mut img_buf: ImageBuffer<Rgba<u8>, Vec<u8>> = ImageBuffer::new(10, 10);
        for pixel in img_buf.pixels_mut() {
            *pixel = Rgba([100, 150, 200, 255]);
        }
        let mut encoded = Vec::new();
        img_buf
            .write_to(&mut Cursor::new(&mut encoded), image::ImageFormat::Png)
            .unwrap();

        let decoded = decode_image_bytes(&encoded, None, encoded.len() as u64).unwrap();
        assert_eq!(decoded.format, ImageFormat::Png);
        assert_eq!(decoded.width, 10);
        assert_eq!(decoded.height, 10);
        assert_eq!(decoded.rgba[0], 100);
        assert_eq!(decoded.rgba[1], 150);
        assert_eq!(decoded.rgba[2], 200);
    }

    #[test]
    fn test_decode_jpeg_simd_fast_roundtrip() {
        let mut img_buf: ImageBuffer<Rgb<u8>, Vec<u8>> = ImageBuffer::new(16, 16);
        for pixel in img_buf.pixels_mut() {
            *pixel = Rgb([120, 80, 220]);
        }
        let mut encoded = Vec::new();
        img_buf
            .write_to(&mut Cursor::new(&mut encoded), image::ImageFormat::Jpeg)
            .unwrap();

        let decoded = decode_jpeg_fast(&encoded).unwrap();
        assert_eq!(decoded.width, 16);
        assert_eq!(decoded.height, 16);
        assert_eq!(decoded.rgba.len(), 16 * 16 * 4);
    }

    #[test]
    fn test_decode_gif_roundtrip() {
        let mut img_buf: ImageBuffer<Rgba<u8>, Vec<u8>> = ImageBuffer::new(8, 8);
        for pixel in img_buf.pixels_mut() {
            *pixel = Rgba([50, 60, 70, 255]);
        }
        let mut encoded = Vec::new();
        img_buf
            .write_to(&mut Cursor::new(&mut encoded), image::ImageFormat::Gif)
            .unwrap();

        let decoded = decode_image_bytes(&encoded, None, encoded.len() as u64).unwrap();
        assert_eq!(decoded.format, ImageFormat::Gif);
        assert_eq!(decoded.width, 8);
        assert_eq!(decoded.height, 8);
    }

    #[test]
    fn test_gpu_texture_limit_clamp() {
        let (w, h) = fit_to_safe_gpu_bounds(16000, 12000);
        assert!(w <= 8192);
        assert!(h <= 8192);
        assert_eq!(w, 8192);
        assert_eq!(h, 6144);
    }

    #[test]
    fn test_simd_resize() {
        let src = vec![255u8; 40 * 40 * 4];
        let resized = resize_rgba8(&src, 40, 40, 20, 20).unwrap();
        assert_eq!(resized.len(), 20 * 20 * 4);
    }

    #[test]
    fn test_exif_orientation_parsing() {
        let (meta, thumb) = parse_exif(&[]);
        assert_eq!(meta.orientation, ExifOrientation::Normal);
        assert!(thumb.is_none());
    }

    #[test]
    fn test_decode_camera_raw_embedded_jpeg_picks_largest() {
        let mut small_buf: ImageBuffer<Rgb<u8>, Vec<u8>> = ImageBuffer::new(8, 8);
        for p in small_buf.pixels_mut() {
            *p = Rgb([10, 20, 30]);
        }
        let mut small_jpg = Vec::new();
        small_buf
            .write_to(&mut Cursor::new(&mut small_jpg), image::ImageFormat::Jpeg)
            .unwrap();

        let mut large_buf: ImageBuffer<Rgb<u8>, Vec<u8>> = ImageBuffer::new(24, 18);
        for p in large_buf.pixels_mut() {
            *p = Rgb([200, 100, 50]);
        }
        let mut large_jpg = Vec::new();
        large_buf
            .write_to(&mut Cursor::new(&mut large_jpg), image::ImageFormat::Jpeg)
            .unwrap();

        let mut cr2 = Vec::new();
        cr2.extend_from_slice(b"II*\x00\x10\x00\x00\x00CR\x02\x00");
        cr2.extend_from_slice(&small_jpg);
        cr2.extend_from_slice(&[0u8; 32]);
        cr2.extend_from_slice(&large_jpg);

        let decoded = decode_image_bytes(&cr2, None, cr2.len() as u64).unwrap();
        assert_eq!(decoded.format, ImageFormat::CameraRaw(RawFormat::Canon));
        assert_eq!(decoded.width, 24);
        assert_eq!(decoded.height, 18);
    }

    #[test]
    fn test_decode_camera_raw_tiff_dng_fallback() {
        let mut tiff_buf: ImageBuffer<Rgba<u8>, Vec<u8>> = ImageBuffer::new(12, 10);
        for p in tiff_buf.pixels_mut() {
            *p = Rgba([30, 120, 210, 255]);
        }
        let mut encoded = Vec::new();
        tiff_buf
            .write_to(&mut Cursor::new(&mut encoded), image::ImageFormat::Tiff)
            .unwrap();

        let decoded = decode_camera_raw(&encoded, None).unwrap();
        assert_eq!(decoded.format, ImageFormat::CameraRaw(RawFormat::Dng));
        assert_eq!(decoded.width, 12);
        assert_eq!(decoded.height, 10);
    }

    #[test]
    fn test_benchmark_real_file() {
        let path = std::path::Path::new(r"C:\Users\Administrator\Desktop\微信图片_20261105101752_312_40.jpg");
        if path.exists() {
            let bytes = std::fs::read(path).unwrap();
            
            let t0 = std::time::Instant::now();
            let _format = ImageFormat::sniff(&bytes);
            let d_sniff = t0.elapsed();

            let t1 = std::time::Instant::now();
            let (_exif, _thumb) = parse_exif(&bytes);
            let d_exif = t1.elapsed();

            let t2 = std::time::Instant::now();
            let jpeg_res = decode_jpeg_fast(&bytes);
            let d_jpeg_fast = t2.elapsed();

            let t3 = std::time::Instant::now();
            let generic_res = decode_generic_raster(&bytes);
            let d_generic = t3.elapsed();

            println!("\n>>> BREAKDOWN:\n  sniff: {:?}\n  exif: {:?}\n  zune_jpeg: {:?} (is_ok={})\n  image_rs: {:?} (is_ok={})\n",
                d_sniff, d_exif, d_jpeg_fast, jpeg_res.is_ok(), d_generic, generic_res.is_ok());
            if let Err(e) = &jpeg_res {
                println!("  zune_jpeg err: {:?}", e);
            }
        }
    }
}
