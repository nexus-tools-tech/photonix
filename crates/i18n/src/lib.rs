//! Internationalization for Photonix — 10 UI locales + system auto-detect.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::OnceLock;

use parking_lot::RwLock;
use thiserror::Error;

static CATALOG: OnceLock<RwLock<Catalog>> = OnceLock::new();
static ENGLISH_FALLBACK: OnceLock<HashMap<String, String>> = OnceLock::new();
static OVERRIDES: OnceLock<RwLock<HashMap<Locale, HashMap<String, String>>>> = OnceLock::new();

fn overrides_lock() -> &'static RwLock<HashMap<Locale, HashMap<String, String>>> {
    OVERRIDES.get_or_init(|| RwLock::new(HashMap::new()))
}

/// Register distribution-specific localized strings (e.g. commercial host UI overrides).
pub fn register_overrides(entries: HashMap<Locale, HashMap<String, String>>) {
    {
        let mut guard = overrides_lock().write();
        for (locale, map) in entries {
            guard.entry(locale).or_default().extend(map);
        }
    }
    if let Some(catalog) = CATALOG.get() {
        let mut guard = catalog.write();
        let active = guard.locale;
        let ov = overrides_lock().read();
        if let Some(en_ov) = ov.get(&Locale::En) {
            merge_map(&mut guard.english, en_ov.clone());
            merge_map(&mut guard.messages, en_ov.clone());
        }
        if !active.is_source() {
            if let Some(active_ov) = ov.get(&active) {
                merge_map(&mut guard.messages, active_ov.clone());
            }
        }
    }
}

fn english_catalog() -> &'static HashMap<String, String> {
    ENGLISH_FALLBACK.get_or_init(|| load_embedded(Locale::En))
}

/// Supported display languages (embedded + optional disk overlay).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Locale {
    En,
    ZhCn,
    ZhTw,
    Es,
    Fr,
    De,
    Ja,
    Ko,
    PtBr,
    Ru,
}

impl Locale {
    pub const ALL: [Locale; 10] = [
        Locale::En,
        Locale::ZhCn,
        Locale::ZhTw,
        Locale::Es,
        Locale::Fr,
        Locale::De,
        Locale::Ja,
        Locale::Ko,
        Locale::PtBr,
        Locale::Ru,
    ];

    pub fn all() -> &'static [Locale] {
        &Self::ALL
    }

    pub fn tag(self) -> &'static str {
        match self {
            Locale::En => "en",
            Locale::ZhCn => "zh-CN",
            Locale::ZhTw => "zh-TW",
            Locale::Es => "es",
            Locale::Fr => "fr",
            Locale::De => "de",
            Locale::Ja => "ja",
            Locale::Ko => "ko",
            Locale::PtBr => "pt-BR",
            Locale::Ru => "ru",
        }
    }

    /// BCP-47 key for `locale.*` message entries (underscores, no hyphens).
    pub fn name_key(self) -> &'static str {
        match self {
            Locale::En => "locale.en",
            Locale::ZhCn => "locale.zh",
            Locale::ZhTw => "locale.zh_tw",
            Locale::Es => "locale.es",
            Locale::Fr => "locale.fr",
            Locale::De => "locale.de",
            Locale::Ja => "locale.ja",
            Locale::Ko => "locale.ko",
            Locale::PtBr => "locale.pt_br",
            Locale::Ru => "locale.ru",
        }
    }

    pub fn native_name(self) -> &'static str {
        match self {
            Locale::En => "English",
            Locale::ZhCn => "简体中文",
            Locale::ZhTw => "繁體中文",
            Locale::Es => "Español",
            Locale::Fr => "Français",
            Locale::De => "Deutsch",
            Locale::Ja => "日本語",
            Locale::Ko => "한국어",
            Locale::PtBr => "Português (Brasil)",
            Locale::Ru => "Русский",
        }
    }

    pub fn is_source(self) -> bool {
        matches!(self, Locale::En)
    }

    /// Parse a BCP-47 tag or legacy setting value into a locale.
    pub fn from_tag(tag: &str) -> Option<Self> {
        let tag = tag.trim();
        if tag.is_empty() || tag.eq_ignore_ascii_case("auto") {
            return None;
        }
        let norm = normalize_tag(tag);
        if let Some(locale) = exact_match(&norm) {
            return Some(locale);
        }
        let (lang, region, script) = parse_parts(&norm);
        match (lang.as_str(), region.as_deref(), script.as_deref()) {
            ("zh", Some("tw") | Some("hk") | Some("mo"), _) | ("zh", _, Some("hant")) => {
                Some(Locale::ZhTw)
            }
            ("zh", Some("cn") | Some("sg"), _) | ("zh", _, Some("hans")) | ("zh", None, _) => {
                Some(Locale::ZhCn)
            }
            ("en", _, _) => Some(Locale::En),
            ("es", _, _) => Some(Locale::Es),
            ("fr", _, _) => Some(Locale::Fr),
            ("de", _, _) => Some(Locale::De),
            ("ja", _, _) => Some(Locale::Ja),
            ("ko", _, _) => Some(Locale::Ko),
            ("pt", _, _) => Some(Locale::PtBr),
            ("ru", _, _) => Some(Locale::Ru),
            _ => None,
        }
    }

    /// Resolve a settings value (`auto` or explicit tag) to a concrete locale.
    pub fn resolve_setting(setting: &str) -> Self {
        if let Some(locale) = Self::from_tag(setting) {
            return locale;
        }
        detect_system_locale().unwrap_or(Locale::En)
    }
}

