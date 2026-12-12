//! Global logging facade for Photonix.

pub mod telemetry;
pub use telemetry::{
    check_and_report_previous_crash, default_telemetry_dsn, init_telemetry,
    init_telemetry_deferred, init_telemetry_lazy, register_deferred_slot, CrashMarker,
    CrashReportSummary, DeferredSentrySlot, LoggingGuard, TelemetryConfig,
};

use std::cell::RefCell;
use std::collections::VecDeque;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, SyncSender};
use std::sync::{Arc, OnceLock};
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use parking_lot::Mutex;
use tracing::Level;
use tracing_subscriber::layer::SubscriberExt;
use tracing_subscriber::reload::{self, Layer as ReloadLayer};
use tracing_subscriber::util::SubscriberInitExt;
use tracing_subscriber::{EnvFilter, Layer};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipWriter};

const MAX_LOG_BYTES: u64 = 5 * 1024 * 1024;
const RING_CAPACITY: usize = 2048;
const CHANNEL_CAPACITY: usize = 4096;
const RETAIN_DAILY_LOGS: usize = 7;

static RING: OnceLock<Arc<Mutex<VecDeque<String>>>> = OnceLock::new();
static LOG_FILE_PATH: OnceLock<Mutex<PathBuf>> = OnceLock::new();
static ASYNC_TX: OnceLock<SyncSender<LogEntry>> = OnceLock::new();
static MAX_LEVEL: OnceLock<Mutex<Level>> = OnceLock::new();
static FILTER_HANDLE: OnceLock<reload::Handle<EnvFilter, tracing_subscriber::Registry>> =
    OnceLock::new();
static DROPPED_TOTAL: AtomicU64 = AtomicU64::new(0);
static LAST_WORKSPACE_ID: OnceLock<Mutex<Option<String>>> = OnceLock::new();
static LOCAL_OFFSET: OnceLock<time::UtcOffset> = OnceLock::new();

#[derive(Clone, Debug, Default)]
pub struct LogScope {
    pub workspace_id: Option<String>,
    pub doc_id: Option<String>,
}

thread_local! {
    static SCOPE_STACK: RefCell<Vec<LogScope>> = const { RefCell::new(Vec::new()) };
}

/// Enter a logging scope for the current thread. Nested scopes stack.
pub fn enter_scope(scope: LogScope) -> ScopeGuard {
    if let Some(id) = &scope.workspace_id {
        if let Some(lock) = LAST_WORKSPACE_ID.get() {
            *lock.lock() = Some(id.clone());
        }
    }
    SCOPE_STACK.with(|stack| stack.borrow_mut().push(scope));
    ScopeGuard
}

/// Current effective scope (top of thread-local stack).
pub fn current_scope() -> LogScope {
    SCOPE_STACK.with(|stack| stack.borrow().last().cloned().unwrap_or_default())
}

pub struct ScopeGuard;

impl Drop for ScopeGuard {
    fn drop(&mut self) {
        SCOPE_STACK.with(|stack| {
            stack.borrow_mut().pop();
        });
    }
}

pub fn dropped_total() -> u64 {
    DROPPED_TOTAL.load(Ordering::Relaxed)
}

