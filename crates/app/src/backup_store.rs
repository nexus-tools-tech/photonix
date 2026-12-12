//! Hot-exit backup store for unsaved / untitled document bodies.
//!
//! Lives under `{user_config}/Photonix/backups/` — never inside `.photonix`.

use std::io::Write;
use std::path::{Path, PathBuf};

use photonix_core::{Eol, LanguageHint};
use photonix_settings::{user_config_dir, SettingsError};
use serde::{Deserialize, Serialize};

/// Maximum single-document backup size (16 MiB UTF-8 bytes).
pub const BACKUP_MAX_BYTES: usize = 16 * 1024 * 1024;

pub const BACKUP_SCHEMA_VERSION: u32 = 1;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BackupEntryMeta {
    pub backup_id: String,
    #[serde(default)]
    pub path: Option<PathBuf>,
    #[serde(default)]
    pub untitled_id: Option<u32>,
    pub title: String,
    pub encoding: String,
    pub eol: String,
    pub language: String,
    #[serde(default)]
    pub disk_fingerprint: Option<u64>,
    #[serde(default)]
    pub byte_len: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BackupManifest {
    #[serde(default = "default_schema_version")]
    pub schema_version: u32,
    #[serde(default)]
    pub entries: Vec<BackupEntryMeta>,
}

fn default_schema_version() -> u32 {
    BACKUP_SCHEMA_VERSION
}

impl Default for BackupManifest {
    fn default() -> Self {
        Self {
            schema_version: BACKUP_SCHEMA_VERSION,
            entries: Vec::new(),
        }
    }
}

/// One document body to persist in the backup store.
#[derive(Debug, Clone)]
pub struct BackupItem {
    pub backup_id: String,
    pub path: Option<PathBuf>,
    pub untitled_id: Option<u32>,
    pub title: String,
    pub encoding: String,
    pub eol: Eol,
    pub language: LanguageHint,
    pub disk_fingerprint: Option<u64>,
    pub text: String,
}

/// Snapshot handed to a blocking write task.
#[derive(Debug, Clone)]
pub struct BackupSnapshot {
    pub workspace_key: String,
    pub items: Vec<BackupItem>,
    pub remove_ids: Vec<String>,
}

impl BackupSnapshot {
    pub fn write(self) -> Result<(), SettingsError> {
        if self.items.is_empty() && self.remove_ids.is_empty() {
            return Ok(());
        }
        let dir = backup_workspace_dir(&self.workspace_key)?;
        std::fs::create_dir_all(&dir)?;
        let mut manifest = load_manifest(&dir);
        for id in &self.remove_ids {
            remove_entry_files(&dir, id);
            manifest.entries.retain(|e| e.backup_id != *id);
        }
        for item in self.items {
            if item.text.len() > BACKUP_MAX_BYTES {
                photonix_logging::px_warn!(
                    target: "session",
                    op = "session.backup",
                    phase = "skip",
                    backup_id = %item.backup_id,
                    bytes = item.text.len(),
                    reason = "size_limit",
                    "backup skipped: exceeds size limit"
                );
                continue;
            }
            let body_path = dir.join(&item.backup_id);
            atomic_write(&body_path, item.text.as_bytes())?;
            let meta = BackupEntryMeta {
                backup_id: item.backup_id.clone(),
                path: item.path.clone(),
                untitled_id: item.untitled_id,
                title: item.title.clone(),
                encoding: item.encoding.clone(),
                eol: eol_label(item.eol).into(),
                language: language_label(item.language),
                disk_fingerprint: item.disk_fingerprint,
                byte_len: item.text.len(),
            };
            if let Some(pos) = manifest
                .entries
                .iter()
                .position(|e| e.backup_id == meta.backup_id)
            {
                manifest.entries[pos] = meta;
            } else {
                manifest.entries.push(meta);
            }
        }
        manifest.schema_version = BACKUP_SCHEMA_VERSION;
        let manifest_path = dir.join("manifest.json");
        atomic_write(&manifest_path, &serde_json::to_vec_pretty(&manifest)?)?;
        write_backup_index(&dir, &manifest)?;
        Ok(())
    }
}

#[derive(Debug, Clone)]
pub struct RestoredBackup {
    pub meta: BackupEntryMeta,
    pub text: String,
}

pub fn workspace_key_for(root: Option<&Path>, workspace_id: Option<&str>) -> String {
    if let Some(id) = workspace_id {
        return id.to_string();
    }
    if let Some(root) = root {
        return format!("path:{}", root.to_string_lossy().replace('\\', "/"));
    }
    "global".into()
}

pub fn load_backup(workspace_key: &str, backup_id: &str) -> Option<RestoredBackup> {
    let dir = backup_workspace_dir(workspace_key).ok()?;
    let manifest = load_manifest(&dir);
    let meta = manifest
        .entries
        .iter()
        .find(|e| e.backup_id == backup_id)?
        .clone();
    let body_path = dir.join(backup_id);
    let text = std::fs::read_to_string(&body_path).ok()?;
    Some(RestoredBackup { meta, text })
}

pub fn remove_backup(workspace_key: &str, backup_id: &str) -> Result<(), SettingsError> {
    let dir = backup_workspace_dir(workspace_key)?;
    if !dir.exists() {
        return Ok(());
    }
    let mut manifest = load_manifest(&dir);
    remove_entry_files(&dir, backup_id);
    manifest.entries.retain(|e| e.backup_id != backup_id);
    let manifest_path = dir.join("manifest.json");
    atomic_write(&manifest_path, &serde_json::to_vec_pretty(&manifest)?)?;
    write_backup_index(&dir, &manifest)?;
    Ok(())
}

/// All backup ids currently listed in the workspace manifest.
pub fn list_manifest_backup_ids(workspace_key: &str) -> Vec<String> {
    let Ok(dir) = backup_workspace_dir(workspace_key) else {
        return Vec::new();
    };
    load_manifest(&dir)
        .entries
        .iter()
        .map(|e| e.backup_id.clone())
        .collect()
}

pub fn eol_from_label(label: &str) -> Eol {
    match label.to_ascii_lowercase().as_str() {
        "crlf" => Eol::CrLf,
        _ => Eol::Lf,
    }
}

pub fn eol_label(eol: Eol) -> &'static str {
    match eol {
        Eol::Lf => "lf",
        Eol::CrLf => "crlf",
    }
}

