//! Locale selection helpers (settings, welcome, picker).

use photonix_i18n::{current_locale, locale_display_name, t, Locale};
use photonix_settings::update_user_settings;

/// Setting tags for the language list: `auto` then each embedded locale.
pub fn locale_setting_tags() -> Vec<&'static str> {
    let mut tags = vec!["auto"];
    tags.extend(Locale::all().iter().map(|l| l.tag()));
    tags
}

/// Native label for a setting tag (`auto` or BCP-47).
pub fn label_for_setting_tag(tag: &str) -> String {
    if tag.eq_ignore_ascii_case("auto") {
        return t("locale.auto");
    }
    if let Some(locale) = Locale::from_tag(tag) {
        return locale_display_name(locale);
    }
    tag.to_string()
}

/// Status bar / menu label for the active resolved locale.
pub fn active_locale_label() -> String {
    let persisted = photonix_settings::load_user_settings().locale;
    let active = current_locale();
    if persisted.eq_ignore_ascii_case("auto") {
        format!("{} ({})", t("locale.auto"), locale_display_name(active))
    } else {
        locale_display_name(active)
    }
}

pub fn apply_locale_setting(setting: &str) {
    photonix_i18n::init_from_setting(setting);
}

/// Apply locale and persist to user settings immediately.
pub fn persist_locale_setting(setting: &str) {
    apply_locale_setting(setting);
    update_user_settings(|user| {
        user.locale = setting.to_string();
    });
}

pub fn is_locale_selected(draft_tag: &str, option_tag: &str) -> bool {
    draft_tag.eq_ignore_ascii_case(option_tag)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn locale_tags_include_auto_and_ten() {
        let tags = locale_setting_tags();
        assert_eq!(tags.len(), 11);
        assert_eq!(tags[0], "auto");
    }
}