/// Retrieve the most recent N log lines from the in-memory ring buffer.
pub fn recent_log_lines(limit: usize) -> Vec<String> {
    if let Some(ring) = RING.get() {
        let guard = ring.lock();
        let start = guard.len().saturating_sub(limit);
        guard.iter().skip(start).cloned().collect()
    } else {
        Vec::new()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LogPriority {
    High,
    Normal,
    Low,
}

#[derive(Debug, Clone)]
struct LogEntry {
    line: String,
}

fn level_priority(level: &Level) -> LogPriority {
    match *level {
        Level::ERROR | Level::WARN => LogPriority::High,
        Level::INFO => LogPriority::Normal,
        Level::DEBUG | Level::TRACE => LogPriority::Low,
    }
}

fn env_filter_for(level: Level) -> EnvFilter {
    if let Ok(spec) = std::env::var("RUST_LOG") {
        if !spec.trim().is_empty() {
            return EnvFilter::try_new(&spec).unwrap_or_else(|_| EnvFilter::new(level.to_string()));
        }
    }
    EnvFilter::new(level.to_string())
}

fn stderr_enabled() -> bool {
    cfg!(debug_assertions) || std::env::var_os("PHOTONIX_LOG_STDERR").is_some()
}

fn log_now() -> time::OffsetDateTime {
    match LOCAL_OFFSET.get().copied() {
        Some(offset) => time::OffsetDateTime::now_utc().to_offset(offset),
        None => time::OffsetDateTime::now_utc(),
    }
}

fn init_local_offset() {
    let _ = LOCAL_OFFSET.set(
        time::UtcOffset::current_local_offset().unwrap_or(time::UtcOffset::UTC),
    );
}

fn daily_log_filename() -> String {
    let now = log_now();
    format!(
        "photonix-{:04}-{:02}-{:02}.log",
        now.year(),
        u8::from(now.month()),
        now.day()
    )
}

fn prune_old_logs(log_dir: &Path) {
    let mut dated: Vec<(String, PathBuf)> = Vec::new();
    if let Ok(entries) = fs::read_dir(log_dir) {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.starts_with("photonix-")
                && name.ends_with(".log")
                && name.matches('-').count() == 3
            {
                dated.push((name, entry.path()));
            }
        }
    }
    dated.sort_by(|a, b| a.0.cmp(&b.0));
    if dated.len() > RETAIN_DAILY_LOGS {
        let excess = dated.len() - RETAIN_DAILY_LOGS;
        for (_, path) in dated.into_iter().take(excess) {
            let rotated = path.with_extension("log.1");
            let _ = fs::remove_file(&path);
            let _ = fs::remove_file(rotated);
        }
    }
}

fn open_log_file(log_dir: &Path, name: &str) -> std::io::Result<std::fs::File> {
    std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(log_dir.join(name))
}

fn maybe_rotate(
    log_dir: &Path,
    current_name: &str,
    mut file: std::fs::File,
) -> std::io::Result<std::fs::File> {
    let current_path = log_dir.join(current_name);
    if file.metadata().map(|m| m.len()).unwrap_or(0) < MAX_LOG_BYTES {
        return Ok(file);
    }
    file.flush()?;
    let rotated = current_path.with_extension("log.1");
    let _ = fs::rename(&current_path, rotated);
    open_log_file(log_dir, current_name)
}

fn enqueue_line(tx: &SyncSender<LogEntry>, priority: LogPriority, line: String) {
    let entry = LogEntry {
        line: redact_message(&line),
    };
    match priority {
        LogPriority::High => {
            if tx.send(entry).is_err() {
                DROPPED_TOTAL.fetch_add(1, Ordering::Relaxed);
            }
        }
        LogPriority::Normal => {
            if tx.try_send(entry).is_err() {
                DROPPED_TOTAL.fetch_add(1, Ordering::Relaxed);
            }
        }
        LogPriority::Low => {
            if tx.try_send(entry).is_err() {
                DROPPED_TOTAL.fetch_add(1, Ordering::Relaxed);
            }
        }
    }
}

/// Initialize global logging. Returns the log file path when file sink is enabled.
pub fn init(level: Level) -> Result<Option<PathBuf>> {
    init_with_telemetry(level, None).map(|g| g.log_file)
}

/// Initialize global logging fast path (panic hook + Win32 VEH + async file writer).
/// Telemetry (`sentry::init` + crash reporting) is deferred until after first frame renders.
pub fn init_fast(level: Level) -> Result<LoggingGuard> {
    let guard = init_with_telemetry(level, None)?;
    crate::telemetry::register_deferred_slot(guard.telemetry_slot());
    Ok(guard)
}

/// Initialize global logging with Sentry error telemetry and panic tracking.
pub fn init_with_telemetry(
    level: Level,
    telemetry: Option<&TelemetryConfig>,
) -> Result<LoggingGuard> {
    install_panic_hook();
    let _ = MAX_LEVEL.get_or_init(|| Mutex::new(level));
    let _ = LAST_WORKSPACE_ID.get_or_init(|| Mutex::new(None));
    let sentry_guard = telemetry.and_then(crate::telemetry::init_telemetry);

    let log_dir = log_directory()?;
    fs::create_dir_all(&log_dir).context("create log directory")?;
    let log_file = log_dir.join(daily_log_filename());
    let _ = LOG_FILE_PATH.set(Mutex::new(log_file.clone()));

    let ring = RING
        .get_or_init(|| Arc::new(Mutex::new(VecDeque::with_capacity(RING_CAPACITY))))
        .clone();

    let (tx, rx) = mpsc::sync_channel::<LogEntry>(CHANNEL_CAPACITY);
    let _ = ASYNC_TX.set(tx.clone());
    let log_dir_async = log_dir.clone();
    thread::Builder::new()
        .name("photonix-log-writer".into())
        .spawn(move || {
            init_local_offset();
            let mut current_name = daily_log_filename();
            let mut file = open_log_file(&log_dir_async, &current_name).expect("log file");
            let mut last_drop_report = Instant::now();
            while let Ok(entry) = rx.recv() {
                let today = daily_log_filename();
                if today != current_name {
                    let _ = file.flush();
                    current_name = today;
                    prune_old_logs(&log_dir_async);
                    file = open_log_file(&log_dir_async, &current_name).expect("log file");
                    if let Some(lock) = LOG_FILE_PATH.get() {
                        *lock.lock() = log_dir_async.join(&current_name);
                    }
                }
                file = maybe_rotate(&log_dir_async, &current_name, file).unwrap_or_else(|_| {
                    open_log_file(&log_dir_async, &current_name).expect("log file")
                });
                let _ = file.write_all(entry.line.as_bytes());
                if last_drop_report.elapsed() >= Duration::from_secs(5) {
                    let dropped = DROPPED_TOTAL.load(Ordering::Relaxed);
                    if dropped > 0 {
                        let line = format!(
                            "{} [WARN] logging dropped_total={} (channel saturated)\n",
                            format_log_timestamp(),
                            dropped
                        );
                        let _ = file.write_all(line.as_bytes());
                    }
                    last_drop_report = Instant::now();
                }
            }
        })
        .context("spawn log writer")?;

    let filter = env_filter_for(level);
    let (reload_layer, handle) = ReloadLayer::new(filter);
    let _ = FILTER_HANDLE.set(handle);

    let ring_layer = RingLayer { ring: ring.clone() };
    let file_layer = FileLayer { tx: tx.clone() };
    let stderr_layer = StderrLayer;

    let registry = tracing_subscriber::registry()
        .with(reload_layer)
        .with(ring_layer)
        .with(file_layer);
    #[cfg(feature = "sentry-telemetry")]
    let registry = {
        #[allow(deprecated)]
        let sentry_layer = sentry_tracing::layer().event_filter(|md| match *md.level() {
            tracing::Level::ERROR => sentry_tracing::EventFilter::Event,
            tracing::Level::WARN | tracing::Level::INFO => sentry_tracing::EventFilter::Breadcrumb,
            _ => sentry_tracing::EventFilter::Ignore,
        });
        registry.with(sentry_layer)
    };
    if stderr_enabled() {
        registry
            .with(stderr_layer)
            .try_init()
            .context("init tracing subscriber")?;
    } else {
        registry.try_init().context("init tracing subscriber")?;
    }

    px_info!(
        target: "logging",
        op = "logging.init",
        phase = "ok",
        level = ?level,
        log_path = %log_file.display(),
        "logging initialized"
    );
    Ok(LoggingGuard::new(Some(log_file), sentry_guard))
}

pub fn set_max_level(level: Level) {
    if let Some(guard) = MAX_LEVEL.get() {
        *guard.lock() = level;
    }
    if let Some(handle) = FILTER_HANDLE.get() {
        let _ = handle.modify(|filter| {
            *filter = env_filter_for(level);
        });
    }
    px_info!(
        target: "logging",
        op = "logging.level",
        phase = "ok",
        ?level,
        "log level updated"
    );
}

#[cfg(windows)]
mod crash_handler {
    use std::io::Write;
    use std::os::windows::ffi::OsStrExt;


    #[repr(C)]
    struct ExceptionRecord {
        exception_code: u32,
        exception_flags: u32,
        exception_record: *mut ExceptionRecord,
        exception_address: *mut std::ffi::c_void,
        number_parameters: u32,
        exception_information: [usize; 15],
    }

    #[repr(C)]
    struct ExceptionPointers {
        exception_record: *mut ExceptionRecord,
        context_record: *mut std::ffi::c_void,
    }

    extern "system" {
        fn AddVectoredExceptionHandler(
            first: u32,
            handler: unsafe extern "system" fn(*mut ExceptionPointers) -> i32,
        ) -> *mut std::ffi::c_void;
        fn LoadLibraryA(lpLibFileName: *const u8) -> *mut std::ffi::c_void;
        fn GetProcAddress(
            hModule: *mut std::ffi::c_void,
            lpProcName: *const u8,
        ) -> *mut std::ffi::c_void;
        fn GetCurrentProcess() -> *mut std::ffi::c_void;
        fn GetCurrentProcessId() -> u32;
        fn GetCurrentThreadId() -> u32;
        fn CreateFileW(
            lpFileName: *const u16,
            dwDesiredAccess: u32,
            dwShareMode: u32,
            lpSecurityAttributes: *mut std::ffi::c_void,
            dwCreationDisposition: u32,
            dwFlagsAndAttributes: u32,
            hTemplateFile: *mut std::ffi::c_void,
        ) -> *mut std::ffi::c_void;
        fn CloseHandle(hObject: *mut std::ffi::c_void) -> i32;
    }

    #[repr(C)]
    struct MiniDumpExceptionInformation {
        thread_id: u32,
        exception_pointers: *mut ExceptionPointers,
        client_pointers: i32,
    }

    #[allow(non_snake_case)]
    type MiniDumpWriteDumpFn = unsafe extern "system" fn(
        hProcess: *mut std::ffi::c_void,
        ProcessId: u32,
        hFile: *mut std::ffi::c_void,
        DumpType: u32,
        ExceptionParam: *mut MiniDumpExceptionInformation,
        UserStreamParam: *mut std::ffi::c_void,
        CallbackParam: *mut std::ffi::c_void,
    ) -> i32;

    const EXCEPTION_CONTINUE_SEARCH: i32 = 0;

    fn write_minidump(pointers: *mut ExceptionPointers, dump_path: &std::path::Path) -> bool {
        unsafe {
            let h_dbghelp = LoadLibraryA(b"dbghelp.dll\0".as_ptr());
            if h_dbghelp.is_null() {
                return false;
            }
            let p_fn = GetProcAddress(h_dbghelp, b"MiniDumpWriteDump\0".as_ptr());
            if p_fn.is_null() {
                return false;
            }
            let minidump_fn: MiniDumpWriteDumpFn = std::mem::transmute(p_fn);

            let mut wide_path: Vec<u16> = dump_path.as_os_str().encode_wide().collect();
            wide_path.push(0);

            const GENERIC_WRITE: u32 = 0x40000000;
            const FILE_SHARE_READ: u32 = 0x00000001;
            const CREATE_ALWAYS: u32 = 2;
            const FILE_ATTRIBUTE_NORMAL: u32 = 0x00000080;
            const INVALID_HANDLE_VALUE: *mut std::ffi::c_void = -1isize as *mut std::ffi::c_void;

            let h_file = CreateFileW(
                wide_path.as_ptr(),
                GENERIC_WRITE,
                FILE_SHARE_READ,
                std::ptr::null_mut(),
                CREATE_ALWAYS,
                FILE_ATTRIBUTE_NORMAL,
                std::ptr::null_mut(),
            );
            if h_file == INVALID_HANDLE_VALUE {
                return false;
            }

            let mut exc_param = MiniDumpExceptionInformation {
                thread_id: GetCurrentThreadId(),
                exception_pointers: pointers,
                client_pointers: 0,
            };

            let ok = minidump_fn(
                GetCurrentProcess(),
                GetCurrentProcessId(),
                h_file,
                0,
                &mut exc_param,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
            );

            CloseHandle(h_file);
            ok != 0
        }
    }

    unsafe extern "system" fn handle_exception(pointers: *mut ExceptionPointers) -> i32 {
        if pointers.is_null() {
            return EXCEPTION_CONTINUE_SEARCH;
        }
        let record = (*pointers).exception_record;
        if record.is_null() {
            return EXCEPTION_CONTINUE_SEARCH;
        }
        let code = (*record).exception_code;
        if (code >> 30) == 3 && code != 0xE06D7363 {
            let addr = (*record).exception_address;
            let msg = format!("FATAL NATIVE EXCEPTION: code=0x{:08X} at address={:p}\n", code, addr);
            let mut marker = crate::telemetry::CrashMarker {
                timestamp: format!("{:?}", std::time::SystemTime::now()),
                kind: "native_exception".into(),
                code: Some(format!("0x{:08X}", code)),
                message: format!("Fatal native exception at address {:p}", addr),
                backtrace: None,
                dump_path: None,
            };
            let mut dump_path = None;
            if let Some(mut dir) = dirs::data_local_dir() {
                dir.push("Photonix");
                let crashes_dir = dir.join("logs").join("crashes");
                let _ = std::fs::create_dir_all(&crashes_dir);
                let dump_file = crashes_dir.join(format!(
                    "crash-{:08X}-{}.dmp",
                    code,
                    std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .map(|d| d.as_secs())
                        .unwrap_or(0)
                ));
                if write_minidump(pointers, &dump_file) {
                    dump_path = Some(dump_file.to_string_lossy().into_owned());
                }
            }
            marker.dump_path = dump_path;
            crate::telemetry::write_crash_marker(&marker);
            if let Some(mut dir) = dirs::data_local_dir() {
                dir.push("Photonix");
                let _ = std::fs::create_dir_all(&dir);
                let _ = std::fs::OpenOptions::new()
                    .create(true)
                    .append(true)
                    .open(dir.join("crash.log"))
                    .and_then(|mut f| f.write_all(msg.as_bytes()));
            }
        }
        EXCEPTION_CONTINUE_SEARCH
    }

    pub fn install() {
        unsafe {
            AddVectoredExceptionHandler(1, handle_exception);
        }
    }
}

pub fn install_panic_hook() {
    static ONCE: OnceLock<()> = OnceLock::new();
    ONCE.get_or_init(|| {
        #[cfg(windows)]
        crash_handler::install();

        let default = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            let backtrace = std::backtrace::Backtrace::force_capture();
            let msg = format!("PANIC: {info}\nBACKTRACE:\n{backtrace}\n");
            let marker = crate::telemetry::CrashMarker {
                timestamp: format!("{:?}", std::time::SystemTime::now()),
                kind: "panic".into(),
                code: None,
                message: info.to_string(),
                backtrace: Some(backtrace.to_string()),
                dump_path: None,
            };
            crate::telemetry::write_crash_marker(&marker);

            #[cfg(feature = "sentry-telemetry")]
            if sentry::Hub::current().client().is_some() {
                let mut event = sentry::protocol::Event::new();
                event.level = sentry::protocol::Level::Fatal;
                event.message = Some(format!("Panic: {info}"));
                event.tags.insert("panic".into(), "true".into());
                event.extra.insert("backtrace".into(), serde_json::Value::String(backtrace.to_string()));
                let recent = crate::recent_log_lines(40);
                if !recent.is_empty() {
                    event.extra.insert("recent_logs".into(), serde_json::Value::String(recent.join("")));
                }
                sentry::capture_event(event);
                if let Some(client) = sentry::Hub::current().client() {
                    client.close(Some(std::time::Duration::from_millis(1500)));
                }
            }
            if let Ok(dir) = log_directory() {
                let _ = std::fs::write(dir.join("panic.log"), &msg);
                if let Some(lock) = LOG_FILE_PATH.get() {
                    let path = lock.lock().clone();
                    if let Ok(mut f) = std::fs::OpenOptions::new().append(true).open(&path) {
                        use std::io::Write;

                        let _ = writeln!(f, "\n[FATAL PANIC] {msg}");
                        let _ = f.flush();
                    }
                }
            }
            if let Some(dir) = dirs::data_local_dir() {
                let _ = std::fs::write(dir.join("Photonix").join("panic.log"), &msg);
            }
            eprintln!("{msg}");
            tracing::error!(
                target: "logging",
                op = "logging.panic",
                phase = "fail",
                panic = %info,
                backtrace = %backtrace,
                "panic"
            );
            default(info);
        }));
    });
}

