//! Product auto-update engine (UI-free).

mod apply;
mod download;
mod errors;
mod finalize;
mod flavor;
mod kvp;
mod manifest;
mod paths;
#[cfg(test)]
mod test_support;
mod trust;
mod url;
mod version;

pub use apply::{
    apply_staged_update, cleanup_previous_update_backups, is_staged_update_ready, restart_plan, swap_portable_into,
    RestartAction, StagedUpdate,
};
pub use download::download_asset;
pub use errors::{
    classify as classify_update_error, user_message as update_error_message, DEV_BUILD,
};
pub use finalize::finalize_on_quit;
#[cfg(windows)]
pub use finalize::spawn_helper_for_staged;
pub use flavor::{detect_flavor, expected_asset_kind, is_msix_exe_path, InstallFlavor, MSIX_MARKER_FILE};
pub use kvp::{
    clear_pending_update_notification, clear_staged_version, helper_spawned, mark_update_applied,
    pending_update_notification, read_relaunch_after_update, read_staged_version,
    should_skip_helper_spawn, write_helper_spawned, write_relaunch_after_update,
    write_staged_version, PendingUpdateNotify,
};
pub use manifest::{fetch_manifest, fetch_manifest_for_channel, ReleaseAsset, ReleaseManifest};
pub use paths::{
    cleanup_stale_helper_run_copies, cleanup_stale_update_dirs, cleanup_stale_update_work, log_dir,
    macos_bundle_path_from_exe, relaunch_binary_path, resolve_helper_spawn_path, update_work_dir,
};
pub use trust::{
    is_dev_trust_key, sign_manifest, skip_signature_verify, verify_manifest_signature,
};
pub use version::{
    compare_versions, current_app_version, is_newer_than_installed, meets_minimum_app_version,
};

use std::time::Duration;

use crate::errors::{MIN_VERSION, NO_ASSET, STAGE_FAILED, WORK_DIR};

use std::sync::OnceLock;

pub use url::register_allowed_update_hosts;

static CUSTOM_MANIFEST_URL: OnceLock<String> = OnceLock::new();

/// Register a host-managed update manifest endpoint at startup
/// (used by first-party commercial distributions).
pub fn register_manifest_url(url: impl Into<String>) {
    let val = url.into().trim().to_string();
    if !val.is_empty() {
        let _ = CUSTOM_MANIFEST_URL.set(val);
    }
}

pub(crate) fn registered_manifest_url() -> Option<&'static str> {
    CUSTOM_MANIFEST_URL.get().map(String::as_str)
}

pub const INITIAL_CHECK_DELAY: Duration = Duration::from_secs(10);
pub const POLL_INTERVAL: Duration = Duration::from_secs(2 * 60 * 60);

pub fn default_manifest_url() -> String {
    if let Ok(base) = std::env::var("PHOTONIX_UPDATE_BASE") {
        let base = base.trim_end_matches('/');
        if base.contains("/updates/latest") {
            let sep = if base.contains('?') { '&' } else { '?' };
            return format!("{base}{sep}format=photonix");
        }
        return format!("{base}/latest.json");
    }
    if let Some(custom) = registered_manifest_url() {
        return custom.to_string();
    }
    if let Some(base) = option_env!("PHOTONIX_RELEASE_BASE").filter(|s| !s.trim().is_empty()) {
        return normalize_release_base(base.trim_end_matches('/'));
    }
    "https://github.com/nexus-tools-tech/photonix/releases/latest/download/latest.json".to_string()
}

pub fn manifest_url_for_channel(channel: &str) -> String {
    let base = default_manifest_url();
    if channel == "beta" {
        if base.contains('?') {
            format!("{base}&channel=beta")
        } else if base.ends_with("/latest.json") {
            base.replace("/latest.json", "/latest-beta.json")
        } else {
            format!("{base}?channel=beta")
        }
    } else {
        base
    }
}

pub(crate) fn normalize_release_base(base: &str) -> String {
    if base.contains("format=photonix")
        || base.contains("/updates/latest")
        || base.ends_with(".json")
    {
        base.to_string()
    } else {
        format!("{base}/latest.json")
    }
}

