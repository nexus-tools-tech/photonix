use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

const PENDING_NOTIFY: &str = "update-pending-notify.json";
const STAGED_VERSION: &str = "update-staged-version";
const NOTES_URL_FILE: &str = "notes_url.txt";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct PendingUpdateNotify {
    pub version: String,
    #[serde(default)]
    pub notes_url: Option<String>,
}

fn kvp_path(name: &str) -> Option<PathBuf> {
    crate::paths::kvp_dir().map(|d| d.join(name))
}

pub fn write_staging_notes_url(work: &Path, notes_url: &str) -> anyhow::Result<()> {
    std::fs::write(work.join(NOTES_URL_FILE), notes_url.as_bytes())?;
    Ok(())
}

#[cfg_attr(windows, allow(dead_code))]
pub fn read_staging_notes_url(work: &Path) -> Option<String> {
    let text = std::fs::read_to_string(work.join(NOTES_URL_FILE)).ok()?;
    let trimmed = text.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_string())
    }
}

pub fn mark_update_applied(version: &str, notes_url: Option<&str>) -> anyhow::Result<()> {
    let Some(path) = kvp_path(PENDING_NOTIFY) else {
        return Ok(());
    };
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let payload = PendingUpdateNotify {
        version: version.to_string(),
        notes_url: notes_url.map(str::to_string),
    };
    std::fs::write(path, serde_json::to_vec(&payload)?)?;
    Ok(())
}

pub fn pending_update_notification() -> Option<PendingUpdateNotify> {
    let path = kvp_path(PENDING_NOTIFY)?;
    let bytes = std::fs::read(path).ok()?;
    serde_json::from_slice(&bytes).ok()
}

pub fn clear_pending_update_notification() {
    if let Some(path) = kvp_path(PENDING_NOTIFY) {
        let _ = std::fs::remove_file(path);
    }
}

pub fn write_staged_version(version: &str) -> anyhow::Result<()> {
    let work = crate::paths::update_work_dir()?;
    std::fs::write(work.join("staged-version.txt"), version.as_bytes())?;
    if let Some(path) = kvp_path(STAGED_VERSION) {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(path, version.as_bytes())?;
    }
    Ok(())
}

pub fn read_staged_version() -> Option<String> {
    if let Some(path) = kvp_path(STAGED_VERSION) {
        if let Ok(text) = std::fs::read_to_string(path) {
            let t = text.trim().to_string();
            if !t.is_empty() {
                return Some(t);
            }
        }
    }
    let work = crate::paths::update_work_dir().ok()?;
    let text = std::fs::read_to_string(work.join("staged-version.txt")).ok()?;
    let t = text.trim().to_string();
    if t.is_empty() {
        None
    } else {
        Some(t)
    }
}

pub fn clear_staged_version() {
    if let Some(path) = kvp_path(STAGED_VERSION) {
        let _ = std::fs::remove_file(path);
    }
    if let Ok(work) = crate::paths::update_work_dir() {
        let _ = std::fs::remove_file(work.join("staged-version.txt"));
        let _ = std::fs::remove_file(work.join(NOTES_URL_FILE));
    }
}

pub fn pending_flag_path(work: &Path) -> PathBuf {
    work.join("pending.flag")
}

const HELPER_SPAWNED: &str = "helper-spawned.flag";
const RELAUNCH_AFTER_UPDATE: &str = "relaunch.flag";

pub fn write_helper_spawned(work: &Path) -> anyhow::Result<()> {
    std::fs::write(
        work.join(HELPER_SPAWNED),
        std::process::id().to_string().as_bytes(),
    )?;
    Ok(())
}

pub fn helper_spawned_pid(work: &Path) -> Option<u32> {
    let text = std::fs::read_to_string(work.join(HELPER_SPAWNED)).ok()?;
    text.trim().parse().ok()
}

pub fn helper_spawned(work: &Path) -> bool {
    work.join(HELPER_SPAWNED).is_file()
}

/// Skip spawning only when this quit already spawned a helper (same PID in flag).
pub fn should_skip_helper_spawn(work: &Path) -> bool {
    helper_spawned_pid(work) == Some(std::process::id())
}

pub fn clear_helper_spawned(work: &Path) {
    let _ = std::fs::remove_file(work.join(HELPER_SPAWNED));
}

pub fn clear_relaunch_after_update(work: &Path) {
    let _ = std::fs::remove_file(work.join(RELAUNCH_AFTER_UPDATE));
}

/// Clear stale quit/spawn markers before a new staging cycle.
pub fn clear_update_session_flags(work: &Path) {
    clear_helper_spawned(work);
    clear_relaunch_after_update(work);
}

pub fn write_relaunch_after_update(work: &Path, relaunch: bool) -> anyhow::Result<()> {
    std::fs::write(
        work.join(RELAUNCH_AFTER_UPDATE),
        if relaunch { "true" } else { "false" },
    )?;
    Ok(())
}

pub fn read_relaunch_after_update(work: &Path) -> bool {
    std::fs::read_to_string(work.join(RELAUNCH_AFTER_UPDATE))
        .map(|s| s.trim() == "true")
        .unwrap_or(false)
}