pub fn language_from_label(label: &str) -> LanguageHint {
    match label {
        "markdown" => LanguageHint::Markdown,
        "rust" => LanguageHint::Rust,
        "javascript" => LanguageHint::JavaScript,
        "typescript" => LanguageHint::TypeScript,
        "python" => LanguageHint::Python,
        "go" => LanguageHint::Go,
        "json" => LanguageHint::Json,
        "yaml" => LanguageHint::Yaml,
        "toml" => LanguageHint::Toml,
        "html" => LanguageHint::Html,
        "css" => LanguageHint::Css,
        "shell" => LanguageHint::Shell,
        "sql" => LanguageHint::Sql,
        "srt" => LanguageHint::Srt,
        "c" => LanguageHint::C,
        "cpp" => LanguageHint::C,
        "java" => LanguageHint::Java,
        "csharp" => LanguageHint::CSharp,
        "ruby" => LanguageHint::Ruby,
        "php" => LanguageHint::Php,
        "custom" => LanguageHint::Custom,
        _ => LanguageHint::Plain,
    }
}

pub fn language_label(lang: LanguageHint) -> String {
    crate::status_bar::buffer_language_label(lang)
}

fn backups_root() -> Option<PathBuf> {
    #[cfg(test)]
    if let Some(dir) = TEST_BACKUPS_ROOT.with(|c| c.borrow().clone()) {
        return Some(dir);
    }
    user_config_dir().map(|d| d.join("backups"))
}

#[cfg(test)]
thread_local! {
    static TEST_BACKUPS_ROOT: std::cell::RefCell<Option<PathBuf>> =
        const { std::cell::RefCell::new(None) };
}

fn backup_workspace_dir(workspace_key: &str) -> Result<PathBuf, SettingsError> {
    let Some(root) = backups_root() else {
        return Err(SettingsError::Io(std::io::Error::new(
            std::io::ErrorKind::NotFound,
            "no user config dir",
        )));
    };
    Ok(root.join(sanitize_key(workspace_key)))
}

fn sanitize_key(key: &str) -> String {
    key.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == ':' {
                c
            } else {
                '_'
            }
        })
        .collect()
}

fn load_manifest(dir: &Path) -> BackupManifest {
    let path = dir.join("manifest.json");
    if path.exists() {
        if let Ok(bytes) = std::fs::read(&path) {
            if let Ok(m) = serde_json::from_slice::<BackupManifest>(&bytes) {
                return m;
            }
        }
    }
    BackupManifest::default()
}

fn write_backup_index(dir: &Path, manifest: &BackupManifest) -> Result<(), SettingsError> {
    let ids: Vec<&str> = manifest
        .entries
        .iter()
        .map(|e| e.backup_id.as_str())
        .collect();
    atomic_write(&dir.join("index.json"), &serde_json::to_vec_pretty(&ids)?)?;
    Ok(())
}

fn remove_entry_files(dir: &Path, backup_id: &str) {
    let body = dir.join(backup_id);
    let _ = std::fs::remove_file(body);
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn eol_roundtrip() {
        assert_eq!(eol_from_label("crlf"), Eol::CrLf);
        assert_eq!(eol_label(Eol::Lf), "lf");
    }

    #[test]
    fn workspace_key_global() {
        assert_eq!(workspace_key_for(None, None), "global");
    }

    struct OverrideBackupsRoot;

    impl OverrideBackupsRoot {
        fn install(dir: PathBuf) -> Self {
            TEST_BACKUPS_ROOT.with(|c| *c.borrow_mut() = Some(dir));
            Self
        }
    }

    impl Drop for OverrideBackupsRoot {
        fn drop(&mut self) {
            TEST_BACKUPS_ROOT.with(|c| *c.borrow_mut() = None);
        }
    }

    #[test]
    fn backup_write_read_roundtrip() {
        let tmp = tempfile::tempdir().unwrap();
        let _guard = OverrideBackupsRoot::install(tmp.path().to_path_buf());
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let key = format!("test-ws-{nonce}");
        let backup_id = format!("b1-{nonce}");
        let snapshot = BackupSnapshot {
            workspace_key: key.clone(),
            items: vec![BackupItem {
                backup_id: backup_id.clone(),
                path: None,
                untitled_id: Some(1),
                title: "untitled".into(),
                encoding: "UTF-8".into(),
                eol: Eol::Lf,
                language: LanguageHint::Plain,
                disk_fingerprint: None,
                text: "hello backup".into(),
            }],
            remove_ids: Vec::new(),
        };
        snapshot.write().expect("backup write");
        let restored = load_backup(&key, &backup_id).expect("backup loaded");
        assert_eq!(restored.text, "hello backup");
        assert_eq!(restored.meta.untitled_id, Some(1));
        remove_backup(&key, &backup_id).expect("backup remove");
    }
}
