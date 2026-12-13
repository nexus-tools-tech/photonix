//! Update UI helpers (About, status chip text, restart flow).

use std::sync::Arc;
use std::time::Duration;

use gpui::Context;
use photonix_i18n::{t, translate};
use photonix_update::{
    cleanup_previous_update_backups, cleanup_stale_update_work, update_work_dir,
    UpdateStatus,
};

use crate::root::RootView;
use crate::update_service::UpdateController;

pub fn format_update_chip(controller: &UpdateController) -> Option<String> {
    if let Some(notify) = controller.post_update_notice() {
        return translate("update.toast.updated", &[("version", &notify.version)]).ok();
    }
    let (status, _, _, _) = controller.snapshot();
    format_update_status_chip(&status)
}

pub fn format_update_status_chip(status: &UpdateStatus) -> Option<String> {
    match status {
        UpdateStatus::Checking => Some(t("update.status.checking")),
        UpdateStatus::Downloading { version, progress } => {
            let pct = progress
                .map(|p| p.to_string())
                .unwrap_or_else(|| "?".into());
            translate(
                "update.status.downloading",
                &[("version", version), ("percent", &pct)],
            )
            .ok()
        }
        UpdateStatus::Installing { version } => {
            translate("update.status.installing", &[("version", version)]).ok()
        }
        UpdateStatus::Updated { version } => {
            translate("update.status.restart", &[("version", version)]).ok()
        }
        UpdateStatus::Errored { message: _ } => Some(t("update.status.failed")),
        UpdateStatus::ExternalAvailable { version, .. } => {
            translate("update.status.external", &[("version", version)]).ok()
        }
        UpdateStatus::Managed { .. } | UpdateStatus::Idle => None,
    }
}

#[derive(Clone, Debug)]
pub struct UpdatePromptState {
    pub title: String,
    pub message: String,
    pub hint: Option<String>,
    pub action: UpdatePromptAction,
}

#[derive(Clone, Debug)]
pub enum UpdatePromptAction {
    /// Error / dev build: can open logs folder, or confirm/dismiss
    Error {
        open_logs: bool,
    },
    /// External package available: download or cancel
    External {
        url: String,
    },
    /// Managed update: dismiss
    Managed,
    /// Restart ready: restart, optional release notes, or cancel
    Restart {
        notes_url: Option<String>,
    },
    /// Up to date: dismiss
    UpToDate,
}


impl RootView {
    pub(crate) fn sync_update_status_bar(&self, cx: &mut Context<Self>) {
        let chip = if self.update_controller.chip_visible() {
            format_update_chip(&self.update_controller)
        } else {
            None
        };
        let is_ready = self.update_controller.is_ready_to_restart();
        self.status_bar_chrome.update(cx, |bar, cx| {
            if bar.update_chip != chip || bar.update_ready != is_ready {
                bar.update_chip = chip;
                bar.update_ready = is_ready;
                cx.notify();
            }
        });
    }

    pub(crate) fn init_update_poller(&self, cx: &mut Context<Self>) {
        if !crate::host::app_host().updater_enabled() {
            return;
        }
        std::thread::Builder::new()
            .name("photonix-update-cleanup".into())
            .spawn(|| {
                cleanup_previous_update_backups();
                if let Ok(work) = update_work_dir() {
                    let _ = cleanup_stale_update_work(&work);
                }
            })
            .ok();
        let _ = self.update_controller.take_post_update_notification();
        self.sync_update_status_bar(cx);
        let controller = Arc::clone(&self.update_controller);
        cx.spawn(async move |view, cx| {
            crate::async_util::sleep(photonix_update::INITIAL_CHECK_DELAY).await;
            loop {
                let (auto_update, channel) = photonix_settings::with_user_settings(|s| {
                    (s.auto_update, s.update_channel.clone())
                });
                let flavor = photonix_update::detect_flavor();
                if photonix_update::poll_allowed(flavor, auto_update) {
                    let (result_tx, result_rx) = std::sync::mpsc::channel();
                    let controller_check = Arc::clone(&controller);
                    crate::async_util::spawn(async move {
                        let outcome = controller_check
                            .run_check(
                                photonix_update::UpdateCheckType::Automatic,
                                auto_update,
                                &channel,
                            )
                            .await;
                        let _ = result_tx.send(outcome);
                    });
                    loop {
                        if controller.take_ui_sync_pending() {
                            let _ = view.update(cx, |this, cx| {
                                this.sync_update_status_bar(cx);
                                cx.notify();
                            });
                        }
                        if let Ok(_outcome) = result_rx.try_recv() {
                            let _ = view.update(cx, |this, cx| {
                                this.sync_update_status_bar(cx);
                                cx.notify();
                            });
                            break;
                        }
                        crate::async_util::sleep(Duration::from_millis(150)).await;
                    }
                }
                crate::async_util::sleep(photonix_update::POLL_INTERVAL).await;
            }
        })
        .detach();
    }

