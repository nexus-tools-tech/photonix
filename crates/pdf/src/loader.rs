use std::path::{Path, PathBuf};
use std::sync::Arc;

use lopdf::{Document, LoadOptions, Object, ObjectId};

use crate::error::{PdfError, Result};
use crate::page_index::{DocumentSummary, OutlineItem, PageInfo, PdfMetadata};

pub struct PdfDocument {
    inner: Arc<Document>,
    hayro_pdf: Option<Arc<hayro_syntax::Pdf>>,
    raw_bytes: Arc<Vec<u8>>,
    path: PathBuf,
    page_count: u32,
    is_encrypted: bool,
    metadata: PdfMetadata,
    outlines: Vec<OutlineItem>,
}

impl std::fmt::Debug for PdfDocument {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PdfDocument")
            .field("path", &self.path)
            .field("page_count", &self.page_count)
            .field("is_encrypted", &self.is_encrypted)
            .field("metadata", &self.metadata)
            .finish()
    }
}

impl PdfDocument {
    /// Open a PDF file without password. If the file is encrypted, returns `PdfError::NeedsPassword`.
    pub fn open(path: impl AsRef<Path>) -> Result<Self> {
        Self::open_internal(path.as_ref(), None)
    }

    /// Open a PDF file with an optional password.
    pub fn open_with_password(path: impl AsRef<Path>, password: &str) -> Result<Self> {
        Self::open_internal(path.as_ref(), Some(password))
    }

    /// Load PDF from memory buffer.
    pub fn from_bytes(bytes: &[u8], password: Option<&str>) -> Result<Self> {
        let raw_bytes = Arc::new(bytes.to_vec());
        let hayro_pdf = match password {
            Some(pwd) => hayro_syntax::Pdf::new_with_password(raw_bytes.clone(), pwd).ok().map(Arc::new),
            None => hayro_syntax::Pdf::new(raw_bytes.clone()).ok().map(Arc::new),
        };

        let options = LoadOptions {
            password: password.map(|s| s.to_string()),
            ..Default::default()
        };

        let doc = Document::load_mem_with_options(bytes, options).map_err(|err| {
            if err.to_string().contains("password") || err.to_string().contains("Password") {
                if password.is_some() {
                    PdfError::WrongPassword
                } else {
                    PdfError::NeedsPassword
                }
            } else {
                PdfError::InvalidPdf(err.to_string())
            }
        })?;

        Self::from_lopdf(doc, PathBuf::from("in-memory.pdf"), raw_bytes, hayro_pdf)
    }

    fn open_internal(path: &Path, password: Option<&str>) -> Result<Self> {
        if !path.exists() {
            return Err(PdfError::Io(std::io::Error::new(
                std::io::ErrorKind::NotFound,
                format!("File not found: {}", path.display()),
            )));
        }

        let bytes = std::fs::read(path).map_err(PdfError::Io)?;
        let raw_bytes = Arc::new(bytes);

        // Warm up system fonts in background immediately so first page render doesn't stall on reading Windows Fonts
        std::thread::spawn(|| {
            crate::system_font::warm_up();
        });
        let hayro_pdf = match password {
            Some(pwd) => hayro_syntax::Pdf::new_with_password(raw_bytes.clone(), pwd).ok().map(Arc::new),
            None => hayro_syntax::Pdf::new(raw_bytes.clone()).ok().map(Arc::new),
        };

        let options = LoadOptions {
            password: password.map(|s| s.to_string()),
            ..Default::default()
        };

        let doc = Document::load_mem_with_options(&raw_bytes, options).map_err(|err| {
            let err_str = err.to_string();
            if err_str.contains("password") || err_str.contains("Password") {
                if password.is_some() {
                    PdfError::WrongPassword
                } else {
                    PdfError::NeedsPassword
                }
            } else {
                PdfError::InvalidPdf(err_str)
            }
        })?;

        Self::from_lopdf(doc, path.to_path_buf(), raw_bytes, hayro_pdf)
    }

    fn from_lopdf(
        doc: Document,
        path: PathBuf,
        raw_bytes: Arc<Vec<u8>>,
        hayro_pdf: Option<Arc<hayro_syntax::Pdf>>,
    ) -> Result<Self> {
        let is_encrypted = doc.is_encrypted();
        let lopdf_pages = doc.get_pages().len() as u32;
        let hayro_pages = hayro_pdf.as_ref().map(|p| p.pages().len() as u32).unwrap_or(0);
        let page_count = lopdf_pages.max(hayro_pages);

        let metadata = extract_metadata(&doc);
        let outlines = extract_outlines(&doc);

        Ok(Self {
            inner: Arc::new(doc),
            hayro_pdf,
            raw_bytes,
            path,
            page_count,
            is_encrypted,
            metadata,
            outlines,
        })
    }

    pub fn inner(&self) -> &Arc<Document> {
        &self.inner
    }

    pub fn hayro_pdf(&self) -> Option<&Arc<hayro_syntax::Pdf>> {
        self.hayro_pdf.as_ref()
    }

