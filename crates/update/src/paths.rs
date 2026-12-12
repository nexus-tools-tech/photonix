use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use crate::flavor::{app_install_dir, detect_flavor, InstallFlavor};

const STALE_AGE: Duration = Duration::from_secs(24 * 60 * 60);

/// True when debug builds may contact an update feed (explicit test base URL).
pub fn update_test_allowed() -> bool {
    std::env::var("PHOTONIX_UPDATE_BASE").is_ok()
}

/// Update working directory for staging downloads and install trees.
pub fn update_work_dir() -> anyhow::Result<PathBuf> {
    let flavor = detect_flavor();
    match flavor {
        InstallFlavor::Portable | InstallFlavor::UserInstall => {
            let exe = std::env::current_exe()?;
            let dir = exe
                .parent()
                .ok_or_else(|| anyhow::anyhow!("no exe parent"))?
                .join(".photonix-update");
            std::fs::create_dir_all(&dir)?;
            Ok(dir)
        }
        InstallFlavor::AppImage | InstallFlavor::MacApp => {
            let dir = dirs::data_local_dir()
                .map(|d| d.join("Photonix").join("updates"))
                .ok_or_else(|| anyhow::anyhow!("no local data dir"))?;
            std::fs::create_dir_all(&dir)?;
            Ok(dir)
        }
        _ => {
            let dir = dirs::data_local_dir()
                .map(|d| d.join("Photonix").join("updates"))
                .ok_or_else(|| anyhow::anyhow!("no local data dir"))?;
            std::fs::create_dir_all(&dir)?;
            Ok(dir)
        }
    }
}

/// Windows portable / per-user install tree uses `{app}/data` for KVP (matches helper).
pub fn is_windows_app_tree(app_dir: &Path) -> bool {
    app_dir.join("photonix.exe").is_file() && app_dir.join(helper_binary_name()).is_file()
}

/// KVP directory for a given app install root (used by helper via `--app-dir`).
pub fn kvp_dir_for_app(app_dir: &Path) -> PathBuf {
    if is_windows_app_tree(app_dir) {
        app_dir.join("data")
    } else {
        dirs::config_dir()
            .map(|d| d.join("Photonix"))
            .unwrap_or_else(|| app_dir.join("data"))
    }
}

/// Log directory for a given app install root (used by helper via `--app-dir`).
pub fn log_dir_for_app(app_dir: &Path) -> PathBuf {
    if is_windows_app_tree(app_dir) {
        app_dir.join("data").join("logs")
    } else {
        dirs::data_local_dir()
            .map(|d| d.join("Photonix").join("logs"))
            .unwrap_or_else(|| app_dir.join("data").join("logs"))
    }
}

pub fn kvp_dir() -> Option<PathBuf> {
    match detect_flavor() {
        InstallFlavor::Portable | InstallFlavor::UserInstall => std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(kvp_dir_for_app)),
        InstallFlavor::AppImage | InstallFlavor::MacApp | InstallFlavor::Managed => {
            dirs::config_dir().map(|d| d.join("Photonix"))
        }
        _ => dirs::config_dir().map(|d| d.join("Photonix")),
    }
}

pub fn log_dir() -> Option<PathBuf> {
    match detect_flavor() {
        InstallFlavor::Portable | InstallFlavor::UserInstall => std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(log_dir_for_app)),
        InstallFlavor::AppImage | InstallFlavor::MacApp | InstallFlavor::Managed => {
            dirs::data_local_dir().map(|d| d.join("Photonix").join("logs"))
        }
        _ => dirs::data_local_dir().map(|d| d.join("Photonix").join("logs")),
    }
}

/// Resolve `.app` bundle root from `{bundle}.app/Contents/MacOS/{binary}` (testable on all OSes).
pub fn macos_bundle_path_from_exe(exe: &Path) -> Option<PathBuf> {
    let macos_dir = exe.parent()?;
    if macos_dir.file_name()?.to_string_lossy() != "MacOS" {
        return None;
    }
    let contents = macos_dir.parent()?;
    if contents.file_name()?.to_string_lossy() != "Contents" {
        return None;
    }
    contents.parent().map(PathBuf::from)
}

pub fn macos_app_bundle_path() -> anyhow::Result<PathBuf> {
    let exe = app_install_dir().ok_or_else(|| anyhow::anyhow!("no app dir"))?;
    macos_bundle_path_from_exe(&exe).ok_or_else(|| anyhow::anyhow!("not in .app bundle"))
}

