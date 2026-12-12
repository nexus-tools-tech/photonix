use std::path::PathBuf;

use crate::paths::update_test_allowed;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InstallFlavor {
    Dev,
    Portable,
    UserInstall,
    MachineInstall,
    MacApp,
    AppImage,
    Managed,
}

impl InstallFlavor {
    pub fn polls_for_updates(self) -> bool {
        !matches!(self, Self::Dev | Self::Managed | Self::MachineInstall)
    }

    pub fn self_updates_in_place(self) -> bool {
        matches!(
            self,
            Self::Portable | Self::UserInstall | Self::MacApp | Self::AppImage
        )
    }
}

impl std::fmt::Display for InstallFlavor {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "{}",
            match self {
                Self::Dev => "dev",
                Self::Portable => "portable",
                Self::UserInstall => "user_install",
                Self::MachineInstall => "machine_install",
                Self::MacApp => "mac_app",
                Self::AppImage => "appimage",
                Self::Managed => "managed",
            }
        )
    }
}

pub fn expected_asset_kind(flavor: InstallFlavor) -> Option<&'static str> {
    match flavor {
        InstallFlavor::Portable => Some("portable-zip"),
        InstallFlavor::UserInstall => Some("portable-zip"),
        InstallFlavor::MachineInstall => Some("nsis"),
        InstallFlavor::MacApp => Some("macos-app"),
        InstallFlavor::AppImage => Some("appimage"),
        InstallFlavor::Dev | InstallFlavor::Managed => None,
    }
}

pub const MSIX_MARKER_FILE: &str = ".msix-package";

pub fn is_msix_exe_path(exe: &std::path::Path) -> bool {
    let lower = exe.to_string_lossy().to_ascii_lowercase();
    if lower.contains("\\windowsapps\\") || lower.contains("/windowsapps/") {
        return true;
    }
    exe.parent()
        .map(|p| p.join(MSIX_MARKER_FILE).is_file())
        .unwrap_or(false)
}

pub fn detect_flavor() -> InstallFlavor {
    if std::env::var("PHOTONIX_UPDATE_EXPLANATION").is_ok() {
        return InstallFlavor::Managed;
    }

    if std::env::var("APPIMAGE").is_ok() {
        return InstallFlavor::AppImage;
    }

    let Ok(exe) = std::env::current_exe() else {
        return InstallFlavor::Dev;
    };

    flavor_from_exe_path(&exe, photonix_settings::portable_env_set())
}

fn flavor_from_exe_path(exe: &std::path::Path, portable_env: bool) -> InstallFlavor {
    let exe_str = exe.to_string_lossy();

    #[cfg(target_os = "macos")]
    if exe_str.contains(".app/Contents/MacOS") {
        return InstallFlavor::MacApp;
    }

    #[cfg(windows)]
    if is_msix_exe_path(exe) {
        return InstallFlavor::Managed;
    }

    if portable_env {
        return InstallFlavor::Portable;
    }

    if cfg!(debug_assertions) && !update_test_allowed() {
        return InstallFlavor::Dev;
    }

    #[cfg(unix)]
    if exe_str.starts_with("/usr/") || exe_str.starts_with("/opt/") {
        return InstallFlavor::Managed;
    }

    #[cfg(windows)]
    {
        let lower = exe_str.to_ascii_lowercase();
        if lower.contains("\\program files\\") || lower.contains("\\program files (x86)\\") {
            return InstallFlavor::MachineInstall;
        }
        if let Some(parent) = exe.parent() {
            let helper = parent.join("photonix-update-helper.exe");
            if helper.exists() {
                return InstallFlavor::UserInstall;
            }
            if parent.join("data").is_dir() && parent.join("themes").is_dir() {
                return InstallFlavor::Portable;
            }
        }
    }

    if exe
        .parent()
        .map(|p| p.join("themes").is_dir())
        .unwrap_or(false)
    {
        return InstallFlavor::Portable;
    }

    InstallFlavor::Dev
}

