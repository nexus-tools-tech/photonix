//! In-app auto-update controller (state only; polling wired from RootView).

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

#[cfg(windows)]
use photonix_update::spawn_helper_for_staged;
use photonix_update::{
    clear_pending_update_notification, detect_flavor, managed_explanation,
    pending_update_notification, restart_plan, write_relaunch_after_update,
    InstallFlavor, PendingUpdateNotify, RestartAction, UpdateCheckType, UpdateOutcome, UpdatePhase,
    UpdateStatus,
};

#[derive(Debug, Clone)]
pub struct UpdateController {
    inner: Arc<Mutex<UpdateState>>,
    ui_sync_pending: Arc<AtomicBool>,
    check_lock: Arc<tokio::sync::Mutex<()>>,
}

#[derive(Debug, Clone)]
struct UpdateState {
    status: UpdateStatus,
    dismissed: bool,
    dismissed_version: Option<String>,
    staged_version: Option<String>,
    check_type: UpdateCheckType,
    notes_url: Option<String>,
    flavor: InstallFlavor,
    last_error: Option<String>,
    post_update: Option<PendingUpdateNotify>,
}

impl UpdateController {
    pub fn new() -> Self {
        let flavor = detect_flavor();
        let mut staged_version = None;
        let initial_status = if let Some(explanation) = managed_explanation() {
            UpdateStatus::Managed { explanation }
        } else if let Ok(work) = photonix_update::update_work_dir() {
            let candidate = std::fs::read_to_string(work.join("pending.flag"))
                .ok()
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .or_else(photonix_update::read_staged_version);
            if let Some(staged_ver) = candidate {
                if photonix_update::is_newer_than_installed(&staged_ver)
                    && photonix_update::is_staged_update_ready(&work, flavor, &staged_ver)
                {
                    staged_version = Some(staged_ver.clone());
                    UpdateStatus::Updated { version: staged_ver }
                } else {
                    UpdateStatus::Idle
                }
            } else {
                UpdateStatus::Idle
            }
        } else {
            UpdateStatus::Idle
        };

        Self {
            inner: Arc::new(Mutex::new(UpdateState {
                status: initial_status,
                dismissed: false,
                dismissed_version: None,
                staged_version,
                check_type: UpdateCheckType::Automatic,
                notes_url: None,
                flavor,
                last_error: None,
                post_update: None,
            })),
            ui_sync_pending: Arc::new(AtomicBool::new(false)),
            check_lock: Arc::new(tokio::sync::Mutex::new(())),
        }
    }

    pub fn take_ui_sync_pending(&self) -> bool {
        self.ui_sync_pending.swap(false, Ordering::AcqRel)
    }

    pub fn snapshot(&self) -> (UpdateStatus, bool, UpdateCheckType, InstallFlavor) {
        let g = self.inner.lock().expect("update lock");
        (g.status.clone(), g.dismissed, g.check_type, g.flavor)
    }

    pub fn post_update_notice(&self) -> Option<PendingUpdateNotify> {
        self.inner.lock().expect("update lock").post_update.clone()
    }

    #[allow(dead_code)]
    pub fn last_error(&self) -> Option<String> {
        self.inner.lock().expect("update lock").last_error.clone()
    }

    pub fn notes_url(&self) -> Option<String> {
        let mem = self.inner.lock().expect("update lock").notes_url.clone();
        if mem.is_some() {
            return mem;
        }
        photonix_update::update_work_dir().ok().and_then(|work| {
            std::fs::read_to_string(work.join("notes_url.txt"))
                .ok()
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
        })
    }

    pub fn is_ready_to_restart(&self) -> bool {
        let (status, _, _, _) = self.snapshot();
        matches!(status, UpdateStatus::Updated { .. })
    }

    pub fn chip_visible(&self) -> bool {
        if self.post_update_notice().is_some() {
            return true;
        }
        let (status, dismissed, check_type, _) = self.snapshot();
        if dismissed {
            return false;
        }
        match check_type {
            UpdateCheckType::Automatic => {
                // In automatic mode, downloading and staging are completely SILENT.
                // The status bar chip is only shown when the update is fully ready
                // to restart/install, or if external package install is required.
                matches!(
                    status,
                    UpdateStatus::Updated { .. } | UpdateStatus::ExternalAvailable { .. }
                )
            }
            UpdateCheckType::Manual => status.shows_chip(),
        }
    }

