//! Crash-on-restart recording and optional Sentry telemetry (enabled via `sentry-telemetry` feature).

use std::fs;
use std::path::PathBuf;
use std::sync::Arc;

use serde::{Deserialize, Serialize};

#[cfg(feature = "sentry-telemetry")]
pub type TelemetryClientGuard = sentry::ClientInitGuard;

#[cfg(not(feature = "sentry-telemetry"))]
pub struct TelemetryClientGuard;

/// Configuration options for crash reporting and telemetry.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TelemetryConfig {
    /// Whether crash reporting & anonymous error telemetry is enabled.
    pub enabled: bool,
    /// Sentry DSN endpoint. If None, checks PHOTONIX_SENTRY_DSN environment variable.
    pub dsn: Option<String>,
    /// Release environment name (e.g. "production", "development").
    pub environment: Option<String>,
    /// Application version (e.g. "0.1.7").
    pub release: Option<String>,
}

impl Default for TelemetryConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            dsn: None,
            environment: None,
            release: None,
        }
    }
}

/// Structured record written to disk when an abnormal exit or crash occurs.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CrashMarker {
    pub timestamp: String,
    pub kind: String, // "panic" or "native_exception"
    #[serde(default)]
    pub code: Option<String>,
    pub message: String,
    #[serde(default)]
    pub backtrace: Option<String>,
    #[serde(default)]
    pub dump_path: Option<String>,
}

/// Summary of a crash report detected from a previous application session.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CrashReportSummary {
    pub kind: String,
    pub timestamp: String,
    pub message: String,
    pub dump_path: Option<String>,
    pub archived_path: PathBuf,
}

/// Shared handle holding a lazily initialized telemetry client guard.
pub type DeferredSentrySlot = Arc<parking_lot::Mutex<Option<TelemetryClientGuard>>>;

/// RAII Guard that manages file logging and flushes telemetry events upon process exit.
pub struct LoggingGuard {
    pub log_file: Option<PathBuf>,
    pub _sentry_guard: Option<TelemetryClientGuard>,
    deferred_sentry_guard: DeferredSentrySlot,
}

impl LoggingGuard {
    pub fn new(
        log_file: Option<PathBuf>,
        sentry_guard: Option<TelemetryClientGuard>,
    ) -> Self {
        Self {
            log_file,
            _sentry_guard: sentry_guard,
            deferred_sentry_guard: Arc::new(parking_lot::Mutex::new(None)),
        }
    }

    pub fn telemetry_slot(&self) -> DeferredSentrySlot {
        Arc::clone(&self.deferred_sentry_guard)
    }
}

pub fn default_telemetry_dsn() -> Option<String> {
    #[cfg(feature = "sentry-telemetry")]
    {
        return option_env!("PHOTONIX_OFFICIAL_SENTRY_DSN")
            .filter(|s| !s.is_empty())
            .map(str::to_string);
    }
    #[cfg(not(feature = "sentry-telemetry"))]
    {
        None
    }
}

static DEFERRED_SLOT: std::sync::OnceLock<DeferredSentrySlot> = std::sync::OnceLock::new();

pub fn register_deferred_slot(slot: DeferredSentrySlot) {
    let _ = DEFERRED_SLOT.set(slot);
}

/// Initialize telemetry SDK and archive/report previous crash on a background thread after first frame.
pub fn init_telemetry_deferred(config: TelemetryConfig) {
    let _ = std::thread::Builder::new()
        .name("photonix-telemetry-init".into())
        .spawn(move || {
            let guard = init_telemetry(&config);
            if let Some(g) = guard {
                if let Some(slot) = DEFERRED_SLOT.get() {
                    *slot.lock() = Some(g);
                }
            }
            if config.enabled {
                check_and_report_previous_crash();
            }
        });
}

/// Legacy alias for background telemetry initialization.
pub fn init_telemetry_lazy(config: TelemetryConfig) {
    init_telemetry_deferred(config);
}

/// Initialize Sentry SDK according to user configuration and environment variables.
#[cfg(feature = "sentry-telemetry")]
pub fn init_telemetry(config: &TelemetryConfig) -> Option<TelemetryClientGuard> {
    if !config.enabled
        || std::env::var("PHOTONIX_TELEMETRY_DISABLED")
            .map(|v| v == "1" || v.eq_ignore_ascii_case("true"))
            .unwrap_or(false)
    {
        return None;
    }

    let dsn = config
        .dsn
        .clone()
        .filter(|s| !s.trim().is_empty())
        .or_else(|| {
            std::env::var("PHOTONIX_SENTRY_DSN")
                .ok()
                .filter(|s| !s.trim().is_empty())
        })?;

    let release = config
        .release
        .clone()
        .unwrap_or_else(|| env!("CARGO_PKG_VERSION").to_string());

    let environment = config.environment.clone().unwrap_or_else(|| {
        if cfg!(debug_assertions) {
            "development".into()
        } else {
            "production".into()
        }
    });

    let mut client_options = sentry::ClientOptions::default();
    client_options.release = Some(release.into());
    client_options.environment = Some(environment.into());
    client_options.send_default_pii = false;
    client_options.attach_stacktrace = true;
    client_options.before_send = Some(Arc::new(|mut event| {
        if let Some(msg) = event.message.take() {
            event.message = Some(crate::redact_message(&msg));
        }
        for exception in &mut event.exception {
            if let Some(val) = exception.value.as_mut() {
                *val = crate::redact_message(val);
            }
        }
        for breadcrumb in &mut event.breadcrumbs {
            if let Some(msg) = breadcrumb.message.as_mut() {
                *msg = crate::redact_message(msg);
            }
        }
        Some(event)
    }));

    Some(sentry::init((dsn, client_options)))
}