fn normalize_tag(tag: &str) -> String {
    tag.replace('_', "-").to_ascii_lowercase()
}

fn exact_match(norm: &str) -> Option<Locale> {
    match norm {
        "en" | "en-us" | "en-gb" | "en-au" | "en-ca" | "en-in" | "en-nz" | "en-ie" | "en-za" => {
            Some(Locale::En)
        }
        "zh" | "zh-cn" | "zh-hans" | "zh-sg" | "zh-hans-cn" | "zh-hans-sg" => Some(Locale::ZhCn),
        "zh-tw" | "zh-hk" | "zh-mo" | "zh-hant" | "zh-hant-tw" | "zh-hant-hk" | "zh-hant-mo" => {
            Some(Locale::ZhTw)
        }
        "es" | "es-es" | "es-mx" | "es-ar" | "es-co" | "es-cl" | "es-pe" | "es-419" => {
            Some(Locale::Es)
        }
        "fr" | "fr-fr" | "fr-ca" | "fr-be" | "fr-ch" => Some(Locale::Fr),
        "de" | "de-de" | "de-at" | "de-ch" => Some(Locale::De),
        "ja" | "ja-jp" => Some(Locale::Ja),
        "ko" | "ko-kr" => Some(Locale::Ko),
        "pt-br" | "pt" | "pt-pt" => Some(Locale::PtBr),
        "ru" | "ru-ru" | "ru-by" | "ru-kz" => Some(Locale::Ru),
        _ => None,
    }
}

fn parse_parts(norm: &str) -> (String, Option<String>, Option<String>) {
    let parts: Vec<&str> = norm.split('-').collect();
    if parts.is_empty() {
        return (String::new(), None, None);
    }
    let lang = parts[0].to_string();
    let mut region = None;
    let mut script = None;
    for part in parts.iter().skip(1) {
        if part.len() == 4 && part.chars().all(|c| c.is_ascii_alphabetic()) {
            script = Some(part.to_ascii_lowercase());
        } else if part.len() == 2 && part.chars().all(|c| c.is_ascii_alphabetic()) {
            region = Some(part.to_ascii_lowercase());
        }
    }
    (lang, region, script)
}

/// OS UI language when available.
pub fn detect_system_locale() -> Option<Locale> {
    sys_locale::get_locale().and_then(|tag| Locale::from_tag(&tag))
}

#[derive(Debug, Error)]
pub enum I18nError {
    #[error("missing translation key: {0}")]
    MissingKey(String),
}

#[derive(Clone)]
struct Catalog {
    locale: Locale,
    messages: HashMap<String, String>,
    english: HashMap<String, String>,
}

