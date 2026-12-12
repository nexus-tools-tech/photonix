//! Sidebar tab model and activity bar.

use photonix_core::LanguageHint;
use serde::{Deserialize, Serialize};

use crate::icons::IconName;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SidebarTab {
    #[default]
    Files,
    Tasks,
    Outline,
    Preview,
    Subtitles,
    Diagnostics,
}

impl SidebarTab {
    pub fn from_session_str(s: &str) -> Self {
        match s {
            "tasks" => Self::Tasks,
            "outline" => Self::Outline,
            "preview" => Self::Preview,
            "subtitles" => Self::Subtitles,
            "diagnostics" => Self::Diagnostics,
            _ => Self::Files,
        }
    }

    pub fn to_session_str(self) -> &'static str {
        match self {
            Self::Files => "files",
            Self::Tasks => "tasks",
            Self::Outline => "outline",
            Self::Preview => "preview",
            Self::Subtitles => "subtitles",
            Self::Diagnostics => "diagnostics",
        }
    }

    pub fn label_key(self) -> &'static str {
        match self {
            Self::Files => "sidebar.tab.files",
            Self::Tasks => "sidebar.tab.tasks",
            Self::Outline => "sidebar.tab.outline",
            Self::Preview => "sidebar.tab.preview",
            Self::Subtitles => "sidebar.tab.subtitles",
            Self::Diagnostics => "sidebar.tab.diagnostics",
        }
    }

    pub fn icon(self) -> IconName {
        match self {
            Self::Files => IconName::Files,
            Self::Tasks => IconName::CircleCheck,
            Self::Outline => IconName::ListTree,
            Self::Preview => IconName::Eye,
            Self::Subtitles => IconName::Captions,
            Self::Diagnostics => IconName::CircleAlert,
        }
    }

    /// Left activity bar tabs (Chat lives in the right rail).
    pub fn left_tabs() -> &'static [SidebarTab] {
        &[
            Self::Files,
            Self::Tasks,
            Self::Outline,
            Self::Preview,
            Self::Subtitles,
            Self::Diagnostics,
        ]
    }
}

pub fn sidebar_tab_visible(
    tab: SidebarTab,
    has_workspace: bool,
    language: LanguageHint,
    has_subtitles: bool,
    has_tasks: bool,
) -> bool {
    match tab {
        SidebarTab::Files => true,
        SidebarTab::Tasks => has_tasks,
        SidebarTab::Outline => !matches!(
            language,
            LanguageHint::Plain | LanguageHint::Custom | LanguageHint::Srt
        ),
        SidebarTab::Preview => matches!(language, LanguageHint::Markdown),
        SidebarTab::Subtitles => has_subtitles,
        SidebarTab::Diagnostics => has_workspace,
    }
}
