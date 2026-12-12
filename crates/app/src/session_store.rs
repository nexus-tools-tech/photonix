//! Persist last session (tabs, layout, cursor) to user config.

use std::io::Write;
use std::path::{Path, PathBuf};

use photonix_workspace::WorkMode;
use serde::{Deserialize, Serialize};

use photonix_settings::{user_config_dir, SettingsError};

pub const APP_SESSION_SCHEMA_VERSION: u32 = 2;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TabState {
    pub path: Option<PathBuf>,
    pub cursor: usize,
    pub scroll_line: usize,
    /// Markdown files default to source mode; preview mode when false.
    #[serde(default = "default_markdown_source_mode")]
    pub markdown_source_mode: bool,
    /// Stable id for untitled tabs (`None` when the tab is bound to a path).
    #[serde(default)]
    pub untitled_id: Option<u32>,
    /// Key into the user-config backup store for unsaved body text.
    #[serde(default)]
    pub backup_id: Option<String>,
    #[serde(default)]
    pub dirty: bool,
    /// Display title for untitled tabs.
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub encoding: Option<String>,
    #[serde(default)]
    pub eol: Option<String>,
    #[serde(default)]
    pub language: Option<String>,
    #[serde(default)]
    pub bookmarks: Vec<usize>,
    /// Fingerprint of on-disk content at last load/save (for conflict detection).
    #[serde(default)]
    pub disk_fingerprint: Option<u64>,
    /// Selection anchor offset when it differs from `cursor` (head).
    #[serde(default)]
    pub selection_anchor: Option<usize>,
    /// Set when hot-exit backup was skipped (size / large-file policy).
    #[serde(default)]
    pub backup_skipped: Option<String>,
}

impl Default for TabState {
    fn default() -> Self {
        Self {
            path: None,
            cursor: 0,
            scroll_line: 0,
            markdown_source_mode: true,
            untitled_id: None,
            backup_id: None,
            dirty: false,
            title: None,
            encoding: None,
            eol: None,
            language: None,
            bookmarks: Vec::new(),
            disk_fingerprint: None,
            selection_anchor: None,
            backup_skipped: None,
        }
    }
}

fn default_markdown_source_mode() -> bool {
    true
}

fn default_sidebar_panel_width() -> f32 {
    240.
}

fn default_chat_panel_width() -> f32 {
    280.
}

fn default_schema_version() -> u32 {
    1
}

fn default_true() -> bool {
    true
}

fn default_split_ratio() -> f32 {
    0.5
}

/// Last native window geometry (restored on next launch).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WindowState {
    #[serde(default)]
    pub maximized: bool,
    #[serde(default)]
    pub x: f32,
    #[serde(default)]
    pub y: f32,
    #[serde(default = "default_window_width")]
    pub width: f32,
    #[serde(default = "default_window_height")]
    pub height: f32,
}

fn default_window_width() -> f32 {
    crate::ui::window_default_w().into()
}

fn default_window_height() -> f32 {
    crate::ui::window_default_h().into()
}