fn log_directory() -> Result<PathBuf> {
    let base = dirs::data_local_dir().context("resolve local data dir")?;
    Ok(base.join("Photonix").join("logs"))
}

pub fn redact_message(msg: &str) -> String {
    let home = dirs::home_dir()
        .map(|h| h.to_string_lossy().to_string())
        .unwrap_or_default();
    let mut out = msg.to_string();
    if !home.is_empty() {
        out = out.replace(&home, "~");
    }
    mask_secrets(&out)
}

fn mask_secrets(text: &str) -> String {
    let mut out = text.to_string();
    out = mask_marker_value(&out, "api_key=");
    out = mask_marker_value(&out, "authorization:");
    out = mask_marker_value(&out, "bearer ");
    out = mask_marker_value(&out, "deepseek_api_key=");
    out
}

fn mask_marker_value(text: &str, marker: &str) -> String {
    let lower_text = text.to_lowercase();
    let lower_marker = marker.to_lowercase();
    let mut out = String::new();
    let mut byte_idx = 0;
    while byte_idx < text.len() {
        if lower_text[byte_idx..].starts_with(&lower_marker) {
            let end_marker = byte_idx + marker.len();
            out.push_str(&text[byte_idx..end_marker]);
            let mut end_value = end_marker;
            while end_value < text.len() {
                let b = text.as_bytes()[end_value];
                if b.is_ascii_whitespace() || b == b',' || b == b'"' || b == b'\'' || b == b')' {
                    break;
                }
                end_value += 1;
            }
            out.push_str("[REDACTED]");
            byte_idx = end_value;
        } else {
            let ch = text[byte_idx..].chars().next().unwrap();
            out.push(ch);
            byte_idx += ch.len_utf8();
        }
    }
    out
}

