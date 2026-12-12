//! Appearance labels only. Theme / density application is [`crate::ui::UiManager`].

use photonix_i18n::t;
use photonix_settings::UserSettings;

pub fn appearance_label(appearance: &str) -> String {
    match appearance {
        "light" => t("theme.light"),
        "dark" => t("theme.dark"),
        "high-contrast" => t("theme.high_contrast"),
        _ => t("theme.system"),
    }
}

/// Compact status-bar theme name — no "Current theme:" prefix or system suffix.
pub fn theme_status_label(user: &UserSettings) -> String {
    let _ = user.appearance;
    photonix_theme::current().name.to_string()
}
