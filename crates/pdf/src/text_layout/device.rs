use std::collections::HashMap;

use hayro::hayro_interpret::font::Glyph;
use hayro::hayro_interpret::hayro_syntax::Pdf;
use hayro::hayro_interpret::{
    interpret_page, BlendMode, ClipPath, Context, Device, GlyphDrawMode, Image, InterpreterCache,
    InterpreterSettings, Paint, PathDrawMode, SoftMask, TransformExt,
};
use kurbo::{Affine, BezPath, Rect, Shape};

use super::layout::{
    along_baseline, arrange_flow, compatible, continues, from_upright, to_upright, unrolled, Flow,
};
use super::{PdfPageText, TextFilter, TextGlyph};

pub(super) const DIRECTION_TOLERANCE: f64 = WORD_GAP as f64;
pub const WORD_GAP: f32 = 0.15;
pub(super) type Drawn = (usize, [f64; 2], TextGlyph);

pub(super) struct TextDevice {
    pub(super) glyphs: Vec<Drawn>,
    depth: usize,
    actual: Option<(usize, String, Vec<Drawn>)>,
    pub(super) replaced: Vec<Replaced>,
    page: Rect,
    filter: TextFilter,
    excluded_depth: Option<usize>,
    actual_filtered: bool,
    actual_cropped: bool,
    partial_replacement: bool,
}

pub(super) struct Replaced {
    pub(super) at: Option<usize>,
    pub(super) text: String,
    pub(super) originals: Vec<(String, [f32; 4])>,
}

const CELL: f32 = 8.0;
const MAX_CELLS: i64 = 4096;
const MAX_REDRAW_WORK: usize = 1 << 22;
pub(super) const MAX_REDRAW_TEXT: usize = 1 << 22;

fn cell(v: f32) -> i64 {
    (v / CELL).floor() as i64
}

fn redraw_tolerance(rect: &[f32; 4]) -> f32 {
    0.2 * (rect[3] - rect[1]).max(0.1)
}

fn decode_pdf_text(bytes: &[u8]) -> String {
    match bytes {
        [0xFE, 0xFF, rest @ ..] => {
            let units: Vec<u16> = rest
                .chunks_exact(2)
                .map(|c| u16::from_be_bytes([c[0], c[1]]))
                .collect();
            String::from_utf16_lossy(&units)
        }
        [0xEF, 0xBB, 0xBF, rest @ ..] => String::from_utf8_lossy(rest).into_owned(),
        b => match std::str::from_utf8(b) {
            Ok(utf8) if !b.is_ascii() => utf8.to_owned(),
            _ => b.iter().map(|&c| c as char).collect(),
        },
    }
}

fn merge(drawn: &[Drawn], text: String) -> Option<Drawn> {
    let first = drawn.first()?;
    let (quarter, u) = (first.0, first.1);
    let n = [-u[1], u[0]];
    let along = |p: &[f32; 2]| f64::from(p[0]) * u[0] + f64::from(p[1]) * u[1];
    let across = |p: &[f32; 2]| f64::from(p[0]) * n[0] + f64::from(p[1]) * n[1];
    let height = across(&first.2.quad[0]) - across(&first.2.quad[3]);
    let (mut s0, mut s1, mut t0, mut t1) = (
        f64::INFINITY,
        f64::NEG_INFINITY,
        f64::INFINITY,
        f64::NEG_INFINITY,
    );
    for p in drawn.iter().flat_map(|d| d.2.quad.iter()) {
        (s0, s1) = (s0.min(along(p)), s1.max(along(p)));
        (t0, t1) = (t0.min(across(p)), t1.max(across(p)));
    }
    let one_line = drawn.iter().all(|d| compatible(u, d.1)) && t1 - t0 <= 2.0 * height.abs();
    if !(one_line && s0.is_finite() && s1.is_finite() && t0.is_finite() && t1.is_finite()) {
        return None;
    }
    let (near, far) = if height >= 0.0 { (t1, t0) } else { (t0, t1) };
    let point = |s: f64, t: f64| [(s * u[0] + t * n[0]) as f32, (s * u[1] + t * n[1]) as f32];
    let quad = [
        point(s0, near),
        point(s1, near),
        point(s1, far),
        point(s0, far),
    ];
    let rect = quad.iter().fold(
        [
            f32::INFINITY,
            f32::INFINITY,
            f32::NEG_INFINITY,
            f32::NEG_INFINITY,
        ],
        |r, p| {
            [
                r[0].min(p[0]),
                r[1].min(p[1]),
                r[2].max(p[0]),
                r[3].max(p[1]),
            ]
        },
    );
    Some((
        quarter,
        u,
        TextGlyph {
            text,
            rect,
            quad,
            direction: first.2.direction,
        },
    ))
}