    pub(crate) fn check_for_updates(&mut self, cx: &mut Context<Self>) {
        if !crate::host::app_host().updater_enabled() {
            self.update_prompt = Some(UpdatePromptState {
                title: t("update.oss.title"),
                message: t("update.oss.message"),
                hint: None,
                action: UpdatePromptAction::External {
                    url: "https://github.com/nexus-tools-tech/photonix/releases".to_string(),
                },
            });
            cx.notify();
            return;
        }
        let (auto_update, channel) =
            photonix_settings::with_user_settings(|s| (s.auto_update, s.update_channel.clone()));
        let controller = Arc::clone(&self.update_controller);
        cx.spawn(async move |view, cx| {
            let (result_tx, result_rx) = std::sync::mpsc::channel();
            let controller_check = Arc::clone(&controller);
            crate::async_util::spawn(async move {
                let outcome = controller_check
                    .run_check(
                        photonix_update::UpdateCheckType::Manual,
                        auto_update,
                        &channel,
                    )
                    .await;
                let _ = result_tx.send(outcome);
            });
            loop {
                if controller.take_ui_sync_pending() {
                    let _ = view.update(cx, |this, cx| {
                        this.sync_update_status_bar(cx);
                    });
                }
                if let Ok(outcome) = result_rx.try_recv() {
                    let _ = view.update(cx, |this, cx| {
                        this.sync_update_status_bar(cx);
                        this.handle_update_outcome(cx, &outcome);
                    });
                    break;
                }
                crate::async_util::sleep(Duration::from_millis(150)).await;
            }
        })
        .detach();
    }

    pub(crate) fn handle_update_outcome(
        &mut self,
        cx: &mut Context<Self>,
        outcome: &photonix_update::UpdateOutcome,
    ) {
        match &outcome.status {
            UpdateStatus::Managed { explanation } => {
                let text = if explanation.is_empty() {
                    t("settings.update.managed_hint")
                } else {
                    explanation.clone()
                };
                self.update_prompt = Some(UpdatePromptState {
                    title: t("update.managed.title"),
                    message: text,
                    hint: None,
                    action: UpdatePromptAction::Managed,
                });
            }
            UpdateStatus::ExternalAvailable { version, url } => {
                let body = translate("update.external.body", &[("version", version)])
                    .unwrap_or_else(|_| t("error.missing_translation"));
                self.update_prompt = Some(UpdatePromptState {
                    title: t("update.external.title"),
                    message: body,
                    hint: None,
                    action: UpdatePromptAction::External { url: url.clone() },
                });
            }
            UpdateStatus::Errored { message } => {
                let (title, body, hint, can_open_logs) = if message == "min_version" {
                    (
                        t("update.error.title"),
                        t("update.error.min_version"),
                        Some(t("update.error.min_version_hint")),
                        false,
                    )
                } else {
                    let body = if message == photonix_update::DEV_BUILD
                        || message == "dev_build_no_updates"
                    {
                        t("update.error.dev_build")
                    } else {
                        let key = photonix_update::update_error_message(message);
                        t(key)
                    };
                    (
                        t("update.error.title"),
                        body,
                        Some(t("update.error.open_logs_hint")),
                        true,
                    )
                };
                self.update_prompt = Some(UpdatePromptState {
                    title,
                    message: body,
                    hint,
                    action: UpdatePromptAction::Error {
                        open_logs: can_open_logs,
                    },
                });
            }
            UpdateStatus::Updated { version } => {
                let body = translate("update.restart.ready_body", &[("version", version)])
                    .unwrap_or_else(|_| format!("Photonix {} is ready to install.", version));
                let notes_url = self.update_controller.notes_url();
                self.update_prompt = Some(UpdatePromptState {
                    title: t("update.restart.ready_title"),
                    message: body,
                    hint: Some(t("update.restart.ready_hint")),
                    action: UpdatePromptAction::Restart { notes_url },
                });
            }
            UpdateStatus::Idle => {
                self.update_prompt = Some(UpdatePromptState {
                    title: t("command.check_updates"),
                    message: t("update.status.up_to_date"),
                    hint: None,
                    action: UpdatePromptAction::UpToDate,
                });
            }
            _ => {}
        }
        cx.notify();
    }

