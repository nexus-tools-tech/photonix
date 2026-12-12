//! In-app text prompt modal (replaces blocking native dialogs on the UI thread).

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextPromptKind {
    ApiKey,
    AiModel,
    AiBaseUrl,
    AiTone,
    AiBanned,
    LocalAiUrl,
    LocalAiModel,
    CompletionModel,
    CompletionBaseUrl,
    Glossary,
    TaskTitle,
    TaskChecklist,
}

impl TextPromptKind {
    pub fn title_key(self) -> &'static str {
        match self {
            Self::ApiKey => "settings.ai.key.prompt",
            Self::AiModel => "settings.ai.model.prompt",
            Self::AiBaseUrl => "settings.ai.base_url.prompt",
            Self::AiTone => "settings.ai.tone.prompt",
            Self::AiBanned => "settings.ai.banned.prompt",
            Self::LocalAiUrl => "settings.ai.local.url.prompt",
            Self::LocalAiModel => "settings.ai.local.model.prompt",
            Self::CompletionModel => "settings.ai.completion_model.prompt",
            Self::CompletionBaseUrl => "settings.ai.completion_base_url.prompt",
            Self::Glossary => "settings.glossary.prompt",
            Self::TaskTitle => "task.edit.title",
            Self::TaskChecklist => "task.edit.checklist",
        }
    }

    pub fn multiline(self) -> bool {
        matches!(self, Self::Glossary | Self::TaskChecklist)
    }

    /// Editable inline inside the settings panel (not task/glossary modals).
    pub fn uses_settings_inline(self) -> bool {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::TextPromptKind;

    #[test]
    fn task_prompt_uses_modal_not_settings_inline() {
        assert!(!TextPromptKind::TaskTitle.uses_settings_inline());
        assert!(!TextPromptKind::TaskChecklist.uses_settings_inline());
        assert!(!TextPromptKind::ApiKey.uses_settings_inline());
        assert!(!TextPromptKind::AiModel.uses_settings_inline());
        assert!(!TextPromptKind::AiBaseUrl.uses_settings_inline());
        assert!(!TextPromptKind::CompletionModel.uses_settings_inline());
        assert!(!TextPromptKind::CompletionBaseUrl.uses_settings_inline());
    }
}