#[cfg(not(windows))]
pub fn unix_single_instance_sock_path() -> PathBuf {
    let uid = unsafe { libc::getuid() };
    std::env::temp_dir().join(format!("photonix-{uid}.sock"))
}

/// Path to spawn for post-update relaunch.
/// On macOS, call **before** bundle swap; after swap `current_exe()` still points at `.app.bak`.
pub fn relaunch_binary_path(flavor: InstallFlavor) -> anyhow::Result<PathBuf> {
    match flavor {
        InstallFlavor::AppImage => std::env::var("APPIMAGE")
            .map(PathBuf::from)
            .map_err(|_| anyhow::anyhow!("APPIMAGE not set")),
        InstallFlavor::MacApp => macos_app_bundle_path(),
        InstallFlavor::Portable | InstallFlavor::UserInstall => {
            let app_dir = app_install_dir().ok_or_else(|| anyhow::anyhow!("no app dir"))?;
            #[cfg(windows)]
            {
                Ok(app_dir.join("photonix.exe"))
            }
            #[cfg(not(windows))]
            {
                Ok(app_dir.join("photonix"))
            }
        }
        other => anyhow::bail!("no relaunch path for flavor {other}"),
    }
}

/// Remove stale `helper-run*.exe` copies from prior update attempts.
#[cfg(windows)]
pub fn cleanup_stale_helper_run_copies(work: &Path) -> anyhow::Result<()> {
    if !work.is_dir() {
        return Ok(());
    }
    for entry in std::fs::read_dir(work)? {
        let entry = entry?;
        if !entry.file_type()?.is_file() {
            continue;
        }
        let name = entry.file_name();
        let name_str = name.to_string_lossy();
        if name_str.starts_with("helper-run") && name_str.ends_with(".exe") {
            let _ = std::fs::remove_file(entry.path());
        }
    }
    Ok(())
}

/// Resolve a helper executable copy outside `install/` safe to run during swap.
#[cfg(windows)]
pub fn resolve_helper_spawn_path(work: &Path, app_dir: &Path) -> anyhow::Result<PathBuf> {
    cleanup_stale_helper_run_copies(work)?;
    let staged = work.join("install").join(helper_binary_name());
    let source = if staged.is_file() {
        staged
    } else {
        let live = app_dir.join(helper_binary_name());
        anyhow::ensure!(live.is_file(), "update helper missing");
        live
    };
    let run_copy = work.join(format!("helper-run-{}.exe", std::process::id()));
    std::fs::copy(&source, &run_copy)?;
    Ok(run_copy)
}

#[cfg(not(windows))]
pub fn cleanup_stale_helper_run_copies(_work: &Path) -> anyhow::Result<()> {
    Ok(())
}

#[cfg(not(windows))]
pub fn resolve_helper_spawn_path(_work: &Path, _app_dir: &Path) -> anyhow::Result<PathBuf> {
    anyhow::bail!("helper spawn path is Windows-only")
}

pub fn cleanup_stale_update_work(work: &Path) -> anyhow::Result<()> {
    if !work.exists() {
        return Ok(());
    }
    let has_pending = work.join("pending.flag").is_file();
    let now = SystemTime::now();
    for entry in std::fs::read_dir(work)? {
        let entry = entry?;
        let meta = entry.metadata()?;
        let stale = meta
            .modified()
            .ok()
            .map(|m| now.duration_since(m).unwrap_or(Duration::ZERO) > STALE_AGE)
            .unwrap_or(false);
        if !stale {
            continue;
        }
        let name = entry.file_name();
        let name_str = name.to_string_lossy();
        if matches!(
            name_str.as_ref(),
            "pending.flag"
                | "helper-spawned.flag"
                | "relaunch.flag"
                | "staged-version.txt"
                | "notes_url.txt"
        ) {
            continue;
        }
        if has_pending && matches!(name_str.as_ref(), "install" | "Photonix-new.AppImage") {
            continue;
        }
        if meta.is_dir() {
            let _ = std::fs::remove_dir_all(entry.path());
        } else if name_str.starts_with("download.")
            || (name_str.starts_with("helper-run") && name_str.ends_with(".exe"))
        {
            let _ = std::fs::remove_file(entry.path());
        }
    }
    Ok(())
}

/// Remove stale subdirectories under the update work dir (24h+).
pub fn cleanup_stale_update_dirs(work: &Path) -> anyhow::Result<()> {
    cleanup_stale_update_work(work)
}

#[cfg(windows)]
pub fn helper_binary_name() -> &'static str {
    "photonix-update-helper.exe"
}