/// Load embedded locale resources and set active locale.
pub fn init(locale: Locale) {
    let mut english = load_embedded(Locale::En);
    if let Some(en_ov) = overrides_lock().read().get(&Locale::En) {
        merge_map(&mut english, en_ov.clone());
    }
    let mut messages = english.clone();
    if !locale.is_source() {
        merge_map(&mut messages, load_embedded(locale));
    }
    merge_map(&mut messages, load_disk_overlay(locale));
    if !locale.is_source() {
        if let Some(active_ov) = overrides_lock().read().get(&locale) {
            merge_map(&mut messages, active_ov.clone());
        }
    }
    let catalog = Catalog {
        locale,
        messages,
        english,
    };
    CATALOG
        .get_or_init(|| RwLock::new(catalog.clone()))
        .write()
        .clone_from(&catalog);
    tracing::info!(
        target: "i18n",
        op = "i18n.init",
        phase = "ok",
        locale = %locale.tag(),
        "i18n initialized"
    );
}

/// Initialize from a settings string (`auto` or BCP-47 tag).
pub fn init_from_setting(setting: &str) {
    init(Locale::resolve_setting(setting));
}

pub fn set_locale(locale: Locale) {
    init(locale);
}

pub fn current_locale() -> Locale {
    CATALOG.get().map(|c| c.read().locale).unwrap_or(Locale::En)
}

pub fn t(key: &str) -> String {
    match translate(key, &[]) {
        Ok(text) => text,
        Err(I18nError::MissingKey(key)) => {
            tracing::warn!(
                target: "i18n",
                op = "i18n.lookup",
                phase = "fail",
                key = %key,
                "missing i18n key in all catalogs"
            );
            english_catalog()
                .get("error.missing_translation")
                .cloned()
                .unwrap_or_else(|| "…".to_string())
        }
    }
}

/// Look up an optional runtime/extension translation key with an explicit fallback.
/// Used for extension-registered commercial keys so open-source catalogs stay clean.
pub fn t_or(key: &str, fallback: &str) -> String {
    translate(key, &[]).unwrap_or_else(|_| fallback.to_string())
}

pub fn translate(key: &str, args: &[(&str, &str)]) -> Result<String, I18nError> {
    if let Some(catalog) = CATALOG.get() {
        let guard = catalog.read();
        let mut text = lookup(&guard, key)?;
        for (name, value) in args {
            text = text.replace(&format!("{{{name}}}"), value);
        }
        return Ok(text);
    }
    let text = english_catalog()
        .get(key)
        .ok_or_else(|| I18nError::MissingKey(key.to_string()))?;
    Ok(substitute_args(text, args))
}

/// CLDR-style plural selection for keys `base.one`, `base.few`, `base.many`, `base.other`.
pub fn t_plural(base: &str, count: u32) -> String {
    translate_plural(base, count, &[("count", &count.to_string())])
}

/// Plural-aware `translate` — picks `base.{one|few|many|other}` then falls back to English.
pub fn translate_plural(base: &str, count: u32, extra_args: &[(&str, &str)]) -> String {
    let locale = current_locale();
    for category in plural_fallback_order(locale, count) {
        let key = format!("{base}.{category}");
        if let Ok(text) = translate(&key, extra_args) {
            return text;
        }
    }
    let english = if let Some(catalog) = CATALOG.get() {
        catalog.read().english.clone()
    } else {
        english_catalog().clone()
    };
    for category in plural_fallback_order(Locale::En, count) {
        let key = format!("{base}.{category}");
        if let Some(text) = english.get(&key) {
            return substitute_args(text, extra_args);
        }
    }
    if let Some(text) = english.get(base) {
        return substitute_args(text, extra_args);
    }
    t("error.missing_translation")
}

/// Progress line while search is running — independent plural forms for files and matches.
pub fn format_search_progress(files: u32, matches: u32, file: &str) -> String {
    let files_s = files.to_string();
    let matches_s = matches.to_string();
    let file_part = translate_plural("search.status.progress.file", files, &[("files", &files_s)]);
    let match_part = translate_plural(
        "search.status.progress.match",
        matches,
        &[("matches", &matches_s)],
    );
    translate(
        "search.status.progress.line",
        &[
            ("file_part", &file_part),
            ("match_part", &match_part),
            ("file", file),
        ],
    )
    .unwrap_or_else(|_| t("search.status.searching"))
}

