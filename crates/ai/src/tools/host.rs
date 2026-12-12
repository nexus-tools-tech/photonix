//! Host bridge for workspace tool execution (implemented in app).

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum HostError {
    #[error("path outside workspace")]
    OutsideWorkspace,
    #[error("io: {0}")]
    Io(#[from] std::io::Error),
    #[error("not found: {0}")]
    NotFound(String),
    #[error("edit failed: {0}")]
    EditFailed(String),
    #[error("{0}")]
    Other(String),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WriteMeta {
    pub path: PathBuf,
    pub created: bool,
    pub diff: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EditMeta {
    pub path: PathBuf,
    pub replacements: usize,
    pub diff: String,
}

pub trait ToolHost: Send + Sync {
    /// Raw file text for diff preview and edit planning (no line numbers).
    fn peek_text(&self, path: &Path) -> Result<String, HostError>;

    fn read_text(
        &self,
        path: &Path,
        offset: Option<usize>,
        limit: Option<usize>,
    ) -> Result<String, HostError>;

    fn list_dir(&self, path: &Path) -> Result<Vec<String>, HostError>;

    fn write_text(&self, path: &Path, content: &str) -> Result<WriteMeta, HostError>;

    fn edit_text(
        &self,
        path: &Path,
        old_string: &str,
        new_string: &str,
        replace_all: bool,
    ) -> Result<EditMeta, HostError>;

    fn trash(&self, path: &Path) -> Result<PathBuf, HostError>;

    fn glob(&self, pattern: &str) -> Result<Vec<PathBuf>, HostError>;

    fn grep(
        &self,
        pattern: &str,
        path: Option<&Path>,
        glob: Option<&str>,
    ) -> Result<String, HostError>;
}
