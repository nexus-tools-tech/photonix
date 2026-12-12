//! UI main-path smoke checks as unit-style integration assertions.

use photonix_app::command_palette;
use photonix_i18n::{init, t, Locale};
use photonix_theme::{color_strict, init_by_name, ThemeId};

const MAIN_COMMANDS: &[&str] = &[
    "file.new",
    "file.open",
    "file.open_folder",
    "file.save",
    "file.save_all",
    "find.toggle",
    "find.replace",
    "find.project",
    "find.mark",
    "goto.line",
    "theme.toggle",
    "locale.toggle",
    "logs.export",
    "settings.open",
    "focus.toggle",
    "ai.rewrite",
    "lsp.hover",
    "lsp.goto_definition",
    "lsp.format",
    "export.pdf",
    "chat.toggle",
    "chat.agent.toggle",
    "agent.cancel",
    "settings.ai.ghost.toggle",
    "ghost.trigger",
    "ghost.prompt",
    "ghost.accept",
    "ghost.accept_word",
    "ghost.accept_line",
];

const MAIN_I18N_KEYS: &[&str] = &[
    "app.title",
    "command.file.new",
    "command.file.open",
    "command.file.open_folder",
    "command.file.save",
    "command.find.toggle",
    "search.dialog.title",
    "command.logs.export",
    "action.toggle_theme",
    "command.locale.pick",
    "locale.auto",
    "theme.dark",
    "theme.light",
    "theme.preview",
    "locale.zh",
    "locale.en",
    "locale.zh_tw",
    "locale.es",
    "locale.fr",
    "locale.de",
    "locale.ja",
    "locale.ko",
    "locale.pt_br",
    "locale.ru",
    "error.readonly",
    "chat.system_prompt",
    "chat.agent.toggle",
    "agent.cancel",
    "agent.scope.title",
    "agent.scope.in_scope",
    "agent.scope.confirm",
    "agent.permission.reject",
    "settings.ai.agent_permissions",
    "settings.ai.agent_permissions_clear",
    "settings.ai.agent",
    "settings.ai.agent_auto_allow_read",
    "settings.ai.agent_max_steps",
    "status.ai_agent",
    "status.ai_agent_busy",
    "settings.ai.ghost",
    "settings.ai.ghost.toggle",
    "settings.ai.completion_length",
    "settings.ai.completion_length.short",
    "settings.ai.completion_length.medium",
    "settings.ai.completion_length.long",
    "command.ghost.trigger",
    "command.ghost.prompt",
    "command.ghost.accept",
    "command.ghost.accept_word",
    "command.ghost.accept_line",
    "status.ghost_requesting",
    "status.ghost_ready",
    "status.ghost_cancelled",
    "status.ghost_empty",
    "command.lsp.hover",
    "dialog.filter.text",
    "search.result.line",
    "ghost.prompt.rewrite.placeholder",
    "context.chat.quote",
    "chat.quote.truncated",
    "chat.quote.line_range",
    "chat.quote.single_line",
    "chat.quote.chip",
    "chat.quote.remove",
    "chat.quote.context_header",
    "chat.quote.already_included",
    "chat.quote.must_edit",
    "startup.loading",
];

#[test]
fn command_registry_covers_main_paths() {
    let ids: Vec<&str> = command_palette::registry().iter().map(|e| e.id).collect();
    for id in MAIN_COMMANDS {
        assert!(ids.contains(id), "command palette missing main path: {id}");
    }
    assert!(ids.len() >= 30, "expected substantial command registry");
}

static LOCALE_TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[test]
fn i18n_main_keys_present_all_locales() {
    let _g = LOCALE_TEST_LOCK.lock().unwrap();
    for locale in Locale::all() {
        init(*locale);
        let missing_sentinel = t("error.missing_translation");
        for key in MAIN_I18N_KEYS {
            let value = t(key);
            assert!(!value.trim().is_empty(), "empty i18n key {key} for {:?}", locale);
            assert_ne!(value, *key, "missing i18n key {key} for {:?}", locale);
            assert_ne!(
                value, missing_sentinel,
                "untranslated i18n key {key} (returned missing_translation sentinel) for {:?}",
                locale
            );
        }
    }
}

#[test]
fn builtin_themes_load_required_tokens() {
    for theme in [ThemeId::Dark, ThemeId::Light, ThemeId::HighContrast] {
        photonix_theme::init(theme).expect("init theme");
        for token in [
            "editor.bg",
            "editor.fg",
            "editor.gutter",
            "chrome.bg",
            "chrome.elevated",
            "chrome.overlay",
            "accent.primary",
            "list.selected",
            "chat.user",
            "search.match",
            "sem.error",
            "syntax.keyword",
        ] {
            assert!(
                color_strict(token).is_ok(),
                "theme {:?} missing token {token}",
                theme
            );
        }
    }
}

#[test]
fn theme_status_label_uses_current_key() {
    let _g = LOCALE_TEST_LOCK.lock().unwrap();
    photonix_theme::init(ThemeId::Dark).unwrap();
    init(Locale::En);
    let user = photonix_settings::UserSettings::default();
    let label = photonix_app::theme_manager::theme_status_label(&user);
    assert!(label.contains("photonix-dark") || label.contains("Photonix"));
    assert_ne!(label, "theme.current");
}