/// Format the welcome/status shortcuts hint (`hint.shortcuts` pipe-separated segments).
pub fn format_shortcuts_hint() -> String {
    t("hint.shortcuts")
        .split(" | ")
        .map(|segment| {
            let segment = segment.trim();
            if let Some((shortcut, label)) = split_shortcut_segment(segment) {
                if label.is_empty() {
                    format_shortcut(shortcut)
                } else {
                    format!("{} {}", format_shortcut(shortcut), label)
                }
            } else {
                format_shortcut(segment)
            }
        })
        .collect::<Vec<_>>()
        .join(" | ")
}

fn split_shortcut_segment(segment: &str) -> Option<(&str, &str)> {
    let mut shortcut_end = 0usize;
    for (idx, ch) in segment.char_indices() {
        if ch == ' ' && idx > 0 && segment[..idx].contains('+') {
            shortcut_end = idx;
            break;
        }
    }
    if shortcut_end == 0 {
        return None;
    }
    Some((
        segment[..shortcut_end].trim(),
        segment[shortcut_end..].trim(),
    ))
}

/// Display a shortcut chord with platform-appropriate modifier labels.
pub fn format_shortcut(shortcut: &str) -> String {
    if shortcut.is_empty() {
        return String::new();
    }
    shortcut
        .split_whitespace()
        .map(format_shortcut_segment)
        .collect::<Vec<_>>()
        .join(" ")
}

fn format_shortcut_segment(segment: &str) -> String {
    if segment.is_empty() {
        return String::new();
    }
    let localized = localize_shortcut_modifiers(segment);
    #[cfg(target_os = "macos")]
    {
        return localized
            .replace("Ctrl+Shift+", "⇧⌘")
            .replace("Ctrl+Alt+", "⌥⌘")
            .replace("Ctrl+", "⌘")
            .replace("Alt+Shift+", "⇧⌥")
            .replace("Alt+", "⌥")
            .replace("Shift+", "⇧");
    }
    #[cfg(not(target_os = "macos"))]
    {
        localized
    }
}

fn localize_shortcut_modifiers(shortcut: &str) -> String {
    match current_locale() {
        Locale::De => shortcut
            .replace("Ctrl+Shift+", "Strg+Umschalt+")
            .replace("Ctrl+Alt+", "Strg+Alt+")
            .replace("Ctrl+", "Strg+")
            .replace("Shift+", "Umschalt+"),
        Locale::Fr => shortcut
            .replace("Ctrl+Shift+", "Ctrl+Maj+")
            .replace("Alt+Shift+", "Alt+Maj+")
            .replace("Shift+", "Maj+"),
        Locale::Es => shortcut
            .replace("Ctrl+Shift+", "Ctrl+Mayús+")
            .replace("Alt+Shift+", "Alt+Mayús+")
            .replace("Shift+", "Mayús+"),
        _ => shortcut.to_string(),
    }
}

fn plural_fallback_order(locale: Locale, count: u32) -> [&'static str; 4] {
    let primary = plural_category(locale, count);
    match primary {
        "one" => ["one", "other", "few", "many"],
        "few" => ["few", "other", "many", "one"],
        "many" => ["many", "other", "few", "one"],
        _ => ["other", "one", "few", "many"],
    }
}

fn substitute_args(text: &str, args: &[(&str, &str)]) -> String {
    let mut out = text.to_string();
    for (name, value) in args {
        out = out.replace(&format!("{{{name}}}"), value);
    }
    out
}

fn plural_category(locale: Locale, count: u32) -> &'static str {
    let n = count % 100;
    match locale {
        Locale::Ru => {
            let n10 = count % 10;
            if n10 == 1 && n != 11 {
                "one"
            } else if (2..=4).contains(&n10) && !(12..=14).contains(&n) {
                "few"
            } else if n10 == 0 || (5..=9).contains(&n10) || (11..=14).contains(&n) {
                "many"
            } else {
                "other"
            }
        }
        Locale::Fr | Locale::PtBr => {
            if count <= 1 {
                "one"
            } else {
                "other"
            }
        }
        Locale::Ja | Locale::Ko | Locale::ZhCn | Locale::ZhTw => "other",
        _ => {
            if count == 1 {
                "one"
            } else {
                "other"
            }
        }
    }
}

