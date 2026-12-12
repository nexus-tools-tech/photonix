use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::WorkspaceId;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum WorkMode {
    #[default]
    Create,
    Craft,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ViewState {
    pub scroll_line: usize,
    pub cursor: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OpenDocumentState {
    pub path: PathBuf,
    pub view: ViewState,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct SessionLayout {
    #[serde(default)]
    pub split: bool,
    #[serde(default = "default_split_ratio")]
    pub split_ratio: f32,
    #[serde(default)]
    pub sync_scroll: bool,
}

fn default_split_ratio() -> f32 {
    0.5
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Session {
    pub workspace_id: Option<WorkspaceId>,
    pub documents: Vec<OpenDocumentState>,
    pub work_mode: WorkMode,
    #[serde(default)]
    pub layout: SessionLayout,
    #[serde(default)]
    pub extra_roots: Vec<PathBuf>,
}
