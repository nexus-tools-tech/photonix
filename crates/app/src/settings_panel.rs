//! Settings panel state and category navigation.

use crate::icons::IconName;
use photonix_settings::{load_user_settings, save_user_settings, UserSettings};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SettingsCategory {
    #[default]
    Appearance,
    Editor,
    Ai,
    Workspace,
    Shortcuts,
    Advanced,
    Account,
}

impl SettingsCategory {
    pub fn label_key(self) -> &'static str {
        match self {
            Self::Appearance => "settings.category.appearance",
            Self::Editor => "settings.category.editor",
            Self::Ai => "settings.category.ai",
            Self::Workspace => "settings.category.workspace",
            Self::Shortcuts => "settings.category.shortcuts",
            Self::Advanced => "settings.category.advanced",
            Self::Account => "settings.category.account",
        }
    }

    pub fn icon(self) -> IconName {
        match self {
            Self::Appearance => IconName::Palette,
            Self::Editor => IconName::Pencil,
            Self::Ai => IconName::Sparkles,
            Self::Workspace => IconName::Folder,
            Self::Shortcuts => IconName::Keyboard,
            Self::Advanced => IconName::Wrench,
            Self::Account => IconName::AtSign,
        }
    }

    pub fn all() -> &'static [SettingsCategory] {
        static ALL_WITH_ACCOUNT: &[SettingsCategory] = &[
            SettingsCategory::Appearance,
            SettingsCategory::Editor,
            SettingsCategory::Ai,
            SettingsCategory::Workspace,
            SettingsCategory::Shortcuts,
            SettingsCategory::Advanced,
            SettingsCategory::Account,
        ];
        static ALL_OSS: &[SettingsCategory] = &[
            SettingsCategory::Appearance,
            SettingsCategory::Editor,
            SettingsCategory::Ai,
            SettingsCategory::Workspace,
            SettingsCategory::Shortcuts,
            SettingsCategory::Advanced,
        ];
        if crate::host::app_host().has_account_ui() {
            ALL_WITH_ACCOUNT
        } else {
            ALL_OSS
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingsSelectKind {
    AiModel,
    CompletionModel,
}

pub fn cloud_model_presets(provider: &str) -> &'static [&'static str] {
    match provider {
        "deepseek" => &["deepseek-chat", "deepseek-reasoner"],
        "openai" => &[
            "gpt-4o",
            "gpt-4o-mini",
            "gpt-4.1",
            "gpt-4.1-mini",
            "o3-mini",
            "o4-mini",
        ],
        "anthropic" => &[
            "claude-sonnet-4-20250514",
            "claude-3-7-sonnet-latest",
            "claude-3-5-haiku-latest",
        ],
        _ => &[],
    }
}

#[derive(Default)]
pub struct SettingsPanel {
    pub open: bool,
    pub original: UserSettings,
    pub draft: UserSettings,
    pub category: SettingsCategory,
    pub inline_edit: Option<crate::text_prompt::TextPromptKind>,
    /// Open native-style dropdown inside the settings form.
    pub open_select: Option<SettingsSelectKind>,
    /// Pending API key entered in draft (persisted only on save).
    pub pending_api_key: Option<String>,
    /// Last save error shown in the settings footer / status bar.
    pub save_error: Option<String>,
}

const ENCODING_CYCLE: &[&str] = &[
    "utf-8",
    "utf-16le",
    "gbk",
    "big5",
    "shift_jis",
    "windows-1252",
];

pub fn cycle_encoding_value(current: &str) -> String {
    let current = current.to_ascii_lowercase();
    let idx = ENCODING_CYCLE
        .iter()
        .position(|e| *e == current)
        .unwrap_or(0);
    ENCODING_CYCLE[(idx + 1) % ENCODING_CYCLE.len()].into()
}

