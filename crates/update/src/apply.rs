use std::path::{Path, PathBuf};

use crate::flavor::{app_install_dir, InstallFlavor};
use crate::kvp::{clear_update_session_flags, pending_flag_path, write_staging_notes_url};
use crate::paths::{cleanup_stale_helper_run_copies, resolve_helper_spawn_path};

#[derive(Debug, Clone)]
pub struct StagedUpdate {
    pub version: String,
    pub flavor: InstallFlavor,
    pub work_dir: PathBuf,
    pub install_dir: PathBuf,
    pub notes_url: Option<String>,
}

#[derive(Debug, Clone)]
pub enum RestartAction {
    QuitOnly,
    #[cfg(windows)]
    SpawnHelper {
        helper: PathBuf,
        app_dir: PathBuf,
        work_dir: PathBuf,
        launch: bool,
        wait_pid: u32,
    },
    /// Swap is deferred until `finalize_on_quit` (Unix / quit-without-restart).
    QuitForSwap {
        relaunch: bool,
    },
}

pub async fn apply_staged_update(
    flavor: InstallFlavor,
    downloaded: &Path,
    work_dir: &Path,
    version: &str,
    notes_url: &str,
) -> anyhow::Result<StagedUpdate> {
    clear_update_session_flags(work_dir);
    let _ = cleanup_stale_helper_run_copies(work_dir);
    let _ = std::fs::remove_file(pending_flag_path(work_dir));
    crate::kvp::clear_staged_version();

    let install_dir = work_dir.join("install");
    if install_dir.exists() {
        tokio::fs::remove_dir_all(&install_dir).await?;
    }
    tokio::fs::create_dir_all(&install_dir).await?;
    write_staging_notes_url(work_dir, notes_url)?;

    match flavor {
        InstallFlavor::Portable | InstallFlavor::UserInstall => {
            extract_zip(downloaded, &install_dir)?;
            normalize_install_root(&install_dir)?;
        }
        InstallFlavor::MacApp => {
            extract_tar_gz(downloaded, &install_dir)?;
            normalize_macos_staging(&install_dir)?;
        }
        InstallFlavor::AppImage => {
            let target = work_dir.join("Photonix-new.AppImage");
            tokio::fs::copy(downloaded, &target).await?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let mut perms = tokio::fs::metadata(&target).await?.permissions();
                perms.set_mode(0o755);
                tokio::fs::set_permissions(&target, perms).await?;
            }
        }
        _ => anyhow::bail!("flavor {flavor:?} cannot stage in place"),
    }

    tokio::fs::write(pending_flag_path(work_dir), version.as_bytes()).await?;

    Ok(StagedUpdate {
        version: version.to_string(),
        flavor,
        work_dir: work_dir.to_path_buf(),
        install_dir,
        notes_url: Some(notes_url.to_string()),
    })
}

pub fn is_staged_update_ready(work_dir: &Path, flavor: InstallFlavor, version: &str) -> bool {
    let flag = pending_flag_path(work_dir);
    if !flag.is_file() {
        return false;
    }
    let Ok(staged_ver) = std::fs::read_to_string(&flag) else {
        return false;
    };
    if staged_ver.trim() != version {
        return false;
    }
    let install_dir = work_dir.join("install");
    match flavor {
        InstallFlavor::Portable | InstallFlavor::UserInstall => {
            install_dir.is_dir() && executable_at_root(&install_dir)
        }
        InstallFlavor::MacApp => {
            install_dir.is_dir() && has_app_bundle(&install_dir)
        }
        InstallFlavor::AppImage => {
            work_dir.join("Photonix-new.AppImage").is_file()
        }
        _ => false,
    }
}