    pub fn dismiss(&self) {
        let mut g = self.inner.lock().expect("update lock");
        if g.post_update.is_some() {
            g.post_update = None;
        } else {
            g.dismissed = true;
            match &g.status {
                UpdateStatus::Updated { version }
                | UpdateStatus::ExternalAvailable { version, .. } => {
                    g.dismissed_version = Some(version.clone());
                }
                _ => {}
            }
        }
        self.ui_sync_pending.store(true, Ordering::Release);
    }

    pub fn set_checking(&self, check_type: UpdateCheckType) {
        let mut g = self.inner.lock().expect("update lock");
        if check_type.is_manual() {
            g.status = UpdateStatus::Checking;
            g.check_type = UpdateCheckType::Manual;
            g.dismissed = false;
            g.dismissed_version = None;
        } else if !matches!(g.status, UpdateStatus::Updated { .. }) {
            g.status = UpdateStatus::Checking;
            g.check_type = UpdateCheckType::Automatic;
        } else {
            g.check_type = UpdateCheckType::Automatic;
        }
        g.last_error = None;
        self.ui_sync_pending.store(true, Ordering::Release);
    }

    fn set_phase(&self, phase: UpdatePhase) {
        let mut g = self.inner.lock().expect("update lock");
        g.status = match phase {
            UpdatePhase::Downloading { version, progress } => {
                UpdateStatus::Downloading { version, progress }
            }
            UpdatePhase::Installing { version } => {
                // Installing overwrites the staging directory; previous staged version is no longer valid.
                g.staged_version = None;
                UpdateStatus::Installing { version }
            }
        };
        if g.check_type.is_manual() {
            g.dismissed = false;
        }
        self.ui_sync_pending.store(true, Ordering::Release);
    }

    pub fn apply_outcome(&self, outcome: UpdateOutcome, check_type: UpdateCheckType) {
        let mut g = self.inner.lock().expect("update lock");
        let effective_check_type = if g.check_type.is_manual() || check_type.is_manual() {
            UpdateCheckType::Manual
        } else {
            UpdateCheckType::Automatic
        };

        if let UpdateStatus::Errored { ref message } = outcome.status {
            g.last_error = Some(message.clone());
        } else {
            g.last_error = None;
        }

        let final_status = match outcome.status {
            UpdateStatus::Updated { ref version } => {
                g.staged_version = Some(version.clone());
                outcome.status
            }
            UpdateStatus::Idle
                if !effective_check_type.is_manual() && outcome.notes_url.is_none() =>
            {
                if let Some(ref staged_ver) = g.staged_version {
                    UpdateStatus::Updated {
                        version: staged_ver.clone(),
                    }
                } else {
                    UpdateStatus::Idle
                }
            }
            other => other,
        };

        if effective_check_type.is_manual() {
            g.dismissed = false;
            g.dismissed_version = None;
        } else {
            match &final_status {
                UpdateStatus::Updated { version }
                | UpdateStatus::ExternalAvailable { version, .. } => {
                    if g.dismissed_version.as_deref() == Some(version.as_str()) {
                        g.dismissed = true;
                    } else {
                        g.dismissed = false;
                        g.dismissed_version = None;
                    }
                }
                _ => {
                    g.dismissed = false;
                }
            }
        }

        g.status = final_status;
        if outcome.notes_url.is_some() {
            g.notes_url = outcome.notes_url;
        }
        g.check_type = effective_check_type;
        self.ui_sync_pending.store(true, Ordering::Release);
    }