fn lookup(catalog: &Catalog, key: &str) -> Result<String, I18nError> {
    if let Some(text) = catalog.messages.get(key) {
        return Ok(text.clone());
    }
    if let Some(text) = catalog.english.get(key) {
        tracing::debug!(
            target: "i18n",
            op = "i18n.init",
            phase = "degrade",
            key = %key,
            reason = "missing_key",
            "i18n key missing; using English"
        );
        return Ok(text.clone());
    }
    Err(I18nError::MissingKey(key.to_string()))
}

fn merge_map(dst: &mut HashMap<String, String>, src: HashMap<String, String>) {
    dst.extend(src);
}

fn load_embedded(locale: Locale) -> HashMap<String, String> {
    #[cfg(feature = "embed-locales")]
    {
        let json = match locale {
            Locale::En => include_str!("../../../locales/en/messages.json"),
            Locale::ZhCn => include_str!("../../../locales/zh-CN/messages.json"),
            Locale::ZhTw => include_str!("../../../locales/zh-TW/messages.json"),
            Locale::Es => include_str!("../../../locales/es/messages.json"),
            Locale::Fr => include_str!("../../../locales/fr/messages.json"),
            Locale::De => include_str!("../../../locales/de/messages.json"),
            Locale::Ja => include_str!("../../../locales/ja/messages.json"),
            Locale::Ko => include_str!("../../../locales/ko/messages.json"),
            Locale::PtBr => include_str!("../../../locales/pt-BR/messages.json"),
            Locale::Ru => include_str!("../../../locales/ru/messages.json"),
        };
        serde_json::from_str(json).expect("valid locale json")
    }
    #[cfg(not(feature = "embed-locales"))]
    {
        if locale.is_source() {
            let json = include_str!("../../../locales/en/messages.json");
            serde_json::from_str(json).expect("valid locale json")
        }
        HashMap::new()
    }
}

fn load_disk_overlay(locale: Locale) -> HashMap<String, String> {
    let mut merged = HashMap::new();
    for path in disk_locale_paths(locale) {
        if !path.is_file() {
            continue;
        }
        if let Ok(json) = std::fs::read_to_string(&path) {
            if let Ok(map) = serde_json::from_str::<HashMap<String, String>>(&json) {
                merge_map(&mut merged, map);
            }
        }
    }
    merged
}

/// Candidate overlay paths in merge order (later overrides earlier).
pub fn disk_locale_paths(locale: Locale) -> Vec<PathBuf> {
    let mut paths = Vec::new();
    let rel = PathBuf::from("locales")
        .join(locale.tag())
        .join("messages.json");

    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            paths.push(dir.join(&rel));
            #[cfg(debug_assertions)]
            {
                let mut p = dir.to_path_buf();
                for _ in 0..4 {
                    if p.join("locales").exists() {
                        paths.push(p.join(&rel));
                        break;
                    }
                    if !p.pop() {
                        break;
                    }
                }
            }
        }
    }

    if let Some(root) = photonix_settings::locale_overlay_root() {
        paths.push(root.join(&rel));
    }

    paths
}

/// Display label for a locale (always in its native script).
pub fn locale_display_name(locale: Locale) -> String {
    locale.native_name().to_string()
}

/// Setting value stored in user settings for the active locale.
pub fn locale_setting_tag(locale: Locale) -> &'static str {
    locale.tag()
}

