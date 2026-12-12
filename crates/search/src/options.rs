use std::ops::Range;
use std::path::PathBuf;

/// Maximum query length to mitigate ReDoS and excessive memory use.
pub const MAX_QUERY_LEN: usize = 500;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SearchMode {
    #[default]
    Normal,
    Extended,
    Regex,
}

impl SearchMode {
    pub fn label_key(self) -> &'static str {
        match self {
            Self::Normal => "search.mode.normal",
            Self::Extended => "search.mode.extended",
            Self::Regex => "search.mode.regex",
        }
    }
}

#[derive(Debug, Clone)]
pub struct SearchOptions {
    pub query: String,
    pub replacement: Option<String>,
    pub mode: SearchMode,
    pub case_sensitive: bool,
    pub whole_word: bool,
    pub backward: bool,
    pub wrap_around: bool,
    pub in_selection: bool,
    pub regex_dot_matches_newline: bool,
}

impl Default for SearchOptions {
    fn default() -> Self {
        Self {
            query: String::new(),
            replacement: None,
            mode: SearchMode::Normal,
            case_sensitive: false,
            whole_word: false,
            backward: false,
            wrap_around: true,
            in_selection: false,
            regex_dot_matches_newline: false,
        }
    }
}

#[derive(Debug, Clone)]
pub enum SearchScope {
    CurrentBuffer {
        selection: Option<Range<usize>>,
    },
    WorkspaceFiles {
        roots: Vec<PathBuf>,
        directory: Option<PathBuf>,
        include_globs: Vec<String>,
        exclude_globs: Vec<String>,
        recurse_subdirs: bool,
    },
}

#[derive(Debug, Clone, Default)]
pub struct WorkspaceFileScope {
    pub directory: Option<PathBuf>,
    pub include_globs: Vec<String>,
    pub exclude_globs: Vec<String>,
    pub recurse_subdirs: bool,
}

impl WorkspaceFileScope {
    pub fn default_filters() -> Self {
        Self {
            include_globs: vec!["*".into()],
            exclude_globs: Vec::new(),
            recurse_subdirs: true,
            ..Default::default()
        }
    }
}

/// Expand extended-mode escape sequences: `\n`, `\r`, `\t`, `\0`, `\xHH`.
pub fn unescape_extended(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut chars = input.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '\\' {
            match chars.next() {
                Some('n') => out.push('\n'),
                Some('r') => out.push('\r'),
                Some('t') => out.push('\t'),
                Some('0') => out.push('\0'),
                Some('x') => {
                    let hi = chars.next();
                    let lo = chars.next();
                    if let (Some(h), Some(l)) = (hi, lo) {
                        if let Ok(byte) = u8::from_str_radix(&format!("{h}{l}"), 16) {
                            out.push(byte as char);
                            continue;
                        }
                    }
                    out.push('\\');
                    out.push('x');
                }
                Some(other) => {
                    out.push('\\');
                    out.push(other);
                }
                None => out.push('\\'),
            }
        } else {
            out.push(ch);
        }
    }
    out
}

/// Resolve the effective search needle after mode processing.
pub fn effective_query(opts: &SearchOptions) -> String {
    match opts.mode {
        SearchMode::Normal => opts.query.clone(),
        SearchMode::Extended => unescape_extended(&opts.query),
        SearchMode::Regex => opts.query.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unescape_extended_sequences() {
        assert_eq!(unescape_extended(r"a\nb\ttab"), "a\nb\ttab");
        assert_eq!(unescape_extended(r"\x41"), "A");
    }
}
