//! Theme Manager — token-based visual system.

mod metrics;
mod typography;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use parking_lot::RwLock;
use serde::Deserialize;
use thiserror::Error;

pub use metrics::{ThemeMetrics, ThemeMetricsFile, UiDensity};
pub use typography::{ThemeTypography, ThemeTypographyFile};

static ACTIVE: OnceLock<RwLock<ThemeSnapshot>> = OnceLock::new();
static GLOBAL_DENSITY: OnceLock<RwLock<UiDensity>> = OnceLock::new();

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ThemeId {
    Light,
    Dark,
    HighContrast,
}

impl ThemeId {
    pub fn from_name(name: &str) -> Self {
        match name {
            "photonix-light" => ThemeId::Light,
            "photonix-high-contrast" => ThemeId::HighContrast,
            _ => ThemeId::Dark,
        }
    }

    pub fn file_name(self) -> &'static str {
        match self {
            ThemeId::Light => "photonix-light",
            ThemeId::Dark => "photonix-dark",
            ThemeId::HighContrast => "photonix-high-contrast",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Color {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

impl Color {
    pub const fn rgb(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b, a: 255 }
    }

    pub const fn rgba(r: u8, g: u8, b: u8, a: u8) -> Self {
        Self { r, g, b, a }
    }

    pub fn to_hex(&self) -> String {
        format!("#{:02x}{:02x}{:02x}", self.r, self.g, self.b)
    }

    /// sRGB relative luminance (WCAG 2).
    pub fn relative_luminance(self) -> f32 {
        fn lin(channel: u8) -> f32 {
            let s = channel as f32 / 255.0;
            if s <= 0.04045 {
                s / 12.92
            } else {
                ((s + 0.055) / 1.055).powf(2.4)
            }
        }
        0.2126 * lin(self.r) + 0.7152 * lin(self.g) + 0.0722 * lin(self.b)
    }

    /// WCAG contrast ratio between two opaque colors.
    pub fn contrast_ratio(self, other: Color) -> f32 {
        let l1 = self.relative_luminance();
        let l2 = other.relative_luminance();
        let (hi, lo) = if l1 > l2 { (l1, l2) } else { (l2, l1) };
        (hi + 0.05) / (lo + 0.05)
    }
}

#[derive(Debug, Clone)]
pub struct ThemeSnapshot {
    pub id: ThemeId,
    pub name: String,
    pub appearance: String,
    pub tokens: HashMap<String, Color>,
    pub metrics: ThemeMetrics,
    pub typography: ThemeTypography,
    pub theme_density: UiDensity,
}

#[derive(Debug, Error)]
pub enum ThemeError {
    #[error("missing required token: {0}")]
    MissingToken(String),
    #[error("parse error: {0}")]
    Parse(String),
}

const REQUIRED_TOKENS: &[&str] = &[
    "editor.bg",
    "editor.fg",
    "editor.gutter",
    "editor.gutter.fg",
    "editor.selection",
    "editor.cursor",
    "editor.bracket_match",
    "chrome.bg",
    "chrome.bar",
    "chrome.border",
    "chrome.muted",
    "chrome.button.bg",
    "chrome.button.border",
    "chrome.button.hover",
    "chrome.elevated",
    "chrome.overlay",
    "chrome.close.hover",
    "tab.active",
    "tab.inactive",
    "tab.hover",
    "sidebar.bg",
    "statusbar.bg",
    "fg.primary",
    "accent.primary",
    "accent.muted",
    "list.hover",
    "list.selected",
    "chat.user",
    "chat.assistant",
    "search.match",
    "sem.ai",
    "sem.error",
    "sem.warn",
    "sem.success",
    "syntax.keyword",
    "syntax.string",
    "syntax.heading",
    "syntax.comment",
];

/// Optional tokens fall back to another token when absent from user themes.
const OPTIONAL_TOKEN_FALLBACKS: &[(&str, &str)] = &[
    ("surface.canvas", "editor.bg"),
    ("surface.panel", "chrome.bg"),
    ("surface.subtle", "tab.inactive"),
    ("surface.hover", "chrome.button.hover"),
    ("surface.selected", "list.selected"),
    ("border.subtle", "chrome.border"),
    ("border.default", "chrome.border"),
    ("border.focus", "focus.ring"),
    ("text.primary", "fg.primary"),
    ("text.secondary", "fg.muted"),
    ("text.muted", "fg.disabled"),
    ("accent.success", "sem.success"),
    ("editor.word_highlight", "editor.selection"),
    ("main.bg", "chrome.bg"),
    ("island.bg", "editor.bg"),
    ("island.border", "chrome.border"),
    ("fg.muted", "chrome.muted"),
    ("fg.disabled", "chrome.muted"),
    ("focus.ring", "accent.primary"),
    ("separator", "chrome.border"),
    ("toolbar.bg", "chrome.bar"),
    ("menu.bg", "chrome.elevated"),
    ("menu.hover", "list.hover"),
    ("button.ghost.hover", "list.hover"),
    ("tab.underline", "accent.primary"),
    ("tab.selected.bg", "tab.hover"),
    ("tab.bar.bg", "editor.bg"),
    ("syntax.identifier", "editor.fg"),
    ("syntax.number", "editor.fg"),
    ("syntax.function", "syntax.heading"),
    ("syntax.keyword.control", "syntax.keyword"),
    ("syntax.operator", "editor.fg"),
    ("syntax.punctuation", "editor.fg"),
    ("syntax.string.escape", "syntax.number"),
    ("syntax.constant", "syntax.number"),
    ("syntax.type", "syntax.heading"),
    ("syntax.type.builtin", "syntax.type"),
    ("syntax.macro", "syntax.function"),
    ("syntax.property", "syntax.identifier"),
    ("syntax.parameter", "syntax.identifier"),
    ("syntax.variable.builtin", "syntax.keyword"),
];

pub fn init(theme: ThemeId) -> Result<(), ThemeError> {
    let snapshot = load_theme(theme)?;
    ACTIVE
        .get_or_init(|| RwLock::new(snapshot.clone()))
        .write()
        .clone_from(&snapshot);
    Ok(())
}

pub fn init_by_name(name: &str) -> Result<(), ThemeError> {
    if let Some(path) = resolve_user_theme_path(name) {
        let snapshot = load_theme_file(&path, ThemeId::from_name(name))?;
        ACTIVE
            .get_or_init(|| RwLock::new(snapshot.clone()))
            .write()
            .clone_from(&snapshot);
        return Ok(());
    }
    if let Some(path) = resolve_bundled_theme_path(name) {
        let snapshot = load_theme_file(&path, ThemeId::from_name(name))?;
        ACTIVE
            .get_or_init(|| RwLock::new(snapshot.clone()))
            .write()
            .clone_from(&snapshot);
        return Ok(());
    }
    if let Some(raw) = embedded_theme_toml(name) {
        let snapshot = parse_theme_toml(raw, ThemeId::from_name(name))?;
        ACTIVE
            .get_or_init(|| RwLock::new(snapshot.clone()))
            .write()
            .clone_from(&snapshot);
        return Ok(());
    }
    init(ThemeId::from_name(name))
}

pub fn set_theme(theme: ThemeId) -> Result<(), ThemeError> {
    init(theme)
}

pub fn set_global_density(density: UiDensity) {
    GLOBAL_DENSITY
        .get_or_init(|| RwLock::new(UiDensity::Default))
        .write()
        .clone_from(&density);
}

pub fn global_density() -> UiDensity {
    GLOBAL_DENSITY
        .get()
        .map(|d| *d.read())
        .unwrap_or(UiDensity::Default)
}

pub fn effective_metrics() -> ThemeMetrics {
    let base = current().metrics;
    match global_density() {
        UiDensity::Default => base,
        UiDensity::Compact => base.compact(),
    }
}

pub fn effective_typography() -> ThemeTypography {
    let base = current().typography;
    match global_density() {
        UiDensity::Default => base,
        UiDensity::Compact => base.compact(),
    }
}

pub fn current() -> ThemeSnapshot {
    ACTIVE
        .get()
        .map(|t| t.read().clone())
        .unwrap_or_else(|| load_theme(ThemeId::Dark).expect("builtin dark theme"))
}

pub fn with_active<R>(f: impl FnOnce(&ThemeSnapshot) -> R) -> Option<R> {
    ACTIVE.get().map(|t| f(&t.read()))
}

pub fn visit_tokens(mut f: impl FnMut(&str, &Color)) {
    if let Some(snapshot) = ACTIVE.get() {
        let snapshot = snapshot.read();
        for (name, color) in &snapshot.tokens {
            f(name, color);
        }
    }
}

pub fn color(token: &str) -> Color {
    if let Some(c) = color_from_active(token) {
        return c;
    }
    for (name, fallback) in OPTIONAL_TOKEN_FALLBACKS {
        if *name == token {
            if let Some(c) = color_from_active(fallback) {
                return c;
            }
        }
    }
    Color::rgb(128, 128, 128)
}

fn color_from_active(token: &str) -> Option<Color> {
    with_active(|snapshot| snapshot.tokens.get(token).copied()).flatten()
}

pub fn color_strict(token: &str) -> Result<Color, ThemeError> {
    with_active(|snapshot| {
        snapshot
            .tokens
            .get(token)
            .copied()
            .ok_or_else(|| ThemeError::MissingToken(token.to_string()))
    })
    .unwrap_or_else(|| {
        load_theme(ThemeId::Dark).and_then(|snapshot| {
            snapshot
                .tokens
                .get(token)
                .copied()
                .ok_or_else(|| ThemeError::MissingToken(token.to_string()))
        })
    })
}

#[deprecated(note = "use app::ui::UiManager::quick_cycle_appearance instead")]
pub fn toggle() -> Result<ThemeId, ThemeError> {
    let next = match current().id {
        ThemeId::Dark => ThemeId::Light,
        ThemeId::Light => ThemeId::HighContrast,
        ThemeId::HighContrast => ThemeId::Dark,
    };
    set_theme(next)?;
    Ok(next)
}

pub fn user_themes_dir(config_dir: &Path) -> PathBuf {
    config_dir.join("themes")
}

pub fn list_user_theme_names(config_dir: &Path) -> Vec<String> {
    let dir = user_themes_dir(config_dir);
    let Ok(read) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    read.filter_map(|e| e.ok())
        .filter(|e| e.path().extension().is_some_and(|x| x == "toml"))
        .filter_map(|e| {
            e.path()
                .file_stem()
                .map(|s| s.to_string_lossy().into_owned())
        })
        .collect()
}

fn resolve_user_theme_path(name: &str) -> Option<PathBuf> {
    let dir = user_config_dir()?;
    let path = user_themes_dir(&dir).join(format!("{name}.toml"));
    path.exists().then_some(path)
}

fn user_config_dir() -> Option<PathBuf> {
    photonix_settings::user_config_dir()
}

fn resolve_bundled_theme_path(name: &str) -> Option<PathBuf> {
    std::env::current_exe().ok().and_then(|exe| {
        let path = exe.parent()?.join("themes").join(format!("{name}.toml"));
        path.exists().then_some(path)
    })
}

fn embedded_theme_toml(name: &str) -> Option<&'static str> {
    match name {
        "photonix-high-contrast" => {
            Some(include_str!("../../../themes/photonix-high-contrast.toml"))
        }
        _ => None,
    }
}

fn load_theme(id: ThemeId) -> Result<ThemeSnapshot, ThemeError> {
    let raw = match id {
        ThemeId::Dark => include_str!("../../../themes/photonix-dark.toml"),
        ThemeId::Light => include_str!("../../../themes/photonix-light.toml"),
        ThemeId::HighContrast => embedded_theme_toml("photonix-high-contrast")
            .ok_or_else(|| ThemeError::Parse("high contrast theme missing".into()))?,
    };
    parse_theme_toml(raw, id)
}

fn load_theme_file(path: &Path, id: ThemeId) -> Result<ThemeSnapshot, ThemeError> {
    let raw = std::fs::read_to_string(path).map_err(|e| ThemeError::Parse(e.to_string()))?;
    parse_theme_toml(&raw, id)
}

fn parse_theme_toml(raw: &str, id: ThemeId) -> Result<ThemeSnapshot, ThemeError> {
    let file: ThemeFile = toml::from_str(raw).map_err(|e| ThemeError::Parse(e.to_string()))?;
    let mut tokens = HashMap::new();
    for (key, value) in file.tokens {
        tokens.insert(key, parse_color(&value)?);
    }
    for key in REQUIRED_TOKENS {
        if !tokens.contains_key(*key) {
            return Err(ThemeError::MissingToken((*key).to_string()));
        }
    }
    let metrics = ThemeMetrics::merge_file(&file.metrics.unwrap_or_default());
    let typography = ThemeTypography::merge_file(&file.typography.unwrap_or_default());
    let theme_density = file
        .density
        .as_deref()
        .map(UiDensity::from_name)
        .unwrap_or(UiDensity::Default);
    Ok(ThemeSnapshot {
        id,
        name: file.name,
        appearance: file.appearance,
        tokens,
        metrics,
        typography,
        theme_density,
    })
}

fn parse_color(value: &str) -> Result<Color, ThemeError> {
    let value = value.trim();
    if let Some(hex) = value.strip_prefix('#') {
        let hex = hex.trim();
        if hex.len() == 6 {
            let r =
                u8::from_str_radix(&hex[0..2], 16).map_err(|e| ThemeError::Parse(e.to_string()))?;
            let g =
                u8::from_str_radix(&hex[2..4], 16).map_err(|e| ThemeError::Parse(e.to_string()))?;
            let b =
                u8::from_str_radix(&hex[4..6], 16).map_err(|e| ThemeError::Parse(e.to_string()))?;
            return Ok(Color::rgb(r, g, b));
        }
        if hex.len() == 8 {
            let r =
                u8::from_str_radix(&hex[0..2], 16).map_err(|e| ThemeError::Parse(e.to_string()))?;
            let g =
                u8::from_str_radix(&hex[2..4], 16).map_err(|e| ThemeError::Parse(e.to_string()))?;
            let b =
                u8::from_str_radix(&hex[4..6], 16).map_err(|e| ThemeError::Parse(e.to_string()))?;
            let a =
                u8::from_str_radix(&hex[6..8], 16).map_err(|e| ThemeError::Parse(e.to_string()))?;
            return Ok(Color::rgba(r, g, b, a));
        }
    }
    Err(ThemeError::Parse(format!("unsupported color: {value}")))
}

#[derive(Debug, Deserialize)]
struct ThemeFile {
    name: String,
    appearance: String,
    tokens: HashMap<String, String>,
    #[serde(default)]
    metrics: Option<ThemeMetricsFile>,
    #[serde(default)]
    typography: Option<ThemeTypographyFile>,
    #[serde(default)]
    density: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loads_both_themes() {
        init(ThemeId::Dark).unwrap();
        assert!(color_strict("editor.bg").is_ok());
        init(ThemeId::Light).unwrap();
        assert!(color_strict("editor.bg").is_ok());
    }