pub fn recent_lines(limit: usize) -> Vec<String> {
    RING.get()
        .map(|ring| {
            let guard = ring.lock();
            let start = guard.len().saturating_sub(limit);
            guard.iter().skip(start).cloned().collect()
        })
        .unwrap_or_default()
}

fn build_manifest() -> String {
    let level = MAX_LEVEL
        .get()
        .map(|g| format!("{:?}", *g.lock()))
        .unwrap_or_else(|| "unknown".into());
    let dropped = dropped_total();
    let workspace = LAST_WORKSPACE_ID
        .get()
        .and_then(|l| l.lock().clone())
        .unwrap_or_else(|| "-".into());
    let log_path = LOG_FILE_PATH
        .get()
        .map(|p| p.lock().display().to_string())
        .unwrap_or_else(|| "-".into());
    format!(
        "app_version={}\nos={}\nlogging_level={}\nlog_path={}\ndropped_total={}\nworkspace_id={}\n",
        env!("CARGO_PKG_VERSION"),
        std::env::consts::OS,
        level,
        log_path,
        dropped,
        workspace,
    )
}

fn build_diagnostic_export() -> String {
    let mut out = String::from("# Photonix diagnostic export\n");
    out.push_str("# manifest\n");
    out.push_str(&build_manifest());
    out.push('\n');
    for line in recent_lines(RING_CAPACITY) {
        out.push_str(&line);
        if !line.ends_with('\n') {
            out.push('\n');
        }
    }
    if let Some(main) = LOG_FILE_PATH.get() {
        let path = main.lock().clone();
        if path.exists() {
            if let Ok(bytes) = fs::read(&path) {
                if let Ok(text) = String::from_utf8(bytes) {
                    let tail: String = text
                        .chars()
                        .rev()
                        .take(8000)
                        .collect::<String>()
                        .chars()
                        .rev()
                        .collect();
                    out.push_str("\n# --- log file tail ---\n");
                    out.push_str(&redact_message(&tail));
                }
            }
        }
    }
    out
}

