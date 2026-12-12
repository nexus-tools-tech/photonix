use crate::error::{PdfError, Result};
use crate::loader::PdfDocument;
use unicode_normalization::UnicodeNormalization;

#[derive(Debug, Clone, PartialEq)]
pub struct PageText {
    pub page: u32,
    pub page_number: u32,
    pub lines: Vec<String>,
    pub raw: String,
    pub text: String,
}

impl PageText {
    pub fn is_empty(&self) -> bool {
        self.text.trim().is_empty()
    }
}

/// Extract clean text from a single page (1-based index).
pub fn extract_text(doc: &PdfDocument, page_num: u32) -> Result<PageText> {
    extract_page_text(doc, page_num)
}

/// Extract clean text from a single page (1-based index).
pub fn extract_page_text(doc: &PdfDocument, page_num: u32) -> Result<PageText> {
    if page_num == 0 || page_num > doc.page_count() {
        return Err(PdfError::PageOutOfRange {
            requested: page_num,
            total: doc.page_count(),
        });
    }

    let raw_text = doc
        .inner()
        .extract_text(&[page_num])
        .map_err(|e| PdfError::TextExtractError(format!("Page {page_num}: {e}")))?;

    let cleaned = clean_extracted_text(&raw_text);
    let lines: Vec<String> = cleaned.lines().map(|l| l.trim_end().to_string()).collect();

    Ok(PageText {
        page: page_num,
        page_number: page_num,
        lines,
        raw: cleaned.clone(),
        text: cleaned,
    })
}

/// Extract all pages into individual `PageText` records.
pub fn extract_all_page_texts(doc: &PdfDocument) -> Result<Vec<PageText>> {
    let mut pages = Vec::with_capacity(doc.page_count() as usize);
    for p in 1..=doc.page_count() {
        match extract_page_text(doc, p) {
            Ok(pt) => pages.push(pt),
            Err(PdfError::TextExtractError(e)) => {
                tracing::warn!(page = p, error = %e, "Failed to extract text from page, continuing");
                pages.push(PageText {
                    page: p,
                    page_number: p,
                    lines: Vec::new(),
                    raw: String::new(),
                    text: String::new(),
                });
            }
            Err(e) => return Err(e),
        }
    }
    Ok(pages)
}

/// Extract full document text as a single string, with page separators.
pub fn extract_all_text(doc: &PdfDocument) -> Result<String> {
    let pages = extract_all_page_texts(doc)?;
    let mut result = String::new();
    for (i, p) in pages.iter().enumerate() {
        if i > 0 {
            result.push_str("\n\n");
        }
        result.push_str(&p.text);
    }
    Ok(result)
}

/// Clean up and normalize raw extracted PDF text.
pub fn clean_extracted_text(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut consecutive_newlines = 0;

    for c in raw.chars() {
        if c == '\r' {
            continue;
        }
        if c == '\n' {
            consecutive_newlines += 1;
            if consecutive_newlines <= 2 {
                out.push('\n');
            }
            continue;
        }

        consecutive_newlines = 0;

        // Skip unprintable control characters, but allow tab
        if c.is_control() && c != '\t' {
            continue;
        }

        out.push(c);
    }

    // Apply Unicode NFKC normalization (normalizes Kangxi radicals 0x2F00..=0x2FD5 to standard CJK unified ideographs)
    let nfkc_text: String = out.nfkc().collect();

    // Map any residual Kangxi or CJK radicals
    let normalized: String = nfkc_text.chars().map(normalize_cjk_radical_char).collect();
    normalized.trim().to_string()
}