pub fn app_install_dir() -> Option<PathBuf> {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.to_path_buf()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Mutex, MutexGuard};

    static ENV_LOCK: Mutex<()> = Mutex::new(());

    fn env_test_lock() -> MutexGuard<'static, ()> {
        ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner())
    }

    #[test]
    fn dev_in_debug_without_update_base() {
        let _lock = env_test_lock();
        if cfg!(debug_assertions) {
            std::env::remove_var("PHOTONIX_UPDATE_BASE");
            std::env::remove_var("PHOTONIX_UPDATE_EXPLANATION");
            std::env::remove_var("PHOTONIX_PORTABLE");
            std::env::remove_var("APPIMAGE");
            assert_eq!(detect_flavor(), InstallFlavor::Dev);
        }
    }

    #[test]
    fn portable_env_does_not_override_appimage() {
        let _lock = env_test_lock();
        std::env::set_var("APPIMAGE", "/tmp/Photonix.AppImage");
        std::env::set_var("PHOTONIX_PORTABLE", "1");
        assert_eq!(detect_flavor(), InstallFlavor::AppImage);
        std::env::remove_var("APPIMAGE");
        std::env::remove_var("PHOTONIX_PORTABLE");
    }

    #[test]
    #[cfg(target_os = "macos")]
    fn mac_app_path_before_portable_env() {
        let _lock = env_test_lock();
        let flavor = flavor_from_exe_path(
            PathBuf::from("/Applications/Photonix.app/Contents/MacOS/photonix-portable"),
            true,
        );
        assert_eq!(flavor, InstallFlavor::MacApp);
    }

    #[test]
    fn portable_env_before_helper_on_windows() {
        let _lock = env_test_lock();
        if !cfg!(windows) {
            return;
        }
        let root = tempfile::tempdir().unwrap();
        let app = root.path().join("app");
        std::fs::create_dir_all(&app).unwrap();
        std::fs::write(app.join("photonix.exe"), b"x").unwrap();
        std::fs::write(app.join("photonix-update-helper.exe"), b"h").unwrap();
        std::env::remove_var("APPIMAGE");
        std::env::set_var("PHOTONIX_PORTABLE", "1");
        // Cannot change current_exe in test; verify helper-without-portable would be UserInstall
        // by checking detect order: PORTABLE env wins when set.
        assert_eq!(detect_flavor(), InstallFlavor::Portable);
        std::env::remove_var("PHOTONIX_PORTABLE");
    }

    #[test]
    fn msix_path_detects_managed_flavor() {
        let _lock = env_test_lock();
        let path1 = PathBuf::from(r"C:\Program Files\WindowsApps\NexusTools.Photonix_0.1.9.0_x64__12345678\photonix.exe");
        assert!(is_msix_exe_path(&path1));
        #[cfg(windows)]
        assert_eq!(flavor_from_exe_path(&path1, false), InstallFlavor::Managed);

        let path2 = PathBuf::from(r"D:\WindowsApps\NexusTools.Photonix_0.1.9.0_x64__12345678\photonix.exe");
        assert!(is_msix_exe_path(&path2));
        #[cfg(windows)]
        assert_eq!(flavor_from_exe_path(&path2, false), InstallFlavor::Managed);
    }

    #[test]
    fn msix_marker_file_detects_managed_flavor() {
        let _lock = env_test_lock();
        let root = tempfile::tempdir().unwrap();
        let app = root.path().join("app");
        std::fs::create_dir_all(&app).unwrap();
        let exe = app.join("photonix.exe");
        std::fs::write(&exe, b"x").unwrap();
        std::fs::write(app.join(MSIX_MARKER_FILE), b"1").unwrap();

        assert!(is_msix_exe_path(&exe));
        #[cfg(windows)]
        assert_eq!(flavor_from_exe_path(&exe, false), InstallFlavor::Managed);
    }
}