pub fn export_log_bundle(dest: &Path) -> Result<()> {
    fs::write(dest, build_diagnostic_export())?;
    Ok(())
}

/// Export diagnostic bundle as a zip archive (diagnostic.txt + manifest + current log file).
pub fn export_log_bundle_zip(dest: &Path) -> Result<()> {
    let file = fs::File::create(dest).context("create zip export")?;
    let mut zip = ZipWriter::new(file);
    let options = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);

    zip.start_file("manifest.txt", options)
        .context("zip manifest.txt")?;
    zip.write_all(build_manifest().as_bytes())
        .context("write manifest.txt")?;

    let diag = build_diagnostic_export();
    zip.start_file("diagnostic.txt", options)
        .context("zip diagnostic.txt")?;
    zip.write_all(diag.as_bytes())
        .context("write diagnostic.txt")?;

    if let Some(main) = LOG_FILE_PATH.get() {
        let path = main.lock().clone();
        if path.exists() {
            let name = path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| "photonix.log".into());
            zip.start_file(name, options).context("zip log file")?;
            let raw = fs::read(&path).context("read log file")?;
            let redacted = redact_message(&String::from_utf8_lossy(&raw));
            zip.write_all(redacted.as_bytes())
                .context("write log file")?;
        }
    }

    zip.finish().context("finish zip")?;
    Ok(())
}

