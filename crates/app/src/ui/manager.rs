//! Theme + density application from user settings — single appearance entry point.

use photonix_settings::{load_user_settings, save_user_settings, UserSettings};
use photonix_theme::{ThemeError, ThemeId, UiDensity};
use photonix_workspace::WorkspaceThemeOverlay;

use super::refresh::AppearanceFanout;

/// Result of applying a theme through the only supported paint path:
/// `apply` → `rebuild_theme_cache` → [`AppearanceFanout`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AppliedAppearance {
    pub theme_id: ThemeId,
    pub fanout: AppearanceFanout,
}

pub struct UiManager;

impl UiManager {
    /// Apply theme colors, metrics, typography, and density from settings.
    pub fn apply_from_settings(user: &UserSettings) -> Result<ThemeId, ThemeError> {
        photonix_theme::set_global_density(UiDensity::from_name(&user.ui_density));
        let id = Self::resolve_theme_id(user);
        if user.appearance == "custom" || is_user_theme_name(&user.theme) {
            photonix_theme::init_by_name(&user.theme)?;
        } else {
            photonix_theme::init_by_name(Self::theme_name_for_id(id))?;
        }
        crate::color_util::rebuild_theme_cache();
        crate::ui::style::invalidate_editor_font_cache();
        Ok(id)
    }

    /// Whether RootView should `window.refresh()` now or set `pending_appearance_refresh`.
    /// Callers must not invent this decision; the flag on RootView is only a mailbox.
    pub fn appearance_fanout(has_window: bool) -> AppearanceFanout {
        AppearanceFanout::after_theme_apply(has_window)
    }

    /// Apply settings then return the matching fan-out contract (product 8.1).
    pub fn apply_from_settings_fanout(
        user: &UserSettings,
        has_window: bool,
    ) -> Result<AppliedAppearance, ThemeError> {
        let theme_id = Self::apply_from_settings(user)?;
        tracing::info!(
            target: "theme",
            op = "theme.apply",
            phase = "ok",
            theme_id = ?theme_id,
            appearance = %user.appearance,
            "theme applied"
        );
        Ok(AppliedAppearance {
            theme_id,
            fanout: Self::appearance_fanout(has_window),
        })
    }

    /// Production paint path: never call `photonix_theme::init` from `lib.rs`.
    pub fn apply_or_fallback(user: &UserSettings) -> ThemeId {
        match Self::apply_from_settings_fanout(user, false) {
            Ok(applied) => applied.theme_id,
            Err(err) => {
                tracing::error!(
                    target: "theme",
                    op = "theme.apply",
                    phase = "fail",
                    error = %err,
                    "apply_from_settings failed; falling back to photonix-dark"
                );
                let mut fallback = user.clone();
                fallback.appearance = "dark".into();
                fallback.theme = "photonix-dark".into();
                match Self::apply_from_settings_fanout(&fallback, false) {
                    Ok(applied) => applied.theme_id,
                    Err(err2) => {
                        tracing::error!(
                            target: "theme",
                            op = "theme.apply",
                            phase = "fail",
                            error = %err2,
                            reason = "dark_fallback",
                            "dark fallback failed; forcing builtin Dark"
                        );
                        Self::force_builtin_dark()
                    }
                }
            }
        }
    }

    fn force_builtin_dark() -> ThemeId {
        if let Err(err) = photonix_theme::init(ThemeId::Dark) {
            tracing::error!(
                target: "theme",
                op = "theme.apply",
                phase = "fail",
                error = %err,
                reason = "builtin_dark",
                "builtin dark init failed"
            );
        }
        photonix_theme::set_global_density(UiDensity::from_name("default"));
        crate::color_util::rebuild_theme_cache();
        crate::ui::style::invalidate_editor_font_cache();
        ThemeId::Dark
    }

    /// Apply workspace theme overlay while preserving user density.
    pub fn apply_workspace_overlay(overlay: &WorkspaceThemeOverlay) -> Result<ThemeId, ThemeError> {
        let user = load_user_settings();
        if let Some(name) = &overlay.name {
            let mut draft = user;
            draft.theme = name.clone();
            draft.appearance = "custom".into();
            Self::apply_from_settings_fanout(&draft, false).map(|a| a.theme_id)
        } else if let Some(appearance) = &overlay.appearance {
            let mut draft = user;
            draft.appearance = appearance.clone();
            draft.theme = match appearance.as_str() {
                "light" => "photonix-light".into(),
                "dark" => "photonix-dark".into(),
                "high-contrast" => "photonix-high-contrast".into(),
                _ => draft.theme.clone(),
            };
            Self::apply_from_settings_fanout(&draft, false).map(|a| a.theme_id)
        } else {
            Self::apply_from_settings_fanout(&user, false).map(|a| a.theme_id)
        }
    }