pub fn restart_plan(staged: &StagedUpdate) -> anyhow::Result<RestartAction> {
    match staged.flavor {
        InstallFlavor::Portable | InstallFlavor::UserInstall => {
            let app_dir = app_install_dir().ok_or_else(|| anyhow::anyhow!("no app dir"))?;
            #[cfg(windows)]
            {
                let helper = resolve_helper_spawn_path(&staged.work_dir, &app_dir)?;
                Ok(RestartAction::SpawnHelper {
                    helper,
                    app_dir,
                    work_dir: staged.work_dir.clone(),
                    launch: true,
                    wait_pid: std::process::id(),
                })
            }
            #[cfg(not(windows))]
            {
                let _ = app_dir;
                return Ok(RestartAction::QuitForSwap { relaunch: true });
            }
        }
        InstallFlavor::AppImage | InstallFlavor::MacApp => {
            Ok(RestartAction::QuitForSwap { relaunch: true })
        }
        _ => anyhow::bail!("no restart plan for {:?}", staged.flavor),
    }
}

pub fn cleanup_previous_update_backups() {
    let flavor = crate::flavor::detect_flavor();
    if !matches!(
        flavor,
        InstallFlavor::Portable
            | InstallFlavor::UserInstall
            | InstallFlavor::MacApp
            | InstallFlavor::AppImage
    ) {
        return;
    }
    let Some(notify) = crate::kvp::pending_update_notification() else {
        return;
    };
    if notify.version != crate::version::current_app_version() {
        return;
    }

    if let Some(app_dir) = app_install_dir() {
        let old = app_dir.join(".photonix-old");
        if old.exists() {
            let _ = std::fs::remove_dir_all(old);
        }
    }

    #[cfg(unix)]
    {
        if flavor == InstallFlavor::AppImage {
            if let Ok(image) = std::env::var("APPIMAGE") {
                let bak = PathBuf::from(format!("{image}.bak"));
                if bak.exists() {
                    let _ = std::fs::remove_file(bak);
                }
            }
        }
        if flavor == InstallFlavor::MacApp {
            if let Some(app_dir) = app_install_dir() {
                if let Some(bundle) = app_dir.parent().and_then(|p| p.parent()) {
                    if let Some(name) = bundle.file_name() {
                        let parent = bundle.parent().unwrap_or(bundle);
                        let bak = parent.join(format!("{}.bak", name.to_string_lossy()));
                        if bak.exists() {
                            let _ = std::fs::remove_dir_all(bak);
                        }
                    }
                }
            }
        }
    }

    crate::kvp::clear_staged_version();
}

#[cfg_attr(windows, allow(dead_code))]
pub fn apply_portable_swap(staged: &StagedUpdate) -> anyhow::Result<()> {
    let app_dir = app_install_dir().ok_or_else(|| anyhow::anyhow!("no app dir"))?;
    swap_portable_into(&app_dir, &staged.install_dir)
}

#[cfg_attr(not(windows), allow(dead_code))]
pub fn swap_portable_into(app_dir: &Path, install_dir: &Path) -> anyhow::Result<()> {
    let old_dir = app_dir.join(".photonix-old");
    if old_dir.exists() {
        std::fs::remove_dir_all(&old_dir)?;
    }
    std::fs::create_dir_all(&old_dir)?;

    let mut backed_up = Vec::new();
    let result = (|| -> anyhow::Result<()> {
        for entry in std::fs::read_dir(install_dir)? {
            let entry = entry?;
            let name = entry.file_name();
            let name_str = name.to_string_lossy();
            if name_str == "data" {
                continue;
            }
            let src = entry.path();
            let dst = app_dir.join(&name);
            if (name_str == "themes" || name_str == "locales") && src.is_dir() && dst.is_dir() {
                merge_dir_contents(&src, &dst)?;
                continue;
            }
            if dst.exists() {
                let backup = old_dir.join(&name);
                backup_and_replace(&dst, &backup)?;
                backed_up.push((backup, dst.clone()));
            }
            if src.is_dir() {
                copy_dir_recursive(&src, &dst)?;
            } else {
                if let Some(parent) = dst.parent() {
                    std::fs::create_dir_all(parent)?;
                }
                std::fs::copy(&src, &dst)?;
            }
        }
        #[cfg(windows)]
        anyhow::ensure!(
            app_dir.join("photonix.exe").exists(),
            "staged photonix.exe missing"
        );
        Ok(())
    })();

    if result.is_err() {
        for (backup, dst) in backed_up.into_iter().rev() {
            restore_backup(&backup, &dst);
        }
        return result;
    }
    Ok(())
}