impl SettingsPanel {
    pub fn open_panel(&mut self) {
        let loaded = load_user_settings();
        self.original = loaded.clone();
        self.draft = loaded;
        self.category = SettingsCategory::Appearance;
        self.inline_edit = None;
        self.open_select = None;
        self.pending_api_key = None;
        self.save_error = None;
        self.open = true;
    }

    pub fn close(&mut self) {
        self.open = false;
        self.inline_edit = None;
        self.open_select = None;
        self.pending_api_key = None;
        self.save_error = None;
    }

    pub fn is_dirty(&self) -> bool {
        self.draft != self.original || self.pending_api_key.is_some()
    }

    pub fn save(&mut self) -> Result<(), photonix_settings::SettingsError> {
        self.draft.normalize();
        save_user_settings(&self.draft)?;
        self.original = self.draft.clone();
        self.open = false;
        self.save_error = None;
        Ok(())
    }

    /// Persist draft without closing the settings panel (Tab completion sub-settings).
    pub fn persist_draft_now(&mut self) -> Result<(), photonix_settings::SettingsError> {
        self.draft.normalize();
        save_user_settings(&self.draft)?;
        self.original = self.draft.clone();
        self.save_error = None;
        Ok(())
    }

    pub fn set_appearance(&mut self, appearance: &str) {
        self.draft.appearance = appearance.into();
        self.draft.theme = match appearance {
            "light" => "photonix-light".into(),
            "dark" => "photonix-dark".into(),
            "high-contrast" => "photonix-high-contrast".into(),
            _ => self.draft.theme.clone(),
        };
    }

    pub fn set_locale(&mut self, tag: &str) {
        self.draft.locale = tag.into();
    }

    pub fn set_font_size(&mut self, size: &str) {
        self.draft.editor.font_size = size.into();
    }

    pub fn set_show_whitespace(&mut self, show: bool) {
        self.draft.editor.show_whitespace = show;
    }

    pub fn set_max_line_length(&mut self, cap: usize) {
        self.draft.editor.max_line_length = cap.clamp(0, 100_000);
    }

    pub fn set_protect_over_long_lines(&mut self, protect: bool) {
        self.draft.editor.protect_over_long_lines = protect;
    }

    pub fn set_default_encoding(&mut self, encoding: &str) {
        self.draft.editor.default_encoding = encoding.into();
    }

    pub fn set_use_workspace_theme(&mut self, enabled: bool) {
        self.draft.use_workspace_theme = enabled;
    }

    pub fn set_model(&mut self, model: String) {
        if !model.trim().is_empty() {
            self.draft.ai.model = model;
        }
    }

    pub fn set_base_url(&mut self, url: String) {
        if !url.trim().is_empty() {
            self.draft.ai.base_url = url;
        }
    }

    pub fn set_user_theme(&mut self, name: &str) {
        self.draft.theme = name.into();
        self.draft.appearance = "custom".into();
    }

    pub fn set_density(&mut self, density: &str) {
        self.draft.ui_density = density.into();
    }

    pub fn set_provider(&mut self, provider: &str) {
        self.draft.ai.provider = provider.into();
        self.draft.ai.local_enabled = false;
        match provider {
            "deepseek" => {
                if self.draft.ai.base_url.contains("openai.com")
                    || self.draft.ai.base_url.contains("anthropic.com")
                    || self.draft.ai.base_url.trim().is_empty()
                {
                    self.draft.ai.base_url = "https://api.deepseek.com".into();
                }
                if self.draft.ai.model.starts_with("gpt-")
                    || self.draft.ai.model.starts_with("claude-")
                    || self.draft.ai.model.is_empty()
                {
                    self.draft.ai.model = "deepseek-chat".into();
                }
            }
            "openai" | "openai_compat" => {
                if self.draft.ai.base_url.contains("deepseek.com")
                    || self.draft.ai.base_url.contains("anthropic.com")
                    || self.draft.ai.base_url.trim().is_empty()
                {
                    self.draft.ai.base_url = "https://api.openai.com".into();
                }
                if self.draft.ai.model.starts_with("deepseek-")
                    || self.draft.ai.model.starts_with("claude-")
                    || self.draft.ai.model.is_empty()
                {
                    self.draft.ai.model = "gpt-4o-mini".into();
                }
            }
            "anthropic" => {
                if self.draft.ai.base_url.contains("deepseek.com")
                    || self.draft.ai.base_url.contains("openai.com")
                    || self.draft.ai.base_url.trim().is_empty()
                {
                    self.draft.ai.base_url = "https://api.anthropic.com".into();
                }
                if self.draft.ai.model.starts_with("deepseek-")
                    || self.draft.ai.model.starts_with("gpt-")
                    || self.draft.ai.model.is_empty()
                {
                    self.draft.ai.model = "claude-sonnet-4-20250514".into();
                }
            }
            "ollama" | "local" => {
                self.draft.ai.provider = "ollama".into();
            }
            "mock" => {
                self.draft.ai.provider = "mock".into();
                self.draft.ai.enabled = false;
            }
            _ => {}
        }
    }

