//! Workspace model and path boundary.

mod glossary;
mod ignore_rules;
mod session;
mod task;

pub use glossary::{format_for_ai, load_glossary, save_glossary, Glossary, GlossaryTerm};

pub use ignore_rules::{walk_workspace, walk_workspace_roots, IgnoreMatcher};
pub use session::{OpenDocumentState, Session, SessionLayout, ViewState, WorkMode};
pub use task::{load_task, save_task, CheckItem, TaskMeta};

use std::path::{Component, Path, PathBuf};

use serde::{Deserialize, Serialize};
use thiserror::Error;
use uuid::Uuid;

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct WorkspaceId(pub String);

impl Default for WorkspaceId {
    fn default() -> Self {
        Self(Uuid::new_v4().to_string())
    }
}

impl WorkspaceId {
    pub fn new() -> Self {
        Self::default()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Workspace {
    pub id: WorkspaceId,
    pub name: String,
    pub root: PathBuf,
    #[serde(default)]
    pub extra_roots: Vec<PathBuf>,
    #[serde(default)]
    pub settings_overlay: photonix_settings::EditorSettings,
}

#[derive(Debug, Error)]
pub enum WorkspaceError {
    #[error("path outside workspace")]
    OutsideRoot,
    #[error("io: {0}")]
    Io(#[from] std::io::Error),
    #[error("json: {0}")]
    Json(#[from] serde_json::Error),
}

impl Workspace {
    pub fn open(root: PathBuf) -> Self {
        Self::open_with_session(root).0
    }

    pub fn open_with_session(root: PathBuf) -> (Self, Session) {
        let name = root
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or(if root.is_file() { "File" } else { "Folder" })
            .to_string();
        let is_file = root.is_file();
        let session_path = if is_file {
            None
        } else {
            Some(root.join(".photonix").join("session.json"))
        };
        let mut id = WorkspaceId::new();
        let mut loaded = None;
        if let Some(session_path) = &session_path {
            if let Ok(bytes) = std::fs::read(session_path) {
                if let Ok(session) = serde_json::from_slice::<Session>(&bytes) {
                    if let Some(stored) = session.workspace_id.clone() {
                        id = stored;
                    }
                    loaded = Some(session);
                }
            }
        }
        let ws = Self {
            id: id.clone(),
            name,
            root,
            extra_roots: Vec::new(),
            settings_overlay: photonix_settings::EditorSettings::default(),
        };
        let session = if let Some(session) = loaded {
            session
        } else {
            let session = Session {
                workspace_id: Some(id),
                documents: Vec::new(),
                work_mode: WorkMode::Create,
                layout: SessionLayout::default(),
                extra_roots: Vec::new(),
            };
            if let Some(session_path) = &session_path {
                if !session_path.exists() {
                    let _ = ws.save_session(&session);
                }
            }
            session
        };
        tracing::info!(
            target: "workspace",
            op = "workspace.open",
            phase = "ok",
            workspace_id = %ws.id.0,
            root = %ws.root.display(),
            "workspace opened"
        );
        (ws, session)
    }

    pub fn all_roots(&self) -> impl Iterator<Item = &Path> {
        std::iter::once(self.root.as_path()).chain(self.extra_roots.iter().map(PathBuf::as_path))
    }

    pub fn contains(&self, path: &Path) -> bool {
        if self.root.is_file() {
            if let (Ok(a), Ok(b)) = (std::fs::canonicalize(&self.root), std::fs::canonicalize(path)) {
                return a == b;
            }
            return self.root == path;
        }
        self.all_roots()
            .any(|root| self.normalize_under_root(root, path).is_some())
    }

    fn normalize_under_root(&self, root: &Path, path: &Path) -> Option<PathBuf> {
        let root = std::fs::canonicalize(root).ok()?;
        let abs = if path.is_absolute() {
            path.to_path_buf()
        } else {
            root.join(path)
        };
        let abs = if abs.exists() {
            std::fs::canonicalize(&abs).ok()?
        } else if let Some(parent) = abs.parent().filter(|p| p.exists()) {
            let parent = std::fs::canonicalize(parent).ok()?;
            parent.join(abs.file_name()?)
        } else {
            abs
        };
        if abs.starts_with(&root) {
            Some(abs)
        } else {
            None
        }
    }

    pub fn normalize_in_workspace(&self, path: &Path) -> Option<PathBuf> {
        self.all_roots()
            .find_map(|root| self.normalize_under_root(root, path))
    }

    pub fn photonix_dir(&self) -> PathBuf {
        self.root.join(".photonix")
    }

    pub fn load_session(&self) -> Session {
        let path = self.photonix_dir().join("session.json");
        if path.exists() {
            if let Ok(bytes) = std::fs::read(path) {
                if let Ok(s) = serde_json::from_slice(&bytes) {
                    return s;
                }
            }
        }
        Session {
            workspace_id: Some(self.id.clone()),
            documents: Vec::new(),
            work_mode: WorkMode::Create,
            layout: SessionLayout::default(),
            extra_roots: Vec::new(),
        }
    }

    pub fn save_session(&self, session: &Session) -> Result<(), WorkspaceError> {
        if self.root.is_file() {
            return Ok(());
        }
        let dir = self.photonix_dir();
        std::fs::create_dir_all(&dir)?;
        let json = serde_json::to_vec_pretty(session)?;
        std::fs::write(dir.join("session.json"), json)?;
        Ok(())
    }

    pub fn load_ignore(&self) -> IgnoreMatcher {
        if self.root.is_file() {
            return IgnoreMatcher::empty();
        }
        IgnoreMatcher::load(&self.root)
    }

    pub fn load_settings_overlay(&self) -> photonix_settings::EditorSettings {
        let path = self.photonix_dir().join("workspace.toml");
        if !path.exists() {
            return self.settings_overlay.clone();
        }
        let Ok(text) = std::fs::read_to_string(&path) else {
            return self.settings_overlay.clone();
        };
        let Ok(file) = toml::from_str::<WorkspaceToml>(&text) else {
            return self.settings_overlay.clone();
        };
        let mut overlay = self.settings_overlay.clone();
        if let Some(settings) = file.settings {
            if let Some(tab) = settings.tab_size {
                overlay.tab_size = tab;
            }
            if let Some(spaces) = settings.insert_spaces {
                overlay.insert_spaces = spaces;
            }
            if let Some(eol) = settings.default_eol {
                overlay.default_eol = eol;
            }
            if let Some(enc) = settings.default_encoding {
                overlay.default_encoding = enc;
            }
        }
        overlay
    }

    /// Optional workspace theme override from `.photonix/workspace.toml` `[theme]`.
    pub fn load_theme_overlay(&self) -> Option<WorkspaceThemeOverlay> {
        let path = self.photonix_dir().join("workspace.toml");
        if !path.exists() {
            return None;
        }
        let text = std::fs::read_to_string(&path).ok()?;
        let file = toml::from_str::<WorkspaceToml>(&text).ok()?;
        file.theme.map(Into::into)
    }
}

#[derive(Debug, Clone, Default)]
pub struct WorkspaceThemeOverlay {
    pub name: Option<String>,
    pub appearance: Option<String>,
}

#[derive(Debug, Deserialize)]
struct WorkspaceToml {
    #[serde(default)]
    settings: Option<WorkspaceSettingsToml>,
    #[serde(default)]
    theme: Option<WorkspaceThemeOverlayToml>,
}

#[derive(Debug, Deserialize)]
struct WorkspaceThemeOverlayToml {
    name: Option<String>,
    appearance: Option<String>,
}

impl From<WorkspaceThemeOverlayToml> for WorkspaceThemeOverlay {
    fn from(value: WorkspaceThemeOverlayToml) -> Self {
        Self {
            name: value.name,
            appearance: value.appearance,
        }
    }
}

#[derive(Debug, Deserialize)]
struct WorkspaceSettingsToml {
    tab_size: Option<u32>,
    insert_spaces: Option<bool>,
    default_eol: Option<String>,
    default_encoding: Option<String>,
}

pub fn sanitize_relative(path: &Path) -> bool {
    !path.components().any(|c| matches!(c, Component::ParentDir))
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn contains_file_under_root() {
        let dir = tempdir().unwrap();
        let file = dir.path().join("a.txt");
        std::fs::write(&file, b"hi").unwrap();
        let ws = Workspace::open(dir.path().to_path_buf());
        assert!(ws.contains(&file));
    }

    #[test]
    fn workspace_single_file_target() {
        let dir = tempdir().unwrap();
        let file = dir.path().join("document.txt");
        std::fs::write(&file, b"hello single file").unwrap();
        let ws = Workspace::open(file.clone());
        assert_eq!(ws.name, "document.txt");
        assert!(ws.contains(&file));
        assert!(!ws.contains(&dir.path().join("other.txt")));
        assert!(ws.save_session(&Session {
            workspace_id: None,
            documents: Vec::new(),
            work_mode: WorkMode::Create,
            layout: SessionLayout::default(),
            extra_roots: Vec::new(),
        }).is_ok());
    }

    #[test]
    fn workspace_id_stable_across_open() {
        let dir = tempdir().unwrap();
        let ws1 = Workspace::open(dir.path().to_path_buf());
        let id1 = ws1.id.clone();
        let ws2 = Workspace::open(dir.path().to_path_buf());
        assert_eq!(ws1.id, ws2.id);
        assert_eq!(id1, ws2.id);
    }
}
