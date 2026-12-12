use std::collections::HashSet;
use std::ops::Range;

pub mod device;
pub mod layout;
pub mod order;
pub mod search;

pub use device::{extract_page, extract_page_filtered, WORD_GAP};
pub use layout::layout;
use layout::{is_rtl, union};

/// One glyph on the page.
#[derive(Clone, Debug, PartialEq)]
pub struct TextGlyph {
    /// The glyph's Unicode text: one character, or several for a ligature.
    pub text: String,
    /// Box in page view space (points, y down): [x0, y0, x1, y1]. The bounding box of `quad`.
    pub rect: [f32; 4],
    /// The glyph's em box in page view space, as it is drawn (rotated, skewed or mirrored).
    pub quad: [[f32; 2]; 4],
    /// Unit vector of the writing direction in page view space ([1, 0]: left to right).
    pub direction: [f32; 2],
}

/// Semantic exclusions for text extraction.
#[derive(Clone, Debug, Default)]
pub struct TextFilter {
    pub tables: bool,
    pub code: bool,
    pub images: bool,
    pub mcids: HashSet<i32>,
}

impl TextFilter {
    pub fn excludes(&self, tag: &[u8], mcid: Option<i32>) -> bool {
        (self.tables
            && matches!(
                tag,
                b"Table" | b"TR" | b"TH" | b"TD" | b"THead" | b"TBody" | b"TFoot"
            ))
            || (self.code && tag == b"Code")
            || (self.images && tag == b"Figure")
            || mcid.is_some_and(|id| self.mcids.contains(&id))
    }
}

/// Case fold string for search.
pub fn fold_case(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            'I' | 'i' | '\u{130}' | '\u{131}' => out.push('i'),
            'Σ' | 'σ' | 'ς' => out.push('σ'),
            _ => out.extend(c.to_lowercase()),
        }
    }
    out
}

pub fn quad_contains(quad: &[[f32; 2]; 4], x: f32, y: f32) -> bool {
    let (mut positive, mut negative) = (false, false);
    for (k, a) in quad.iter().enumerate() {
        let b = quad[(k + 1) % 4];
        let cross = (b[0] - a[0]) * (y - a[1]) - (b[1] - a[1]) * (x - a[0]);
        positive |= cross > 0.0;
        negative |= cross < 0.0;
        if cross.is_nan() {
            return false;
        }
    }
    positive != negative
}

/// The rich text layout of one page in reading order with line structure.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PdfPageText {
    pub page: u32,
    pub glyphs: Vec<TextGlyph>,
    pub line_of: Vec<u32>,
    pub space_before: Vec<bool>,
}

impl PdfPageText {
    pub fn is_empty(&self) -> bool {
        self.glyphs.is_empty()
    }

    /// Text of glyphs `range` with spaces and line breaks reconstructed.
    pub fn text_of(&self, range: Range<usize>) -> String {
        let mut s = String::new();
        let mut prev_line = None;
        for i in range.clone() {
            let Some(g) = self.glyphs.get(i) else { break };
            if i != range.start {
                if prev_line != Some(self.line_of[i]) {
                    s.push('\n');
                } else if self.space_before[i] {
                    s.push(' ');
                }
            }
            s.push_str(&g.text);
            prev_line = Some(self.line_of[i]);
        }
        s
    }

    pub fn plain_text(&self) -> String {
        self.text_of(0..self.glyphs.len())
    }

    /// Index of the glyph nearest to a view-space point (for selection anchors).
    pub fn nearest(&self, x: f32, y: f32) -> Option<usize> {
        let centre_distance = |g: &TextGlyph| {
            let (cx, cy) = (
                g.quad.iter().map(|q| q[0]).sum::<f32>() / 4.0,
                g.quad.iter().map(|q| q[1]).sum::<f32>() / 4.0,
            );
            (cx - x).powi(2) + (cy - y).powi(2)
        };
        let inside = self
            .glyphs
            .iter()
            .enumerate()
            .filter(|(_, g)| quad_contains(&g.quad, x, y))
            .min_by(|a, b| centre_distance(a.1).total_cmp(&centre_distance(b.1)))
            .map(|(i, _)| i);
        if inside.is_some() {
            return inside;
        }
        self.glyphs
            .iter()
            .enumerate()
            .map(|(i, g)| {
                let dx = if x < g.rect[0] {
                    g.rect[0] - x
                } else if x > g.rect[2] {
                    x - g.rect[2]
                } else {
                    0.0
                };
                let dy = if y < g.rect[1] {
                    g.rect[1] - y
                } else if y > g.rect[3] {
                    y - g.rect[3]
                } else {
                    0.0
                };
                (i, dx + dy * 3.0, centre_distance(g))
            })
            .min_by(|a, b| a.1.total_cmp(&b.1).then(a.2.total_cmp(&b.2)))
            .map(|(i, _, _)| i)
    }

