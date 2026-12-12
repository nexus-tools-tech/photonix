use std::path::PathBuf;

#[derive(Debug, Clone, PartialEq)]
pub struct PageInfo {
    /// 1-based page number.
    pub page_number: u32,
    /// Width in PDF points (72 pt = 1 inch).
    pub width_pt: f32,
    /// Height in PDF points.
    pub height_pt: f32,
}

impl Default for PageInfo {
    fn default() -> Self {
        Self {
            page_number: 1,
            width_pt: 595.0, // Standard A4 width in points
            height_pt: 842.0, // Standard A4 height in points
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct OutlineItem {
    pub title: String,
    pub page: Option<u32>,
    pub level: usize,
    pub children: Vec<OutlineItem>,
}

#[derive(Debug, Clone, Default)]
pub struct PdfMetadata {
    pub title: Option<String>,
    pub author: Option<String>,
    pub subject: Option<String>,
    pub keywords: Option<String>,
    pub creator: Option<String>,
    pub producer: Option<String>,
    pub creation_date: Option<String>,
    pub mod_date: Option<String>,
}

#[derive(Debug, Clone)]
pub struct DocumentSummary {
    pub path: PathBuf,
    pub page_count: u32,
    pub is_encrypted: bool,
    pub metadata: PdfMetadata,
    pub outlines: Vec<OutlineItem>,
}