#[cfg(not(windows))]
pub fn helper_binary_name() -> &'static str {
    "photonix-update-helper"
}

#[cfg(test)]
mod tests {
    use super::*;

    // resolve_helper_spawn_path is Windows-only (non-Windows builds bail by design).
    #[cfg(windows)]
    #[test]
    fn resolve_helper_always_uses_helper_run_copy() {
        let root = tempfile::tempdir().unwrap();
        let app = root.path().join("app");
        let work = root.path().join("work");
        let install = work.join("install");
        std::fs::create_dir_all(&app).unwrap();
        std::fs::create_dir_all(&install).unwrap();
        std::fs::write(app.join("photonix-update-helper.exe"), b"live").unwrap();
        std::fs::write(install.join("photonix-update-helper.exe"), b"staged").unwrap();
        let path = resolve_helper_spawn_path(&work, &app).unwrap();
        assert_eq!(
            path,
            work.join(format!("helper-run-{}.exe", std::process::id()))
        );
        assert_ne!(path, install.join("photonix-update-helper.exe"));
        assert_ne!(path, app.join("photonix-update-helper.exe"));
        assert_eq!(std::fs::read(&path).unwrap(), b"staged");
    }

    #[cfg(windows)]
    #[test]
    fn resolve_helper_run_copy_outside_install_when_only_live_helper() {
        let root = tempfile::tempdir().unwrap();
        let app = root.path().join("app");
        let work = root.path().join("work");
        std::fs::create_dir_all(&app).unwrap();
        std::fs::create_dir_all(&work).unwrap();
        std::fs::write(app.join("photonix-update-helper.exe"), b"live").unwrap();
        let path = resolve_helper_spawn_path(&work, &app).unwrap();
        assert_eq!(
            path,
            work.join(format!("helper-run-{}.exe", std::process::id()))
        );
        assert_eq!(std::fs::read(&path).unwrap(), b"live");
    }

    #[cfg(windows)]
    #[test]
    fn resolve_helper_run_replaces_stale_copy() {
        let root = tempfile::tempdir().unwrap();
        let app = root.path().join("app");
        let work = root.path().join("work");
        std::fs::create_dir_all(&app).unwrap();
        std::fs::create_dir_all(&work).unwrap();
        std::fs::write(app.join("photonix-update-helper.exe"), b"v1").unwrap();
        std::fs::write(work.join("helper-run-99999.exe"), b"stale").unwrap();
        let path = resolve_helper_spawn_path(&work, &app).unwrap();
        assert!(!work.join("helper-run-99999.exe").exists());
        assert_eq!(std::fs::read(&path).unwrap(), b"v1");
    }

    #[test]
    fn macos_bundle_path_from_exe_and_survives_bak_rename() {
        let root = tempfile::tempdir().unwrap();
        let bundle = root.path().join("Photonix.app");
        let macos = bundle.join("Contents/MacOS");
        std::fs::create_dir_all(&macos).unwrap();
        let exe = macos.join("photonix");
        std::fs::write(&exe, b"x").unwrap();
        let relaunch = macos_bundle_path_from_exe(&exe).unwrap();
        assert_eq!(relaunch, bundle);
        let bak = root.path().join("Photonix.app.bak");
        std::fs::rename(&bundle, &bak).unwrap();
        assert_eq!(relaunch, root.path().join("Photonix.app"));
        assert!(!relaunch.to_string_lossy().ends_with(".bak"));
    }

    #[test]
    fn cleanup_stale_update_work_keeps_recent_downloads() {
        let root = tempfile::tempdir().unwrap();
        let work = root.path().join("work");
        std::fs::create_dir_all(&work).unwrap();
        std::fs::write(work.join("download.zip"), b"x").unwrap();
        std::fs::write(work.join("pending.flag"), b"1.0.0").unwrap();
        cleanup_stale_update_work(&work).unwrap();
        assert!(work.join("download.zip").exists());
        assert!(work.join("pending.flag").exists());
    }

    #[test]
    fn kvp_dir_for_app_uses_data_without_portable_env() {
        let root = tempfile::tempdir().unwrap();
        let app = root.path().join("app");
        std::fs::create_dir_all(&app).unwrap();
        std::fs::write(app.join("photonix.exe"), b"x").unwrap();
        std::fs::write(app.join(helper_binary_name()), b"h").unwrap();
        assert_eq!(kvp_dir_for_app(&app), app.join("data"));
        assert_eq!(log_dir_for_app(&app), app.join("data").join("logs"));
    }
}