    /// The word around glyph `i` as its first and last glyph (double-click).
    pub fn word_at(&self, i: usize) -> Option<(usize, usize)> {
        self.glyphs.get(i)?;
        let blank = |k: usize| self.glyphs.get(k).is_none_or(|g| g.text.trim().is_empty());
        let joined = |k: usize| {
            !self.space_before.get(k).copied().unwrap_or(true)
                && self.line_of.get(k - 1) == self.line_of.get(k)
        };
        let mut first = i;
        while first > 0 && joined(first) && !blank(first - 1) {
            first -= 1;
        }
        let mut last = i;
        while joined(last + 1) && !blank(last + 1) {
            last += 1;
        }
        Some((first, last))
    }

    /// The line around glyph `i` as its first and last glyph (triple-click).
    pub fn line_at(&self, i: usize) -> Option<(usize, usize)> {
        self.glyphs.get(i)?;
        let line = self.line_of.get(i)?;
        let same = |k: usize| self.line_of.get(k) == Some(line);
        let mut first = i;
        while first > 0 && same(first - 1) {
            first -= 1;
        }
        let mut last = i;
        while same(last + 1) {
            last += 1;
        }
        Some((first, last))
    }

    /// Merge the boxes of `range` into one rectangle per line (for highlighting).
    pub fn line_rects(&self, range: Range<usize>) -> Vec<[f32; 4]> {
        self.merged_rects(range)
    }

    pub fn glyph_rects(&self, glyphs: &[usize]) -> Vec<[f32; 4]> {
        self.merged_rects(glyphs.iter().copied())
    }

    fn merged_rects(&self, glyphs: impl IntoIterator<Item = usize>) -> Vec<[f32; 4]> {
        let mut out: Vec<(u32, usize, [f32; 4])> = Vec::new();
        for i in glyphs {
            let (Some(g), Some(&line)) = (self.glyphs.get(i), self.line_of.get(i)) else {
                break;
            };
            match out.last_mut() {
                Some((l, last, r)) if *l == line && last.checked_add(1) == Some(i) => {
                    *last = i;
                    union(r, &g.rect);
                }
                _ => out.push((line, i, g.rect)),
            }
        }
        out.into_iter().map(|(_, _, r)| r).collect()
    }

    pub fn glyphs_in(&self, rect: [f32; 4]) -> Vec<usize> {
        let (x0, x1) = (rect[0].min(rect[2]), rect[0].max(rect[2]));
        let (y0, y1) = (rect[1].min(rect[3]), rect[1].max(rect[3]));
        let inside = |g: &TextGlyph| {
            let (cx, cy) = (
                (g.rect[0] + g.rect[2]) / 2.0,
                (g.rect[1] + g.rect[3]) / 2.0,
            );
            (x0..=x1).contains(&cx) && (y0..=y1).contains(&cy)
        };
        self.glyphs
            .iter()
            .enumerate()
            .filter(|(_, g)| inside(g))
            .map(|(i, _)| i)
            .collect()
    }