#[cfg(unix)]
pub fn apply_appimage_swap(staged: &StagedUpdate) -> anyhow::Result<()> {
    let new_image = staged.work_dir.join("Photonix-new.AppImage");
    let target = std::env::var("APPIMAGE")
        .map(PathBuf::from)
        .map_err(|_| anyhow::anyhow!("APPIMAGE not set; cannot swap AppImage in place"))?;
    let bak = PathBuf::from(format!("{}.bak", target.display()));
    if bak.exists() {
        std::fs::remove_file(&bak)?;
    }
    if target.exists() {
        std::fs::rename(&target, &bak)?;
    }
    if let Err(err) = std::fs::rename(&new_image, &target) {
        if bak.exists() {
            let _ = std::fs::rename(&bak, &target);
        }
        return Err(err.into());
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mut perms = std::fs::metadata(&target)?.permissions();
        perms.set_mode(0o755);
        std::fs::set_permissions(&target, perms)?;
    }
    Ok(())
}

#[cfg(unix)]
pub fn apply_macos_bundle_swap(staged: &StagedUpdate) -> anyhow::Result<()> {
    let app_dir = app_install_dir().ok_or_else(|| anyhow::anyhow!("no exe"))?;
    let bundle = app_dir
        .parent()
        .and_then(|p| p.parent())
        .ok_or_else(|| anyhow::anyhow!("not in .app bundle"))?;
    let bundle_name = bundle
        .file_name()
        .ok_or_else(|| anyhow::anyhow!("no bundle name"))?;
    let parent = bundle
        .parent()
        .ok_or_else(|| anyhow::anyhow!("no bundle parent"))?;

    let new_bundle = std::fs::read_dir(&staged.install_dir)?
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .find(|p| p.extension().map(|x| x == "app").unwrap_or(false))
        .ok_or_else(|| anyhow::anyhow!("no .app in staged update"))?;

    let bak = parent.join(format!("{}.bak", bundle_name.to_string_lossy()));
    if bak.exists() {
        std::fs::remove_dir_all(&bak)?;
    }
    std::fs::rename(bundle, &bak)?;
    if let Err(err) = std::fs::rename(&new_bundle, bundle) {
        let _ = std::fs::rename(&bak, bundle);
        return Err(err.into());
    }
    Ok(())
}

fn normalize_macos_staging(install_dir: &Path) -> anyhow::Result<()> {
    for _ in 0..8 {
        if has_app_bundle(install_dir) {
            return Ok(());
        }
        let entries: Vec<_> = std::fs::read_dir(install_dir)?
            .filter_map(|e| e.ok())
            .collect();
        if entries.len() == 1 && entries[0].file_type()?.is_dir() {
            let wrapper = entries[0].path();
            if wrapper.extension().map(|x| x == "app").unwrap_or(false) {
                return Ok(());
            }
            for entry in std::fs::read_dir(&wrapper)? {
                let entry = entry?;
                let dest = install_dir.join(entry.file_name());
                if dest.exists() {
                    if dest.is_dir() {
                        std::fs::remove_dir_all(&dest)?;
                    } else {
                        std::fs::remove_file(&dest)?;
                    }
                }
                std::fs::rename(entry.path(), &dest)?;
            }
            std::fs::remove_dir(&wrapper)?;
        } else {
            break;
        }
    }
    anyhow::ensure!(
        has_app_bundle(install_dir),
        "staged update missing .app bundle"
    );
    Ok(())
}

