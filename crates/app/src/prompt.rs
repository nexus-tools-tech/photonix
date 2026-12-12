//! Cross-platform text prompts (rfd + platform fallbacks).

use photonix_i18n::t;

/// Fallback file picker when GPUI confirm overlay is unavailable (CLI/tests).
#[allow(dead_code)]
pub fn prompt_file_selection(title_key: &str, paths: &[&str]) -> Vec<usize> {
    if paths.is_empty() {
        return Vec::new();
    }
    let numbered: Vec<String> = paths
        .iter()
        .enumerate()
        .map(|(i, p)| format!("[{}] {}", i + 1, p))
        .collect();
    let body = format!(
        "{}\n\n{}\n\n{}",
        t(title_key),
        numbered.join("\n"),
        t("dialog.ai.files_hint")
    );
    if !prompt_confirm("dialog.ai.files_confirm", &body) {
        return Vec::new();
    }
    if let Some(answer) = prompt_text("dialog.ai.files_pick", "") {
        let trimmed = answer.trim();
        if trimmed.is_empty() {
            return (0..paths.len()).collect();
        }
        return trimmed
            .split([',', ' ', ';'])
            .filter_map(|part| part.trim().parse::<usize>().ok())
            .map(|n| n.saturating_sub(1))
            .filter(|idx| *idx < paths.len())
            .collect();
    }
    (0..paths.len()).collect()
}

pub fn prompt_confirm(title_key: &str, body: &str) -> bool {
    let title = t(title_key);
    let result = rfd::MessageDialog::new()
        .set_title(&title)
        .set_description(body)
        .set_buttons(rfd::MessageButtons::YesNo)
        .show();
    result == rfd::MessageDialogResult::Yes
}

/// User choice when opening a 2GB+ file (single dialog, plan §4.4).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HugeFileOpenChoice {
    Cancel,
    Open,
    OpenSuppress,
}

/// Single-step 2GB+ open confirmation (Yes / No / Open+suppress via YesNoCancel).
pub fn prompt_huge_file_confirm() -> HugeFileOpenChoice {
    let body = format!(
        "{}\n\n{}",
        t("dialog.huge_file.body"),
        t("dialog.huge_file.suppress_hint")
    );
    let title = t("dialog.huge_file.title");
    let result = rfd::MessageDialog::new()
        .set_title(&title)
        .set_description(&body)
        .set_buttons(rfd::MessageButtons::YesNoCancel)
        .show();
    match result {
        rfd::MessageDialogResult::Yes => HugeFileOpenChoice::Open,
        rfd::MessageDialogResult::No => HugeFileOpenChoice::Cancel,
        rfd::MessageDialogResult::Cancel => HugeFileOpenChoice::OpenSuppress,
        _ => HugeFileOpenChoice::Cancel,
    }
}

pub fn prompt_text(title_key: &str, default: &str) -> Option<String> {
    let title = t(title_key);
    #[cfg(windows)]
    {
        let script = format!(
            "[void][System.Reflection.Assembly]::LoadWithPartialName('Microsoft.VisualBasic'); \
             [Microsoft.VisualBasic.Interaction]::InputBox('{}', '{}', '{}')",
            title.replace('\'', "''"),
            t("app.title").replace('\'', "''"),
            default.replace('\'', "''"),
        );
        let mut cmd = std::process::Command::new("powershell");
        cmd.args(["-NoProfile", "-Command", &script]);
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x08000000);
        }
        let output = cmd.output().ok()?;
        let s = String::from_utf8_lossy(&output.stdout).trim().to_string();
        if s.is_empty() {
            None
        } else {
            Some(s)
        }
    }
    #[cfg(target_os = "macos")]
    {
        let script = format!(
            "display dialog \"{}\" default answer \"{}\" with title \"{}\"",
            title.replace('"', "\\\""),
            default.replace('"', "\\\""),
            t("app.title").replace('"', "\\\"")
        );
        let output = std::process::Command::new("osascript")
            .args(["-e", &script])
            .output()
            .ok()?;
        let s = String::from_utf8_lossy(&output.stdout);
        s.split("text returned:")
            .nth(1)
            .map(|v| v.trim().to_string())
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let output = std::process::Command::new("zenity")
            .args([
                "--entry",
                "--title",
                &t("app.title"),
                "--text",
                &title,
                "--entry-text",
                default,
            ])
            .output()
            .ok()?;
        if !output.status.success() {
            return None;
        }
        let s = String::from_utf8_lossy(&output.stdout).trim().to_string();
        if s.is_empty() {
            None
        } else {
            Some(s)
        }
    }
    #[cfg(not(any(windows, target_os = "macos", unix)))]
    {
        let _ = (title, default);
        None
    }
}

#[cfg(test)]
mod prompt_tests {
    use super::prompt_file_selection;

    #[test]
    fn empty_paths_returns_empty() {
        assert!(prompt_file_selection("dialog.ai.files_body", &[]).is_empty());
    }
}