/// Fallback mapper for Kangxi Radicals (U+2F00..U+2FD5) and CJK Radicals Supplement (U+2E80..U+2EFF) to standard CJK Unified Ideographs
fn normalize_cjk_radical_char(c: char) -> char {
    match c {
        // CJK Radicals Supplement
        '\u{2E81}' => '厂',
        '\u{2E84}' => '乙',
        '\u{2E86}' => '卜',
        '\u{2E87}' => '冂',
        '\u{2E88}' => '勹',
        '\u{2E8C}' | '\u{2E8D}' => '小',
        '\u{2E97}' => '兀',
        '\u{2EA7}' => '气',
        '\u{2EAA}' => '水',
        '\u{2EAC}' => '犬',
        '\u{2EB3}' => '示',
        '\u{2EB6}' => '糸',
        '\u{2EB7}' => '纟',
        '\u{2EBA}' => '肉',
        '\u{2EBB}' | '\u{2EBC}' => '老',
        '\u{2EBD}' | '\u{2EBE}' => '艹',
        '\u{2EC2}' => '衣',
        '\u{2EC4}' => '西',
        '\u{2EC5}' => '讠',
        '\u{2EC6}' => '饣',
        '\u{2EC9}' => '钅',
        '\u{2ECC}' | '\u{2EDC}' => '门',
        '\u{2ECD}' => '阜',
        '\u{2ECF}' | '\u{2ED0}' => '阝',
        '\u{2ED4}' => '雨',
        '\u{2ED7}' => '青',
        '\u{2EDB}' => '长',
        '\u{2EDE}' => '飞',
        '\u{2EE5}' => '麦',
        '\u{2EEA}' => '齿',
        '\u{2EEF}' => '龙',
        '\u{2EF2}' => '龟',

        // Kangxi Radicals
        '\u{2F00}' => '一',
        '\u{2F01}' => '丨',
        '\u{2F02}' => '丶',
        '\u{2F03}' => '丿',
        '\u{2F04}' => '乙',
        '\u{2F05}' => '亅',
        '\u{2F06}' => '二',
        '\u{2F07}' => '亠',
        '\u{2F08}' => '人',
        '\u{2F09}' => '儿',
        '\u{2F0A}' => '入',
        '\u{2F0B}' => '八',
        '\u{2F0C}' => '冂',
        '\u{2F0D}' => '冖',
        '\u{2F0E}' => '冫',
        '\u{2F0F}' => '几',
        '\u{2F10}' => '凵',
        '\u{2F11}' => '刀',
        '\u{2F12}' => '力',
        '\u{2F13}' => '勹',
        '\u{2F14}' => '匕',
        '\u{2F15}' => '匚',
        '\u{2F16}' => '匸',
        '\u{2F17}' => '十',
        '\u{2F18}' => '卜',
        '\u{2F19}' => '卩',
        '\u{2F1A}' => '厂',
        '\u{2F1B}' => '厶',
        '\u{2F1C}' => '又',
        '\u{2F1D}' => '口',
        '\u{2F1E}' => '囗',
        '\u{2F1F}' => '土',
        '\u{2F20}' => '士',
        '\u{2F21}' => '夂',
        '\u{2F22}' => '夕',
        '\u{2F23}' => '大',
        '\u{2F24}' => '女',
        '\u{2F25}' => '子',
        '\u{2F26}' => '宀',
        '\u{2F27}' => '寸',
        '\u{2F28}' => '小',
        '\u{2F29}' => '尢',
        '\u{2F2A}' => '尸',
        '\u{2F2B}' => '屮',
        '\u{2F2C}' => '山',
        '\u{2F2D}' => '巛',
        '\u{2F2E}' => '工',
        '\u{2F2F}' => '己',
        '\u{2F30}' => '巾',
        '\u{2F31}' => '干',
        '\u{2F32}' => '幺',
        '\u{2F33}' => '广',
        '\u{2F34}' => '廴',
        '\u{2F35}' => '廾',
        '\u{2F36}' => '弋',
        '\u{2F37}' => '弓',
        '\u{2F38}' => '彐',
        '\u{2F39}' => '彡',
        '\u{2F3A}' => '彳',
        '\u{2F3B}' => '心',
        '\u{2F3C}' => '心',
        '\u{2F3D}' => '戈',
        '\u{2F3E}' => '戶',
        '\u{2F3F}' => '手',
        '\u{2F40}' => '支',
        '\u{2F41}' => '攴',
        '\u{2F42}' => '文',
        '\u{2F43}' => '斗',
        '\u{2F44}' => '斤',
        '\u{2F45}' => '方',
        '\u{2F46}' => '无',
        '\u{2F47}' => '日',
        '\u{2F48}' => '曰',
        '\u{2F49}' => '月',
        '\u{2F4A}' => '木',
        '\u{2F4B}' => '欠',
        '\u{2F4C}' => '止',
        '\u{2F4D}' => '歹',
        '\u{2F4E}' => '殳',
        '\u{2F4F}' => '毋',
        '\u{2F50}' => '比',
        '\u{2F51}' => '毛',
        '\u{2F52}' => '氏',
        '\u{2F53}' => '气',
        '\u{2F54}' => '水',
        '\u{2F55}' => '火',
        '\u{2F56}' => '爪',
        '\u{2F57}' => '父',
        '\u{2F58}' => '爻',
        '\u{2F59}' => '爿',
        '\u{2F5A}' => '片',
        '\u{2F5B}' => '牙',
        '\u{2F5C}' => '牛',
        '\u{2F5D}' => '犬',
        '\u{2F5E}' => '玄',
        '\u{2F5F}' => '玉',
        '\u{2F60}' => '瓜',
        '\u{2F61}' => '瓦',
        '\u{2F62}' => '甘',
        '\u{2F63}' => '生',
        '\u{2F64}' => '用',
        '\u{2F65}' => '田',
        '\u{2F66}' => '疋',
        '\u{2F67}' => '疒',
        '\u{2F68}' => '癶',
        '\u{2F69}' => '白',
        '\u{2F6A}' => '皮',
        '\u{2F6B}' => '皿',
        '\u{2F6C}' => '目',
        '\u{2F6D}' => '矛',
        '\u{2F6E}' => '矢',
        '\u{2F6F}' => '石',
        '\u{2F70}' => '示',
        '\u{2F71}' => '禸',
        '\u{2F72}' => '禾',
        '\u{2F73}' => '穴',
        '\u{2F74}' => '立',
        '\u{2F75}' => '竹',
        '\u{2F76}' => '米',
        '\u{2F77}' => '糸',
        '\u{2F78}' => '缶',
        '\u{2F79}' => '网',
        '\u{2F7A}' => '羊',
        '\u{2F7B}' => '羽',
        '\u{2F7C}' => '老',
        '\u{2F7D}' => '而',
        '\u{2F7E}' => '耒',
        '\u{2F7F}' => '耳',
        '\u{2F80}' => '聿',
        '\u{2F81}' => '肉',
        '\u{2F82}' => '臣',
        '\u{2F83}' => '自',
        '\u{2F84}' => '至',
        '\u{2F85}' => '臼',
        '\u{2F86}' => '舌',
        '\u{2F87}' => '舛',
        '\u{2F88}' => '舟',
        '\u{2F89}' => '艮',
        '\u{2F8A}' => '色',
        '\u{2F8B}' => '艸',
        '\u{2F8C}' => '虍',
        '\u{2F8D}' => '虫',
        '\u{2F8E}' => '血',
        '\u{2F8F}' => '行',
        '\u{2F90}' => '衣',
        '\u{2F91}' => '襾',
        '\u{2F92}' => '见',
        '\u{2F93}' => '角',
        '\u{2F94}' => '言',
        '\u{2F95}' => '谷',
        '\u{2F96}' => '豆',
        '\u{2F97}' => '豕',
        '\u{2F98}' => '豸',
        '\u{2F99}' => '贝',
        '\u{2F9A}' => '赤',
        '\u{2F9B}' => '走',
        '\u{2F9C}' => '足',
        '\u{2F9D}' => '身',
        '\u{2F9E}' => '车',
        '\u{2F9F}' => '辛',
        '\u{2FA0}' => '辰',
        '\u{2FA1}' => '辵',
        '\u{2FA2}' => '邑',
        '\u{2FA3}' => '酉',
        '\u{2FA4}' => '釆',
        '\u{2FA5}' => '里',
        '\u{2FA6}' => '金',
        '\u{2FA7}' => '长',
        '\u{2FA8}' => '门',
        '\u{2FA9}' => '阜',
        '\u{2FAA}' => '隶',
        '\u{2FAB}' => '隹',
        '\u{2FAC}' => '雨',
        '\u{2FAD}' => '青',
        '\u{2FAE}' => '非',
        '\u{2FAF}' => '面',
        '\u{2FB0}' => '革',
        '\u{2FB1}' => '韦',
        '\u{2FB2}' => '韭',
        '\u{2FB3}' => '音',
        '\u{2FB4}' => '页',
        '\u{2FB5}' => '风',
        '\u{2FB6}' => '飞',
        '\u{2FB7}' => '食',
        '\u{2FB8}' => '首',
        '\u{2FB9}' => '香',
        '\u{2FBA}' => '马',
        '\u{2FBB}' => '骨',
        '\u{2FBC}' => '高',
        '\u{2FBD}' => '髟',
        '\u{2FBE}' => '鬥',
        '\u{2FBF}' => '鬯',
        '\u{2FC0}' => '鬲',
        '\u{2FC1}' => '鬼',
        '\u{2FC2}' => '鱼',
        '\u{2FC3}' => '鸟',
        '\u{2FC4}' => '卤',
        '\u{2FC5}' => '鹿',
        '\u{2FC6}' => '麦',
        '\u{2FC7}' => '麻',
        '\u{2FC8}' => '黄',
        '\u{2FC9}' => '黍',
        '\u{2FCA}' => '黑',
        '\u{2FCB}' => '黹',
        '\u{2FCC}' => '黾',
        '\u{2FCD}' => '鼎',
        '\u{2FCE}' => '鼓',
        '\u{2FCF}' => '鼠',
        '\u{2FD0}' => '鼻',
        '\u{2FD1}' => '齐',
        '\u{2FD2}' => '齿',
        '\u{2FD3}' => '龙',
        '\u{2FD4}' => '龟',
        '\u{2FD5}' => '龠',
        _ => c,
    }
}