#[test]
fn design_typography_constants_non_empty() {
    assert!(!photonix_app::design::typography::UI_SANS.is_empty());
    assert!(!photonix_app::design::typography::editor_font_family().is_empty());
}

#[test]
fn theme_toggle_does_not_panic() {
    photonix_theme::init(ThemeId::Light).unwrap();
    let user = photonix_settings::UserSettings::default();
    photonix_app::apply_theme_from_draft(&user);
}

#[test]
fn high_contrast_theme_parses() {
    init_by_name("photonix-high-contrast").expect("high contrast theme");
    assert!(color_strict("editor.bg").is_ok());
    assert!(color_strict("editor.fg").is_ok());
}

#[test]
fn ui_smoke_zh_tw_locale_loads() {
    let _g = LOCALE_TEST_LOCK.lock().unwrap();
    init(Locale::ZhTw);
    assert_ne!(t("app.title"), "app.title");
    assert_ne!(t("action.confirm"), "action.confirm");
}

#[test]
fn ui_smoke_spanish_locale_loads() {
    let _g = LOCALE_TEST_LOCK.lock().unwrap();
    init(Locale::Es);
    assert_ne!(t("menu.file"), "menu.file");
    assert_ne!(t("menu.file"), "File");
}

#[test]
fn ollama_rewrite_cloud_is_always_allowed() {
    use photonix_app::subscription::{cloud_ai_access, QuotaVerdict};
    let verdict = cloud_ai_access(
        "ollama",
        false,
        false,
        false,
        false,
        false,
        "ai.rewrite.cloud",
    );
    assert_eq!(verdict, QuotaVerdict::Allowed);
}

#[test]
fn oss_host_byok_and_local_features_are_allowed() {
    use photonix_host_api::{HostExtension, OssHost};
    use photonix_settings::UserSettings;
    let host = OssHost;
    let user = UserSettings::default();
    assert!(host.check_feature("core.edit").is_allowed());
    assert!(host.check_feature("export.advanced").is_allowed());
    assert!(host.check_cloud_ai(&user, "ai.rewrite.cloud").is_allowed());
    assert!(!host.has_account_ui());
    assert!(!host.updater_enabled());
    assert!(host.default_telemetry_dsn().is_none());
}

#[test]
fn anthropic_and_openai_configs_resolve_defaults() {
    use photonix_app::ai_config::resolve_anthropic_config;
    use photonix_settings::UserSettings;
    let mut user = UserSettings::default();
    user.ai.provider = "anthropic".into();
    let cfg = resolve_anthropic_config(&user, "sk-ant-test".into());
    assert_eq!(cfg.base_url, "https://api.anthropic.com");
    assert_eq!(cfg.model, "claude-sonnet-4-20250514");
    assert_eq!(cfg.api_key, "sk-ant-test");
}

#[test]
fn ghost_completion_settings_gate() {
    use photonix_app::completion_from_user;
    use photonix_settings::UserSettings;

    let mut user = UserSettings::default();
    user.ai.enabled = true;
    user.ai.ghost_completion = true;
    user.ai.provider = "ollama".into();
    assert!(completion_from_user(&user).is_some());
    user.ai.ghost_completion = false;
    assert!(completion_from_user(&user).is_none());
}

#[test]
fn file_scale_thresholds() {
    use photonix_app::{FileScale, LARGE_FILE_LINE_THRESHOLD};

    assert_eq!(FileScale::from_line_count(100), FileScale::Normal);
    assert_eq!(
        FileScale::from_line_count(LARGE_FILE_LINE_THRESHOLD),
        FileScale::Large
    );
    assert_eq!(FileScale::from_line_count(100_000), FileScale::Huge);
}

#[test]
fn i18n_keys_parity_all_embedded_locales() {
    use std::collections::BTreeSet;

    fn keys(path: &str) -> BTreeSet<String> {
        let map: std::collections::HashMap<String, String> = serde_json::from_str(path).unwrap();
        map.into_keys().collect()
    }
    let en = keys(include_str!("../../../locales/en/messages.json"));
    for (name, path) in [
        (
            "zh-CN",
            include_str!("../../../locales/zh-CN/messages.json"),
        ),
        (
            "zh-TW",
            include_str!("../../../locales/zh-TW/messages.json"),
        ),
        ("es", include_str!("../../../locales/es/messages.json")),
        ("fr", include_str!("../../../locales/fr/messages.json")),
        ("de", include_str!("../../../locales/de/messages.json")),
        ("ja", include_str!("../../../locales/ja/messages.json")),
        ("ko", include_str!("../../../locales/ko/messages.json")),
        (
            "pt-BR",
            include_str!("../../../locales/pt-BR/messages.json"),
        ),
        ("ru", include_str!("../../../locales/ru/messages.json")),
    ] {
        assert_eq!(en, keys(path), "key mismatch for {name}");
    }
    assert!(en.len() >= 550);
}

#[test]
fn locale_resolve_auto_and_tags() {
    assert_eq!(Locale::from_tag("es-MX"), Some(Locale::Es));
    assert_eq!(Locale::from_tag("ja-JP"), Some(Locale::Ja));
    assert!(Locale::from_tag("auto").is_none());
    let resolved = Locale::resolve_setting("auto");
    assert!(Locale::all().contains(&resolved));
}
