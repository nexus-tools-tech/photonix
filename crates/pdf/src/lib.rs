//! `photonix-pdf` — Core PDF manipulation, extraction, markdown conversion, and rendering.
//!
//! Architectural contract: This crate is UI-free and contains zero GPUI dependencies.
//! Rendering produces standard pixel buffers (RGBA8) consumable by any UI renderer.

pub mod error;
pub mod loader;
pub mod page_index;
pub mod raster;
pub mod system_font;
pub mod text;
pub mod text_layout;
pub mod to_markdown;

pub use error::{PdfError, Result};
pub use loader::PdfDocument;
pub use page_index::{DocumentSummary, OutlineItem, PageInfo, PdfMetadata};
pub use raster::{render_page_safe, RasterPool, RasterRequest, RasterResult};
pub use text::{
    clean_extracted_text, extract_all_page_texts, extract_all_text, extract_page_text,
    extract_text, find_page_text_rects, PageText,
};
pub use text_layout::{
    click_unit, extract_page_layout, fold_case, PdfPageText, Selection as PdfSelection,
    SelectionSpan as PdfSelectionSpan, TextFilter, TextGlyph,
};
pub use to_markdown::{pdf_to_markdown, MarkdownExportOptions, MdExportOptions};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_empty_string_cleaning() {
        let text = clean_extracted_text("Hello\r\n\r\n\r\nWorld\t!");
        assert_eq!(text, "Hello\n\nWorld\t!");
    }

    #[test]
    fn test_page_text_structure() {
        let pt = PageText {
            page: 1,
            page_number: 1,
            lines: vec!["First line".into(), "Second line".into()],
            raw: "First line\nSecond line".into(),
            text: "First line\nSecond line".into(),
        };
        assert_eq!(pt.page, 1);
        assert_eq!(pt.page_number, 1);
        assert_eq!(pt.lines.len(), 2);
        assert!(!pt.is_empty());

        let empty_pt = PageText {
            page: 2,
            page_number: 2,
            lines: Vec::new(),
            raw: "   \n\t ".into(),
            text: "   \n\t ".into(),
        };
        assert!(empty_pt.is_empty());
    }

    #[test]
    fn test_markdown_export_options() {
        let default_opts = MdExportOptions::default();
        assert!(default_opts.include_page_breaks);
        assert!(default_opts.include_frontmatter);
        assert!(default_opts.detect_headings);
        assert!(default_opts.heading_detection);
        assert_eq!(default_opts.max_pages, None);
    }

    #[test]
    fn test_invalid_pdf_bytes() {
        let invalid_bytes = b"Not a valid PDF header";
        let res = PdfDocument::from_bytes(invalid_bytes, None);
        assert!(res.is_err());
        match res {
            Err(PdfError::InvalidPdf(_)) => {}
            other => panic!("Expected InvalidPdf error, got {other:?}"),
        }
    }

    #[test]
    fn test_swash_font_rendering() {
        let font_paths = [
            "C:\\Windows\\Fonts\\msyh.ttc",
            "C:\\Windows\\Fonts\\simsun.ttc",
        ];
        for path in font_paths {
            if let Ok(bytes) = std::fs::read(path) {
                if let Some(font) = swash::FontRef::from_index(&bytes, 0) {
                    let mut context = swash::scale::ScaleContext::new();
                    let mut scaler = context.builder(font).size(16.0).build();
                    let glyph_id = font.charmap().map('中');
                    assert!(glyph_id != 0, "Character '中' should have a glyph in {}", path);
                    let image = swash::scale::Render::new(&[
                        swash::scale::Source::ColorOutline(0),
                        swash::scale::Source::ColorBitmap(swash::scale::StrikeWith::BestFit),
                        swash::scale::Source::Outline,
                    ])
                    .format(swash::zeno::Format::Alpha)
                    .render(&mut scaler, glyph_id);
                    assert!(image.is_some());
                    let img = image.unwrap();
                    let upem = font.metrics(&[]).units_per_em as f32;
                    let adv_units = font.glyph_metrics(&[]).advance_width(glyph_id);
                    let adv_px = (adv_units / upem) * 16.0;
                    println!("Placement for '中': left={}, top={}, width={}, height={}, adv_px={}",
                        img.placement.left, img.placement.top, img.placement.width, img.placement.height, adv_px);
                    assert!(img.placement.width > 0 && img.placement.height > 0);
                    break;
                }
            }
        }
    }

    #[test]
    fn test_render_chinese_characters() {
        let width = 600;
        let height = 800;
        let mut buf = vec![255u8; (width * height * 4) as usize];
        let lines = vec![
            "培养宝宝毅力的系统指南".to_string(),
            "Curiosity 探索与思考".to_string(),
        ];
        crate::raster::render_text_lines(&mut buf, width, height, 1.0, &lines, 1, 1);

        let non_white_count = buf
            .chunks_exact(4)
            .filter(|p| p[0] < 200 || p[1] < 200 || p[2] < 200)
            .count();
        println!("Rendered Chinese page non-white pixels: {non_white_count}");
        assert!(
            non_white_count > 100,
            "Should render Chinese characters into pixel buffer, got {non_white_count}"
        );
    }

    #[test]
    fn test_hayro_pdf_rasterization() {
        let pdf_path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../vendor/lopdf/assets/example.pdf");
        let doc = PdfDocument::open(pdf_path).expect("fixture example.pdf should open");
        let res = render_page_safe(
            &doc,
            RasterRequest {
                page: 1,
                scale: 1.5,
                tag: 1,
            },
        );
        assert!(res.error.is_none(), "Render error: {:?}", res.error);
        assert!(res.width > 0);
        assert!(res.height > 0);
        assert_eq!(res.rgba.len(), (res.width * res.height * 4) as usize);
    }
    #[test]
    fn test_raster_pool_prefetch_and_cache() {
        let pdf_path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../vendor/lopdf/assets/example.pdf");
        if let Ok(doc) = Ok::<_, anyhow::Error>(PdfDocument::open(pdf_path).expect("fixture example.pdf should open")) {
            let doc_arc = std::sync::Arc::new(doc);
            let pool = RasterPool::new(doc_arc);

            // Prefetch page 1
            pool.prefetch(1, 1.5);

            // Wait a brief moment for background prefetch worker
            std::thread::sleep(std::time::Duration::from_millis(600));

            // Request page 1 with timing
            let t0 = std::time::Instant::now();
            let (tx, rx) = std::sync::mpsc::channel();
            pool.request(
                RasterRequest {
                    page: 1,
                    scale: 1.5,
                    tag: 42,
                },
                move |res| {
                    tx.send(res).unwrap();
                },
            );

            let res = rx.recv_timeout(std::time::Duration::from_secs(2)).unwrap();
            let elapsed = t0.elapsed();
            println!("Prefetch cache hit elapsed time: {:?}", elapsed);
            assert_eq!(res.page, 1);
            assert_eq!(res.tag, 42);
            assert!(res.width > 0);
            assert!(res.height > 0);
            assert!(elapsed.as_millis() < 50, "Prefetched page request should hit cache instantly, took {:?}", elapsed);
        }
    }
}