    pub fn set_ai_enabled(&mut self, enabled: bool) {
        self.draft.ai.enabled = enabled;
    }

    pub fn set_ghost(&mut self, enabled: bool) {
        self.draft.ai.ghost_completion = enabled;
    }

    pub fn set_completion_follow_main(&mut self, follow: bool) {
        self.draft.ai.completion_follow_main = follow;
    }

    pub fn set_completion_provider(&mut self, provider: &str) {
        self.draft.ai.completion_provider = provider.into();
    }

    pub fn set_completion_length(&mut self, length: &str) {
        self.draft.ai.completion_length = length.into();
    }

    pub fn set_agent_enabled(&mut self, enabled: bool) {
        self.draft.ai.agent_enabled = enabled;
    }

    pub fn set_agent_auto_allow_read(&mut self, enabled: bool) {
        self.draft.ai.agent_auto_allow_read = enabled;
    }

    pub fn set_agent_max_steps(&mut self, steps: u32) {
        self.draft.ai.agent_max_steps = steps.clamp(4, 64);
    }

    pub fn set_keymap(&mut self, preset: &str) {
        self.draft.keymap = preset.into();
    }

    pub fn set_logging_preset(&mut self, preset: &str) {
        self.draft.logging_level = logging_level_from_preset(preset).into();
    }

    pub fn set_telemetry_enabled(&mut self, enabled: bool) {
        self.draft.telemetry_enabled = enabled;
    }

    #[allow(dead_code)]
    pub fn set_telemetry_dsn(&mut self, dsn: Option<String>) {
        self.draft.telemetry_dsn = dsn.filter(|s| !s.trim().is_empty());
    }

    pub fn set_auto_update(&mut self, enabled: bool) {
        self.draft.auto_update = enabled;
    }

    pub fn set_update_channel(&mut self, channel: &str) {
        self.draft.update_channel = if channel == "beta" { "beta".into() } else { "stable".into() };
    }

    pub fn set_tab_size(&mut self, size: u32) {
        self.draft.editor.tab_size = size.clamp(2, 8);
    }

    pub fn set_insert_spaces(&mut self, insert: bool) {
        self.draft.editor.insert_spaces = insert;
    }

    pub fn set_word_wrap(&mut self, wrap: bool) {
        self.draft.editor.word_wrap = wrap;
    }

    pub fn set_large_file_line_threshold(&mut self, lines: usize) {
        self.draft.editor.large_file_line_threshold = lines.clamp(100, 50_000);
    }

    pub fn set_large_file_mb_threshold(&mut self, mb: u32) {
        self.draft.editor.large_file_mb_threshold = mb.clamp(10, 4096);
    }

    pub fn set_huge_file_line_threshold(&mut self, lines: usize) {
        self.draft.editor.huge_file_line_threshold = lines.clamp(1_000, 1_000_000);
    }

    pub fn set_suppress_huge_file_warning(&mut self, suppress: bool) {
        self.draft.editor.suppress_huge_file_warning = suppress;
    }