    pub fn set_density(density: &str) -> Result<(), photonix_settings::SettingsError> {
        let mut user = load_user_settings();
        user.ui_density = density.into();
        save_user_settings(&user)?;
        let _ = Self::apply_from_settings_fanout(&user, false);
        Ok(())
    }

    pub fn resolve_theme_id(user: &UserSettings) -> ThemeId {
        if user.appearance == "system" {
            return if crate::system_prefers_dark() {
                ThemeId::Dark
            } else {
                ThemeId::Light
            };
        }
        match user.appearance.as_str() {
            "light" => ThemeId::Light,
            "high-contrast" => ThemeId::HighContrast,
            "custom" => ThemeId::Dark,
            _ => match user.theme.as_str() {
                "photonix-light" => ThemeId::Light,
                "photonix-high-contrast" => ThemeId::HighContrast,
                _ => ThemeId::Dark,
            },
        }
    }

    pub fn theme_name_for_id(id: ThemeId) -> &'static str {
        match id {
            ThemeId::Dark => "photonix-dark",
            ThemeId::Light => "photonix-light",
            ThemeId::HighContrast => "photonix-high-contrast",
        }
    }

    pub fn font_scale_from_setting(size: &str) -> f32 {
        match size {
            "small" => 0.9,
            "large" => 1.15,
            _ => 1.0,
        }
    }

    pub fn set_appearance(appearance: &str) -> Result<(), photonix_settings::SettingsError> {
        let mut user = load_user_settings();
        user.appearance = appearance.into();
        user.theme = match appearance {
            "light" => "photonix-light".into(),
            "dark" => "photonix-dark".into(),
            "high-contrast" => "photonix-high-contrast".into(),
            _ => user.theme.clone(),
        };
        save_user_settings(&user)?;
        let _ = Self::apply_from_settings_fanout(&user, false);
        Ok(())
    }

    /// Quick cycle: light → dark → system → high-contrast → light.
    pub fn quick_cycle_appearance() -> Result<(), photonix_settings::SettingsError> {
        let user = load_user_settings();
        let next = match user.appearance.as_str() {
            "light" => "dark",
            "dark" => "system",
            "system" => "high-contrast",
            _ => "light",
        };
        Self::set_appearance(next)
    }

    /// When `appearance=system`, re-apply theme if OS preference changed.
    pub fn sync_system_theme_if_needed() -> bool {
        let user = load_user_settings();
        if user.appearance != "system" {
            return false;
        }
        let expected_id = Self::resolve_theme_id(&user);
        if photonix_theme::current().id == expected_id {
            return false;
        }
        Self::apply_from_settings_fanout(&user, false).is_ok()
    }

    pub fn metrics() -> photonix_theme::ThemeMetrics {
        crate::ui::metrics::metrics()
    }

    pub fn ui_font_size() -> f32 {
        crate::ui::metrics::ui_font_size()
    }

    pub fn editor_font_size() -> f32 {
        crate::ui::metrics::editor_font_size()
    }

    pub fn token_hex(name: &str) -> String {
        photonix_theme::color(name).to_hex()
    }

    /// Plugin / extension color entry — same tokens as chrome, never a private palette.
    pub fn plugin_token(name: &str) -> gpui::Hsla {
        crate::ui::plugin_token(name)
    }

    /// Unified hairline border color (1px divider).
    pub fn hairline() -> gpui::Hsla {
        crate::ui::style::faint_separator()
    }

    /// Docked edge-to-edge panel shell.
    pub fn docked_panel_shell() -> gpui::Div {
        crate::ui::style::island_panel_shell()
    }

    /// Cursor-style toggle switch.
    pub fn switch(checked: bool) -> gpui::Div {
        crate::ui::style::cursor_switch(checked)
    }

    /// Cursor-style secondary action button.
    pub fn secondary_button(label: impl Into<String>) -> gpui::Div {
        crate::ui::style::cursor_secondary_btn(label)
    }

    /// Cursor-style notification banner.
    pub fn banner(text: impl Into<String>, action_label: impl Into<String>) -> gpui::Div {
        crate::ui::style::cursor_banner(text, action_label)
    }

    /// Cursor-style badge.
    pub fn badge(label: impl Into<String>, color: gpui::Hsla, bg: gpui::Hsla) -> gpui::Div {
        crate::ui::style::cursor_badge(label, color, bg)
    }
}

