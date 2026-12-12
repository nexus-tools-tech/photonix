//! Non-blocking native file dialogs (must not run on the GPUI UI thread).

use std::path::PathBuf;

pub async fn pick_file() -> Option<PathBuf> {
    let title = photonix_i18n::t("dialog.file.open.title");
    crate::async_util::run(async {
        tokio::task::spawn_blocking(move || {
            rfd::FileDialog::new()
                .set_title(&title)
                .add_filter(
                    photonix_i18n::t("dialog.filter.text"),
                    &["txt", "md", "rs", "json", "toml", "yaml", "yml", "pdf"],
                )
                .add_filter("PDF Document (*.pdf)", &["pdf"]
                )
                .pick_file()
        })
        .await
        .ok()
        .flatten()
    })
    .await
}

pub async fn pick_folder() -> Option<PathBuf> {
    let title = photonix_i18n::t("dialog.folder.open.title");
    crate::async_util::run(async {
        tokio::task::spawn_blocking(move || rfd::FileDialog::new().set_title(&title).pick_folder())
            .await
            .ok()
            .flatten()
    })
    .await
}

/// Save dialog with a pre-filled file name (plan 三期 U2.4).
pub async fn save_file_named(file_name: &str) -> Option<PathBuf> {
    let file_name = file_name.to_string();
    let title = photonix_i18n::t("dialog.file.save.title");
    crate::async_util::run(async {
        tokio::task::spawn_blocking(move || {
            rfd::FileDialog::new()
                .set_title(&title)
                .set_file_name(&file_name)
                .save_file()
        })
        .await
        .ok()
        .flatten()
    })
    .await
}

/// Async Yes/No confirmation (plan 三期 U2.4): native dialogs must never run
/// on the GPUI UI thread — a slow response used to freeze the whole frame loop.
pub async fn confirm_dialog(title: String, body: String) -> bool {
    crate::async_util::run(async {
        tokio::task::spawn_blocking(move || {
            rfd::MessageDialog::new()
                .set_title(&title)
                .set_description(&body)
                .set_buttons(rfd::MessageButtons::YesNo)
                .show()
                == rfd::MessageDialogResult::Yes
        })
        .await
        .unwrap_or(false)
    })
    .await
}

/// Async Yes/No/Cancel triple (plan 三期 U2.4).
pub async fn yes_no_cancel_dialog(title: String, body: String) -> rfd::MessageDialogResult {
    crate::async_util::run(async {
        tokio::task::spawn_blocking(move || {
            rfd::MessageDialog::new()
                .set_title(&title)
                .set_description(&body)
                .set_buttons(rfd::MessageButtons::YesNoCancel)
                .show()
        })
        .await
        .unwrap_or(rfd::MessageDialogResult::Cancel)
    })
    .await
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BackupConflictChoice {
    KeepBackup,
    LoadFromDisk,
}

/// Backup-vs-disk conflict: dedicated keep / load-from-disk labels.
pub async fn backup_conflict_dialog() -> BackupConflictChoice {
    crate::async_util::run(async {
        tokio::task::spawn_blocking(|| {
            let result = rfd::MessageDialog::new()
                .set_title(photonix_i18n::t("dialog.backup_conflict.title"))
                .set_description(photonix_i18n::t("dialog.backup_conflict.body"))
                .set_buttons(rfd::MessageButtons::OkCancelCustom(
                    photonix_i18n::t("dialog.backup_conflict.keep"),
                    photonix_i18n::t("dialog.backup_conflict.load_disk"),
                ))
                .show();
            match result {
                rfd::MessageDialogResult::Ok => BackupConflictChoice::KeepBackup,
                _ => BackupConflictChoice::LoadFromDisk,
            }
        })
        .await
        .unwrap_or(BackupConflictChoice::KeepBackup)
    })
    .await
}

/// Blocking text prompt offloaded to the blocking pool (plan 三期 U2.4).
/// Long-term these should become GPUI-native prompts; until then the process
/// spawn at least no longer blocks the UI thread.
pub async fn text_prompt_blocking(title_key: &str, default: &str) -> Option<String> {
    let title = title_key.to_string();
    let default = default.to_string();
    crate::async_util::run(async {
        tokio::task::spawn_blocking(move || crate::prompt::prompt_text(&title, &default))
            .await
            .ok()
            .flatten()
    })
    .await
}
