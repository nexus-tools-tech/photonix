use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UserSettings {
    pub locale: String,
    pub theme: String,
    pub appearance: String,
    pub logging_level: String,
    #[serde(default = "default_keymap")]
    pub keymap: String,
    pub editor: EditorSettings,
    pub ai: AiSettings,
    pub recent_files: Vec<String>,
    pub recent_workspaces: Vec<String>,
    #[serde(default)]
    pub first_run_complete: bool,
    /// When true, opening a workspace applies its `workspace.toml` theme overlay.
    #[serde(default = "default_true")]
    pub use_workspace_theme: bool,
    /// UI density: `default` or `compact`.
    #[serde(default = "default_ui_density")]
    pub ui_density: String,
    #[serde(default)]
    pub search: SearchSettings,
    /// Background check for application updates (first-party packages only).
    #[serde(default = "default_auto_update")]
    pub auto_update: bool,
    /// Release channel: `stable` or `beta`.
    #[serde(default = "default_update_channel")]
    pub update_channel: String,
    /// Whether crash reporting & anonymous error telemetry is enabled.
    #[serde(default = "default_telemetry_enabled")]
    pub telemetry_enabled: bool,
    /// Optional custom Sentry DSN endpoint (disabled by default in OSS builds).
    #[serde(default)]
    pub telemetry_dsn: Option<String>,
    /// PDF rendering and processing settings.
    #[serde(default)]
    pub pdf: PdfSettings,
}

fn default_auto_update() -> bool {
    option_env!("PHOTONIX_UPDATE_TRUST_KEY_HEX").is_some()
}

fn default_telemetry_enabled() -> bool {
    false
}

fn default_update_channel() -> String {
    "stable".into()
}

