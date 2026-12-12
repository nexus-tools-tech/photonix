use crate::snapshot::{EditorSettings, SettingsSnapshot, UserSettings};

pub fn merge_layers(user: &UserSettings, workspace: Option<&EditorSettings>) -> SettingsSnapshot {
    let mut editor = user.editor.clone();
    if let Some(ws) = workspace {
        if ws.tab_size != 0 {
            editor.tab_size = ws.tab_size;
        }
        if !ws.default_eol.is_empty() {
            editor.default_eol = ws.default_eol.clone();
        }
        if !ws.default_encoding.is_empty() {
            editor.default_encoding = ws.default_encoding.clone();
        }
        // Workspace.toml only overlays tab/eol/encoding. Do not clobber user
        // wrap / whitespace with `EditorSettings::default()` from the overlay.
        editor.insert_spaces = ws.insert_spaces;
    }
    SettingsSnapshot {
        locale: user.locale.clone(),
        theme: user.theme.clone(),
        appearance: user.appearance.clone(),
        logging_level: user.logging_level.clone(),
        keymap: user.keymap.clone(),
        editor,
        ai: user.ai.clone(),
    }
}
