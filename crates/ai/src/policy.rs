//! Workspace boundary and privacy checks.

use std::path::Path;

use photonix_workspace::Workspace;

#[derive(Debug, thiserror::Error)]
pub enum PolicyError {
    #[error("path outside workspace")]
    OutsideWorkspace,
}

pub fn assert_in_workspace(workspace: Option<&Workspace>, path: &Path) -> Result<(), PolicyError> {
    let Some(ws) = workspace else {
        return Ok(());
    };
    if ws.contains(path) {
        Ok(())
    } else {
        Err(PolicyError::OutsideWorkspace)
    }
}

pub fn filter_paths<'a>(
    workspace: Option<&Workspace>,
    paths: impl Iterator<Item = &'a Path>,
) -> Vec<&'a Path> {
    paths
        .filter(|p| workspace.map(|w| w.contains(p)).unwrap_or(true))
        .collect()
}