impl Default for WindowState {
    fn default() -> Self {
        Self {
            maximized: true,
            x: 0.,
            y: 0.,
            width: default_window_width(),
            height: default_window_height(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppSession {
    #[serde(default = "default_schema_version")]
    pub schema_version: u32,
    #[serde(default, alias = "tab_paths")]
    pub tabs: Vec<TabState>,
    pub active: usize,
    pub last_workspace: Option<PathBuf>,
    #[serde(default = "default_sidebar_panel_width")]
    pub sidebar_panel_width: f32,
    #[serde(default = "default_chat_panel_width")]
    pub chat_panel_width: f32,
    /// Workspace-relative paths of expanded file-tree directories.
    #[serde(default)]
    pub file_tree_expanded: Vec<String>,
    /// Workspace-relative paths of collapsed file-tree directories (kept for backward compatibility).
    #[serde(default)]
    pub file_tree_collapsed: Vec<String>,
    /// Bottom tool-window height in px; `None` uses theme metrics default.
    #[serde(default)]
    pub bottom_panel_height: Option<f32>,
    #[serde(default = "default_true")]
    pub sidebar_visible: bool,
    #[serde(default = "default_true")]
    pub chat_visible: bool,
    #[serde(default)]
    pub sidebar_tab: String,
    #[serde(default)]
    pub bottom_panel: String,
    #[serde(default)]
    pub split_view: bool,
    #[serde(default = "default_split_ratio")]
    pub split_ratio: f32,
    #[serde(default)]
    pub sync_scroll: bool,
    #[serde(default)]
    pub work_mode: WorkMode,
    #[serde(default)]
    pub window: WindowState,
}

impl Default for AppSession {
    fn default() -> Self {
        Self {
            schema_version: APP_SESSION_SCHEMA_VERSION,
            tabs: Vec::new(),
            active: 0,
            last_workspace: None,
            sidebar_panel_width: default_sidebar_panel_width(),
            chat_panel_width: default_chat_panel_width(),
            file_tree_expanded: Vec::new(),
            file_tree_collapsed: Vec::new(),
            bottom_panel_height: None,
            sidebar_visible: true,
            chat_visible: true,
            sidebar_tab: "files".into(),
            bottom_panel: "none".into(),
            split_view: false,
            split_ratio: default_split_ratio(),
            sync_scroll: false,
            work_mode: WorkMode::Create,
            window: WindowState::default(),
        }
    }
}

pub fn load_app_session() -> AppSession {
    if let Some(session) = crate::startup_prefetch::take_prefetched_session() {
        return session;
    }
    let Some(dir) = user_config_dir() else {
        return AppSession::default();
    };
    let path = dir.join("app_session.json");
    if path.exists() {
        if let Ok(bytes) = std::fs::read(&path) {
            if let Ok(s) = serde_json::from_slice::<AppSession>(&bytes) {
                return s;
            }
            photonix_logging::px_warn!(
                target: "session",
                op = "session.restore",
                phase = "degrade",
                path = %path.display(),
                reason = "corrupt_json",
                "app session restore failed; using defaults"
            );
        }
    }
    AppSession::default()
}

fn atomic_write(path: &Path, bytes: &[u8]) -> Result<(), SettingsError> {
    let parent = path
        .parent()
        .ok_or_else(|| SettingsError::Io(std::io::Error::other("no parent")))?;
    std::fs::create_dir_all(parent)?;
    let tmp = path.with_extension("tmp");
    {
        let mut f = std::fs::File::create(&tmp)?;
        f.write_all(bytes)?;
        f.sync_all()?;
    }
    std::fs::rename(tmp, path)?;
    Ok(())
}

pub fn save_app_session(session: &AppSession) -> Result<(), SettingsError> {
    let Some(dir) = user_config_dir() else {
        photonix_logging::px_warn!(
            target: "session",
            op = "session.save",
            phase = "skip",
            reason = "no_config_dir",
            "app session save skipped"
        );
        return Ok(());
    };
    std::fs::create_dir_all(&dir)?;
    let path = dir.join("app_session.json");
    let mut session = session.clone();
    session.schema_version = APP_SESSION_SCHEMA_VERSION;
    match atomic_write(&path, &serde_json::to_vec_pretty(&session)?) {
        Ok(()) => Ok(()),
        Err(err) => {
            photonix_logging::px_error!(
                target: "session",
                op = "session.save",
                phase = "fail",
                path = %path.display(),
                error = %err,
                "app session save failed"
            );
            Err(err)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_selection_anchor_deserializes_as_none() {
        let json = r#"{
            "tabs":[{"path":null,"cursor":12,"scroll_line":0}],
            "active":0
        }"#;
        let decoded: AppSession = serde_json::from_str(json).unwrap();
        assert_eq!(decoded.tabs[0].cursor, 12);
        assert_eq!(decoded.tabs[0].selection_anchor, None);
    }
}