    pub async fn run_check(
        &self,
        check_type: UpdateCheckType,
        auto_update: bool,
        channel: &str,
    ) -> UpdateOutcome {
        let _guard = match self.check_lock.try_lock() {
            Ok(guard) => guard,
            Err(_) => {
                // Another update check/download is already running.
                if check_type.is_manual() {
                    // User explicitly clicked "Check for updates" while check/download is active.
                    {
                        let mut g = self.inner.lock().expect("update lock");
                        g.check_type = UpdateCheckType::Manual;
                        if !matches!(
                            g.status,
                            UpdateStatus::Downloading { .. } | UpdateStatus::Installing { .. }
                        ) {
                            g.status = UpdateStatus::Checking;
                        }
                        g.dismissed = false;
                        g.dismissed_version = None;
                        self.ui_sync_pending.store(true, Ordering::Release);
                    }
                    let guard = self.check_lock.lock().await;
                    let (status, _, _, _) = self.snapshot();
                    if matches!(
                        status,
                        UpdateStatus::Updated { .. } | UpdateStatus::ExternalAvailable { .. }
                    ) {
                        return UpdateOutcome {
                            status,
                            notes_url: self.notes_url(),
                            staged: None,
                        };
                    }
                    guard
                } else {
                    let (status, _, _, _) = self.snapshot();
                    return UpdateOutcome {
                        status,
                        notes_url: self.notes_url(),
                        staged: None,
                    };
                }
            }
        };

        self.set_checking(check_type);
        let controller = Arc::new(self.clone());
        let outcome = photonix_update::run_update_cycle_for_channel(
            check_type,
            auto_update,
            channel,
            |phase| {
                controller.set_phase(phase);
            },
        )
        .await;
        self.apply_outcome(outcome.clone(), check_type);
        let (final_status, _, _, _) = self.snapshot();
        UpdateOutcome {
            status: final_status,
            notes_url: self.notes_url().or(outcome.notes_url),
            staged: outcome.staged,
        }
    }

    pub fn take_post_update_notification(&self) -> Option<PendingUpdateNotify> {
        if let Some(notify) = pending_update_notification() {
            clear_pending_update_notification();
            let mut g = self.inner.lock().expect("update lock");
            g.post_update = Some(notify.clone());
            g.dismissed = false;
            self.ui_sync_pending.store(true, Ordering::Release);
            Some(notify)
        } else {
            None
        }
    }

    pub fn restart_for_update(&self) -> anyhow::Result<()> {
        let flavor = detect_flavor();
        let work = photonix_update::update_work_dir()?;
        let notes_url = std::fs::read_to_string(work.join("notes_url.txt"))
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        let version = std::fs::read_to_string(work.join("pending.flag"))
            .unwrap_or_default()
            .trim()
            .to_string();
        anyhow::ensure!(
            !version.is_empty()
                && photonix_update::is_staged_update_ready(&work, flavor, &version),
            "staged update is not ready"
        );
        let staged = photonix_update::StagedUpdate {
            version,
            flavor,
            work_dir: work.clone(),
            install_dir: work.join("install"),
            notes_url,
        };
        match restart_plan(&staged)? {
            #[cfg(windows)]
            RestartAction::SpawnHelper {
                helper,
                app_dir,
                work_dir,
                launch,
                wait_pid,
            } => {
                write_relaunch_after_update(&work, launch)?;
                spawn_helper_for_staged(&helper, &app_dir, &work_dir, launch, wait_pid)?;
            }
            RestartAction::QuitForSwap { relaunch } => {
                write_relaunch_after_update(&work, relaunch)?;
            }
            RestartAction::QuitOnly => {}
        }
        Ok(())
    }

    pub fn open_external_url(&self, url: &str) {
        crate::platform::open_url(url);
    }

    pub fn open_logs_folder(&self) {
        if let Some(dir) = photonix_update::log_dir() {
            crate::platform::open_folder(&dir);
        }
    }