fn default_ui_density() -> String {
    "default".into()
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct SearchSettings {
    #[serde(default)]
    pub find_history: Vec<String>,
    #[serde(default)]
    pub replace_history: Vec<String>,
    #[serde(default)]
    pub last_tab: String,
    #[serde(default)]
    pub last_query: String,
    #[serde(default)]
    pub last_replacement: String,
    #[serde(default)]
    pub case_sensitive: bool,
    #[serde(default)]
    pub whole_word: bool,
    #[serde(default)]
    pub backward: bool,
    #[serde(default = "default_true")]
    pub wrap_around: bool,
    #[serde(default)]
    pub regex: bool,
    #[serde(default)]
    pub extended_mode: bool,
    #[serde(default)]
    pub regex_dot_matches_newline: bool,
    #[serde(default)]
    pub directory: String,
    #[serde(default = "default_include_globs")]
    pub include_globs: String,
    #[serde(default)]
    pub exclude_globs: String,
    #[serde(default = "default_true")]
    pub recurse_subdirs: bool,
    #[serde(default)]
    pub mark_color: u8,
}

fn default_include_globs() -> String {
    "*".into()
}

fn default_true() -> bool {
    true
}

impl Default for UserSettings {
    fn default() -> Self {
        Self {
            locale: "auto".into(),
            theme: "photonix-dark".into(),
            appearance: "system".into(),
            logging_level: "info".into(),
            keymap: default_keymap(),
            editor: EditorSettings::default(),
            ai: AiSettings::default(),
            recent_files: Vec::new(),
            recent_workspaces: Vec::new(),
            first_run_complete: false,
            use_workspace_theme: true,
            ui_density: default_ui_density(),
            search: SearchSettings::default(),
            auto_update: default_auto_update(),
            update_channel: default_update_channel(),
            telemetry_enabled: default_telemetry_enabled(),
            telemetry_dsn: default_telemetry_dsn(),
            pdf: PdfSettings::default(),
        }
    }
}

pub fn default_telemetry_dsn() -> Option<String> {
    None
}

impl UserSettings {
    pub fn normalize(&mut self) {
        if self.update_channel != "stable" && self.update_channel != "beta" {
            self.update_channel = default_update_channel();
        }
        if self.editor.large_file_line_threshold <= 500 {
            self.editor.large_file_line_threshold = default_large_file_lines();
        }
        if self.editor.huge_file_line_threshold <= 5_000 {
            self.editor.huge_file_line_threshold = default_huge_file_lines();
        }
        self.ai.normalize();
    }
}

fn default_keymap() -> String {
    "modern".into()
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EditorSettings {
    pub tab_size: u32,
    pub insert_spaces: bool,
    pub default_eol: String,
    pub default_encoding: String,
    #[serde(default = "default_word_wrap")]
    pub word_wrap: bool,
    pub show_whitespace: bool,
    #[serde(default = "default_font_size")]
    pub font_size: String,
    /// Below this line count, syntax highlight uses full buffer; above uses viewport-only.
    #[serde(default = "default_large_file_lines")]
    pub large_file_line_threshold: usize,
    /// Large-file byte threshold in megabytes (N++ default 200).
    #[serde(default = "default_large_file_mb")]
    pub large_file_mb_threshold: u32,
    /// Above this line count, the most aggressive fast path is used (N++ default 50000).
    #[serde(default = "default_huge_file_lines")]
    pub huge_file_line_threshold: usize,
    /// When true, skip the 2GB+ open confirmation dialog (plan §4.4).
    #[serde(default)]
    pub suppress_huge_file_warning: bool,
    /// Pathological long-line soft cap (plan Kate §5.1): lines longer than
    /// this render a折断 window around the cursor and raise a warning chip.
    /// 0 disables the policy.
    #[serde(default = "default_max_line_length")]
    pub max_line_length: usize,
    /// When true, documents containing over-cap lines open read-only so a
    /// save cannot rewrite minified content wholesale (plan Kate §5.1).
    #[serde(default)]
    pub protect_over_long_lines: bool,
}

fn default_word_wrap() -> bool {
    true
}

fn default_max_line_length() -> usize {
    20_000
}

fn default_large_file_lines() -> usize {
    5_000
}

fn default_large_file_mb() -> u32 {
    200
}

fn default_huge_file_lines() -> usize {
    50_000
}

fn default_font_size() -> String {
    "medium".into()
}

impl Default for EditorSettings {
    fn default() -> Self {
        Self {
            tab_size: 4,
            insert_spaces: true,
            default_eol: "lf".into(),
            default_encoding: "utf-8".into(),
            word_wrap: true,
            show_whitespace: false,
            font_size: default_font_size(),
            large_file_line_threshold: default_large_file_lines(),
            large_file_mb_threshold: default_large_file_mb(),
            huge_file_line_threshold: default_huge_file_lines(),
            suppress_huge_file_warning: false,
            max_line_length: default_max_line_length(),
            protect_over_long_lines: false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AiSettings {
    pub enabled: bool,
    pub ghost_completion: bool,
    pub provider: String,
    pub base_url: String,
    pub model: String,
    #[serde(default)]
    pub tone: String,
    #[serde(default)]
    pub banned_words: Vec<String>,
    #[serde(default)]
    pub local_enabled: bool,
    #[serde(default = "default_local_base_url")]
    pub local_base_url: String,
    #[serde(default = "default_local_model")]
    pub local_model: String,
    #[serde(default = "default_true")]
    pub agent_enabled: bool,
    #[serde(default = "default_agent_max_steps")]
    pub agent_max_steps: u32,
    #[serde(default = "default_true")]
    pub agent_auto_allow_read: bool,
    /// Tab completion uses the same provider/model as chat when true.
    #[serde(default = "default_true")]
    pub completion_follow_main: bool,
    #[serde(default)]
    pub completion_provider: String,
    #[serde(default)]
    pub completion_model: String,
    #[serde(default)]
    pub completion_base_url: String,
    /// Tab completion length: short | medium | long
    #[serde(default = "default_completion_length")]
    pub completion_length: String,
    /// AI response language preference: "auto" (follow query) | "ui" (follow UI) | "zh" | "en"
    #[serde(default = "default_ai_response_language")]
    pub response_language: String,
}

fn default_ai_response_language() -> String {
    "auto".into()
}

fn default_completion_length() -> String {
    "medium".into()
}

fn default_agent_max_steps() -> u32 {
    24
}

fn default_local_base_url() -> String {
    "http://127.0.0.1:11434/v1".into()
}

fn default_local_model() -> String {
    "llama3.2".into()
}

impl Default for AiSettings {
    fn default() -> Self {
        Self {
            enabled: true,
            ghost_completion: false,
            provider: "deepseek".into(),
            base_url: "https://api.deepseek.com".into(),
            model: "deepseek-chat".into(),
            tone: String::new(),
            banned_words: Vec::new(),
            local_enabled: false,
            local_base_url: default_local_base_url(),
            local_model: default_local_model(),
            agent_enabled: true,
            agent_max_steps: default_agent_max_steps(),
            agent_auto_allow_read: true,
            completion_follow_main: true,
            completion_provider: String::new(),
            completion_model: String::new(),
            completion_base_url: String::new(),
            completion_length: default_completion_length(),
            response_language: default_ai_response_language(),
        }
    }
}

impl AiSettings {
    /// Whether requests should use the local Ollama endpoint.
    pub fn uses_local(&self) -> bool {
        matches!(self.provider.as_str(), "ollama" | "local")
    }

    /// Provider used for Tab completion (may differ from chat when `completion_follow_main` is false).
    pub fn completion_uses_local(&self) -> bool {
        let p = if self.completion_follow_main || self.completion_provider.is_empty() {
            self.provider.as_str()
        } else {
            self.completion_provider.as_str()
        };
        matches!(p, "ollama" | "local")
    }

    /// Migrate legacy `local_enabled` and keep provider as the single source of truth.
    pub fn normalize(&mut self) {
        if self.local_enabled {
            self.provider = "ollama".into();
            self.local_enabled = false;
        }
        if self.provider == "local" {
            self.provider = "ollama".into();
        }
        if self.response_language.is_empty() {
            self.response_language = default_ai_response_language();
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PdfSettings {
    #[serde(default = "default_pdf_render_dpi")]
    pub render_dpi: u32,
    #[serde(default = "default_true")]
    pub extract_for_ai: bool,
}

fn default_pdf_render_dpi() -> u32 {
    144
}

impl Default for PdfSettings {
    fn default() -> Self {
        Self {
            render_dpi: default_pdf_render_dpi(),
            extract_for_ai: true,
        }
    }
}

#[derive(Debug, Clone)]
pub struct SettingsSnapshot {
    pub locale: String,
    pub theme: String,
    pub appearance: String,
    pub logging_level: String,
    pub keymap: String,
    pub editor: EditorSettings,
    pub ai: AiSettings,
}