    pub(crate) fn restart_for_update(&mut self, cx: &mut Context<Self>) {
        if self.has_unsaved_documents()
            && !crate::prompt::prompt_confirm(
                "update.restart.unsaved.title",
                &t("update.restart.unsaved.body"),
            )
        {
            return;
        }
        self.flush_session_now(cx);
        if let Err(_err) = self.update_controller.restart_for_update() {
            photonix_logging::px_warn!(
                target: "update",
                op = "update.restart",
                phase = "fail",
                reason = "restart_failed",
                "failed to restart for update"
            );
            let key = photonix_update::update_error_message("stage_failed");
            self.update_prompt = Some(UpdatePromptState {
                title: t("update.error.title"),
                message: t(key),
                hint: Some(t("update.error.open_logs_hint")),
                action: UpdatePromptAction::Error { open_logs: true },
            });
            cx.notify();
            return;
        }
        cx.quit();
    }

    pub(crate) fn on_titlebar_restart_click(&mut self, cx: &mut Context<Self>) {
        self.on_update_chip_click(cx);
    }

    pub(crate) fn on_update_chip_click(&mut self, cx: &mut Context<Self>) {
        if let Some(notify) = self.update_controller.post_update_notice() {
            if let Some(url) = notify.notes_url.as_deref() {
                self.update_controller.open_external_url(url);
            }
            self.update_controller.dismiss();
            self.sync_update_status_bar(cx);
            return;
        }
        let (status, _, _, _) = self.update_controller.snapshot();
        match status {
            UpdateStatus::Updated { version } => {
                let body = translate("update.restart.ready_body", &[("version", &version)])
                    .unwrap_or_else(|_| format!("Photonix {} is ready to install.", version));
                let notes_url = self.update_controller.notes_url();
                self.update_prompt = Some(UpdatePromptState {
                    title: t("update.restart.ready_title"),
                    message: body,
                    hint: Some(t("update.restart.ready_hint")),
                    action: UpdatePromptAction::Restart { notes_url },
                });
                cx.notify();
            }
            UpdateStatus::Errored { message } => {
                let body = if message == photonix_update::DEV_BUILD
                    || message == "dev_build_no_updates"
                {
                    t("update.error.dev_build")
                } else {
                    let key = photonix_update::update_error_message(&message);
                    t(key)
                };
                self.update_prompt = Some(UpdatePromptState {
                    title: t("update.error.title"),
                    message: body,
                    hint: Some(t("update.error.open_logs_hint")),
                    action: UpdatePromptAction::Error { open_logs: true },
                });
                cx.notify();
            }
            UpdateStatus::ExternalAvailable { url, .. } => {
                self.update_controller.open_external_url(&url);
            }
            UpdateStatus::Downloading { .. } | UpdateStatus::Installing { .. } => {
                // Background download or installation is currently in progress;
                // do nothing on click to prevent duplicate download tasks.
            }
            UpdateStatus::Idle
            | UpdateStatus::Checking
            | UpdateStatus::Managed { .. } => self.check_for_updates(cx),
        }
    }
}