    pub fn on_app_quit(&self) {
        photonix_update::finalize_on_quit();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn automatic_mode_is_silent_during_download_and_install() {
        let controller = UpdateController::new();

        // Automatic checking: invisible
        controller.set_checking(UpdateCheckType::Automatic);
        assert!(!controller.chip_visible());
        assert!(!controller.is_ready_to_restart());

        // Automatic downloading: invisible (silent download)
        controller.set_phase(UpdatePhase::Downloading {
            version: "0.2.0".into(),
            progress: Some(42),
        });
        assert!(!controller.chip_visible());
        assert!(!controller.is_ready_to_restart());

        // Automatic installing/staging: invisible
        controller.set_phase(UpdatePhase::Installing {
            version: "0.2.0".into(),
        });
        assert!(!controller.chip_visible());
        assert!(!controller.is_ready_to_restart());

        // Download and staging finished: NOW visible!
        controller.apply_outcome(
            UpdateOutcome {
                status: UpdateStatus::Updated {
                    version: "0.2.0".into(),
                },
                notes_url: None,
                staged: None,
            },
            UpdateCheckType::Automatic,
        );
        assert!(controller.chip_visible());
        assert!(controller.is_ready_to_restart());

        // User dismisses
        controller.dismiss();
        assert!(!controller.chip_visible());
    }

    #[test]
    fn manual_mode_shows_download_and_install_progress() {
        let controller = UpdateController::new();

        // Manual checking: visible
        controller.set_checking(UpdateCheckType::Manual);
        assert!(controller.chip_visible());

        // Manual downloading: visible
        controller.set_phase(UpdatePhase::Downloading {
            version: "0.2.0".into(),
            progress: Some(50),
        });
        assert!(controller.chip_visible());
        assert!(!controller.is_ready_to_restart());

        // Manual completed: visible and ready to restart
        controller.apply_outcome(
            UpdateOutcome {
                status: UpdateStatus::Updated {
                    version: "0.2.0".into(),
                },
                notes_url: None,
                staged: None,
            },
            UpdateCheckType::Manual,
        );
        assert!(controller.chip_visible());
        assert!(controller.is_ready_to_restart());
    }

    #[test]
    fn dismissed_chip_stays_dismissed_for_same_version_on_auto_poll_and_resets_for_newer_or_manual()
    {
        let controller = UpdateController::new();
        controller.apply_outcome(
            UpdateOutcome {
                status: UpdateStatus::Updated {
                    version: "0.2.0".into(),
                },
                notes_url: Some("https://example.com/notes/0.2.0".into()),
                staged: None,
            },
            UpdateCheckType::Automatic,
        );
        assert!(controller.chip_visible());

        // User dismisses 0.2.0
        controller.dismiss();
        assert!(!controller.chip_visible());

        // Next 6h automatic poll starts and finds the same version 0.2.0
        controller.set_checking(UpdateCheckType::Automatic);
        assert!(!controller.chip_visible());
        controller.apply_outcome(
            UpdateOutcome {
                status: UpdateStatus::Updated {
                    version: "0.2.0".into(),
                },
                notes_url: Some("https://example.com/notes/0.2.0".into()),
                staged: None,
            },
            UpdateCheckType::Automatic,
        );
        assert!(
            !controller.chip_visible(),
            "same dismissed version must not pop back up on automatic poll"
        );

        // Next 6h automatic poll finds a newer version 0.3.0
        controller.set_checking(UpdateCheckType::Automatic);
        controller.set_phase(UpdatePhase::Downloading {
            version: "0.3.0".into(),
            progress: Some(10),
        });
        assert!(!controller.chip_visible());
        controller.set_phase(UpdatePhase::Installing {
            version: "0.3.0".into(),
        });
        controller.apply_outcome(
            UpdateOutcome {
                status: UpdateStatus::Updated {
                    version: "0.3.0".into(),
                },
                notes_url: Some("https://example.com/notes/0.3.0".into()),
                staged: None,
            },
            UpdateCheckType::Automatic,
        );
        assert!(
            controller.chip_visible(),
            "newer version must reset dismissed state and show chip"
        );

        // Dismiss 0.3.0, then user triggers a Manual check -> must show chip again
        controller.dismiss();
        assert!(!controller.chip_visible());
        controller.set_checking(UpdateCheckType::Manual);
        controller.apply_outcome(
            UpdateOutcome {
                status: UpdateStatus::Updated {
                    version: "0.3.0".into(),
                },
                notes_url: Some("https://example.com/notes/0.3.0".into()),
                staged: None,
            },
            UpdateCheckType::Manual,
        );
        assert!(
            controller.chip_visible(),
            "manual check must show chip even if previously dismissed"
        );
    }

    #[test]
    fn staged_update_survives_transient_automatic_poll_failure() {
        let controller = UpdateController::new();
        controller.apply_outcome(
            UpdateOutcome {
                status: UpdateStatus::Updated {
                    version: "0.2.0".into(),
                },
                notes_url: Some("https://example.com/notes/0.2.0".into()),
                staged: None,
            },
            UpdateCheckType::Automatic,
        );
        assert!(controller.chip_visible());
        assert!(controller.is_ready_to_restart());

        // Subsequent automatic poll fails due to network disconnect (returns Idle with notes_url: None)
        controller.set_checking(UpdateCheckType::Automatic);
        assert!(
            controller.chip_visible(),
            "chip must remain visible during background automatic check"
        );
        controller.apply_outcome(
            UpdateOutcome {
                status: UpdateStatus::Idle,
                notes_url: None,
                staged: None,
            },
            UpdateCheckType::Automatic,
        );
        assert!(
            controller.chip_visible(),
            "staged update must remain visible after transient automatic poll failure"
        );
        assert!(controller.is_ready_to_restart());
        assert_eq!(
            controller.notes_url().as_deref(),
            Some("https://example.com/notes/0.2.0")
        );
    }
}