fn has_app_bundle(dir: &Path) -> bool {
    std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .filter_map(|e| e.ok())
        .any(|e| e.path().extension().map(|x| x == "app").unwrap_or(false))
}

fn normalize_install_root(install_dir: &Path) -> anyhow::Result<()> {
    if executable_at_root(install_dir) {
        return Ok(());
    }
    let entries: Vec<_> = std::fs::read_dir(install_dir)?
        .filter_map(|e| e.ok())
        .collect();
    if entries.len() == 1 && entries[0].file_type()?.is_dir() {
        let wrapper = entries[0].path();
        for entry in std::fs::read_dir(&wrapper)? {
            let entry = entry?;
            let dest = install_dir.join(entry.file_name());
            if dest.exists() {
                if dest.is_dir() {
                    std::fs::remove_dir_all(&dest)?;
                } else {
                    std::fs::remove_file(&dest)?;
                }
            }
            std::fs::rename(entry.path(), &dest)?;
        }
        std::fs::remove_dir(&wrapper)?;
    }
    anyhow::ensure!(
        executable_at_root(install_dir),
        "staged update missing application binary at install root"
    );
    Ok(())
}

fn executable_at_root(dir: &Path) -> bool {
    dir.join("photonix.exe").is_file() || dir.join("photonix").is_file()
}

fn backup_and_replace(dst: &Path, backup: &Path) -> anyhow::Result<()> {
    if dst.is_dir() {
        if backup.exists() {
            std::fs::remove_dir_all(backup)?;
        }
        std::fs::rename(dst, backup)?;
    } else {
        if backup.exists() {
            std::fs::remove_file(backup)?;
        }
        std::fs::rename(dst, backup)?;
    }
    Ok(())
}

fn restore_backup(backup: &Path, dst: &Path) {
    if !backup.exists() {
        return;
    }
    if dst.exists() {
        if dst.is_dir() {
            let _ = std::fs::remove_dir_all(dst);
        } else {
            let _ = std::fs::remove_file(dst);
        }
    }
    let _ = std::fs::rename(backup, dst);
}

fn extract_zip(archive: &Path, dest: &Path) -> anyhow::Result<()> {
    let file = std::fs::File::open(archive)?;
    let mut zip = zip::ZipArchive::new(file)?;
    for i in 0..zip.len() {
        let mut entry = zip.by_index(i)?;
        let Some(name) = entry.enclosed_name() else {
            continue;
        };
        let outpath = dest.join(name);
        if entry.is_dir() {
            std::fs::create_dir_all(&outpath)?;
        } else {
            if let Some(p) = outpath.parent() {
                std::fs::create_dir_all(p)?;
            }
            let mut outfile = std::fs::File::create(&outpath)?;
            std::io::copy(&mut entry, &mut outfile)?;
        }
    }
    Ok(())
}

fn extract_tar_gz(archive: &Path, dest: &Path) -> anyhow::Result<()> {
    let file = std::fs::File::open(archive)?;
    let gz = flate2::read::GzDecoder::new(file);
    let mut tar = tar::Archive::new(gz);
    tar.unpack(dest)?;
    Ok(())
}

#[cfg_attr(windows, allow(dead_code))]
fn merge_dir_contents(src: &Path, dst: &Path) -> anyhow::Result<()> {
    std::fs::create_dir_all(dst)?;
    for entry in std::fs::read_dir(src)? {
        let entry = entry?;
        let ty = entry.file_type()?;
        let from = entry.path();
        let to = dst.join(entry.file_name());
        if ty.is_dir() {
            merge_dir_contents(&from, &to)?;
        } else {
            if let Some(parent) = to.parent() {
                std::fs::create_dir_all(parent)?;
            }
            std::fs::copy(&from, &to)?;
        }
    }
    Ok(())
}