    #[test]
    fn loads_high_contrast_theme() {
        init(ThemeId::HighContrast).unwrap();
        assert!(color_strict("editor.bg").is_ok());
    }

    #[test]
    fn optional_token_fallback() {
        init(ThemeId::Dark).unwrap();
        assert!(color("main.bg").to_hex().len() == 7);
        assert!(color("fg.muted").to_hex().len() == 7);
    }

    #[test]
    fn compact_density_scales_metrics() {
        let m = ThemeMetrics::default().compact();
        assert_eq!(m.island_radius, 8.);
        assert_eq!(m.island_gap, 4.);
        assert_eq!(m.status_h, 22.);
        assert_eq!(m.tab_h, 28.);
        assert_eq!(m.tree_row_h, 20.);
        assert_eq!(m.toolbar_h, 32.);
        assert_eq!(m.titlebar_h, m.toolbar_h);
        assert_eq!(m.window_default_w, ThemeMetrics::default().window_default_w);
        assert!(m.toolbar_h < ThemeMetrics::default().toolbar_h);
        assert!(m.search_label_w < ThemeMetrics::default().search_label_w);
        assert!(m.work_area_min_h < ThemeMetrics::default().work_area_min_h);
    }

    #[test]
    fn shell_layout_metrics_defaults() {
        let m = ThemeMetrics::default();
        assert_eq!(m.tree_row_h, 22.);
        assert_eq!(m.search_label_w, 88.);
        assert_eq!(m.search_chip_indent, 96.);
        assert_eq!(m.search_action_col_w, 160.);
        assert_eq!(m.palette_list_max_h, 360.);
        assert_eq!(m.context_menu_min_w, 180.);
        assert_eq!(m.settings_nav_w, 172.);
        assert_eq!(m.menu_label_min_w, 160.);
        assert_eq!(m.tool_separator_h, 20.);
        assert_eq!(m.file_tree_guide_x, 5.);
        assert_eq!(m.floating_menu_min_w, 220.);
        assert_eq!(m.work_area_min_h, 120.);
        assert_eq!(m.chat_bubble_max_w, 240.);
        assert_eq!(m.tab_scroll_step, 80.);
        assert_eq!(m.window_default_w, 960.);
        assert_eq!(m.window_default_h, 640.);
        assert_eq!(m.modal_lg_w, 860.);
        assert_eq!(m.modal_lg_h, 580.);
        assert_eq!(m.scrollbar_min_thumb, 28.);
        assert_eq!(m.wheel_line, 22.);
        assert_eq!(m.dirty_dot, 6.);
    }