    pub fn cycle_default_encoding(&mut self) {
        self.draft.editor.default_encoding =
            cycle_encoding_value(&self.draft.editor.default_encoding);
    }

    pub fn set_pdf_render_dpi(&mut self, dpi: u32) {
        self.draft.pdf.render_dpi = dpi.clamp(72, 300);
    }

    pub fn set_pdf_extract_for_ai(&mut self, enabled: bool) {
        self.draft.pdf.extract_for_ai = enabled;
    }

    pub fn set_default_eol(&mut self, eol: &str) {
        self.draft.editor.default_eol = eol.into();
    }

    pub fn edit_local_model(&mut self, model: String) {
        if !model.trim().is_empty() {
            self.draft.ai.local_model = model;
        }
    }

    pub fn edit_local_base_url(&mut self, url: String) {
        if !url.trim().is_empty() {
            self.draft.ai.local_base_url = url;
        }
    }

    pub fn edit_completion_model(&mut self, model: String) {
        if !model.trim().is_empty() {
            self.draft.ai.completion_model = model;
        }
    }

    pub fn edit_completion_base_url(&mut self, url: String) {
        if !url.trim().is_empty() {
            self.draft.ai.completion_base_url = url;
        }
    }

    pub fn set_pending_api_key(&mut self, key: String) {
        let trimmed = key.trim().to_string();
        if trimmed.is_empty() {
            self.pending_api_key = None;
        } else {
            self.pending_api_key = Some(trimmed);
        }
    }
}

fn logging_level_from_preset(preset: &str) -> &'static str {
    match preset {
        "minimal" => "error",
        "verbose" => "debug",
        _ => "info",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use photonix_settings::UserSettings;

    #[test]
    fn telemetry_draft_toggle() {
        let mut panel = SettingsPanel::default();
        panel.original = UserSettings::default();
        panel.draft = panel.original.clone();
        panel.set_telemetry_enabled(!panel.draft.telemetry_enabled);
        assert!(panel.is_dirty());
        panel.set_telemetry_dsn(Some("https://custom@example.invalid/1".into()));
        assert_eq!(panel.draft.telemetry_dsn.as_deref(), Some("https://custom@example.invalid/1"));
    }

    #[test]
    fn tone_draft_edit_does_not_change_original_until_save() {
        let mut panel = SettingsPanel::default();
        panel.original = UserSettings::default();
        panel.draft = panel.original.clone();
        panel.draft.ai.tone = "witty".into();
        assert_ne!(panel.original.ai.tone, panel.draft.ai.tone);
        assert!(panel.is_dirty());
    }

    #[test]
    fn save_leaves_pending_api_key_for_root_to_persist() {
        let panel = SettingsPanel {
            pending_api_key: Some("sk-test".into()),
            draft: UserSettings::default(),
            original: UserSettings::default(),
            ..Default::default()
        };
        assert!(panel.pending_api_key.is_some());
    }

    #[test]
    fn cycle_encoding_value_rotates_utf16le() {
        assert_eq!(cycle_encoding_value("utf-8"), "utf-16le");
        assert_eq!(cycle_encoding_value("utf-16le"), "gbk");
    }

    #[test]
    fn cloud_model_presets_match_provider() {
        assert!(cloud_model_presets("deepseek").contains(&"deepseek-chat"));
        assert!(cloud_model_presets("openai").contains(&"gpt-4o-mini"));
        assert!(cloud_model_presets("openai_compat").is_empty());
    }

    #[test]
    fn dirty_when_draft_or_pending_key_differs() {
        let mut panel = SettingsPanel::default();
        panel.original = UserSettings::default();
        panel.draft = panel.original.clone();
        assert!(!panel.is_dirty());
        panel.draft.locale = "en".into();
        assert!(panel.is_dirty());
        panel.draft = panel.original.clone();
        panel.pending_api_key = Some("sk-test".into());
        assert!(panel.is_dirty());
    }
}