struct RingLayer {
    ring: Arc<Mutex<VecDeque<String>>>,
}

impl<S> Layer<S> for RingLayer
where
    S: tracing::Subscriber,
    S: for<'a> tracing_subscriber::registry::LookupSpan<'a>,
{
    fn on_event(
        &self,
        event: &tracing::Event<'_>,
        _ctx: tracing_subscriber::layer::Context<'_, S>,
    ) {
        let fields = format_event_fields(event);
        let line = format_event_line(event, &fields);
        let redacted = redact_message(&line);
        let mut guard = self.ring.lock();
        if guard.len() >= RING_CAPACITY {
            guard.pop_front();
        }
        guard.push_back(redacted);
    }
}

struct FileLayer {
    tx: SyncSender<LogEntry>,
}

impl<S> Layer<S> for FileLayer
where
    S: tracing::Subscriber,
    S: for<'a> tracing_subscriber::registry::LookupSpan<'a>,
{
    fn on_event(
        &self,
        event: &tracing::Event<'_>,
        _ctx: tracing_subscriber::layer::Context<'_, S>,
    ) {
        let fields = format_event_fields(event);
        let line = format_event_line(event, &fields);
        enqueue_line(&self.tx, level_priority(event.metadata().level()), line);
    }
}

struct StderrLayer;

