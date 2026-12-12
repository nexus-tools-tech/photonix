use std::ops::Range;

use memchr::memchr2_iter;
use regex::RegexBuilder;

use crate::offset::{line_column_at_byte, line_text_at, LineIndex};
use crate::options::{effective_query, SearchMode, SearchOptions, MAX_QUERY_LEN};
use crate::session::LineMatch;
use crate::workspace::DEFAULT_MAX_MATCHES;

fn log_regex_compile_fail(query: &str, err: &regex::Error) {
    tracing::error!(
        target: "search",
        op = "search.find",
        phase = "fail",
        reason = "regex_compile",
        error = %err,
        query_len = query.len(),
        "regex compile failed"
    );
}

#[derive(Debug, Clone)]
pub struct FindOptions {
    pub query: String,
    pub regex: bool,
    pub case_sensitive: bool,
}

impl From<&SearchOptions> for FindOptions {
    fn from(opts: &SearchOptions) -> Self {
        Self {
            query: effective_query(opts),
            regex: opts.mode == SearchMode::Regex,
            case_sensitive: opts.case_sensitive,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FindMatch {
    pub start: usize,
    pub end: usize,
}

#[derive(Debug, Clone, Copy)]
pub enum ReplaceMode {
    Selection,
    All,
}

struct SearchContext<'a> {
    text: &'a str,
    needle: String,
    regex: bool,
    case_sensitive: bool,
    whole_word: bool,
    regex_dot_matches_newline: bool,
    search_range: Range<usize>,
}

fn is_cjk(c: char) -> bool {
    matches!(c,
        '\u{4e00}'..='\u{9fff}'
        | '\u{3400}'..='\u{4dbf}'
        | '\u{20000}'..='\u{2a6df}'
        | '\u{3040}'..='\u{309f}'
        | '\u{30a0}'..='\u{30ff}'
        | '\u{ac00}'..='\u{d7af}'
    )
}

fn is_word_char(c: char) -> bool {
    (c.is_alphanumeric() || c == '_') && !is_cjk(c)
}

fn is_boundary_transition(adjacent: Option<char>, current: Option<char>) -> bool {
    match (adjacent, current) {
        (None, _) => true,
        (_, None) => true,
        (Some(adj), Some(cur)) => {
            if is_word_char(adj) && is_word_char(cur) {
                return false;
            }
            if (is_word_char(adj) && is_cjk(cur)) || (is_cjk(adj) && is_word_char(cur)) {
                return true;
            }
            if is_cjk(adj) && is_cjk(cur) {
                return false;
            }
            true
        }
    }
}

impl<'a> SearchContext<'a> {
    fn from_options(
        text: &'a str,
        opts: &SearchOptions,
        range: Option<Range<usize>>,
    ) -> Option<Self> {
        if opts.query.len() > MAX_QUERY_LEN {
            return None;
        }
        let needle = effective_query(opts);
        if needle.is_empty() || needle.len() > MAX_QUERY_LEN {
            return None;
        }
        let r = range.unwrap_or(0..text.len());
        let start = align_char_boundary(text, r.start.min(text.len()));
        let end = align_char_boundary(text, r.end.min(text.len()));
        if start >= end {
            return None;
        }
        let search_range = start..end;
        Some(Self {
            text,
            needle,
            regex: opts.mode == SearchMode::Regex,
            case_sensitive: opts.case_sensitive,
            whole_word: opts.whole_word,
            regex_dot_matches_newline: opts.regex_dot_matches_newline,
            search_range,
        })
    }

    fn is_word_boundary(&self, start: usize, end: usize) -> bool {
        if !self.whole_word {
            return true;
        }
        if start > end
            || end > self.text.len()
            || !self.text.is_char_boundary(start)
            || !self.text.is_char_boundary(end)
        {
            return false;
        }
        let before = if start == 0 {
            None
        } else {
            self.text[..start].chars().next_back()
        };
        let after = self.text[end..].chars().next();
        let match_first = self.text[start..end].chars().next();
        let match_last = self.text[start..end].chars().next_back();

        is_boundary_transition(before, match_first) && is_boundary_transition(after, match_last)
    }

    /// First match in `range` without scanning the rest of the document for later hits.
    fn find_first_in(&self, range: Range<usize>) -> Option<FindMatch> {
        if range.is_empty() {
            return None;
        }
        let start = align_char_boundary(self.text, range.start.min(self.text.len()));
        let end = align_char_boundary(self.text, range.end.min(self.text.len()));
        if start >= end {
            return None;
        }
        let slice = &self.text[start..end];
        let base = start;
        if self.regex {
            let mut builder = RegexBuilder::new(&self.needle);
            builder
                .case_insensitive(!self.case_sensitive)
                .dot_matches_new_line(self.regex_dot_matches_newline);
            let re = match builder.build() {
                Ok(re) => re,
                Err(e) => {
                    log_regex_compile_fail(&self.needle, &e);
                    return None;
                }
            };
            let mut start = 0usize;
            while start <= slice.len() {
                let m = re.find_at(slice, start)?;
                let abs_start = base + m.start();
                let abs_end = base + m.end();
                if self.is_word_boundary(abs_start, abs_end) {
                    return Some(FindMatch {
                        start: abs_start,
                        end: abs_end,
                    });
                }
                start = advance_one_char(slice, m.start());
            }
            return None;
        }

        let mut pos = 0usize;
        while pos <= slice.len() {
            let Some(idx) = find_literal_in(slice, &self.needle, self.case_sensitive, pos) else {
                break;
            };
            let abs_start = base + idx;
            let abs_end = abs_start + self.needle.len();
            if self.is_word_boundary(abs_start, abs_end) {
                return Some(FindMatch {
                    start: abs_start,
                    end: abs_end,
                });
            }
            pos = advance_one_char(slice, idx);
        }
        None
    }

    /// Last match in `range` (used for backward find).
    fn find_last_in(&self, range: Range<usize>) -> Option<FindMatch> {
        if range.is_empty() {
            return None;
        }
        let start = align_char_boundary(self.text, range.start.min(self.text.len()));
        let end = align_char_boundary(self.text, range.end.min(self.text.len()));
        if start >= end {
            return None;
        }
        let slice = &self.text[start..end];
        let base = start;
        if self.regex {
            let mut builder = RegexBuilder::new(&self.needle);
            builder
                .case_insensitive(!self.case_sensitive)
                .dot_matches_new_line(self.regex_dot_matches_newline);
            let re = match builder.build() {
                Ok(re) => re,
                Err(e) => {
                    log_regex_compile_fail(&self.needle, &e);
                    return None;
                }
            };
            let mut last = None;
            for m in re.find_iter(slice) {
                let abs_start = base + m.start();
                let abs_end = base + m.end();
                if self.is_word_boundary(abs_start, abs_end) {
                    last = Some(FindMatch {
                        start: abs_start,
                        end: abs_end,
                    });
                }
            }
            return last;
        }

        let mut last = None;
        let mut pos = 0usize;
        while pos <= slice.len() {
            let Some(idx) = find_literal_in(slice, &self.needle, self.case_sensitive, pos) else {
                break;
            };
            let abs_start = base + idx;
            let abs_end = abs_start + self.needle.len();
            if self.is_word_boundary(abs_start, abs_end) {
                last = Some(FindMatch {
                    start: abs_start,
                    end: abs_end,
                });
            }
            pos = advance_one_char(slice, idx);
        }
        last
    }

    fn collect_matches_limited(&self, max: usize) -> (Vec<FindMatch>, bool) {
        let slice = &self.text[self.search_range.clone()];
        let base = self.search_range.start;
        let mut raw = if self.regex {
            self.regex_matches_limited(slice, base, max)
        } else {
            self.literal_matches_limited(slice, base, max)
        };
        if self.whole_word {
            raw.retain(|m| self.is_word_boundary(m.start, m.end));
        }
        let truncated = raw.len() >= max;
        (raw, truncated)
    }

    fn regex_matches_limited(&self, slice: &str, base: usize, max: usize) -> Vec<FindMatch> {
        let mut builder = RegexBuilder::new(&self.needle);
        builder
            .case_insensitive(!self.case_sensitive)
            .dot_matches_new_line(self.regex_dot_matches_newline);
        let re = match builder.build() {
            Ok(re) => re,
            Err(e) => {
                log_regex_compile_fail(&self.needle, &e);
                return Vec::new();
            }
        };
        let mut out = Vec::new();
        for m in re.find_iter(slice) {
            if out.len() >= max {
                break;
            }
            out.push(FindMatch {
                start: base + m.start(),
                end: base + m.end(),
            });
        }
        out
    }

    fn literal_matches_limited(&self, slice: &str, base: usize, max: usize) -> Vec<FindMatch> {
        let mut out = Vec::new();
        let mut start = 0usize;
        while start <= slice.len() && out.len() < max {
            let Some(idx) = find_literal_in(slice, &self.needle, self.case_sensitive, start) else {
                break;
            };
            let abs = base + idx;
            out.push(FindMatch {
                start: abs,
                end: abs + self.needle.len(),
            });
            start = idx + self.needle.len().max(1);
        }
        out
    }

    fn count_matches_limited_internal(&self, max: usize) -> (usize, bool) {
        let slice = &self.text[self.search_range.clone()];
        let base = self.search_range.start;
        if self.regex {
            return self.regex_count_limited(slice, base, max);
        }
        self.literal_count_limited(slice, base, max)
    }

    fn regex_count_limited(&self, slice: &str, base: usize, max: usize) -> (usize, bool) {
        let mut builder = RegexBuilder::new(&self.needle);
        builder
            .case_insensitive(!self.case_sensitive)
            .dot_matches_new_line(self.regex_dot_matches_newline);
        let re = match builder.build() {
            Ok(re) => re,
            Err(e) => {
                log_regex_compile_fail(&self.needle, &e);
                return (0, false);
            }
        };
        let mut count = 0usize;
        for m in re.find_iter(slice) {
            let abs_start = base + m.start();
            let abs_end = base + m.end();
            if self.is_word_boundary(abs_start, abs_end) {
                count += 1;
                if count >= max {
                    return (count, true);
                }
            }
        }
        (count, false)
    }

    fn literal_count_limited(&self, slice: &str, base: usize, max: usize) -> (usize, bool) {
        let mut count = 0usize;
        let mut start = 0usize;
        let step = self.needle.len().max(1);
        while start <= slice.len() {
            let Some(idx) = find_literal_in(slice, &self.needle, self.case_sensitive, start) else {
                break;
            };
            let abs_start = base + idx;
            let abs_end = abs_start + self.needle.len();
            if self.is_word_boundary(abs_start, abs_end) {
                count += 1;
                if count >= max {
                    return (count, true);
                }
            }
            start = idx + step;
        }
        (count, false)
    }
}

/// Align a byte offset to the next valid UTF-8 character boundary.
fn align_char_boundary(text: &str, from: usize) -> usize {
    if from >= text.len() {
        return text.len();
    }
    if text.is_char_boundary(from) {
        return from;
    }
    let mut i = from;
    while i < text.len() && !text.is_char_boundary(i) {
        i += 1;
    }
    i
}

/// Advance one UTF-8 character from `idx` (which may be mid-character).
fn advance_one_char(text: &str, idx: usize) -> usize {
    let start = align_char_boundary(text, idx);
    text[start..]
        .chars()
        .next()
        .map(|ch| start + ch.len_utf8())
        .unwrap_or(text.len())
}

/// Case-sensitive or case-insensitive literal search without lowercasing the haystack.
fn find_literal_in(
    haystack: &str,
    needle: &str,
    case_sensitive: bool,
    from: usize,
) -> Option<usize> {
    if needle.is_empty() {
        return None;
    }
    let from = align_char_boundary(haystack, from);
    if from >= haystack.len() {
        return None;
    }
    // Chinese / emoji / digits etc. have no ASCII case — identical to case-sensitive find.
    // This is the critical path for large CJK files (avoid per-match O(n) char collect).
    if case_sensitive || !needle_needs_ascii_case_fold(needle) {
        return haystack[from..].find(needle).map(|idx| from + idx);
    }
    if needle.is_ascii() {
        return find_ascii_needle_case_insensitive(haystack, needle, from);
    }
    find_unicode_needle_case_insensitive(haystack, needle, from)
}

fn needle_needs_ascii_case_fold(needle: &str) -> bool {
    needle.bytes().any(|b| b.is_ascii_alphabetic())
}

/// ASCII needle, any UTF-8 haystack — byte scan with char-boundary checks (no full char collect).
fn find_ascii_needle_case_insensitive(haystack: &str, needle: &str, from: usize) -> Option<usize> {
    debug_assert!(needle.is_ascii());
    let needle_bytes = needle.as_bytes();
    let nlen = needle_bytes.len();
    let hay_bytes = haystack.as_bytes();
    if nlen == 0 || hay_bytes.len() < nlen || from > hay_bytes.len() - nlen {
        return None;
    }
    let last = hay_bytes.len() - nlen;

    let first_lo = needle_bytes[0].to_ascii_lowercase();
    let first_hi = needle_bytes[0].to_ascii_uppercase();
    let tail = &hay_bytes[from..=last];

    for rel in memchr2_iter(first_lo, first_hi, tail) {
        let i = from + rel;
        if !haystack.is_char_boundary(i) {
            continue;
        }
        let end = i + nlen;
        if let Some(sub) = hay_bytes.get(i..end) {
            if sub.eq_ignore_ascii_case(needle_bytes) {
                return Some(i);
            }
        }
    }
    None
}

use std::collections::VecDeque;

/// Mixed / Unicode needle needing ASCII case fold — sliding window, never collect whole haystack.
fn find_unicode_needle_case_insensitive(
    haystack: &str,
    needle: &str,
    from: usize,
) -> Option<usize> {
    if from >= haystack.len() || !haystack.is_char_boundary(from) {
        return None;
    }
    let hay = &haystack[from..];
    let needle_chars: Vec<char> = needle.chars().collect();
    let nlen = needle_chars.len();
    if nlen == 0 {
        return None;
    }
    let mut window: VecDeque<(usize, char)> = VecDeque::with_capacity(nlen);
    for (byte_idx, ch) in hay.char_indices() {
        window.push_back((byte_idx, ch));
        if window.len() > nlen {
            window.pop_front();
        }
        if window.len() == nlen
            && window
                .iter()
                .zip(needle_chars.iter())
                .all(|((_, a), b)| a.eq_ignore_ascii_case(b))
        {
            return Some(from + window.front().map(|(b, _)| *b).unwrap_or(0));
        }
    }
    None
}

pub fn find_in_buffer(text: &str, opts: &FindOptions) -> Vec<FindMatch> {
    let search_opts = SearchOptions {
        query: opts.query.clone(),
        mode: if opts.regex {
            SearchMode::Regex
        } else {
            SearchMode::Normal
        },
        case_sensitive: opts.case_sensitive,
        ..Default::default()
    };
    find_matches(text, &search_opts, None)
}

pub fn find_matches(
    text: &str,
    opts: &SearchOptions,
    range: Option<Range<usize>>,
) -> Vec<FindMatch> {
    find_matches_limited(text, opts, range, DEFAULT_MAX_MATCHES).0
}

pub fn find_matches_limited(
    text: &str,
    opts: &SearchOptions,
    range: Option<Range<usize>>,
    max: usize,
) -> (Vec<FindMatch>, bool) {
    let Some(ctx) = SearchContext::from_options(text, opts, range) else {
        return (Vec::new(), false);
    };
    ctx.collect_matches_limited(max)
}

pub fn count_matches(text: &str, opts: &SearchOptions, range: Option<Range<usize>>) -> usize {
    count_matches_limited(text, opts, range, DEFAULT_MAX_MATCHES).0
}

/// Returns `(count, truncated)` when the scan stopped at `max`.
pub fn count_matches_limited(
    text: &str,
    opts: &SearchOptions,
    range: Option<Range<usize>>,
    max: usize,
) -> (usize, bool) {
    let Some(ctx) = SearchContext::from_options(text, opts, range) else {
        return (0, false);
    };
    ctx.count_matches_limited_internal(max)
}

pub fn find_all_line_matches(
    text: &str,
    opts: &SearchOptions,
    range: Option<Range<usize>>,
) -> Vec<LineMatch> {
    find_all_line_matches_limited(text, opts, range, DEFAULT_MAX_MATCHES).0
}

pub fn find_all_line_matches_limited(
    text: &str,
    opts: &SearchOptions,
    range: Option<Range<usize>>,
    max: usize,
) -> (Vec<LineMatch>, bool) {
    let (matches, truncated) = find_matches_limited(text, opts, range, max);
    if matches.is_empty() {
        return (Vec::new(), truncated);
    }
    let index = LineIndex::new(text);
    let lines = matches
        .iter()
        .map(|m| match_to_line_with_index(&index, text, m))
        .collect();
    (lines, truncated)
}

fn match_to_line_with_index(index: &LineIndex, text: &str, m: &FindMatch) -> LineMatch {
    let (line, column) = index.line_column_at_byte(m.start);
    let line_start = index.line_start(line);
    let line_text = index.line_text_at(text, line);
    let highlight_start = m.start.saturating_sub(line_start);
    let highlight_end = m.end.saturating_sub(line_start);
    let len = line_text.len();
    LineMatch {
        line,
        column,
        line_text,
        highlight_ranges: std::iter::once(highlight_start..highlight_end.min(len)).collect(),
    }
}

#[allow(dead_code)]
fn match_to_line(text: &str, m: &FindMatch) -> LineMatch {
    let (line, column) = line_column_at_byte(text, m.start);
    let line_text = line_text_at(text, line);
    let line_start = text[..m.start].rfind('\n').map(|i| i + 1).unwrap_or(0);
    let highlight_start = m.start.saturating_sub(line_start);
    let highlight_end = m.end.saturating_sub(line_start);
    let len = line_text.len();
    LineMatch {
        line,
        column,
        line_text,
        highlight_ranges: std::iter::once(highlight_start..highlight_end.min(len)).collect(),
    }
}

/// Incremental find: scans only from the cursor, never materializes all matches.
pub fn find_next_match(
    text: &str,
    opts: &SearchOptions,
    cursor_byte: usize,
    range: Option<Range<usize>>,
) -> Option<FindMatch> {
    let ctx = SearchContext::from_options(text, opts, range)?;
    let start = ctx.search_range.start;
    let end = ctx.search_range.end;
    let wrap = opts.wrap_around;
    let cursor_byte = align_char_boundary(text, cursor_byte.min(text.len()));

    if opts.backward {
        let before_end = cursor_byte.min(end);
        if before_end > start {
            if let Some(m) = ctx.find_last_in(start..before_end) {
                return Some(m);
            }
        }
        if wrap && end > before_end {
            return ctx.find_last_in(before_end..end);
        }
        None
    } else {
        let from = cursor_byte.max(start);
        if from < end {
            if let Some(m) = ctx.find_first_in(from..end) {
                return Some(m);
            }
        }
        if wrap && from > start {
            return ctx.find_first_in(start..from.min(end));
        }
        None
    }
}

pub fn replace_in_buffer(
    text: &str,
    opts: &FindOptions,
    replacement: &str,
    mode: ReplaceMode,
) -> String {
    let search_opts = SearchOptions {
        query: opts.query.clone(),
        mode: if opts.regex {
            SearchMode::Regex
        } else {
            SearchMode::Normal
        },
        case_sensitive: opts.case_sensitive,
        ..Default::default()
    };
    replace_in_text(text, &search_opts, replacement, mode, None)
}

pub fn replace_in_text(
    text: &str,
    opts: &SearchOptions,
    replacement: &str,
    mode: ReplaceMode,
    range: Option<Range<usize>>,
) -> String {
    match mode {
        ReplaceMode::Selection => {
            let cursor = range.as_ref().map(|r| r.start).unwrap_or(0);
            let Some(m) = find_next_match(text, opts, cursor, range) else {
                return text.to_string();
            };
            let mut s = String::with_capacity(text.len());
            s.push_str(&text[..m.start]);
            s.push_str(replacement);
            s.push_str(&text[m.end..]);
            s
        }
        ReplaceMode::All => {
            if opts.mode == SearchMode::Regex {
                let mut builder = RegexBuilder::new(&effective_query(opts));
                builder
                    .case_insensitive(!opts.case_sensitive)
                    .dot_matches_new_line(opts.regex_dot_matches_newline);
                let re = match builder.build() {
                    Ok(re) => re,
                    Err(e) => {
                        log_regex_compile_fail(&effective_query(opts), &e);
                        return text.to_string();
                    }
                };
                let slice = match &range {
                    Some(r) => &text[r.clone()],
                    None => text,
                };
                let replaced = re.replace_all(slice, replacement);
                return match &range {
                    Some(r) => {
                        let mut out = text.to_string();
                        out.replace_range(r.start..r.end, &replaced);
                        out
                    }
                    None => replaced.into_owned(),
                };
            }
            let (matches, _) = find_matches_limited(text, opts, range.clone(), DEFAULT_MAX_MATCHES);
            if matches.is_empty() {
                return text.to_string();
            }
            let mut out = text.to_string();
            for m in matches.iter().rev() {
                out.replace_range(m.start..m.end, replacement);
            }
            out
        }
    }
}

pub fn replace_one_at(
    text: &str,
    opts: &SearchOptions,
    replacement: &str,
    cursor_byte: usize,
    range: Option<Range<usize>>,
) -> Option<(String, FindMatch)> {
    let m = find_next_match(text, opts, cursor_byte, range)?;
    let mut s = String::with_capacity(text.len());
    s.push_str(&text[..m.start]);
    s.push_str(replacement);
    s.push_str(&text[m.end..]);
    Some((s, m))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::options::SearchOptions;

    fn opts(query: &str) -> SearchOptions {
        SearchOptions {
            query: query.into(),
            ..Default::default()
        }
    }

    #[test]
    fn find_all_line_matches_many_lines() {
        let mut lines = String::new();
        for i in 0..5_000 {
            lines.push_str(&format!("row{i} hit\n"));
        }
        let o = opts("hit");
        let start = std::time::Instant::now();
        let (matches, _) = find_all_line_matches_limited(&lines, &o, None, 100);
        assert_eq!(matches.len(), 100);
        assert!(start.elapsed().as_secs() < 2);
    }

    #[test]
    fn literal_find() {
        let legacy = FindOptions {
            query: "ab".into(),
            regex: false,
            case_sensitive: true,
        };
        let m = find_in_buffer("xxabxxab", &legacy);
        assert_eq!(m.len(), 2);
    }

    #[test]
    fn whole_word() {
        let mut o = opts("ab");
        o.whole_word = true;
        assert_eq!(find_matches("xxabxx ab xx", &o, None).len(), 1);
    }

    #[test]
    fn whole_word_cjk_boundary() {
        let mut o = opts("app");
        o.whole_word = true;
        // "app" surrounded by CJK chars is a valid whole-word match
        assert_eq!(find_matches("在这个app里运行", &o, None).len(), 1);
        // "app" inside western word "apple" is not
        assert_eq!(find_matches("在这个apple里运行", &o, None).len(), 0);
    }

    #[test]
    fn extended_mode() {
        let mut o = opts(r"a\nb");
        o.mode = SearchMode::Extended;
        assert_eq!(find_matches("a\nb", &o, None).len(), 1);
    }

    #[test]
    fn in_selection_range() {
        let o = opts("ab");
        assert_eq!(find_matches("xxabxxab", &o, Some(4..8)).len(), 1);
    }

    #[test]
    fn find_next_wrap() {
        let mut o = opts("b");
        o.wrap_around = true;
        let m = find_next_match("bab", &o, 3, None).unwrap();
        assert_eq!(m.start, 0);
    }

    #[test]
    fn find_next_incremental_not_whole_scan() {
        let o = opts("a");
        let text = "a".repeat(50_000);
        let m = find_next_match(&text, &o, 25_000, None).unwrap();
        assert_eq!(m.start, 25_000);
    }

    #[test]
    fn case_insensitive_literal() {
        let mut o = opts("ABC");
        o.case_sensitive = false;
        let m = find_next_match("xxabcyy", &o, 0, None).unwrap();
        assert_eq!(m.start, 2);
    }

    #[test]
    fn case_insensitive_ascii_needle_in_utf8_haystack() {
        let mut o = opts("ORDER");
        o.case_sensitive = false;
        let text = format!(
            "{}订单{}ORDER{}",
            "中文".repeat(5000),
            "信息".repeat(5000),
            "x"
        );
        let start = std::time::Instant::now();
        let (count, _) = count_matches_limited(&text, &o, None, DEFAULT_MAX_MATCHES);
        assert!(count >= 1);
        assert!(
            start.elapsed().as_secs() < 2,
            "count took {:?}",
            start.elapsed()
        );
        let (matches, _) = find_all_line_matches_limited(&text, &o, None, 100);
        assert!(!matches.is_empty());
        assert!(start.elapsed().as_secs() < 4);
    }

    #[test]
    fn chinese_needle_count_on_large_file_is_fast() {
        // query_len=12 bytes = 4 CJK chars — the hang path when CI fell into full char collect.
        let mut o = opts("订单信息");
        o.case_sensitive = false;
        let mut text = String::with_capacity(6_000_000);
        for i in 0..100_000 {
            if i % 17 == 0 {
                text.push_str("订单信息\n");
            } else {
                text.push_str("快手订单行数据abcdefgh\n");
            }
        }
        let start = std::time::Instant::now();
        let (count, truncated) = count_matches_limited(&text, &o, None, DEFAULT_MAX_MATCHES);
        let elapsed = start.elapsed();
        assert!(count >= 1000, "count={count}");
        assert!(
            elapsed.as_millis() < 1500,
            "chinese count took {elapsed:?} (must not collect full file per match)"
        );
        let start2 = std::time::Instant::now();
        let (matches, _) = find_all_line_matches_limited(&text, &o, None, 5_000);
        assert_eq!(matches.len(), count.min(5_000).min(DEFAULT_MAX_MATCHES));
        assert!(
            start2.elapsed().as_millis() < 2000,
            "find_all took {:?}",
            start2.elapsed()
        );
        let _ = truncated;
    }

    #[test]
    fn count_without_materializing_matches() {
        let o = opts("a");
        let text = "a".repeat(20_000);
        let (count, truncated) = count_matches_limited(&text, &o, None, 10_000);
        assert_eq!(count, 10_000);
        assert!(truncated);
    }

    #[test]
    fn find_matches_limited_truncates() {
        let o = opts("a");
        let text = "a".repeat(100);
        let (matches, truncated) = find_matches_limited(&text, &o, None, 10);
        assert_eq!(matches.len(), 10);
        assert!(truncated);
    }

    #[test]
    fn backward_find_in_cjk_text_does_not_panic() {
        let text = "以下是一些备受推崇的 AI 小说写作工具：\n\n- **Sudowrite**: 专为小说和剧本作家设计，提供出色的创意写作功能。";
        let mut o = opts("小说写作");
        o.backward = true;
        // Cursor inside a multi-byte character boundary (byte 4911 scenario).
        let cursor = text.len();
        let m = find_next_match(text, &o, cursor, None);
        assert!(m.is_some());
    }

    #[test]
    fn find_literal_advances_past_cjk_char() {
        let haystack = "中文测试";
        // Start mid-character (byte 1 is inside '中').
        let idx = find_literal_in(haystack, "测试", true, 1);
        assert_eq!(idx, Some(6));
    }
    #[test]
    fn needle_longer_than_haystack_case_insensitive_does_not_panic() {
        // Exact regression test for: panic at crates/search/src/buffer.rs:434:21:
        // range end index 37 out of range for slice of length 34
        let needle = "https://example.com/very/long/pattern"; // length 37
        assert_eq!(needle.len(), 37);
        let haystack = "https://example.com/short/path/abc"; // length 34, starts with 'h'
        assert_eq!(haystack.len(), 34);

        // Case-insensitive search
        let found = find_literal_in(haystack, needle, false, 0);
        assert_eq!(found, None);

        // Case-sensitive search
        let found_cs = find_literal_in(haystack, needle, true, 0);
        assert_eq!(found_cs, None);

        // Even shorter haystack with first char matching
        let short = "h";
        assert_eq!(find_literal_in(short, needle, false, 0), None);
    }

    #[test]
    fn find_next_and_count_with_lines_shorter_than_query_does_not_panic() {
        let text = "# Short\n## Sub\nhttps://example.com/very/long/pattern\n---\nshort line\n";
        let mut o = opts("https://example.com/very/long/pattern");
        o.case_sensitive = false;

        // Test find_next_match
        let m = find_next_match(text, &o, 0, None);
        assert!(m.is_some());
        let m = m.unwrap();
        assert_eq!(&text[m.start..m.end], "https://example.com/very/long/pattern");

        // Test count_matches_limited
        let (count, truncated) = count_matches_limited(text, &o, None, 100);
        assert_eq!(count, 1);
        assert!(!truncated);

        // Test find_all_line_matches_limited
        let (lines, _) = find_all_line_matches_limited(text, &o, None, 100);
        assert_eq!(lines.len(), 1);
    }

    #[test]
    fn invalid_or_out_of_bounds_range_does_not_panic() {
        let text = "hello world";
        let o = opts("world");

        // Start >= end
        assert_eq!(find_next_match(text, &o, 0, Some(10..5)), None);
        let (count, _) = count_matches_limited(text, &o, Some(10..5), 10);
        assert_eq!(count, 0);

        // End out of bounds
        let m = find_next_match(text, &o, 0, Some(0..999));
        assert!(m.is_some());

        // Mid-UTF-8 character range start/end
        let cjk_text = "你好世界";
        let o_cjk = opts("世界");
        let m2 = find_next_match(cjk_text, &o_cjk, 1, Some(1..12));
        assert!(m2.is_some());
    }
}