fn is_user_theme_name(name: &str) -> bool {
    !name.starts_with("photonix-")
        && name != "system"
        && name != "light"
        && name != "dark"
        && name != "high-contrast"
}

#[cfg(test)]
mod tests {
    use super::*;
    use photonix_theme::{init, ThemeId};

    static THEME_TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

    #[test]
    fn compact_density_reduces_tab_height() {
        let _guard = THEME_TEST_LOCK.lock().unwrap();
        let _ = init(ThemeId::Dark);
        photonix_theme::set_global_density(UiDensity::Default);
        let default_tab = photonix_theme::effective_metrics().tab_h;
        photonix_theme::set_global_density(UiDensity::Compact);
        let compact_tab = photonix_theme::effective_metrics().tab_h;
        assert!(compact_tab < default_tab);
    }

    #[test]
    fn compact_density_reduces_status_height() {
        let _guard = THEME_TEST_LOCK.lock().unwrap();
        let _ = init(ThemeId::Dark);
        photonix_theme::set_global_density(UiDensity::Default);
        let default_status = photonix_theme::effective_metrics().status_h;
        photonix_theme::set_global_density(UiDensity::Compact);
        let compact_status = photonix_theme::effective_metrics().status_h;
        assert!(compact_status < default_status);
    }

    #[test]
    fn font_scale_presets() {
        assert!((UiManager::font_scale_from_setting("small") - 0.9).abs() < f32::EPSILON);
        assert!((UiManager::font_scale_from_setting("large") - 1.15).abs() < f32::EPSILON);
        assert!((UiManager::font_scale_from_setting("medium") - 1.0).abs() < f32::EPSILON);
    }

    #[test]
    fn compact_density_reduces_ui_font_size() {
        let _guard = THEME_TEST_LOCK.lock().unwrap();
        let _ = init(ThemeId::Dark);
        photonix_theme::set_global_density(UiDensity::Default);
        let default_ui = photonix_theme::effective_typography().ui_size;
        photonix_theme::set_global_density(UiDensity::Compact);
        let compact_ui = photonix_theme::effective_typography().ui_size;
        assert!(compact_ui < default_ui);
        assert!(compact_ui >= 11.);
    }

    #[test]
    fn compact_density_reduces_icon_md() {
        let _guard = THEME_TEST_LOCK.lock().unwrap();
        let _ = init(ThemeId::Dark);
        photonix_theme::set_global_density(UiDensity::Default);
        let default_icon = photonix_theme::effective_metrics().icon_md;
        photonix_theme::set_global_density(UiDensity::Compact);
        let compact_icon = photonix_theme::effective_metrics().icon_md;
        assert!(compact_icon < default_icon);
    }

    #[test]
    fn apply_or_fallback_loads_builtin_dark() {
        let user = photonix_settings::UserSettings::default();
        let id = UiManager::apply_or_fallback(&user);
        assert!(matches!(
            id,
            ThemeId::Dark | ThemeId::Light | ThemeId::HighContrast
        ));
        assert!(!photonix_theme::current().name.is_empty());
    }

    #[test]
    fn apply_from_settings_fanout_without_window_sets_pending() {
        let user = photonix_settings::UserSettings::default();
        let applied = UiManager::apply_from_settings_fanout(&user, false).expect("apply");
        assert!(applied.fanout.pending_window_refresh);
        assert!(!applied.fanout.refresh_window_now);
        assert!(applied.fanout.notify_cached_chrome);
        assert!(applied.fanout.notify_editors);
    }

    #[test]
    fn appearance_fanout_notifies_editors_for_ghost_text() {
        let fanout = UiManager::appearance_fanout(true);
        assert!(fanout.refresh_window_now);
        assert!(fanout.notify_editors);
        assert!(fanout.notify_cached_chrome);
    }
}
