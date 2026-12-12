use std::ops::Range;
use std::path::PathBuf;

use crate::options::SearchMode;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct SessionId(pub u64);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct MatchId {
    pub session_id: u64,
    pub group_index: usize,
    pub match_index: usize,
}

#[derive(Debug, Clone, Default)]
pub struct SearchSummary {
    pub files_matched: usize,
    pub match_count: usize,
    pub files_searched: usize,
    pub truncated: bool,
    /// Files skipped (regex on large file, unreadable, etc.).
    pub files_skipped: usize,
    /// Long lines skipped during streaming disk scan.
    pub long_lines_skipped: usize,
}

#[derive(Debug, Clone)]
pub enum MatchSource {
    Disk(PathBuf),
    OpenTab(usize),
}

#[derive(Debug, Clone)]
pub struct LineMatch {
    pub line: usize,
    pub column: usize,
    pub line_text: String,
    pub highlight_ranges: Vec<Range<usize>>,
}

#[derive(Debug, Clone)]
pub struct FileMatchGroup {
    pub source: MatchSource,
    pub display_name: String,
    pub matches: Vec<LineMatch>,
}

#[derive(Debug, Clone)]
pub struct SearchSession {
    pub id: u64,
    pub query: String,
    pub mode: SearchMode,
    pub summary: SearchSummary,
    pub groups: Vec<FileMatchGroup>,
}

impl SearchSession {
    pub fn new(id: u64, query: String, mode: SearchMode) -> Self {
        Self {
            id,
            query,
            mode,
            summary: SearchSummary::default(),
            groups: Vec::new(),
        }
    }

    pub fn recompute_summary(&mut self) {
        self.summary.files_matched = self.groups.len();
        self.summary.match_count = self.groups.iter().map(|g| g.matches.len()).sum();
    }
}

#[derive(Debug, Clone, Default)]
pub struct SearchProgress {
    pub files_searched: usize,
    pub matches_found: usize,
    pub current_file: Option<PathBuf>,
}