    pub fn column_text(&self, glyphs: &[usize]) -> String {
        let mut lines: Vec<(Vec<usize>, [f32; 4])> = Vec::new();
        let mut line_ids: Vec<u32> = Vec::new();
        for &i in glyphs {
            let (Some(g), Some(&line)) = (self.glyphs.get(i), self.line_of.get(i)) else {
                continue;
            };
            match (lines.last_mut(), line_ids.last()) {
                (Some((members, bb)), Some(&l)) if l == line => {
                    members.push(i);
                    union(bb, &g.rect);
                }
                _ => {
                    lines.push((vec![i], g.rect));
                    line_ids.push(line);
                }
            }
        }
        let vertical = glyphs
            .iter()
            .any(|&i| self.glyphs.get(i).is_some_and(|g| g.direction[1].abs() > WORD_GAP));
        let piece = |members: &[usize]| {
            let mut s = String::new();
            let mut prev: Option<usize> = None;
            for &i in members {
                let Some(g) = self.glyphs.get(i) else { continue };
                let gap = self.space_before.get(i).copied().unwrap_or(false)
                    || prev.and_then(|p| p.checked_add(1)) != Some(i);
                if prev.is_some() && gap {
                    s.push(' ');
                }
                s.push_str(&g.text);
                prev = Some(i);
            }
            s
        };
        if vertical {
            return lines
                .iter()
                .map(|(members, _)| piece(members))
                .collect::<Vec<_>>()
                .join("\n");
        }
        let mut order: Vec<usize> = (0..lines.len()).collect();
        order.sort_by(|a, b| {
            let cy = |k: usize| lines.get(k).map_or(0.0, |(_, bb)| (bb[1] + bb[3]) / 2.0);
            cy(*a).total_cmp(&cy(*b))
        });
        let mut rows: Vec<(f32, f32, Vec<usize>)> = Vec::new();
        for k in order {
            let Some((_, bb)) = lines.get(k) else { continue };
            let cy = (bb[1] + bb[3]) / 2.0;
            match rows.last_mut() {
                Some((top, bottom, members)) if cy >= *top && cy <= *bottom => members.push(k),
                _ => rows.push((bb[1], bb[3], vec![k])),
            }
        }
        let rtl = |members: &[usize]| {
            members
                .iter()
                .any(|&i| self.glyphs.get(i).is_some_and(|g| g.text.chars().any(is_rtl)))
        };
        let mut out = Vec::with_capacity(rows.len());
        for (_, _, mut members) in rows {
            let right_to_left = members
                .iter()
                .all(|&k| lines.get(k).is_some_and(|(m, _)| rtl(m)));
            members.sort_by(|a, b| {
                let x = |k: usize| lines.get(k).map_or(0.0, |(_, bb)| bb[0]);
                if right_to_left {
                    x(*b).total_cmp(&x(*a))
                } else {
                    x(*a).total_cmp(&x(*b))
                }
            });
            let cells: Vec<String> = members
                .iter()
                .filter_map(|&k| lines.get(k))
                .map(|(m, _)| piece(m))
                .collect();
            out.push(cells.join("\t"));
        }
        out.join("\n")
    }

    pub fn find(&self, needle: &str) -> Vec<Range<usize>> {
        self.find_opts(needle, false, false)
    }

    pub fn find_opts(
        &self,
        needle: &str,
        case_sensitive: bool,
        whole_words: bool,
    ) -> Vec<Range<usize>> {
        self.find_opts_limited(needle, case_sensitive, whole_words, usize::MAX)
    }

    pub fn find_opts_limited(
        &self,
        needle: &str,
        case_sensitive: bool,
        whole_words: bool,
        limit: usize,
    ) -> Vec<Range<usize>> {
        search::find(self, needle, case_sensitive, whole_words, limit)
    }
}

/// A text selection on one page.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Selection {
    pub page: u32,
    pub span: SelectionSpan,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SelectionSpan {
    /// Reading order, between two glyph indices.
    Run { anchor: usize, head: usize },
    /// Column select: the glyphs inside a rectangle in page view space.
    Column { rect: [f32; 4] },
}

impl Selection {
    pub fn run(page: u32, anchor: usize, head: usize) -> Self {
        Self {
            page,
            span: SelectionSpan::Run { anchor, head },
        }
    }

    pub fn column(page: u32, rect: [f32; 4]) -> Self {
        Self {
            page,
            span: SelectionSpan::Column { rect },
        }
    }

    pub fn range(anchor: usize, head: usize) -> Range<usize> {
        anchor.min(head)..anchor.max(head).saturating_add(1)
    }

    pub fn rects(&self, text: &PdfPageText) -> Vec<[f32; 4]> {
        match self.span {
            SelectionSpan::Run { anchor, head } => text.line_rects(Self::range(anchor, head)),
            SelectionSpan::Column { rect } => text.glyph_rects(&text.glyphs_in(rect)),
        }
    }

    pub fn text(&self, text: &PdfPageText) -> String {
        match self.span {
            SelectionSpan::Run { anchor, head } => text.text_of(Self::range(anchor, head)),
            SelectionSpan::Column { rect } => text.column_text(&text.glyphs_in(rect)),
        }
    }
}

pub fn click_unit(text: &PdfPageText, clicks: u32, a: usize) -> Option<(usize, usize)> {
    match clicks {
        2 => text.word_at(a),
        3 => text.line_at(a),
        _ => text.glyphs.len().checked_sub(1).map(|last| (0, last)),
    }
}