/// Find on-page bounding boxes (in points from top-left: left, top, width, height)
/// of all occurrences of `query` on the specified page.
pub fn find_page_text_rects(
    doc: &PdfDocument,
    page_num: u32,
    query: &str,
) -> Vec<(f32, f32, f32, f32)> {
    let q = query.trim();
    if q.is_empty() || page_num == 0 || page_num > doc.page_count() {
        return Vec::new();
    }

    let (_, page_h) = doc
        .page_size(page_num)
        .map(|(w, h)| (w as f32, h as f32))
        .unwrap_or((595.0, 842.0));

    let pages = doc.inner().get_pages();
    let Some(&page_id) = pages.get(&page_num) else {
        return Vec::new();
    };

    let fonts = doc.inner().get_page_fonts(page_id).unwrap_or_default();
    let encodings: std::collections::BTreeMap<Vec<u8>, lopdf::Encoding> = fonts
        .into_iter()
        .filter_map(|(name, font)| {
            font.get_font_encoding(doc.inner())
                .ok()
                .map(|enc| (name, enc))
        })
        .collect();

    let content_data = doc.inner().get_page_content(page_id);
    let Ok(content) = lopdf::content::Content::decode(&content_data) else {
        return Vec::new();
    };

    #[derive(Clone, Copy)]
    struct Matrix([f32; 6]);
    impl Matrix {
        fn identity() -> Self {
            Self([1.0, 0.0, 0.0, 1.0, 0.0, 0.0])
        }
        fn multiply(&self, o: &Matrix) -> Self {
            let m1 = self.0;
            let m2 = o.0;
            Self([
                m1[0] * m2[0] + m1[1] * m2[2],
                m1[0] * m2[1] + m1[1] * m2[3],
                m1[2] * m2[0] + m1[3] * m2[2],
                m1[2] * m2[1] + m1[3] * m2[3],
                m1[4] * m2[0] + m1[5] * m2[2] + m2[4],
                m1[4] * m2[1] + m1[5] * m2[3] + m2[5],
            ])
        }
        fn transform(&self, x: f32, y: f32) -> (f32, f32) {
            (
                self.0[0] * x + self.0[2] * y + self.0[4],
                self.0[1] * x + self.0[3] * y + self.0[5],
            )
        }
    }

    let mut ctm_stack: Vec<Matrix> = Vec::new();
    let mut current_ctm = Matrix::identity();

    let mut tm = Matrix::identity();
    let mut tlm = Matrix::identity();
    let mut leading: f32 = 12.0;
    let mut font_size: f32 = 12.0;
    let mut current_encoding: Option<&lopdf::Encoding> = None;

    let mut char_boxes: Vec<(char, (f32, f32, f32, f32))> = Vec::new();

    let process_string_bytes = |bytes: &[u8],
                                enc: Option<&lopdf::Encoding>,
                                tm: &mut Matrix,
                                ctm: &Matrix,
                                fsz: f32,
                                ph: f32,
                                out: &mut Vec<(char, (f32, f32, f32, f32))>| {
        let mut decoded = String::new();
        if let Some(e) = enc {
            let _ = e.write_to_string(bytes, &mut decoded);
        }
        if decoded.is_empty() {
            decoded = String::from_utf8_lossy(bytes).into_owned();
        }

        for raw_ch in decoded.chars() {
            let ch = normalize_cjk_radical_char(raw_ch);
            if ch == '\r' || ch == '\n' {
                continue;
            }

            let is_cjk = matches!(
                ch,
                '\u{2E80}'..='\u{2FFF}'
                    | '\u{3000}'..='\u{303F}'
                    | '\u{3400}'..='\u{4DBF}'
                    | '\u{4E00}'..='\u{9FFF}'
                    | '\u{F900}'..='\u{FAFF}'
                    | '\u{FF00}'..='\u{FFEF}'
            );

            let char_w = if is_cjk {
                fsz * 1.0
            } else if ch == ' ' {
                fsz * 0.3
            } else if ch.is_ascii_punctuation() {
                fsz * 0.35
            } else {
                fsz * 0.55
            };

            let char_h = fsz * 1.15;

            let (pdf_x, pdf_y) = tm.transform(0.0, 0.0);
            let (final_x, final_y) = ctm.transform(pdf_x, pdf_y);

            let screen_x = final_x;
            let screen_y = ph - final_y - (fsz * 0.9);

            out.push((ch, (screen_x, screen_y, char_w, char_h)));

            let advance = Matrix([1.0, 0.0, 0.0, 1.0, char_w, 0.0]);
            *tm = advance.multiply(tm);
        }
    };

    for op in &content.operations {
        match op.operator.as_str() {
            "q" => {
                ctm_stack.push(current_ctm);
            }
            "Q" => {
                if let Some(m) = ctm_stack.pop() {
                    current_ctm = m;
                }
            }
            "cm" => {
                if op.operands.len() >= 6 {
                    let vals: Vec<f32> = op
                        .operands
                        .iter()
                        .take(6)
                        .filter_map(|o| match o {
                            lopdf::Object::Real(r) => Some(*r as f32),
                            lopdf::Object::Integer(i) => Some(*i as f32),
                            _ => None,
                        })
                        .collect();
                    if vals.len() == 6 {
                        let m = Matrix([vals[0], vals[1], vals[2], vals[3], vals[4], vals[5]]);
                        current_ctm = m.multiply(&current_ctm);
                    }
                }
            }
            "BT" => {
                tm = Matrix::identity();
                tlm = Matrix::identity();
            }
            "ET" => {}
            "Tf" => {
                if let Some(name_obj) = op.operands.first() {
                    if let Ok(name) = name_obj.as_name() {
                        current_encoding = encodings.get(name);
                    }
                }
                if let Some(sz_obj) = op.operands.get(1) {
                    if let Some(sz) = match sz_obj {
                        lopdf::Object::Real(r) => Some(*r as f32),
                        lopdf::Object::Integer(i) => Some(*i as f32),
                        _ => None,
                    } {
                        font_size = sz.abs().max(1.0);
                    }
                }
            }
            "Tm" => {
                if op.operands.len() >= 6 {
                    let vals: Vec<f32> = op
                        .operands
                        .iter()
                        .take(6)
                        .filter_map(|o| match o {
                            lopdf::Object::Real(r) => Some(*r as f32),
                            lopdf::Object::Integer(i) => Some(*i as f32),
                            _ => None,
                        })
                        .collect();
                    if vals.len() == 6 {
                        tm = Matrix([vals[0], vals[1], vals[2], vals[3], vals[4], vals[5]]);
                        tlm = tm;
                    }
                }
            }
            "Td" => {
                if op.operands.len() >= 2 {
                    let tx = match &op.operands[0] {
                        lopdf::Object::Real(r) => *r as f32,
                        lopdf::Object::Integer(i) => *i as f32,
                        _ => 0.0,
                    };
                    let ty = match &op.operands[1] {
                        lopdf::Object::Real(r) => *r as f32,
                        lopdf::Object::Integer(i) => *i as f32,
                        _ => 0.0,
                    };
                    let m = Matrix([1.0, 0.0, 0.0, 1.0, tx, ty]);
                    tlm = m.multiply(&tlm);
                    tm = tlm;
                }
            }
            "TD" => {
                if op.operands.len() >= 2 {
                    let tx = match &op.operands[0] {
                        lopdf::Object::Real(r) => *r as f32,
                        lopdf::Object::Integer(i) => *i as f32,
                        _ => 0.0,
                    };
                    let ty = match &op.operands[1] {
                        lopdf::Object::Real(r) => *r as f32,
                        lopdf::Object::Integer(i) => *i as f32,
                        _ => 0.0,
                    };
                    leading = -ty;
                    let m = Matrix([1.0, 0.0, 0.0, 1.0, tx, ty]);
                    tlm = m.multiply(&tlm);
                    tm = tlm;
                }
            }
            "T*" => {
                let m = Matrix([1.0, 0.0, 0.0, 1.0, 0.0, -leading]);
                tlm = m.multiply(&tlm);
                tm = tlm;
            }
            "Tj" | "'" | "\"" => {
                if op.operator == "'" || op.operator == "\"" {
                    let m = Matrix([1.0, 0.0, 0.0, 1.0, 0.0, -leading]);
                    tlm = m.multiply(&tlm);
                    tm = tlm;
                }
                let string_obj = if op.operator == "\"" {
                    op.operands.get(2)
                } else {
                    op.operands.first()
                };
                if let Some(lopdf::Object::String(bytes, _)) = string_obj {
                    process_string_bytes(
                        bytes,
                        current_encoding,
                        &mut tm,
                        &current_ctm,
                        font_size,
                        page_h,
                        &mut char_boxes,
                    );
                }
            }
            "TJ" => {
                if let Some(lopdf::Object::Array(arr)) = op.operands.first() {
                    for item in arr {
                        match item {
                            lopdf::Object::String(bytes, _) => {
                                process_string_bytes(
                                    bytes,
                                    current_encoding,
                                    &mut tm,
                                    &current_ctm,
                                    font_size,
                                    page_h,
                                    &mut char_boxes,
                                );
                            }
                            lopdf::Object::Integer(adj) => {
                                let offset_pt = -(*adj as f32) / 1000.0 * font_size;
                                let shift = Matrix([1.0, 0.0, 0.0, 1.0, offset_pt, 0.0]);
                                tm = shift.multiply(&tm);
                            }
                            lopdf::Object::Real(adj) => {
                                let offset_pt = -(*adj as f32) / 1000.0 * font_size;
                                let shift = Matrix([1.0, 0.0, 0.0, 1.0, offset_pt, 0.0]);
                                tm = shift.multiply(&tm);
                            }
                            _ => {}
                        }
                    }
                }
            }
            _ => {}
        }
    }

    let norm_q: String = clean_extracted_text(query).to_lowercase();
    let q_chars: Vec<char> = norm_q.chars().filter(|c| !c.is_whitespace()).collect();
    if q_chars.is_empty() {
        return Vec::new();
    }

    let mut matches = Vec::new();
    let n = char_boxes.len();
    let m = q_chars.len();

    let mut i = 0;
    while i < n {
        let mut match_len = 0;
        let mut box_indices = Vec::new();
        let mut j = i;
        while j < n && match_len < m {
            let ch = char_boxes[j].0;
            if ch.is_whitespace() {
                j += 1;
                continue;
            }
            let ch_lower = ch.to_lowercase().next().unwrap_or(ch);
            if ch_lower == q_chars[match_len] {
                box_indices.push(j);
                match_len += 1;
                j += 1;
            } else {
                break;
            }
        }

        if match_len == m && !box_indices.is_empty() {
            let mut line_groups: Vec<Vec<usize>> = Vec::new();
            for &idx in &box_indices {
                if let Some(group) = line_groups.last_mut() {
                    let first_y = char_boxes[group[0]].1 .1;
                    let curr_y = char_boxes[idx].1 .1;
                    if (first_y - curr_y).abs() < font_size * 0.75 {
                        group.push(idx);
                        continue;
                    }
                }
                line_groups.push(vec![idx]);
            }

            for group in line_groups {
                let min_x = group
                    .iter()
                    .map(|&idx| char_boxes[idx].1 .0)
                    .fold(f32::INFINITY, f32::min);
                let max_x = group
                    .iter()
                    .map(|&idx| char_boxes[idx].1 .0 + char_boxes[idx].1 .2)
                    .fold(f32::NEG_INFINITY, f32::max);
                let min_y = group
                    .iter()
                    .map(|&idx| char_boxes[idx].1 .1)
                    .fold(f32::INFINITY, f32::min);
                let max_y = group
                    .iter()
                    .map(|&idx| char_boxes[idx].1 .1 + char_boxes[idx].1 .3)
                    .fold(f32::NEG_INFINITY, f32::max);

                if max_x > min_x && max_y > min_y {
                    matches.push((
                        min_x - 1.0,
                        min_y - 1.0,
                        (max_x - min_x) + 2.0,
                        (max_y - min_y) + 2.0,
                    ));
                }
            }
            i = j;
        } else {
            i += 1;
        }
    }

    matches
}