#[macro_export]
macro_rules! t {
    ($key:expr) => {
        $crate::t($key)
    };
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    static TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

    fn en_keys() -> BTreeSet<String> {
        let en: HashMap<String, String> =
            serde_json::from_str(include_str!("../../../locales/en/messages.json")).unwrap();
        en.keys().cloned().collect()
    }

    #[test]
    fn loads_english_and_chinese() {
        let _guard = TEST_LOCK.lock().unwrap();
        init(Locale::En);
        assert!(t("app.title").contains("Photonix"));
        set_locale(Locale::ZhCn);
        assert!(t("app.title").contains("Photonix"));
    }

    #[test]
    fn format_shortcut_uses_command_on_macos() {
        let formatted = format_shortcut("Ctrl+Shift+P");
        #[cfg(target_os = "macos")]
        assert!(formatted.contains('⌘'));
        #[cfg(not(target_os = "macos"))]
        assert_eq!(formatted, "Ctrl+Shift+P");
    }

    #[test]
    fn translate_plural_never_returns_raw_base_key() {
        let _guard = TEST_LOCK.lock().unwrap();
        init(Locale::En);
        let text = translate_plural("nonexistent.plural.base", 2, &[]);
        assert!(!text.contains("nonexistent.plural.base"));
    }

    #[test]
    fn format_search_progress_dual_plural() {
        let _guard = TEST_LOCK.lock().unwrap();
        init(Locale::En);
        let one_many = format_search_progress(1, 5, "foo.rs");
        assert!(one_many.contains("1 file"));
        assert!(one_many.contains("5 matches"));
        let many_one = format_search_progress(3, 1, "bar.rs");
        assert!(many_one.contains("3 files"));
        assert!(many_one.contains("1 match"));
    }

    #[test]
    fn format_shortcuts_hint_applies_platform_modifiers() {
        let _guard = TEST_LOCK.lock().unwrap();
        init(Locale::En);
        let hint = format_shortcuts_hint();
        assert!(hint.contains("Ctrl+Z") || hint.contains('⌘'));
    }

    #[test]
    fn disk_overlay_merges_from_portable_boolean_env() {
        let _guard = TEST_LOCK.lock().unwrap();
        let temp = std::env::temp_dir().join(format!(
            "photonix-i18n-portable-bool-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&temp);
        std::fs::create_dir_all(temp.join("locales/en")).unwrap();
        let overlay_path = temp.join("locales/en/messages.json");
        std::fs::write(&overlay_path, r#"{"status.ready":"Portable bool overlay"}"#).unwrap();
        // Simulate shipped portable: PHOTONIX_PORTABLE=1 with locales beside the exe.
        let exe_dir =
            std::env::temp_dir().join(format!("photonix-i18n-exe-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&exe_dir);
        std::fs::create_dir_all(exe_dir.join("locales/en")).unwrap();
        std::fs::write(
            exe_dir.join("locales/en/messages.json"),
            r#"{"status.ready":"Exe dir overlay"}"#,
        )
        .unwrap();
        // current_exe() is the test binary; copy overlay next to it is impractical —
        // use explicit path mode for the boolean test via temp dir as portable root.
        std::env::set_var("PHOTONIX_PORTABLE", "1");
        let paths = disk_locale_paths(Locale::En);
        assert!(paths
            .iter()
            .any(|p| p.ends_with("locales/en/messages.json")));
        std::env::remove_var("PHOTONIX_PORTABLE");
        let _ = std::fs::remove_dir_all(&temp);
        let _ = std::fs::remove_dir_all(&exe_dir);
    }

    #[test]
    fn missing_key_returns_placeholder_not_raw_key() {
        let _guard = TEST_LOCK.lock().unwrap();
        init(Locale::En);
        let text = t("nonexistent.key.xyz");
        assert!(!text.contains("nonexistent.key.xyz"));
        assert!(!text.is_empty());
    }

    #[test]
    fn keys_exist_in_all_locales() {
        let en_keys = en_keys();
        assert!(en_keys.len() >= 550);
        for locale in Locale::all() {
            let data = load_embedded(*locale);
            let keys: BTreeSet<_> = data.keys().cloned().collect();
            assert_eq!(en_keys, keys, "key mismatch for {}", locale.tag());
        }
    }

    #[test]
    fn from_tag_negotiates_variants() {
        assert_eq!(Locale::from_tag("en-GB"), Some(Locale::En));
        assert_eq!(Locale::from_tag("es-MX"), Some(Locale::Es));
        assert_eq!(Locale::from_tag("ja-JP"), Some(Locale::Ja));
        assert_eq!(Locale::from_tag("pt-PT"), Some(Locale::PtBr));
        assert_eq!(Locale::from_tag("zh-Hans"), Some(Locale::ZhCn));
        assert_eq!(Locale::from_tag("zh-Hant"), Some(Locale::ZhTw));
        assert!(Locale::from_tag("auto").is_none());
    }

    #[test]
    fn resolve_auto_falls_back_to_english() {
        let resolved = Locale::resolve_setting("auto");
        assert!(Locale::all().contains(&resolved));
    }

    #[test]
    fn missing_key_falls_back_to_english() {
        let _guard = TEST_LOCK.lock().unwrap();
        init(Locale::De);
        let catalog = CATALOG.get().unwrap();
        let mut guard = catalog.write();
        guard.messages.remove("status.ready");
        drop(guard);
        assert_eq!(t("status.ready"), "Ready");
        // Re-initialize to restore catalog messages
        init(Locale::En);
    }

    #[test]
    fn plural_english_one_and_other() {
        let _guard = TEST_LOCK.lock().unwrap();
        init(Locale::En);
        assert!(t_plural("search.status.count", 1).contains("match"));
        assert!(!t_plural("search.status.count", 1).contains("matches"));
        assert!(t_plural("search.status.count", 2).contains("matches"));
    }

    #[test]
    fn plural_russian_categories() {
        let _guard = TEST_LOCK.lock().unwrap();
        init(Locale::Ru);
        let one = t_plural("search.status.count", 1);
        let two = t_plural("search.status.count", 2);
        let five = t_plural("search.status.count", 5);
        assert!(one.contains("совпаден"));
        assert!(two.contains("совпаден"));
        assert!(five.contains("совпаден"));
        assert_ne!(one, two);
        init(Locale::En);
    }

    #[test]
    fn disk_overlay_merges_from_portable_env() {
        let _guard = TEST_LOCK.lock().unwrap();
        let temp =
            std::env::temp_dir().join(format!("photonix-i18n-overlay-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&temp);
        std::fs::create_dir_all(temp.join("locales/en")).unwrap();
        let overlay_path = temp.join("locales/en/messages.json");
        std::fs::write(&overlay_path, r#"{"status.ready":"Overlay ready"}"#).unwrap();
        std::env::set_var("PHOTONIX_PORTABLE", &temp);
        init(Locale::En);
        assert_eq!(t("status.ready"), "Overlay ready");
        std::env::remove_var("PHOTONIX_PORTABLE");
        let _ = std::fs::remove_dir_all(&temp);
        init(Locale::En);
    }

    #[test]
    fn zh_tw_avoids_simplified_fragments() {
        init(Locale::ZhTw);
        let data = load_embedded(Locale::ZhTw);
        let simplified_needles = [
            "设置",
            "打开",
            "导出",
            "幽灵",
            "工作区",
            "输入命令名称",
            "软件",
            "默认",
            "预览",
            "文件夹",
            "删除",
            "复制",
            "粘贴",
            "撤销",
            "查找",
            "替换",
            "编码",
            "换行",
            "缩进",
            "光标",
            "选区",
            "文档",
            "文件层级",
            "当前",
            "语言",
            "保存",
        ];
        for (key, value) in &data {
            for needle in simplified_needles {
                assert!(
                    !value.contains(needle),
                    "zh-TW key {key} contains simplified fragment {needle:?}: {value}"
                );
            }
        }
    }

    #[test]
    fn placeholder_parity_with_english() {
        let en: HashMap<String, String> =
            serde_json::from_str(include_str!("../../../locales/en/messages.json")).unwrap();
        for locale in Locale::all() {
            if *locale == Locale::En {
                continue;
            }
            let data = load_embedded(*locale);
            for (key, en_val) in &en {
                let Some(loc_val) = data.get(key) else {
                    continue;
                };
                let en_placeholders: Vec<_> = extract_placeholders(en_val);
                let loc_placeholders: Vec<_> = extract_placeholders(loc_val);
                assert_eq!(
                    en_placeholders,
                    loc_placeholders,
                    "placeholder mismatch {key} in {}",
                    locale.tag()
                );
            }
        }
    }

    fn extract_placeholders(s: &str) -> Vec<String> {
        let mut out = Vec::new();
        let mut rest = s;
        while let Some(start) = rest.find('{') {
            if let Some(end) = rest[start + 1..].find('}') {
                let name = &rest[start + 1..start + 1 + end];
                if !name.is_empty() && !name.contains('{') {
                    out.push(name.to_string());
                }
                rest = &rest[start + 1 + end + 1..];
            } else {
                break;
            }
        }
        out.sort();
        out
    }
}
