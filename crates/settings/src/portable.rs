//! Shared `PHOTONIX_PORTABLE` semantics for config, themes, and locale overlays.

use std::path::PathBuf;

/// Whether `PHOTONIX_PORTABLE` is set (boolean or explicit root path).
pub fn portable_env_set() -> bool {
    std::env::var("PHOTONIX_PORTABLE").is_ok()
}

/// Portable install root: exe directory for boolean flags, explicit path otherwise.
pub fn portable_root() -> Option<PathBuf> {
    let Ok(raw) = std::env::var("PHOTONIX_PORTABLE") else {
        return None;
    };
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed == "1"
        || trimmed.eq_ignore_ascii_case("true")
        || trimmed.eq_ignore_ascii_case("yes")
    {
        return std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(|d| d.to_path_buf()));
    }
    Some(PathBuf::from(trimmed))
}

/// User settings / secrets / backups directory.
pub fn user_config_dir() -> Option<PathBuf> {
    portable_root()
        .map(|p| p.join("data"))
        .or_else(|| dirs::config_dir().map(|d| d.join("Photonix")))
}

/// Locale bundle overlay root (`{root}/locales/{tag}/messages.json`).
pub fn locale_overlay_root() -> Option<PathBuf> {
    portable_root()
}

#[cfg(test)]
pub(crate) mod test_support {
    use std::sync::{Mutex, MutexGuard};

    static ENV_LOCK: Mutex<()> = Mutex::new(());

    pub(crate) fn env_lock() -> MutexGuard<'static, ()> {
        ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use test_support::env_lock;

    #[test]
    fn boolean_portable_uses_exe_parent_as_root() {
        let _lock = env_lock();
        let prior = std::env::var("PHOTONIX_PORTABLE").ok();
        std::env::set_var("PHOTONIX_PORTABLE", "1");
        assert!(portable_env_set());
        assert!(portable_root().is_some());
        assert!(user_config_dir().unwrap().ends_with("data"));
        match prior {
            Some(v) => std::env::set_var("PHOTONIX_PORTABLE", v),
            None => std::env::remove_var("PHOTONIX_PORTABLE"),
        }
    }

    #[test]
    fn explicit_path_portable_uses_custom_root() {
        let _lock = env_lock();
        let prior = std::env::var("PHOTONIX_PORTABLE").ok();
        let temp =
            std::env::temp_dir().join(format!("photonix-portable-root-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&temp);
        std::fs::create_dir_all(&temp).unwrap();
        std::env::set_var("PHOTONIX_PORTABLE", temp.to_string_lossy().as_ref());
        assert_eq!(portable_root().as_deref(), Some(temp.as_path()));
        assert_eq!(user_config_dir().unwrap(), temp.join("data"));
        match prior {
            Some(v) => std::env::set_var("PHOTONIX_PORTABLE", v),
            None => std::env::remove_var("PHOTONIX_PORTABLE"),
        }
        let _ = std::fs::remove_dir_all(&temp);
    }
}