impl TextDevice {
    pub(super) fn new() -> Self {
        TextDevice {
            glyphs: Vec::new(),
            depth: 0,
            actual: None,
            replaced: Vec::new(),
            page: Rect::new(
                f64::NEG_INFINITY,
                f64::NEG_INFINITY,
                f64::INFINITY,
                f64::INFINITY,
            ),
            filter: TextFilter::default(),
            excluded_depth: None,
            actual_filtered: false,
            actual_cropped: false,
            partial_replacement: false,
        }
    }

    fn end_actual_text(&mut self) {
        let Some((_, text, drawn)) = self.actual.take() else {
            return;
        };
        let cropped = std::mem::take(&mut self.actual_cropped);
        if std::mem::take(&mut self.actual_filtered) {
            self.partial_replacement |= !drawn.is_empty();
            return;
        }
        if cropped {
            self.glyphs.extend(
                drawn
                    .into_iter()
                    .filter(|d| !d.2.text.chars().all(|c| c.is_control())),
            );
            return;
        }
        let Some(glyph) = merge(&drawn, text.clone()) else {
            self.glyphs.extend(
                drawn
                    .into_iter()
                    .filter(|d| !d.2.text.chars().all(char::is_control)),
            );
            return;
        };
        let originals = drawn
            .iter()
            .filter(|d| !d.2.text.chars().all(char::is_control))
            .map(|d| (d.2.text.clone(), d.2.rect))
            .collect();
        let at = if text.chars().all(char::is_control) {
            None
        } else {
            self.glyphs.push(glyph);
            Some(self.glyphs.len() - 1)
        };
        self.replaced.push(Replaced {
            at,
            text,
            originals,
        });
    }

    pub(super) fn finish(&mut self) {
        self.end_actual_text();
        if self.replaced.is_empty() {
            return;
        }
        let mut taken = vec![false; self.glyphs.len()];
        for at in self.replaced.iter().filter_map(|r| r.at) {
            if let Some(t) = taken.get_mut(at) {
                *t = true;
            }
        }
        let mut grid: HashMap<(i64, i64), Vec<usize>> = HashMap::new();
        for (i, g) in self.glyphs.iter().enumerate() {
            if !taken.get(i).copied().unwrap_or(true) {
                grid.entry((cell(g.2.rect[0]), cell(g.2.rect[1])))
                    .or_default()
                    .push(i);
            }
        }
        let mut redraws: Vec<(std::ops::Range<usize>, usize)> = Vec::new();
        let mut budget = MAX_REDRAW_WORK;
        'replacements: for (k, r) in self.replaced.iter().enumerate() {
            let Some((_, rect)) = r.originals.first() else {
                continue;
            };
            let tol = redraw_tolerance(rect);
            let (x0, x1, y0, y1) = (
                cell(rect[0] - tol),
                cell(rect[0] + tol),
                cell(rect[1] - tol),
                cell(rect[1] + tol),
            );
            if x1
                .saturating_sub(x0)
                .saturating_add(1)
                .saturating_mul(y1.saturating_sub(y0).saturating_add(1))
                > MAX_CELLS
            {
                continue;
            }
            let candidate_cost = r.originals.len().saturating_mul(2).saturating_add(1);
            for key in (x0..=x1).flat_map(|x| (y0..=y1).map(move |y| (x, y))) {
                let Some(rest) = budget.checked_sub(1) else {
                    break 'replacements;
                };
                budget = rest;
                for &i in grid.get(&key).map_or(&[][..], Vec::as_slice) {
                    let Some(rest) = budget.checked_sub(candidate_cost) else {
                        break 'replacements;
                    };
                    budget = rest;
                    let Some(range) = i.checked_add(r.originals.len()).map(|end| i..end) else {
                        continue;
                    };
                    let Some(run) = self.glyphs.get(range.clone()) else {
                        continue;
                    };
                    let free = taken
                        .get(range.clone())
                        .is_some_and(|t| t.iter().all(|t| !t));
                    let same = run.iter().zip(&r.originals).all(|(g, (text, o))| {
                        let tol = redraw_tolerance(o);
                        g.2.text == *text
                            && (g.2.rect[0] - o[0]).abs() < tol
                            && (g.2.rect[1] - o[1]).abs() < tol
                    });
                    if free && same {
                        if let Some(t) = taken.get_mut(range.clone()) {
                            t.fill(true);
                        }
                        redraws.push((range, k));
                    }
                }
            }
        }
        if redraws.is_empty() {
            return;
        }
        redraws.sort_by_key(|(range, _)| range.start);
        let glyphs = std::mem::take(&mut self.glyphs);
        let mut redraws = redraws.into_iter().peekable();
        let mut text_left = MAX_REDRAW_TEXT;
        let mut i = 0;
        while let Some(g) = glyphs.get(i) {
            let Some((range, k)) = redraws.next_if(|(range, _)| range.start == i) else {
                self.glyphs.push(g.clone());
                i += 1;
                continue;
            };
            let run = glyphs.get(range.clone()).unwrap_or_default();
            let replacement = self.replaced.get(k).map_or("", |r| r.text.as_str());
            let Some(left) = text_left.checked_sub(replacement.len()) else {
                self.glyphs.extend_from_slice(run);
                i = range.end.max(i + 1);
                continue;
            };
            text_left = left;
            let text = replacement.to_owned();
            if !text.chars().all(char::is_control) {
                match merge(run, text) {
                    Some(glyph) => self.glyphs.push(glyph),
                    None => self.glyphs.extend_from_slice(run),
                }
            }
            i = range.end.max(i + 1);
        }
    }
}

