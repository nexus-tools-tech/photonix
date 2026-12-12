//! User and workspace settings merge.

mod merge;
mod portable;
mod snapshot;

pub use portable::{locale_overlay_root, portable_env_set, portable_root};

pub use merge::merge_layers;
pub use snapshot::{
    AiSettings, EditorSettings, PdfSettings, SearchSettings, SettingsSnapshot, UserSettings,
};

use std::path::PathBuf;
use std::sync::{Arc, OnceLock, RwLock};

use thiserror::Error;

static USER_SETTINGS_CACHE: OnceLock<RwLock<Arc<UserSettings>>> = OnceLock::new();

fn settings_cache() -> &'static RwLock<Arc<UserSettings>> {
    USER_SETTINGS_CACHE.get_or_init(|| RwLock::new(Arc::new(read_user_settings_from_disk())))
}

/// Borrow the cached user settings without cloning the full struct.
pub fn with_user_settings<R>(f: impl FnOnce(&UserSettings) -> R) -> R {
    let guard = settings_cache().read().expect("settings cache poisoned");
    f(guard.as_ref())
}

/// Shared handle to cached settings (updated on `save_user_settings`).
pub fn user_settings_arc() -> Arc<UserSettings> {
    settings_cache()
        .read()
        .expect("settings cache poisoned")
        .clone()
}

#[derive(Debug, Error)]
pub enum SettingsError {
    #[error("io: {0}")]
    Io(#[from] std::io::Error),
    #[error("json: {0}")]
    Json(#[from] serde_json::Error),
    #[error("config directory unavailable")]
    NoConfigDir,
}

pub fn user_config_dir() -> Option<PathBuf> {
    portable::user_config_dir()
}

fn read_user_settings_from_disk() -> UserSettings {
    let Some(dir) = user_config_dir() else {
        tracing::warn!(
            target: "settings",
            op = "settings.load",
            phase = "skip",
            reason = "no_config_dir",
            "settings load skipped"
        );
        return UserSettings::default();
    };
    let path = dir.join("settings.json");
    if path.exists() {
        match std::fs::read(&path) {
            Ok(bytes) => match serde_json::from_slice::<UserSettings>(&bytes) {
                Ok(mut s) => {
                    s.normalize();
                    return s;
                }
                Err(err) => {
                    tracing::error!(
                        target: "settings",
                        op = "settings.load",
                        phase = "fail",
                        error = %err,
                        path = %path.display(),
                        "settings json invalid"
                    );
                }
            },
            Err(err) => {
                tracing::error!(
                    target: "settings",
                    op = "settings.load",
                    phase = "fail",
                    error = %err,
                    path = %path.display(),
                    "settings read failed"
                );
            }
        }
    }
    UserSettings::default()
}

pub fn load_user_settings() -> UserSettings {
    let mut settings = (*user_settings_arc()).clone();
    settings.normalize();
    settings
}

pub fn save_user_settings(settings: &UserSettings) -> Result<(), SettingsError> {
    let Some(dir) = user_config_dir() else {
        tracing::error!(
            target: "settings",
            op = "settings.save",
            phase = "fail",
            reason = "no_config_dir",
            "settings save failed"
        );
        return Err(SettingsError::NoConfigDir);
    };
    std::fs::create_dir_all(&dir)?;
    let path = dir.join("settings.json");
    let json = serde_json::to_vec_pretty(settings)?;
    std::fs::write(&path, json).map_err(|err| {
        tracing::error!(
            target: "settings",
            op = "settings.save",
            phase = "fail",
            error = %err,
            path = %path.display(),
            "settings write failed"
        );
        SettingsError::Io(err)
    })?;
    *settings_cache().write().expect("settings cache poisoned") = Arc::new(settings.clone());
    Ok(())
}

/// Mutate + persist the cached user settings in one step (plan Kate §5.1
/// raise-limit action). Falls back silently when persistence is unavailable —
/// the cache is still updated for this session.
pub fn update_user_settings<R>(f: impl FnOnce(&mut UserSettings) -> R) -> R {
    let mut next: UserSettings = with_user_settings(|s| s.clone());
    let out = f(&mut next);
    if let Err(err) = save_user_settings(&next) {
        tracing::error!(
            target: "settings",
            op = "settings.save",
            phase = "fail",
            error = %err,
            "settings update persist failed"
        );
        *settings_cache().write().expect("settings cache poisoned") = Arc::new(next);
    }
    out
}

pub fn snapshot(
    user: &UserSettings,
    workspace_overlay: Option<&EditorSettings>,
) -> SettingsSnapshot {
    merge_layers(user, workspace_overlay)
}

#[cfg(test)]
mod tests {
    use super::{
        merge_layers, save_user_settings, user_config_dir, AiSettings, EditorSettings,
        SettingsError, UserSettings,
    };

    #[test]
    fn no_config_dir_error_message() {
        assert_eq!(
            SettingsError::NoConfigDir.to_string(),
            "config directory unavailable"
        );
    }

    #[test]
    fn workspace_overlay_overrides_tab_size() {
        let user = UserSettings::default();
        let ws = EditorSettings {
            tab_size: 2,
            ..EditorSettings::default()
        };
        let snap = merge_layers(&user, Some(&ws));
        assert_eq!(snap.editor.tab_size, 2);
    }

    #[test]
    fn workspace_overlay_does_not_clobber_user_word_wrap() {
        let mut user = UserSettings::default();
        user.editor.word_wrap = false;
        let ws = EditorSettings {
            word_wrap: true,
            ..EditorSettings::default()
        };
        let snap = merge_layers(&user, Some(&ws));
        assert!(!snap.editor.word_wrap);
        user.editor.word_wrap = true;
        let ws = EditorSettings {
            word_wrap: false,
            ..EditorSettings::default()
        };
        let snap = merge_layers(&user, Some(&ws));
        assert!(snap.editor.word_wrap);
    }

    #[test]
    fn save_user_settings_errors_without_config_dir() {
        let _lock = crate::portable::test_support::env_lock();
        let prior_portable = std::env::var("PHOTONIX_PORTABLE").ok();
        let prior_home = std::env::var("HOME").ok();
        let prior_userprofile = std::env::var("USERPROFILE").ok();
        std::env::remove_var("PHOTONIX_PORTABLE");
        std::env::remove_var("HOME");
        std::env::remove_var("USERPROFILE");
        if user_config_dir().is_none() {
            let err = save_user_settings(&UserSettings::default()).unwrap_err();
            assert!(matches!(err, SettingsError::NoConfigDir));
        }
        match prior_portable {
            Some(v) => std::env::set_var("PHOTONIX_PORTABLE", v),
            None => std::env::remove_var("PHOTONIX_PORTABLE"),
        }
        if let Some(v) = prior_home {
            std::env::set_var("HOME", v);
        }
        if let Some(v) = prior_userprofile {
            std::env::set_var("USERPROFILE", v);
        }
    }

    #[test]
    fn normalize_migrates_legacy_local_enabled() {
        let mut ai = AiSettings {
            local_enabled: true,
            provider: "deepseek".into(),
            ..AiSettings::default()
        };
        ai.normalize();
        assert_eq!(ai.provider, "ollama");
        assert!(!ai.local_enabled);
    }
}
