//! Welcome / first-run panel state.

use std::path::PathBuf;

use photonix_i18n::t;
use photonix_settings::UserSettings;

#[derive(Debug, Clone)]
pub struct WelcomeState {
    pub show_welcome: bool,
}

impl WelcomeState {
    pub fn from_settings(user: &UserSettings) -> Self {
        let has_history = !user.recent_workspaces.is_empty() || !user.recent_files.is_empty();
        Self {
            show_welcome: !user.first_run_complete && !has_history,
        }
    }
}

#[derive(Debug, Clone)]
pub enum WelcomeEntry {
    Heading(String),
    Path {
        label: String,
        path: PathBuf,
        is_workspace: bool,
    },
}

pub fn welcome_entries(recent_workspaces: &[String], recent_files: &[String]) -> Vec<WelcomeEntry> {
    let mut entries = vec![
        WelcomeEntry::Heading(t("welcome.title")),
        WelcomeEntry::Heading(t("welcome.subtitle")),
    ];
    if !recent_workspaces.is_empty() {
        entries.push(WelcomeEntry::Heading(t("welcome.recent_workspaces")));
        for p in recent_workspaces.iter().take(5) {
            let path = PathBuf::from(p);
            let is_dir = path.is_dir();
            entries.push(WelcomeEntry::Path {
                label: p.clone(),
                path,
                is_workspace: is_dir,
            });
        }
    }
    if !recent_files.is_empty() {
        entries.push(WelcomeEntry::Heading(t("welcome.recent_files")));
        for p in recent_files.iter().take(5) {
            entries.push(WelcomeEntry::Path {
                label: p.clone(),
                path: PathBuf::from(p),
                is_workspace: false,
            });
        }
    }
    entries
}

#[cfg(test)]
/// Legacy string lines for tests / simple display.
pub fn welcome_lines(recent_workspaces: &[String], recent_files: &[String]) -> Vec<String> {
    welcome_entries(recent_workspaces, recent_files)
        .into_iter()
        .map(|e| match e {
            WelcomeEntry::Heading(s) => s,
            WelcomeEntry::Path { label, .. } => label,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn welcome_lines_include_title() {
        let lines = welcome_lines(&[], &[]);
        assert!(lines.len() >= 2);
    }
}