#[cfg(not(feature = "sentry-telemetry"))]
pub fn init_telemetry(_config: &TelemetryConfig) -> Option<TelemetryClientGuard> {
    None
}

fn crash_marker_path() -> Option<PathBuf> {
    dirs::data_local_dir().map(|p| p.join("Photonix").join("last_crash.json"))
}

/// Save a structured crash marker to local disk.
pub fn write_crash_marker(marker: &CrashMarker) {
    if let Some(path) = crash_marker_path() {
        if let Some(parent) = path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        if let Ok(json) = serde_json::to_string_pretty(marker) {
            let _ = fs::write(&path, json);
        }
    }
}

/// Inspect disk for any unhandled crashes from previous runs, archive locally, and optionally report.
pub fn check_and_report_previous_crash() -> Option<CrashReportSummary> {
    let marker_path = crash_marker_path()?;

    let mut marker_to_report: Option<CrashMarker> = None;

    if marker_path.exists() {
        if let Ok(content) = fs::read_to_string(&marker_path) {
            if let Ok(marker) = serde_json::from_str::<CrashMarker>(&content) {
                marker_to_report = Some(marker);
            }
        }
        let _ = fs::remove_file(&marker_path);
    } else if let Some(data_dir) = dirs::data_local_dir() {
        let legacy_panic = data_dir.join("Photonix").join("panic.log");
        if legacy_panic.exists() {
            if let Ok(content) = fs::read_to_string(&legacy_panic) {
                if !content.trim().is_empty() {
                    marker_to_report = Some(CrashMarker {
                        timestamp: "unknown".into(),
                        kind: "panic".into(),
                        code: None,
                        message: crate::redact_message(&content),
                        backtrace: None,
                        dump_path: None,
                    });
                }
            }
            let _ = fs::remove_file(&legacy_panic);
        }
    }

    let marker = marker_to_report?;
    let mut archived_path = PathBuf::new();

    if let Some(data_dir) = dirs::data_local_dir() {
        let crashes_dir = data_dir.join("Photonix").join("logs").join("crashes");
        let _ = fs::create_dir_all(&crashes_dir);
        let safe_ts = marker.timestamp.replace(':', "-").replace(' ', "_");
        let archive_filename = format!("crash-{}-{}.json", marker.kind, safe_ts);
        archived_path = crashes_dir.join(archive_filename);
        if let Ok(json) = serde_json::to_string_pretty(&marker) {
            let _ = fs::write(&archived_path, json);
        }
    }

    #[cfg(feature = "sentry-telemetry")]
    if sentry::Hub::current().client().is_some() {
        let mut event = sentry::protocol::Event::new();
        event.level = sentry::protocol::Level::Fatal;
        event.message = Some(format!(
            "Photonix abnormal termination recovered: {} ({})",
            marker.kind,
            marker.code.as_deref().unwrap_or("none")
        ));
        event.tags.insert("crash_recovery".into(), "true".into());
        event.tags.insert("crash_kind".into(), marker.kind.clone());
        if let Some(code) = &marker.code {
            event.tags.insert("exception_code".into(), code.clone());
        }
        if let Some(dp) = &marker.dump_path {
            event.tags.insert("has_minidump".into(), "true".into());
            event
                .extra
                .insert("minidump_path".into(), serde_json::Value::String(dp.clone()));
        }

        event.extra.insert(
            "crash_details".into(),
            serde_json::Value::String(marker.message.clone()),
        );
        if let Some(bt) = &marker.backtrace {
            event
                .extra
                .insert("backtrace".into(), serde_json::Value::String(bt.clone()));
        }

        sentry::capture_event(event);
        tracing::info!(
            target: "telemetry",
            op = "crash.recovered",
            kind = %marker.kind,
            "Previous session crash report submitted to telemetry"
        );
    }

    Some(CrashReportSummary {
        kind: marker.kind,
        timestamp: marker.timestamp,
        message: marker.message,
        dump_path: marker.dump_path,
        archived_path,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn telemetry_disabled_returns_none() {
        let config = TelemetryConfig {
            enabled: false,
            dsn: Some("https://examplePublicKey@o0.invalid/0".into()),
            environment: None,
            release: None,
        };
        assert!(init_telemetry(&config).is_none());
    }

    #[test]
    fn telemetry_no_dsn_returns_none() {
        let config = TelemetryConfig {
            enabled: true,
            dsn: None,
            environment: None,
            release: None,
        };
        let prev = std::env::var("PHOTONIX_SENTRY_DSN").ok();
        std::env::remove_var("PHOTONIX_SENTRY_DSN");
        assert!(init_telemetry(&config).is_none());
        if let Some(v) = prev {
            std::env::set_var("PHOTONIX_SENTRY_DSN", v);
        }
    }

    #[test]
    fn crash_marker_write_and_recovery() {
        let marker = CrashMarker {
            timestamp: "2026-11-02T13:40:00Z".into(),
            kind: "test_panic".into(),
            code: Some("0x1234".into()),
            message: "Test crash message api_key=supersecret123".into(),
            backtrace: Some("test stack trace".into()),
            dump_path: Some("C:\\logs\\crash.dmp".into()),
        };

        write_crash_marker(&marker);
        let path = crash_marker_path().unwrap();
        assert!(path.exists());

        let summary = check_and_report_previous_crash();
        assert!(summary.is_some());
        let s = summary.unwrap();
        assert_eq!(s.kind, "test_panic");
        assert_eq!(s.dump_path.as_deref(), Some("C:\\logs\\crash.dmp"));
        assert!(!path.exists());
    }
}
