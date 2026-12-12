//! Startup performance timing tracker.

use std::sync::OnceLock;
use std::time::Instant;

static START_TIME: OnceLock<Instant> = OnceLock::new();
static WINDOW_CREATED_TIME: OnceLock<Instant> = OnceLock::new();
static FIRST_FRAME_TIME: OnceLock<Instant> = OnceLock::new();
static DOC_HYDRATED_TIME: OnceLock<Instant> = OnceLock::new();
static TELEMETRY_CONFIG: OnceLock<photonix_logging::TelemetryConfig> = OnceLock::new();

/// Set telemetry configuration to be triggered after first frame.
pub fn set_telemetry_config(cfg: photonix_logging::TelemetryConfig) {
    let _ = TELEMETRY_CONFIG.set(cfg);
}

/// Mark application process start time.
pub fn mark_process_start() {
    let _ = START_TIME.get_or_init(Instant::now);
}

/// Retrieve application process start time.
pub fn start_instant() -> Instant {
    *START_TIME.get_or_init(Instant::now)
}

/// Mark main window creation completed.
pub fn mark_window_created() {
    let _ = WINDOW_CREATED_TIME.get_or_init(Instant::now);
}

/// Mark document loaded / hydrated into editor.
pub fn mark_doc_hydrated() {
    let _ = DOC_HYDRATED_TIME.get_or_init(Instant::now);
}

/// Mark first frame drawn and output structured timing summary.
pub fn mark_first_frame_drawn() {
    let now = Instant::now();
    if FIRST_FRAME_TIME.set(now).is_err() {
        return;
    }
    let first = now;
    let t0 = start_instant();
    let total_ms = first.duration_since(t0).as_millis();
    let win_ms = WINDOW_CREATED_TIME
        .get()
        .map(|t| t.duration_since(t0).as_millis())
        .unwrap_or(total_ms);
    let doc_ms = DOC_HYDRATED_TIME
        .get()
        .map(|t| t.duration_since(t0).as_millis())
        .unwrap_or(total_ms);

    #[cfg(target_os = "windows")]
    let (gpu_ms, dwrite_ms, present_ms, visible_ms) = {
        let inst = gpui::windows_startup_instants();
        (
            inst.gpu_ready_at.map(|t| t.duration_since(t0).as_millis()),
            inst.dwrite_ready_at.map(|t| t.duration_since(t0).as_millis()),
            inst.first_present_at.map(|t| t.duration_since(t0).as_millis()),
            inst.first_visible_at.map(|t| t.duration_since(t0).as_millis()),
        )
    };
    #[cfg(not(target_os = "windows"))]
    let (gpu_ms, dwrite_ms, present_ms, visible_ms): (Option<u128>, Option<u128>, Option<u128>, Option<u128>) = (None, None, None, None);

    photonix_logging::px_info!(
        target: "app.startup_timing",
        op = "startup.summary",
        total_ms = total_ms,
        window_init_ms = win_ms,
        doc_hydrated_ms = doc_ms,
        to_gpu_ready_ms = gpu_ms,
        to_dwrite_ready_ms = dwrite_ms,
        to_first_present_ms = present_ms,
        to_window_visible_ms = visible_ms,
        "Photonix lightning startup achieved: first frame rendered with content"
    );

    // Trigger deferred Sentry telemetry and previous crash check in background
    if let Some(cfg) = TELEMETRY_CONFIG.get() {
        photonix_logging::init_telemetry_deferred(cfg.clone());
    }
}