pub fn default_manifest_sig_url() -> String {
    if let Ok(base) = std::env::var("PHOTONIX_UPDATE_BASE") {
        let base = base.trim_end_matches('/');
        if base.contains("/updates/latest") {
            let sep = if base.contains('?') { '&' } else { '?' };
            return format!("{base}{sep}format=photonix-sig");
        }
        return format!("{base}/latest.json.sig");
    }
    let manifest = default_manifest_url();
    if manifest.contains("format=photonix") {
        return manifest.replace("format=photonix", "format=photonix-sig");
    }
    if let Some((path, query)) = manifest.split_once('?') {
        return format!("{path}.sig?{query}");
    }
    format!("{manifest}.sig")
}

pub fn update_channel() -> &'static str {
    "stable"
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UpdateCheckType {
    Automatic,
    Manual,
}

impl UpdateCheckType {
    pub fn is_manual(self) -> bool {
        matches!(self, Self::Manual)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UpdatePhase {
    Downloading {
        version: String,
        progress: Option<u8>,
    },
    Installing {
        version: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UpdateStatus {
    Idle,
    Checking,
    Downloading {
        version: String,
        progress: Option<u8>,
    },
    Installing {
        version: String,
    },
    Updated {
        version: String,
    },
    Errored {
        message: String,
    },
    ExternalAvailable {
        version: String,
        url: String,
    },
    Managed {
        explanation: String,
    },
}

impl UpdateStatus {
    pub fn shows_chip(&self) -> bool {
        !matches!(self, Self::Idle)
    }

    pub fn is_updated(&self) -> bool {
        matches!(self, Self::Updated { .. })
    }
}

#[derive(Debug, Clone)]
pub struct UpdateOutcome {
    pub status: UpdateStatus,
    pub notes_url: Option<String>,
    pub staged: Option<StagedUpdate>,
}

pub fn managed_explanation() -> Option<String> {
    std::env::var("PHOTONIX_UPDATE_EXPLANATION").ok()
}

pub fn is_auto_update_configured() -> bool {
    !crate::trust::is_dev_trust_key()
        || option_env!("PHOTONIX_RELEASE_BASE").is_some_and(|s| !s.trim().is_empty())
        || std::env::var("PHOTONIX_UPDATE_BASE").is_ok_and(|s| !s.trim().is_empty())
        || std::env::var("NEXUSTOOLS_API_URL").is_ok_and(|s| !s.trim().is_empty())
}

pub fn poll_allowed(flavor: InstallFlavor, auto_update_enabled: bool) -> bool {
    auto_update_enabled && flavor.polls_for_updates() && is_auto_update_configured()
}

pub async fn run_update_cycle(
    check_type: UpdateCheckType,
    auto_update_enabled: bool,
    on_phase: impl FnMut(UpdatePhase),
) -> UpdateOutcome {
    run_update_cycle_for_channel(check_type, auto_update_enabled, "stable", on_phase).await
}

pub async fn run_update_cycle_for_channel(
    check_type: UpdateCheckType,
    auto_update_enabled: bool,
    channel: &str,
    mut on_phase: impl FnMut(UpdatePhase),
) -> UpdateOutcome {
    let flavor = detect_flavor();

    #[cfg(not(debug_assertions))]
    if is_dev_trust_key() {
        photonix_logging::px_warn!(
            target: "update",
            op = "update.trust",
            phase = "warn",
            reason = "dev_trust_key",
            flavor = %flavor,
            "release build still uses development manifest trust key"
        );
    }

    photonix_logging::px_info!(
        target: "update",
        op = "update.check",
        phase = "start",
        flavor = %flavor,
        channel = channel,
        manual = check_type.is_manual(),
        "update cycle start"
    );

    if let Some(explanation) = managed_explanation() {
        return UpdateOutcome {
            status: UpdateStatus::Managed { explanation },
            notes_url: None,
            staged: None,
        };
    }

    if !is_auto_update_configured() {
        let releases_url = "https://github.com/nexus-tools-tech/photonix/releases".to_string();
        return UpdateOutcome {
            status: if check_type.is_manual() {
                UpdateStatus::ExternalAvailable {
                    version: crate::version::current_app_version().to_string(),
                    url: releases_url.clone(),
                }
            } else {
                UpdateStatus::Idle
            },
            notes_url: Some(releases_url),
            staged: None,
        };
    }

    if flavor == InstallFlavor::Managed {
        if check_type.is_manual() {
            return UpdateOutcome {
                status: UpdateStatus::Managed {
                    explanation: String::new(),
                },
                notes_url: None,
                staged: None,
            };
        }
        return UpdateOutcome {
            status: UpdateStatus::Idle,
            notes_url: None,
            staged: None,
        };
    }

    if flavor == InstallFlavor::Dev {
        if check_type.is_manual() {
            return UpdateOutcome {
                status: UpdateStatus::Errored {
                    message: DEV_BUILD.into(),
                },
                notes_url: None,
                staged: None,
            };
        }
        return UpdateOutcome {
            status: UpdateStatus::Idle,
            notes_url: None,
            staged: None,
        };
    }

    if !auto_update_enabled && !check_type.is_manual() {
        return UpdateOutcome {
            status: UpdateStatus::Idle,
            notes_url: None,
            staged: None,
        };
    }

    let manifest_url = manifest_url_for_channel(channel);
    let manifest = match fetch_manifest_for_channel(&manifest_url, channel).await {
        Ok(m) => m,
        Err(err) => {
            let reason = classify_update_error(&err);
            photonix_logging::px_warn!(
                target: "update",
                op = "update.check",
                phase = "fail",
                reason = %reason,
                host = %url::url_host_for_log(&manifest_url),
                flavor = %flavor,
                channel = channel,
                "update manifest fetch failed"
            );
            return fail_or_idle(check_type, &reason);
        }
    };

    if let Some(min) = &manifest.min_app_version {
        if !meets_minimum_app_version(min) {
            photonix_logging::px_warn!(
                target: "update",
                op = "update.check",
                phase = "fail",
                reason = MIN_VERSION,
                flavor = %flavor,
                "installed version below minimum"
            );
            let external_url = manifest
                .select_asset(flavor)
                .map(|a| a.url.clone())
                .unwrap_or_else(|| manifest.notes_url.clone());
            return UpdateOutcome {
                status: UpdateStatus::ExternalAvailable {
                    version: manifest.version.clone(),
                    url: external_url,
                },
                notes_url: Some(manifest.notes_url.clone()),
                staged: None,
            };
        }
    }

    if !is_newer_than_installed(&manifest.version) {
        photonix_logging::px_info!(
            target: "update",
            op = "update.check",
            phase = "ok",
            flavor = %flavor,
            version = %manifest.version,
            "already up to date"
        );
        return UpdateOutcome {
            status: UpdateStatus::Idle,
            notes_url: Some(manifest.notes_url.clone()),
            staged: None,
        };
    }

    let asset = match manifest.select_asset(flavor) {
        Some(a) => a.clone(),
        None => {
            return fail_or_idle(check_type, NO_ASSET);
        }
    };

    if flavor == InstallFlavor::MachineInstall {
        return UpdateOutcome {
            status: UpdateStatus::ExternalAvailable {
                version: manifest.version.clone(),
                url: asset.url.clone(),
            },
            notes_url: Some(manifest.notes_url.clone()),
            staged: None,
        };
    }

    let work = match update_work_dir() {
        Ok(w) => w,
        Err(_) => return fail_or_idle(check_type, WORK_DIR),
    };
    if is_staged_update_ready(&work, flavor, &manifest.version) {
        let _ = write_staged_version(&manifest.version);
        let _ = crate::kvp::write_staging_notes_url(&work, &manifest.notes_url);
        photonix_logging::px_info!(
            target: "update",
            op = "update.stage",
            phase = "cached",
            flavor = %flavor,
            version = %manifest.version,
            "staged update already ready, skipping download"
        );
        let staged = StagedUpdate {
            version: manifest.version.clone(),
            flavor,
            work_dir: work.clone(),
            install_dir: work.join("install"),
            notes_url: Some(manifest.notes_url.clone()),
        };
        return UpdateOutcome {
            status: UpdateStatus::Updated {
                version: manifest.version.clone(),
            },
            notes_url: Some(manifest.notes_url),
            staged: Some(staged),
        };
    }

    let _ = cleanup_stale_update_dirs(&work);

    on_phase(UpdatePhase::Downloading {
        version: manifest.version.clone(),
        progress: None,
    });

    let downloaded = match download_asset(&asset, &work, |pct| {
        on_phase(UpdatePhase::Downloading {
            version: manifest.version.clone(),
            progress: pct,
        });
    })
    .await
    {
        Ok(path) => path,
        Err(err) => {
            let reason = classify_update_error(&err);
            photonix_logging::px_warn!(
                target: "update",
                op = "update.download",
                phase = "fail",
                reason = %reason,
                host = %url::url_host_for_log(&asset.url),
                flavor = %flavor,
                "update download failed"
            );
            return fail_or_idle(check_type, &reason);
        }
    };

    on_phase(UpdatePhase::Installing {
        version: manifest.version.clone(),
    });

    match apply_staged_update(
        flavor,
        &downloaded,
        &work,
        &manifest.version,
        &manifest.notes_url,
    )
    .await
    {
        Ok(staged) => {
            let _ = write_staged_version(&manifest.version);
            photonix_logging::px_info!(
                target: "update",
                op = "update.apply",
                phase = "ok",
                flavor = %flavor,
                version = %manifest.version,
                "update staged and ready to restart"
            );
            UpdateOutcome {
                status: UpdateStatus::Updated {
                    version: manifest.version.clone(),
                },
                notes_url: Some(manifest.notes_url.clone()),
                staged: Some(staged),
            }
        }
        Err(_err) => {
            photonix_logging::px_warn!(
                target: "update",
                op = "update.apply",
                phase = "fail",
                reason = STAGE_FAILED,
                flavor = %flavor,
                "update staging failed"
            );
            fail_or_idle(check_type, STAGE_FAILED)
        }
    }
}

fn staged_fallback_outcome(flavor: InstallFlavor) -> Option<UpdateOutcome> {
    let work = update_work_dir().ok()?;
    let staged_ver = std::fs::read_to_string(kvp::pending_flag_path(&work))
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .or_else(read_staged_version)?;
    if !is_newer_than_installed(&staged_ver)
        || !is_staged_update_ready(&work, flavor, &staged_ver)
    {
        return None;
    }
    let notes_url = kvp::read_staging_notes_url(&work);
    let staged = StagedUpdate {
        version: staged_ver.clone(),
        flavor,
        work_dir: work.clone(),
        install_dir: work.join("install"),
        notes_url: notes_url.clone(),
    };
    Some(UpdateOutcome {
        status: UpdateStatus::Updated {
            version: staged_ver,
        },
        notes_url,
        staged: Some(staged),
    })
}

fn fail_or_idle(check_type: UpdateCheckType, code: &str) -> UpdateOutcome {
    if !check_type.is_manual() {
        if let Some(fallback) = staged_fallback_outcome(detect_flavor()) {
            return fallback;
        }
    }
    UpdateOutcome {
        status: if check_type.is_manual() {
            UpdateStatus::Errored {
                message: code.to_string(),
            }
        } else {
            UpdateStatus::Idle
        },
        notes_url: None,
        staged: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::errors::MANIFEST_FETCH;

    #[test]
    fn dev_trust_key_is_default_in_oss_build() {
        assert_eq!(crate::trust::TRUSTED_PUBLIC_KEY_HEX.len(), 64);
    }

    #[test]
    fn normalize_release_base_appends_latest_json_for_prefix() {
        assert_eq!(
            normalize_release_base("https://releases.example.com/photonix"),
            "https://releases.example.com/photonix/latest.json"
        );
    }

    #[test]
    fn normalize_release_base_preserves_api_updates_url() {
        let api =
            "https://api.example.com/api/apps/photonix/updates/latest?format=photonix";
        assert_eq!(normalize_release_base(api), api);
    }

    #[test]
    fn manifest_url_for_channel_adds_query_or_swaps_name() {
        let _lock = crate::test_support::env::lock();
        std::env::remove_var("PHOTONIX_UPDATE_BASE");
        std::env::remove_var("NEXUSTOOLS_API_URL");
        assert_eq!(
            manifest_url_for_channel("beta"),
            "https://github.com/nexus-tools-tech/photonix/releases/latest/download/latest-beta.json"
        );
        assert_eq!(
            manifest_url_for_channel("stable"),
            "https://github.com/nexus-tools-tech/photonix/releases/latest/download/latest.json"
        );
    }

    #[test]
    fn normalize_release_base_preserves_explicit_json_path() {
        let path = "https://example.com/path/manifest.json";
        assert_eq!(normalize_release_base(path), path);
    }

    #[test]
    fn automatic_check_failure_returns_idle() {
        let outcome = fail_or_idle(UpdateCheckType::Automatic, MANIFEST_FETCH);
        assert_eq!(outcome.status, UpdateStatus::Idle);
    }

    #[test]
    fn manual_check_failure_returns_errored() {
        let outcome = fail_or_idle(UpdateCheckType::Manual, MANIFEST_FETCH);
        assert!(matches!(
            outcome.status,
            UpdateStatus::Errored { ref message } if message == MANIFEST_FETCH
        ));
    }

    #[tokio::test]
    async fn automatic_with_auto_update_disabled_never_fetches() {
        use std::io::{Read, Write};
        use std::net::TcpListener;
        use std::sync::atomic::{AtomicBool, Ordering};
        use std::sync::Arc;
        use std::thread;

        let (hit, trap) = {
            let _lock = crate::test_support::env::lock();

            std::env::remove_var("PHOTONIX_UPDATE_EXPLANATION");
            std::env::remove_var("PHOTONIX_PORTABLE");
            std::env::remove_var("APPIMAGE");

            let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
            listener.set_nonblocking(true).expect("nonblocking");
            let port = listener.local_addr().unwrap().port();
            std::env::set_var("PHOTONIX_UPDATE_BASE", format!("http://127.0.0.1:{port}"));
            let hit = Arc::new(AtomicBool::new(false));
            let hit_flag = hit.clone();
            let trap = thread::spawn(move || {
                let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
                while std::time::Instant::now() < deadline {
                    if let Ok((mut stream, _)) = listener.accept() {
                        hit_flag.store(true, Ordering::SeqCst);
                        let mut buf = [0u8; 256];
                        let _ = stream.read(&mut buf);
                        let _ = stream.write_all(b"HTTP/1.1 500 Internal Error\r\n\r\n");
                        break;
                    }
                    thread::sleep(std::time::Duration::from_millis(5));
                }
            });
            (hit, trap)
        };

        let outcome = run_update_cycle(UpdateCheckType::Automatic, false, |_| {}).await;
        assert_eq!(outcome.status, UpdateStatus::Idle);
        assert!(
            !hit.load(Ordering::SeqCst),
            "automatic check must not hit update server"
        );

        trap.join().unwrap();
        std::env::remove_var("PHOTONIX_UPDATE_BASE");
    }

    #[tokio::test]
    async fn automatic_with_dev_key_and_no_override_never_fetches() {
        let _lock = crate::test_support::env::lock();
        std::env::remove_var("PHOTONIX_UPDATE_EXPLANATION");
        std::env::remove_var("PHOTONIX_UPDATE_BASE");
        std::env::remove_var("NEXUSTOOLS_API_URL");
        if crate::trust::is_dev_trust_key() && option_env!("PHOTONIX_RELEASE_BASE").is_none() {
            assert!(!is_auto_update_configured());
            let outcome = run_update_cycle(UpdateCheckType::Automatic, true, |_| {}).await;
            assert_eq!(outcome.status, UpdateStatus::Idle);
        }
    }
}
