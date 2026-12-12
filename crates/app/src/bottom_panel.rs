//! Bottom panel kinds (mutually exclusive at paint time; tabs may coexist).

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BottomPanel {
    #[default]
    None,
    SearchResults,
    AiPreview,
    Terminal,
    Diagnostics,
}

impl BottomPanel {
    pub fn from_session_str(s: &str) -> Self {
        match s {
            "search_results" => Self::SearchResults,
            "ai_preview" => Self::AiPreview,
            "terminal" => Self::Terminal,
            "diagnostics" => Self::Diagnostics,
            _ => Self::None,
        }
    }

    pub fn to_session_str(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::SearchResults => "search_results",
            Self::AiPreview => "ai_preview",
            Self::Terminal => "terminal",
            Self::Diagnostics => "diagnostics",
        }
    }

    pub fn label_key(self) -> &'static str {
        match self {
            Self::AiPreview => "ai.preview.title",
            Self::SearchResults => "search.results.title",
            Self::Terminal => "terminal.tab",
            Self::Diagnostics => "sidebar.tab.diagnostics",
            Self::None => "",
        }
    }
}