impl<S> Layer<S> for StderrLayer
where
    S: tracing::Subscriber,
    S: for<'a> tracing_subscriber::registry::LookupSpan<'a>,
{
    fn on_event(
        &self,
        event: &tracing::Event<'_>,
        _ctx: tracing_subscriber::layer::Context<'_, S>,
    ) {
        let fields = format_event_fields(event);
        let line = redact_message(&format_event_line(event, &fields));
        let _ = std::io::stderr().write_all(line.as_bytes());
    }
}

fn format_log_timestamp() -> String {
    let now = log_now();
    format!(
        "{:04}-{:02}-{:02} {:02}:{:02}:{:02}.{:03}",
        now.year(),
        u8::from(now.month()),
        now.day(),
        now.hour(),
        now.minute(),
        now.second(),
        now.millisecond(),
    )
}

fn level_label(level: &tracing::Level) -> &'static str {
    match *level {
        Level::ERROR => "ERROR",
        Level::WARN => "WARN",
        Level::INFO => "INFO",
        Level::DEBUG => "DEBUG",
        Level::TRACE => "TRACE",
    }
}

fn source_file_label(meta: &tracing::Metadata<'_>) -> String {
    meta.file()
        .map(|path| {
            std::path::Path::new(path)
                .file_name()
                .and_then(|name| name.to_str())
                .unwrap_or(path)
                .to_string()
        })
        .unwrap_or_else(|| "-".to_string())
}

fn format_event_line(event: &tracing::Event<'_>, fields: &str) -> String {
    let meta = event.metadata();
    let timestamp = format_log_timestamp();
    let level = level_label(meta.level());
    let file = source_file_label(meta);
    let detail = if fields.trim().is_empty() {
        meta.name().to_string()
    } else {
        fields.trim().to_string()
    };
    format!("{timestamp} [{level}] {file} {detail}\n")
}

struct FieldVisitor<'a> {
    out: &'a mut String,
    message: &'a mut String,
}

impl FieldVisitor<'_> {
    fn push_field(&mut self, name: &str, value: &str) {
        if name == "message" {
            self.message.push_str(value);
            return;
        }
        if self.out.is_empty() {
            use std::fmt::Write;
            let _ = write!(self.out, "{}={}", name, value);
        } else {
            use std::fmt::Write;
            let _ = write!(self.out, " {}={}", name, value);
        }
    }
}

impl tracing::field::Visit for FieldVisitor<'_> {
    fn record_debug(&mut self, field: &tracing::field::Field, value: &dyn std::fmt::Debug) {
        let rendered = format!("{:?}", value);
        let value = rendered.trim_matches('"');
        self.push_field(field.name(), value);
    }

    fn record_str(&mut self, field: &tracing::field::Field, value: &str) {
        self.push_field(field.name(), value);
    }
}

fn format_event_fields(event: &tracing::Event<'_>) -> String {
    let mut message = String::new();
    let mut fields = String::new();
    let mut visitor = FieldVisitor {
        out: &mut fields,
        message: &mut message,
    };
    event.record(&mut visitor);
    if message.is_empty() {
        fields
    } else if fields.is_empty() {
        message
    } else {
        format!("{message} {fields}")
    }
}

/// Structured info log with scope fields.
#[macro_export]
macro_rules! px_info {
    (target: $target:literal, $($fields:tt)+) => {
        {
            let scope = $crate::current_scope();
            tracing::info!(
                target: $target,
                workspace_id = scope.workspace_id.as_deref().unwrap_or("-"),
                doc_id = scope.doc_id.as_deref().unwrap_or("-"),
                $($fields)+
            );
        }
    };
}