#[cfg_attr(windows, allow(dead_code))]
fn copy_dir_recursive(src: &Path, dst: &Path) -> anyhow::Result<()> {
    std::fs::create_dir_all(dst)?;
    for entry in std::fs::read_dir(src)? {
        let entry = entry?;
        let ty = entry.file_type()?;
        let from = entry.path();
        let to = dst.join(entry.file_name());
        if ty.is_dir() {
            copy_dir_recursive(&from, &to)?;
        } else {
            std::fs::copy(&from, &to)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use tempfile::tempdir;

    // Tests below mutate the process-global APPIMAGE env var; serialize them
    // via the crate-wide test_support env lock (shared with flavor/download/lib
    // tests) so parallel test threads cannot clobber each other's APPIMAGE value
    // (observed flake on Linux CI: requires_env saw Ok(()) because the swap
    // test had set APPIMAGE concurrently).

    #[test]
    fn normalize_hoists_single_wrapper_dir() {
        let root = tempdir().unwrap();
        let install = root.path().join("install");
        std::fs::create_dir_all(install.join("Photonix-portable")).unwrap();
        std::fs::write(install.join("Photonix-portable/photonix.exe"), b"x").unwrap();
        normalize_install_root(&install).unwrap();
        assert!(install.join("photonix.exe").is_file());
    }

    #[test]
    fn normalize_macos_keeps_app_bundle() {
        let root = tempdir().unwrap();
        let install = root.path().join("install");
        std::fs::create_dir_all(install.join("Photonix.app/Contents/MacOS")).unwrap();
        std::fs::write(install.join("Photonix.app/Contents/MacOS/photonix"), b"x").unwrap();
        normalize_macos_staging(&install).unwrap();
        assert!(install
            .join("Photonix.app/Contents/MacOS/photonix")
            .is_file());
    }

    #[test]
    fn portable_swap_preserves_user_theme_files() {
        let root = tempdir().unwrap();
        let app_dir = root.path().join("app");
        let install_dir = root.path().join("install");
        std::fs::create_dir_all(app_dir.join("themes")).unwrap();
        std::fs::write(app_dir.join("themes/user.toml"), b"user=1").unwrap();
        std::fs::write(app_dir.join("themes/bundled.toml"), b"old=1").unwrap();
        #[cfg(windows)]
        std::fs::write(app_dir.join("photonix.exe"), b"old").unwrap();
        #[cfg(not(windows))]
        std::fs::write(app_dir.join("photonix"), b"old").unwrap();

        std::fs::create_dir_all(&install_dir).unwrap();
        std::fs::create_dir_all(install_dir.join("themes")).unwrap();
        std::fs::write(install_dir.join("themes/bundled.toml"), b"new=1").unwrap();
        #[cfg(windows)]
        std::fs::write(install_dir.join("photonix.exe"), b"new").unwrap();
        #[cfg(not(windows))]
        std::fs::write(install_dir.join("photonix"), b"new").unwrap();

        swap_portable_into(&app_dir, &install_dir).unwrap();

        assert_eq!(
            std::fs::read(app_dir.join("themes/user.toml")).unwrap(),
            b"user=1"
        );
        assert_eq!(
            std::fs::read(app_dir.join("themes/bundled.toml")).unwrap(),
            b"new=1"
        );
    }

    #[test]
    fn portable_swap_preserves_data_dir() {
        let root = tempdir().unwrap();
        let app_dir = root.path().join("app");
        let install_dir = root.path().join("install");
        std::fs::create_dir_all(app_dir.join("data")).unwrap();
        std::fs::write(app_dir.join("data/secrets.toml"), b"secret=1").unwrap();
        #[cfg(windows)]
        std::fs::write(app_dir.join("photonix.exe"), b"old").unwrap();
        #[cfg(not(windows))]
        std::fs::write(app_dir.join("photonix"), b"old").unwrap();

        std::fs::create_dir_all(&install_dir).unwrap();
        #[cfg(windows)]
        std::fs::write(install_dir.join("photonix.exe"), b"new").unwrap();
        #[cfg(not(windows))]
        std::fs::write(install_dir.join("photonix"), b"new").unwrap();
        std::fs::create_dir_all(install_dir.join("data")).unwrap();
        std::fs::write(install_dir.join("data/secrets.toml"), b"ignored").unwrap();

        swap_portable_into(&app_dir, &install_dir).unwrap();

        assert_eq!(
            std::fs::read(app_dir.join("data/secrets.toml")).unwrap(),
            b"secret=1"
        );
        #[cfg(windows)]
        assert_eq!(std::fs::read(app_dir.join("photonix.exe")).unwrap(), b"new");
        #[cfg(not(windows))]
        assert_eq!(std::fs::read(app_dir.join("photonix")).unwrap(), b"new");
    }

    #[test]
    #[cfg(unix)]
    fn appimage_swap_replaces_target_and_leaves_bak() {
        let _lock = crate::test_support::env::lock();
        let root = tempdir().unwrap();
        let work = root.path().join("work");
        let appimage = root.path().join("Photonix.AppImage");
        std::fs::create_dir_all(&work).unwrap();
        std::fs::write(&appimage, b"old").unwrap();
        std::fs::write(work.join("Photonix-new.AppImage"), b"new").unwrap();
        std::env::set_var("APPIMAGE", &appimage);
        let staged = StagedUpdate {
            version: "1.0.0".into(),
            flavor: InstallFlavor::AppImage,
            work_dir: work.clone(),
            install_dir: work.join("install"),
            notes_url: None,
        };
        apply_appimage_swap(&staged).unwrap();
        assert_eq!(std::fs::read(&appimage).unwrap(), b"new");
        assert_eq!(
            std::fs::read(format!("{}.bak", appimage.display())).unwrap(),
            b"old"
        );
        std::env::remove_var("APPIMAGE");
    }

    #[test]
    fn relaunch_path_uses_appimage_env() {
        let _lock = crate::test_support::env::lock();
        std::env::set_var("APPIMAGE", "/tmp/Photonix.AppImage");
        let path = crate::paths::relaunch_binary_path(InstallFlavor::AppImage).unwrap();
        assert_eq!(path, PathBuf::from("/tmp/Photonix.AppImage"));
        std::env::remove_var("APPIMAGE");
    }

    #[test]
    #[cfg(unix)]
    fn appimage_swap_requires_appimage_env() {
        let _lock = crate::test_support::env::lock();
        std::env::remove_var("APPIMAGE");
        let root = tempdir().unwrap();
        let work = root.path().join("work");
        std::fs::create_dir_all(&work).unwrap();
        std::fs::write(work.join("Photonix-new.AppImage"), b"new").unwrap();
        let staged = StagedUpdate {
            version: "1.0.0".into(),
            flavor: InstallFlavor::AppImage,
            work_dir: work.clone(),
            install_dir: work.join("install"),
            notes_url: None,
        };
        let err = apply_appimage_swap(&staged).unwrap_err();
        assert!(err.to_string().contains("APPIMAGE"), "{err}");
    }

    #[test]
    fn staged_update_ready_checks_flag_and_install_tree() {
        let root = tempdir().unwrap();
        let work = root.path().join("work");
        let install = work.join("install");
        std::fs::create_dir_all(&install).unwrap();

        assert!(!is_staged_update_ready(&work, InstallFlavor::Portable, "1.2.0"));

        std::fs::write(pending_flag_path(&work), b"1.1.0").unwrap();
        assert!(!is_staged_update_ready(&work, InstallFlavor::Portable, "1.2.0"));

        std::fs::write(pending_flag_path(&work), b"1.2.0\n").unwrap();
        assert!(!is_staged_update_ready(&work, InstallFlavor::Portable, "1.2.0"));

        #[cfg(windows)]
        std::fs::write(install.join("photonix.exe"), b"bin").unwrap();
        #[cfg(not(windows))]
        std::fs::write(install.join("photonix"), b"bin").unwrap();

        assert!(is_staged_update_ready(&work, InstallFlavor::Portable, "1.2.0"));
    }
}