    pub fn raw_bytes(&self) -> &Arc<Vec<u8>> {
        &self.raw_bytes
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn page_count(&self) -> u32 {
        self.page_count
    }

    pub fn is_encrypted(&self) -> bool {
        self.is_encrypted
    }

    pub fn metadata(&self) -> &PdfMetadata {
        &self.metadata
    }

    pub fn outlines(&self) -> &[OutlineItem] {
        &self.outlines
    }

    /// Extract rich page layout and glyphs (1-based index).
    pub fn extract_page_layout(&self, page_num: u32) -> Result<crate::text_layout::PdfPageText> {
        crate::text_layout::extract_page_layout(self, page_num)
    }

    /// Retrieve (width_pt, height_pt) for a specific page (1-based index).
    pub fn page_size(&self, page: u32) -> Option<(f64, f64)> {
        self.page_info(page).ok().map(|p| (p.width_pt as f64, p.height_pt as f64))
    }

    /// Retrieve geometry info for a specific page (1-based index).
    pub fn page_info(&self, page_num: u32) -> Result<PageInfo> {
        if page_num == 0 || page_num > self.page_count {
            return Err(PdfError::PageOutOfRange {
                requested: page_num,
                total: self.page_count,
            });
        }

        if let Some(hayro_pdf) = &self.hayro_pdf {
            let pages = hayro_pdf.pages();
            if let Some(page) = pages.get((page_num - 1) as usize) {
                let (width_pt, height_pt) = page.render_dimensions();
                if width_pt > 0.5 && height_pt > 0.5 {
                    return Ok(PageInfo {
                        page_number: page_num,
                        width_pt,
                        height_pt,
                    });
                }
            }
        }

        let pages = self.inner.get_pages();
        let Some(&page_id) = pages.get(&page_num) else {
            return Ok(PageInfo {
                page_number: page_num,
                ..Default::default()
            });
        };

        let (width_pt, height_pt) = self.resolve_page_box(page_id).unwrap_or((595.0, 842.0));

        Ok(PageInfo {
            page_number: page_num,
            width_pt,
            height_pt,
        })
    }

    fn resolve_page_box(&self, mut page_id: ObjectId) -> Option<(f32, f32)> {
        for _ in 0..10 {
            if let Ok(page_dict) = self.inner.get_dictionary(page_id) {
                // Check CropBox first, then MediaBox
                let box_obj = page_dict.get(b"CropBox").or_else(|_| page_dict.get(b"MediaBox"));
                if let Ok(obj) = box_obj {
                    if let Ok(arr) = obj.as_array() {
                        if arr.len() >= 4 {
                            let x0 = arr[0].as_float().ok().or_else(|| arr[0].as_i64().ok().map(|v| v as f32))?;
                            let y0 = arr[1].as_float().ok().or_else(|| arr[1].as_i64().ok().map(|v| v as f32))?;
                            let x1 = arr[2].as_float().ok().or_else(|| arr[2].as_i64().ok().map(|v| v as f32))?;
                            let y1 = arr[3].as_float().ok().or_else(|| arr[3].as_i64().ok().map(|v| v as f32))?;
                            let w = (x1 - x0).abs();
                            let h = (y1 - y0).abs();
                            if w > 0.0 && h > 0.0 {
                                return Some((w, h));
                            }
                        }
                    }
                }
                // Try parent if not found on page
                if let Ok(parent_ref) = page_dict.get(b"Parent").and_then(Object::as_reference) {
                    page_id = parent_ref;
                    continue;
                }
            }
            break;
        }
        None
    }

    pub fn summary(&self) -> DocumentSummary {
        DocumentSummary {
            path: self.path.clone(),
            page_count: self.page_count,
            is_encrypted: self.is_encrypted,
            metadata: self.metadata.clone(),
            outlines: self.outlines.clone(),
        }
    }
}

fn extract_metadata(doc: &Document) -> PdfMetadata {
    let mut meta = PdfMetadata::default();
    if let Ok(info_ref) = doc.trailer.get(b"Info") {
        let dict_res = match info_ref {
            Object::Dictionary(ref d) => Ok(d),
            Object::Reference(id) => doc.get_dictionary(*id),
            _ => return meta,
        };
        if let Ok(dict) = dict_res {
            meta.title = read_dict_string(dict, b"Title");
            meta.author = read_dict_string(dict, b"Author");
            meta.subject = read_dict_string(dict, b"Subject");
            meta.keywords = read_dict_string(dict, b"Keywords");
            meta.creator = read_dict_string(dict, b"Creator");
            meta.producer = read_dict_string(dict, b"Producer");
            meta.creation_date = read_dict_string(dict, b"CreationDate");
            meta.mod_date = read_dict_string(dict, b"ModDate");
        }
    }
    meta
}

fn read_dict_string(dict: &lopdf::Dictionary, key: &[u8]) -> Option<String> {
    dict.get(key).ok().and_then(|obj| match obj {
        Object::String(bytes, _) => {
            if bytes.starts_with(&[0xFE, 0xFF]) {
                // UTF-16BE
                let u16s: Vec<u16> = bytes[2..]
                    .chunks_exact(2)
                    .map(|c| u16::from_be_bytes([c[0], c[1]]))
                    .collect();
                String::from_utf16(&u16s).ok()
            } else {
                Some(String::from_utf8_lossy(bytes).into_owned())
            }
        }
        Object::Name(bytes) => Some(String::from_utf8_lossy(bytes).into_owned()),
        _ => None,
    })
}

fn extract_outlines(doc: &Document) -> Vec<OutlineItem> {
    let mut result = Vec::new();
    if let Ok(toc) = doc.get_toc() {
        for item in toc.toc {
            result.push(OutlineItem {
                title: item.title,
                page: if item.page > 0 { Some(item.page as u32) } else { None },
                level: item.level,
                children: Vec::new(),
            });
        }
    }
    result
}
