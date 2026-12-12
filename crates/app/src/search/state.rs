//! Search dialog and controller state.

use gpui::{Pixels, Point};

use crate::icons::IconName;
use photonix_search::{SearchMode, SearchOptions, WorkspaceFileScope};

pub fn search_dialog_width() -> Pixels {
    crate::ui::metrics::search_dialog_w()
}

pub fn search_dialog_height() -> Pixels {
    crate::ui::metrics::search_dialog_h()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SearchTab {
    #[default]
    Find,
    Replace,
    FindInFiles,
    FindInProject,
    Mark,
}

impl SearchTab {
    pub fn all() -> &'static [SearchTab] {
        &[
            SearchTab::Find,
            SearchTab::Replace,
            SearchTab::FindInFiles,
            SearchTab::FindInProject,
            SearchTab::Mark,
        ]
    }

    pub fn label_key(self) -> &'static str {
        match self {
            Self::Find => "search.tab.find",
            Self::Replace => "search.tab.replace",
            Self::FindInFiles => "search.tab.files",
            Self::FindInProject => "search.tab.project",
            Self::Mark => "search.tab.mark",
        }
    }

    pub fn icon(self) -> IconName {
        match self {
            Self::Find => IconName::Search,
            Self::Replace => IconName::Replace,
            Self::FindInFiles => IconName::FolderSearch,
            Self::FindInProject => IconName::Folder,
            Self::Mark => IconName::Bookmark,
        }
    }

    pub fn settings_key(self) -> &'static str {
        match self {
            Self::Find => "find",
            Self::Replace => "replace",
            Self::FindInFiles => "files",
            Self::FindInProject => "project",
            Self::Mark => "mark",
        }
    }

    pub fn from_settings_key(key: &str) -> Option<Self> {
        match key {
            "find" => Some(Self::Find),
            "replace" => Some(Self::Replace),
            "files" => Some(Self::FindInFiles),
            "project" => Some(Self::FindInProject),
            "mark" => Some(Self::Mark),
            _ => None,
        }
    }
}

#[derive(Debug, Clone)]
pub struct SearchDialogState {
    pub open: bool,
    pub active_tab: SearchTab,
    pub options: SearchOptions,
    pub file_scope: WorkspaceFileScope,
    pub mark_color: u8,
    pub status_message: String,
    pub searching: bool,
    pub last_count: Option<usize>,
    pub progress: photonix_search::SearchProgress,
    /// Top-left position when dragged; `None` keeps the dialog centered.
    pub position: Option<Point<Pixels>>,
}

impl Default for SearchDialogState {
    fn default() -> Self {
        Self {
            open: false,
            active_tab: SearchTab::Find,
            options: SearchOptions::default(),
            file_scope: WorkspaceFileScope {
                include_globs: vec!["*".into()],
                recurse_subdirs: true,
                ..Default::default()
            },
            mark_color: 0,
            status_message: String::new(),
            searching: false,
            last_count: None,
            progress: photonix_search::SearchProgress::default(),
            position: None,
        }
    }
}

impl SearchDialogState {
    pub fn open_tab(&mut self, tab: SearchTab) {
        self.open = true;
        self.active_tab = tab;
        self.status_message.clear();
        self.last_count = None;
    }

    pub fn close(&mut self) {
        self.open = false;
        self.searching = false;
        self.position = None;
    }

    pub fn set_mode(&mut self, mode: SearchMode) {
        self.options.mode = mode;
    }

    pub fn toggle_backward(&mut self) {
        self.options.backward = !self.options.backward;
    }

    pub fn toggle_whole_word(&mut self) {
        self.options.whole_word = !self.options.whole_word;
    }

    pub fn toggle_case_sensitive(&mut self) {
        self.options.case_sensitive = !self.options.case_sensitive;
    }

    pub fn toggle_wrap_around(&mut self) {
        self.options.wrap_around = !self.options.wrap_around;
    }

    pub fn toggle_in_selection(&mut self) {
        self.options.in_selection = !self.options.in_selection;
    }

    pub fn toggle_regex_dot_nl(&mut self) {
        self.options.regex_dot_matches_newline = !self.options.regex_dot_matches_newline;
    }

    pub fn toggle_recurse_subdirs(&mut self) {
        self.file_scope.recurse_subdirs = !self.file_scope.recurse_subdirs;
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CollapseId {
    Session(u64),
    Group { session_id: u64, group_index: usize },
}