    #[test]
    fn high_contrast_meets_wcag_contrast_floor() {
        let snap = load_theme(ThemeId::HighContrast).unwrap();
        let token = |name: &str| {
            *snap
                .tokens
                .get(name)
                .unwrap_or_else(|| panic!("missing token {name}"))
        };
        let fg = token("editor.fg");
        let bg = token("editor.bg");
        assert!(
            fg.contrast_ratio(bg) >= 7.0,
            "HC editor.fg vs editor.bg must meet WCAG AAA (7:1), got {}",
            fg.contrast_ratio(bg)
        );
        let chrome_fg = token("fg.primary");
        let chrome_bg = token("chrome.bg");
        assert!(
            chrome_fg.contrast_ratio(chrome_bg) >= 4.5,
            "HC fg.primary vs chrome.bg must meet WCAG AA (4.5:1), got {}",
            chrome_fg.contrast_ratio(chrome_bg)
        );
        let accent = token("accent.primary");
        assert!(
            accent.contrast_ratio(bg) >= 3.0,
            "HC accent.primary vs editor.bg must meet UI-component floor (3:1), got {}",
            accent.contrast_ratio(bg)
        );
        let muted = token("chrome.muted");
        assert!(
            muted.contrast_ratio(bg) >= 4.5,
            "HC chrome.muted vs editor.bg must meet WCAG AA (4.5:1), got {}",
            muted.contrast_ratio(bg)
        );
    }
}
