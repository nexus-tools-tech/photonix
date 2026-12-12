//! AI instruction enrichment from user style + workspace glossary.

use photonix_settings::UserSettings;
use photonix_workspace::{format_for_ai, load_glossary};

pub fn enrich_instruction(base: &str, workspace_root: Option<&std::path::Path>) -> String {
    photonix_settings::with_user_settings(|user| {
        let mut parts = vec![base.to_string()];
        append_style(user, &mut parts);
        if let Some(root) = workspace_root {
            let glossary = load_glossary(root);
            let formatted = format_for_ai(&glossary);
            if !formatted.is_empty() {
                parts.push(formatted);
            }
        }
        parts.join("\n\n")
    })
}

/// Extra system-prompt suffix for chat (tone, banned words, glossary).
pub fn chat_system_suffix(workspace_root: Option<&std::path::Path>) -> String {
    photonix_settings::with_user_settings(|user| chat_system_suffix_for(user, workspace_root))
}

pub fn chat_system_suffix_for(
    user: &UserSettings,
    workspace_root: Option<&std::path::Path>,
) -> String {
    let mut parts = Vec::new();
    append_style(user, &mut parts);
    if let Some(root) = workspace_root {
        let glossary = load_glossary(root);
        let formatted = format_for_ai(&glossary);
        if !formatted.is_empty() {
            parts.push(formatted);
        }
    }
    parts.join("\n\n")
}

fn append_style(user: &UserSettings, parts: &mut Vec<String>) {
    if !user.ai.tone.is_empty() {
        parts.push(
            photonix_i18n::translate("ai.style.tone", &[("tone", &user.ai.tone)])
                .unwrap_or_else(|_| format!("Tone/style: {}", user.ai.tone)),
        );
    }
    if !user.ai.banned_words.is_empty() {
        parts.push(
            photonix_i18n::translate(
                "ai.style.banned",
                &[("words", &user.ai.banned_words.join(", "))],
            )
            .unwrap_or_else(|_| {
                format!(
                    "Avoid these words/phrases: {}",
                    user.ai.banned_words.join(", ")
                )
            }),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use photonix_settings::UserSettings;

    #[test]
    fn chat_system_suffix_includes_tone() {
        let mut user = UserSettings::default();
        user.ai.tone = "formal".into();
        let suffix = chat_system_suffix_for(&user, None);
        assert!(suffix.contains("formal"));
    }
}