/// Structured warn log with scope fields.
#[macro_export]
macro_rules! px_warn {
    (target: $target:literal, $($fields:tt)+) => {
        {
            let scope = $crate::current_scope();
            tracing::warn!(
                target: $target,
                workspace_id = scope.workspace_id.as_deref().unwrap_or("-"),
                doc_id = scope.doc_id.as_deref().unwrap_or("-"),
                $($fields)+
            );
        }
    };
}

/// Structured error log with scope fields.
#[macro_export]
macro_rules! px_error {
    (target: $target:literal, $($fields:tt)+) => {
        {
            let scope = $crate::current_scope();
            tracing::error!(
                target: $target,
                workspace_id = scope.workspace_id.as_deref().unwrap_or("-"),
                doc_id = scope.doc_id.as_deref().unwrap_or("-"),
                $($fields)+
            );
        }
    };
}

/// Structured debug log with scope fields.
#[macro_export]
macro_rules! px_debug {
    (target: $target:literal, $($fields:tt)+) => {
        {
            let scope = $crate::current_scope();
            tracing::debug!(
                target: $target,
                workspace_id = scope.workspace_id.as_deref().unwrap_or("-"),
                doc_id = scope.doc_id.as_deref().unwrap_or("-"),
                $($fields)+
            );
        }
    };
}

/// Structured trace log with scope fields.
#[macro_export]
macro_rules! px_trace {
    (target: $target:literal, $($fields:tt)+) => {
        {
            let scope = $crate::current_scope();
            tracing::trace!(
                target: $target,
                workspace_id = scope.workspace_id.as_deref().unwrap_or("-"),
                doc_id = scope.doc_id.as_deref().unwrap_or("-"),
                $($fields)+
            );
        }
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn log_directory_is_under_photonix() {
        let dir = log_directory().unwrap();
        assert!(dir.to_string_lossy().contains("Photonix"));
    }

    #[test]
    fn daily_log_filename_matches_pattern() {
        let name = daily_log_filename();
        assert!(name.starts_with("photonix-"));
        assert!(name.ends_with(".log"));
        assert_eq!(name.matches('-').count(), 3);
    }

    #[test]
    fn env_filter_for_standard_has_no_ui_debug_override() {
        let filter = env_filter_for(Level::INFO);
        let s = format!("{:?}", filter);
        assert!(!s.contains("ui=debug"));
        assert!(!s.contains("perf=info"));
    }

    #[test]
    fn redact_masks_api_key_not_whole_line() {
        let msg = "request api_key=secret123 failed";
        let out = redact_message(msg);
        assert!(out.contains("api_key=[REDACTED]"));
        assert!(!out.contains("secret123"));
        assert!(out.contains("request"));
    }

    #[test]
    fn scope_stack_nests() {
        let _g1 = enter_scope(LogScope {
            workspace_id: Some("ws1".into()),
            doc_id: None,
        });
        let _g2 = enter_scope(LogScope {
            workspace_id: Some("ws1".into()),
            doc_id: Some("doc2".into()),
        });
        let s = current_scope();
        assert_eq!(s.doc_id.as_deref(), Some("doc2"));
        drop(_g2);
        let s = current_scope();
        assert_eq!(s.doc_id, None);
    }

    #[test]
    fn export_log_bundle_zip_writes_archive() {
        let dir = tempfile::tempdir().unwrap();
        let zip_path = dir.path().join("bundle.zip");
        export_log_bundle_zip(&zip_path).unwrap();
        assert!(zip_path.exists());
        assert!(zip_path.metadata().unwrap().len() > 0);
    }

    #[test]
    fn maybe_rotate_creates_volume_backup() {
        let dir = tempfile::tempdir().unwrap();
        let name = "photonix-rotate-test.log";
        let path = dir.path().join(name);
        std::fs::write(&path, vec![0u8; MAX_LOG_BYTES as usize]).unwrap();
        let file = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)
            .unwrap();
        let _ = maybe_rotate(dir.path(), name, file).expect("rotate");
        assert!(dir.path().join("photonix-rotate-test.log.1").exists());
    }

    #[test]
    fn rust_log_takes_precedence_over_preset() {
        let key = "RUST_LOG";
        let prev = std::env::var(key).ok();
        std::env::set_var(key, "error");
        let a = format!("{:?}", env_filter_for(Level::DEBUG));
        std::env::set_var(key, "trace");
        let b = format!("{:?}", env_filter_for(Level::ERROR));
        assert_ne!(a, b);
        match prev {
            Some(v) => std::env::set_var(key, v),
            None => std::env::remove_var(key),
        }
    }
}
