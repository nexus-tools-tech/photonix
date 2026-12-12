//! Typography tokens (UI-free).

#[derive(Debug, Clone)]
pub struct ThemeTypography {
    pub ui_family: String,
    pub editor_families: Vec<String>,
    pub ui_size: f32,
    pub editor_size: f32,
}

impl Default for ThemeTypography {
    fn default() -> Self {
        Self {
            ui_family: default_ui_family(),
            editor_families: default_editor_families(),
            ui_size: 12.5,
            editor_size: 14.,
        }
    }
}

fn default_ui_family() -> String {
    #[cfg(windows)]
    {
        "Segoe UI".into()
    }
    #[cfg(target_os = "macos")]
    {
        ".SystemUIFont".into()
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        "sans-serif".into()
    }
}

fn default_editor_families() -> Vec<String> {
    vec![
        "Consolas".into(),
        "Cascadia Code".into(),
        "JetBrains Mono".into(),
        "Fira Code".into(),
        "Menlo".into(),
        "DejaVu Sans Mono".into(),
        "monospace".into(),
    ]
}

#[derive(Debug, Clone, Default, serde::Deserialize)]
pub struct ThemeTypographyFile {
    pub ui_family: Option<String>,
    pub editor_families: Option<Vec<String>>,
    pub ui_size: Option<f32>,
    pub editor_size: Option<f32>,
}

impl ThemeTypography {
    pub fn compact(self) -> Self {
        Self {
            ui_family: self.ui_family,
            editor_families: self.editor_families,
            ui_size: 11.5,
            editor_size: 13.,
        }
    }

    pub fn merge_file(file: &ThemeTypographyFile) -> Self {
        let d = Self::default();
        let mut ui_fam = file.ui_family.clone().unwrap_or(d.ui_family);
        #[cfg(windows)]
        {
            if ui_fam == ".SystemUIFont" || ui_fam.is_empty() {
                ui_fam = "Segoe UI".into();
            }
        }
        let mut editor_families = file.editor_families.clone().unwrap_or(d.editor_families);
        #[cfg(windows)]
        {
            if !editor_families.iter().any(|f| f.eq_ignore_ascii_case("Consolas")) {
                editor_families.insert(0, "Consolas".into());
            } else if let Some(idx) = editor_families.iter().position(|f| f.eq_ignore_ascii_case("Consolas")) {
                if idx > 0 {
                    let c = editor_families.remove(idx);
                    editor_families.insert(0, c);
                }
            }
        }
        Self {
            ui_family: ui_fam,
            editor_families,
            ui_size: file.ui_size.unwrap_or(d.ui_size),
            editor_size: file.editor_size.unwrap_or(d.editor_size),
        }
    }
}
