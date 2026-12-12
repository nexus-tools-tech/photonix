//! Photonix application entry.
#![windows_subsystem = "windows"]

use anyhow::Result;
use photonix_logging::px_info;

fn main() -> Result<()> {
    let _t0 = std::time::Instant::now();
    let cli_args: Vec<String> = std::env::args().skip(1).collect();

    // 1. 毫秒级单实例判定与转发（< 1ms，排在任何重资源初始化之前）
    if photonix_app::single_instance::try_forward_to_existing(&cli_args) {
        return Ok(());
    }

    // 2. 极其极速的预热（并行无锁）
    #[cfg(target_os = "windows")]
    photonix_app::prewarm_windows_startup();
    photonix_app::startup_prefetch::prewarm(&cli_args);

    // 3. 启动单实例监听服务
    photonix_app::single_instance::init_server_listener();

    // 4. 读取轻量配置 & 快速非阻塞日志系统初始化
    let user = photonix_settings::load_user_settings();
    let level = user
        .logging_level
        .parse::<tracing::Level>()
        .unwrap_or(tracing::Level::INFO);

    let telemetry_cfg = photonix_logging::TelemetryConfig {
        enabled: user.telemetry_enabled,
        dsn: user
            .telemetry_dsn
            .clone()
            .or_else(photonix_logging::default_telemetry_dsn),
        environment: None,
        release: Some(env!("CARGO_PKG_VERSION").into()),
    };

    let _logging_guard = photonix_logging::init_fast(level)?;
    photonix_app::startup_timing::set_telemetry_config(telemetry_cfg);

    px_info!(
        target: "app",
        op = "app.start",
        phase = "ok",
        "Photonix starting"
    );
    photonix_app::run();
    Ok(())
}