fn text_debug() -> bool {
    static DEBUG: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *DEBUG.get_or_init(|| std::env::var_os("PHOTONIX_PDF_TEXT_DEBUG").is_some())
}

impl<'a> Device<'a> for TextDevice {
    fn set_soft_mask(&mut self, _: Option<SoftMask<'a>>) {}
    fn set_blend_mode(&mut self, _: BlendMode) {}
    fn draw_path(&mut self, _: &BezPath, _: Affine, _: &Paint<'a>, _: &PathDrawMode) {}
    fn push_clip_path(&mut self, _: &ClipPath) {}
    fn push_transparency_group(&mut self, _: f32, _: Option<SoftMask<'a>>, _: BlendMode) {}
    fn draw_glyph(
        &mut self,
        glyph: &Glyph<'a>,
        transform: Affine,
        glyph_transform: Affine,
        _: &Paint<'a>,
        mode: &GlyphDrawMode,
    ) {
        if self.excluded_depth.is_some()
            || (self.filter.images && matches!(mode, GlyphDrawMode::Invisible))
        {
            self.actual_filtered |= self.actual.is_some();
            return;
        }
        let replaced = self.actual.is_some();
        let text = match glyph.as_unicode() {
            Some(hayro::hayro_interpret::hayro_cmap::BfString::Char(c)) => c.to_string(),
            Some(hayro::hayro_interpret::hayro_cmap::BfString::String(s)) => s,
            None if replaced => String::new(),
            None => {
                if text_debug() {
                    eprintln!(
                        "NOUNICODE {} {:?}",
                        if matches!(glyph, Glyph::Type3(_)) {
                            "t3"
                        } else {
                            "ol"
                        },
                        (transform * glyph_transform).as_coeffs()
                    );
                }
                return;
            }
        };
        if !replaced && text.chars().all(char::is_control) {
            return;
        }
        let t = transform * glyph_transform;
        if text_debug() {
            let kind = if matches!(glyph, Glyph::Type3(_)) {
                "t3"
            } else {
                "ol"
            };
            eprintln!(
                "{kind} {text:?} transform={:?} glyph_transform={:?}",
                transform.as_coeffs(),
                glyph_transform.as_coeffs()
            );
        }
        let advance = match glyph {
            Glyph::Outline(g) => g
                .advance_width()
                .filter(|a| *a > 0.0)
                .map(f64::from)
                .unwrap_or_else(|| g.outline().bounding_box().width().max(500.0)),
            Glyph::Type3(g) => g
                .advance_width()
                .filter(|a| a.is_finite() && *a > 0.0)
                .map(f64::from)
                .unwrap_or(600.0),
        };
        let coefficients = t.as_coeffs();
        let (dx, dy) = if matches!(glyph, Glyph::Outline(g) if g.is_vertical()) {
            (-coefficients[2], -coefficients[3])
        } else {
            (coefficients[0], coefficients[1])
        };
        let dir = if dx.abs() >= dy.abs() {
            if dx >= 0.0 {
                0
            } else {
                2
            }
        } else if dy > 0.0 {
            1
        } else {
            3
        };
        let em = Rect::new(0.0, -200.0, advance, 800.0);
        let corners = if matches!(glyph, Glyph::Outline(g) if g.is_vertical()) {
            [(em.x0, em.y1), (em.x0, em.y0), (em.x1, em.y0), (em.x1, em.y1)]
        } else {
            [(em.x0, em.y0), (em.x1, em.y0), (em.x1, em.y1), (em.x0, em.y1)]
        }
        .map(|(x, y)| t * kurbo::Point::new(x, y));
        let b = corners.iter().fold(
            Rect::new(
                f64::INFINITY,
                f64::INFINITY,
                f64::NEG_INFINITY,
                f64::NEG_INFINITY,
            ),
            |b, p| Rect::new(b.x0.min(p.x), b.y0.min(p.y), b.x1.max(p.x), b.y1.max(p.y)),
        );
        let outside_crop = b.x0.max(self.page.x0) >= b.x1.min(self.page.x1)
            || b.y0.max(self.page.y0) >= b.y1.min(self.page.y1);
        if !(b.x0.is_finite() && b.y0.is_finite() && b.x1.is_finite() && b.y1.is_finite())
            || b.width() > 10_000.0
            || b.height() > 10_000.0
            || outside_crop
        {
            self.actual_cropped |= replaced && outside_crop;
            return;
        }
        let length = dx.hypot(dy);
        let direction = if length.is_finite() && length > 0.0 {
            [dx / length, dy / length]
        } else {
            [1.0, 0.0]
        };
        let glyph = TextGlyph {
            text,
            rect: [b.x0 as f32, b.y0 as f32, b.x1 as f32, b.y1 as f32],
            quad: corners.map(|p| [p.x as f32, p.y as f32]),
            direction: direction.map(|d| d as f32),
        };
        match &mut self.actual {
            Some((_, _, drawn)) => drawn.push((dir, direction, glyph)),
            None => self.glyphs.push((dir, direction, glyph)),
        }
    }
    fn draw_image(&mut self, _: Image<'a, '_>, _: Affine) {}
    fn pop_clip_path(&mut self) {}
    fn pop_transparency_group(&mut self) {}
    fn begin_marked_content(&mut self, tag: &[u8], mcid: Option<i32>) {
        self.depth = self.depth.saturating_add(1);
        if self.excluded_depth.is_none() && self.filter.excludes(tag, mcid) {
            self.excluded_depth = Some(self.depth);
        }
    }
    fn actual_text(&mut self, text: &[u8]) {
        if self.actual.is_none() && self.excluded_depth.is_none() {
            self.actual = Some((self.depth, decode_pdf_text(text), Vec::new()));
        }
    }
    fn end_marked_content(&mut self) {
        if self
            .actual
            .as_ref()
            .is_some_and(|(depth, _, _)| *depth == self.depth)
        {
            self.end_actual_text();
        }
        if self.excluded_depth == Some(self.depth) {
            self.excluded_depth = None;
        }
        self.depth = self.depth.saturating_sub(1);
    }
}

pub fn extract_page(
    pdf: &Pdf,
    page: usize,
    settings: &InterpreterSettings,
) -> Option<PdfPageText> {
    extract_page_filtered(pdf, page, settings, TextFilter::default()).ok()
}

pub fn extract_page_filtered(
    pdf: &Pdf,
    page: usize,
    settings: &InterpreterSettings,
    filter: TextFilter,
) -> Result<PdfPageText, String> {
    let pages = pdf.pages();
    let p = pages.get(page).ok_or("the page could not be read")?;
    let (w, h) = p.render_dimensions();
    let cache = InterpreterCache::new();
    let settings = settings.clone();
    let initial = p.initial_transform(true).to_kurbo();
    let c = p.intersected_crop_box();
    let mut ctx = Context::new(
        initial,
        Rect::new(0.0, 0.0, f64::from(w), f64::from(h)),
        &cache,
        p.xref(),
        settings,
    );
    let mut dev = TextDevice::new();
    dev.page = initial.transform_rect_bbox(Rect::new(c.x0, c.y0, c.x1, c.y1));
    dev.filter = filter;
    interpret_page(p, &mut ctx, &mut dev);
    dev.finish();
    if dev.partial_replacement {
        return Err(
            "a replacement text span mixes included and excluded content; disable the exclusions to count this page"
                .into(),
        );
    }
    let glyphs = dev.glyphs;
    let turned = |u: [f64; 2]| u[0].abs().min(u[1].abs()) > DIRECTION_TOLERANCE;
    let mut in_curve = vec![false; glyphs.len()];
    let mut curves: Vec<Vec<usize>> = Vec::new();
    let mut straight: Vec<([f64; 2], Vec<usize>)> = Vec::new();
    let mut start = 0;
    for end in 1..=glyphs.len() {
        if end < glyphs.len() && continues(&glyphs[end - 1], &glyphs[end]) {
            continue;
        }
        let run = &glyphs[start..end];
        if run.iter().any(|g| turned(g.1)) && run.iter().any(|g| !compatible(run[0].1, g.1)) {
            in_curve[start..end].fill(true);
            curves.push((start..end).collect());
        }
        start = end;
    }
    let mut quarters: [Vec<usize>; 4] = Default::default();
    for (i, (quarter, u, _)) in glyphs.iter().enumerate() {
        if in_curve[i] {
            continue;
        }
        if !turned(*u) {
            if let Some(q) = quarters.get_mut(*quarter) {
                q.push(i);
            }
        } else if let Some((_, ids)) = straight.iter_mut().find(|(d, _)| compatible(*d, *u)) {
            ids.push(i);
        } else {
            straight.push((*u, vec![i]));
        }
    }
    let upright = |quarters: [Vec<usize>; 4]| {
        let mut flows: Vec<Flow> = quarters
            .into_iter()
            .enumerate()
            .filter(|(_, ids)| !ids.is_empty())
            .map(|(quarter, ids)| {
                let rects = ids
                    .iter()
                    .map(|&i| to_upright(glyphs[i].2.rect, quarter as u8, w, h))
                    .collect();
                arrange_flow(&glyphs, ids, rects, Some(quarter as u8))
            })
            .collect();
        flows.sort_by(|a, b| a.top.total_cmp(&b.top));
        flows
    };
    let flows = upright(quarters);
    let mut extra: Vec<Flow> = curves
        .into_iter()
        .map(|ids| (None, ids))
        .chain(straight.into_iter().map(|(u, ids)| (Some(u), ids)))
        .map(|(u, ids)| {
            let rects = match u {
                Some(u) => ids
                    .iter()
                    .map(|&i| along_baseline(&glyphs[i].2.quad, u).map(|c| c as f32))
                    .collect(),
                None => unrolled(ids.iter().map(|&i| &glyphs[i])),
            };
            arrange_flow(&glyphs, ids, rects, None)
        })
        .collect();
    let mut rank = Vec::new();
    if !extra.is_empty() {
        rank = vec![usize::MAX; glyphs.len()];
        let mut nearest: [Vec<usize>; 4] = Default::default();
        for (i, g) in glyphs.iter().enumerate() {
            if let Some(q) = nearest.get_mut(g.0) {
                q.push(i);
            }
        }
        for (r, i) in upright(nearest).into_iter().flat_map(|f| f.ids).enumerate() {
            rank[i] = r;
        }
    }
    let first = |ids: &[usize]| {
        ids.iter()
            .filter_map(|&i| rank.get(i).copied())
            .min()
            .unwrap_or(usize::MAX)
    };
    extra.sort_by_key(|f| first(&f.ids));
    let mut extra = extra.into_iter().peekable();
    let mut slots: Vec<Option<TextGlyph>> = glyphs.into_iter().map(|g| Some(g.2)).collect();
    let mut text = PdfPageText::default();
    let mut emit = |text: &mut PdfPageText,
                    ids: &[usize],
                    line_of: &[u32],
                    space_before: &[bool],
                    quarter: Option<u8>| {
        let offset = text.line_of.last().map_or(0, |line| line.saturating_add(1));
        for ((&i, &line), &space) in ids.iter().zip(line_of).zip(space_before) {
            let Some(mut g) = slots.get_mut(i).and_then(Option::take) else {
                continue;
            };
            if let Some(quarter) = quarter {
                g.rect = from_upright(to_upright(g.rect, quarter, w, h), quarter, w, h);
            }
            text.glyphs.push(g);
            text.line_of.push(line.saturating_add(offset));
            text.space_before.push(space);
        }
    };
    for flow in flows {
        let mut k = 0;
        while k < flow.ids.len() {
            let line = flow.line_of[k];
            let end = flow.line_of[k..]
                .iter()
                .position(|l| *l != line)
                .map_or(flow.ids.len(), |n| k + n);
            let before = first(&flow.ids[k..end]);
            while let Some(f) = extra.next_if(|f| first(&f.ids) < before) {
                emit(&mut text, &f.ids, &f.line_of, &f.space_before, None);
            }
            emit(
                &mut text,
                &flow.ids[k..end],
                &vec![0; end - k],
                &flow.space_before[k..end],
                flow.quarter,
            );
            k = end;
        }
    }
    for f in extra {
        emit(&mut text, &f.ids, &f.line_of, &f.space_before, None);
    }
    Ok(text)
}