/// Extract rich layout and glyphs from a PDF page (1-based index).
pub fn extract_page_layout(
    doc: &crate::loader::PdfDocument,
    page_num: u32,
) -> crate::error::Result<PdfPageText> {
    if page_num == 0 || page_num > doc.page_count() {
        return Err(crate::error::PdfError::PageOutOfRange {
            requested: page_num,
            total: doc.page_count(),
        });
    }

    if let Some(hayro_pdf) = doc.hayro_pdf() {
        let settings = hayro::hayro_interpret::InterpreterSettings::default();
        if let Some(mut pt) = device::extract_page(hayro_pdf, (page_num - 1) as usize, &settings) {
            pt.page = page_num;
            return Ok(pt);
        }
    }

    Ok(PdfPageText {
        page: page_num,
        glyphs: Vec::new(),
        line_of: Vec::new(),
        space_before: Vec::new(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dummy_glyph(text: &str, x0: f32, y0: f32, x1: f32, y1: f32) -> TextGlyph {
        TextGlyph {
            text: text.to_string(),
            rect: [x0, y0, x1, y1],
            quad: [
                [x0, y0],
                [x1, y0],
                [x1, y1],
                [x0, y1],
            ],
            direction: [1.0, 0.0],
        }
    }

    #[test]
    fn test_text_selection_and_copy() {
        let glyphs = vec![
            dummy_glyph("H", 10.0, 10.0, 20.0, 25.0),
            dummy_glyph("e", 20.0, 10.0, 30.0, 25.0),
            dummy_glyph("l", 30.0, 10.0, 40.0, 25.0),
            dummy_glyph("l", 40.0, 10.0, 50.0, 25.0),
            dummy_glyph("o", 50.0, 10.0, 60.0, 25.0),
            dummy_glyph("W", 70.0, 10.0, 80.0, 25.0),
            dummy_glyph("o", 80.0, 10.0, 90.0, 25.0),
            dummy_glyph("r", 90.0, 10.0, 100.0, 25.0),
            dummy_glyph("l", 100.0, 10.0, 110.0, 25.0),
            dummy_glyph("d", 110.0, 10.0, 120.0, 25.0),
            // Line 2
            dummy_glyph("P", 10.0, 35.0, 20.0, 50.0),
            dummy_glyph("D", 20.0, 35.0, 30.0, 50.0),
            dummy_glyph("F", 30.0, 35.0, 40.0, 50.0),
        ];

        let line_of = vec![
            0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
            1, 1, 1,
        ];
        let space_before = vec![
            false, false, false, false, false, true, false, false, false, false,
            false, false, false,
        ];

        let page_text = PdfPageText {
            page: 1,
            glyphs,
            line_of,
            space_before,
        };

        // 1. Plain text extraction
        assert_eq!(page_text.plain_text(), "Hello World\nPDF");

        // 2. Nearest glyph hit-testing
        assert_eq!(page_text.nearest(15.0, 15.0), Some(0)); // 'H'
        assert_eq!(page_text.nearest(55.0, 15.0), Some(4)); // 'o'
        assert_eq!(page_text.nearest(75.0, 15.0), Some(5)); // 'W'
        assert_eq!(page_text.nearest(25.0, 40.0), Some(11)); // 'D'

        // 3. Double-click word selection
        let word_hello = click_unit(&page_text, 2, 2); // on first 'l'
        assert_eq!(word_hello, Some((0, 4))); // 0..=4 is "Hello"
        let sel_hello = Selection::run(1, 0, 4);
        assert_eq!(sel_hello.text(&page_text), "Hello");

        let word_world = click_unit(&page_text, 2, 7); // on 'r'
        assert_eq!(word_world, Some((5, 9))); // 5..=9 is "World"
        let sel_world = Selection::run(1, 5, 9);
        assert_eq!(sel_world.text(&page_text), "World");

        // 4. Triple-click line selection
        let line_1 = click_unit(&page_text, 3, 3);
        assert_eq!(line_1, Some((0, 9)));
        let sel_line_1 = Selection::run(1, 0, 9);
        assert_eq!(sel_line_1.text(&page_text), "Hello World");

        // 5. Line rectangles for visual highlight
        let rects = sel_hello.rects(&page_text);
        assert_eq!(rects.len(), 1);
        assert_eq!(rects[0], [10.0, 10.0, 60.0, 25.0]);

        // Selection spanning two lines
        let sel_multi = Selection::run(1, 5, 12);
        assert_eq!(sel_multi.text(&page_text), "World\nPDF");
        let multi_rects = sel_multi.rects(&page_text);
        assert_eq!(multi_rects.len(), 2);
        assert_eq!(multi_rects[0], [70.0, 10.0, 120.0, 25.0]);
        assert_eq!(multi_rects[1], [10.0, 35.0, 40.0, 50.0]);
    }
}
