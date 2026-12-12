use std::ffi::{OsStr, OsString};
use std::fs::OpenOptions;
use std::io::Write;
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::mpsc::{self, Sender};
use std::time::{Duration, Instant};

use anyhow::{Context as _, Result};
use serde::{Deserialize, Serialize};
use windows::core::PWSTR;
use windows::Win32::Foundation::{
    CloseHandle, ERROR_SUCCESS, HANDLE, HWND, LPARAM, WAIT_OBJECT_0, WPARAM,
};
use windows::Win32::System::Registry::{
    RegCloseKey, RegOpenKeyExW, RegSetValueExW, HKEY, HKEY_CURRENT_USER, KEY_SET_VALUE, REG_SZ,
};
use windows::Win32::System::RestartManager::{
    RmEndSession, RmForceShutdown, RmGetList, RmRegisterResources, RmShutdown, RmStartSession,
    CCH_RM_SESSION_KEY, RM_PROCESS_INFO,
};
use windows::Win32::System::Threading::{OpenProcess, WaitForSingleObject, PROCESS_SYNCHRONIZE};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DestroyWindow, DispatchMessageW, MessageBoxW, PeekMessageW, PostMessageW,
    TranslateMessage, MB_ICONERROR, MB_OK, MB_TOPMOST, MSG, PM_REMOVE, WM_CLOSE, WS_EX_TOOLWINDOW,
    WS_EX_TOPMOST, WS_POPUP, WS_VISIBLE,
};

struct Args {
    wait_pid: Option<u32>,
    launch: bool,
    app_dir: PathBuf,
    work_dir: PathBuf,
}

pub fn run() -> Result<()> {
    let args = parse_args(std::env::args_os().skip(1))?;
    let install_dir = args.work_dir.join("install");

    let mut log = LogWriter::open(&args.app_dir)?;
    log.line("helper started")?;

    if let Some(pid) = args.wait_pid {
        log.line(&format!("waiting for pid {pid}"))?;
        wait_for_process(pid, Duration::from_secs(120))?;
        wait_for_single_instance_release(&mut log, Duration::from_secs(15))?;
    }

    anyhow::ensure!(install_dir.is_dir(), "missing install staging dir");

    log.line("installing update")?;

    let progress = ProgressWindow::spawn();
    restart_manager_shutdown(&args.app_dir, &mut log)?;

    let result = swap_portable_tree(&args.app_dir, &install_dir, &mut log);
    drop(progress);

    match result {
        Ok(()) => {
            log.line("swap ok")?;
            let pending_version = std::fs::read_to_string(args.work_dir.join("pending.flag"))
                .unwrap_or_default()
                .trim()
                .to_string();
            if !pending_version.is_empty() {
                sync_uninstall_display_version(&pending_version, &mut log);
            }
            write_pending_notify(&args.app_dir, &args.work_dir)?;
            let _ = std::fs::remove_file(args.work_dir.join("pending.flag"));
            clear_work_session_flags(&args.work_dir);
            cleanup_dir(&args.work_dir.join("install"))?;
            cleanup_dir(&args.app_dir.join(".photonix-old"))?;
            if args.launch {
                wait_for_single_instance_release(&mut log, Duration::from_secs(5))?;
                let exe = args.app_dir.join("photonix.exe");
                Command::new(exe).spawn().context("launch photonix")?;
            }
            Ok(())
        }
        Err(err) => {
            log.line(&format!("swap failed: {err:#}"))?;
            clear_work_session_flags(&args.work_dir);
            show_message(
                "Photonix Update Failed",
                "Update failed. See update-helper.log for details.",
                true,
            );
            Err(err)
        }
    }
}

fn parse_args(mut args: impl Iterator<Item = OsString>) -> Result<Args> {
    let helper_path = std::env::current_exe().context("current exe")?;
    let mut wait_pid = None;
    let mut launch = true;
    let mut app_dir = helper_path.parent().context("helper parent")?.to_path_buf();
    let mut work_dir = app_dir.join(".photonix-update");

    while let Some(arg) = args.next() {
        if arg == OsStr::new("--wait-pid") {
            let v = args
                .next()
                .context("--wait-pid requires value")?
                .to_string_lossy()
                .parse()
                .context("invalid pid")?;
            wait_pid = Some(v);
        } else if arg == OsStr::new("--launch") {
            launch = args.next().as_deref() != Some(OsStr::new("false"));
        } else if arg == OsStr::new("--app-dir") {
            app_dir = PathBuf::from(args.next().context("--app-dir requires value")?);
        } else if arg == OsStr::new("--work-dir") {
            work_dir = PathBuf::from(args.next().context("--work-dir requires value")?);
        } else if let Some(v) = arg.to_str().and_then(|s| s.strip_prefix("--launch=")) {
            launch = v != "false";
        } else if let Some(v) = arg.to_str().and_then(|s| s.strip_prefix("--app-dir=")) {
            app_dir = PathBuf::from(v);
        } else if let Some(v) = arg.to_str().and_then(|s| s.strip_prefix("--work-dir=")) {
            work_dir = PathBuf::from(v);
        }
    }

    Ok(Args {
        wait_pid,
        launch,
        app_dir,
        work_dir,
    })
}

struct ProgressWindow(Sender<()>);

impl ProgressWindow {
    fn spawn() -> Self {
        let (close_tx, close_rx) = mpsc::channel();
        let (ready_tx, ready_rx) = mpsc::channel();
        std::thread::spawn(move || unsafe {
            let title: Vec<u16> = "Photonix Update"
                .encode_utf16()
                .chain(std::iter::once(0))
                .collect();
            let body: Vec<u16> = "Installing update…"
                .encode_utf16()
                .chain(std::iter::once(0))
                .collect();
            let hwnd = CreateWindowExW(
                WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
                windows::core::w!("STATIC"),
                windows::core::PCWSTR(body.as_ptr()),
                WS_POPUP | WS_VISIBLE,
                120,
                120,
                360,
                72,
                None,
                None,
                None,
                None,
            )
            .unwrap_or(HWND::default());
            let _ = ready_tx.send(());
            loop {
                if close_rx.try_recv().is_ok() {
                    if !hwnd.0.is_null() {
                        let _ = PostMessageW(hwnd, WM_CLOSE, WPARAM(0), LPARAM(0));
                        let _ = DestroyWindow(hwnd);
                    }
                    break;
                }
                let mut msg = MSG::default();
                while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).into() {
                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
                std::thread::sleep(Duration::from_millis(30));
            }
            let _ = title;
        });
        let _ = ready_rx.recv_timeout(Duration::from_secs(2));
        Self(close_tx)
    }
}

impl Drop for ProgressWindow {
    fn drop(&mut self) {
        let _ = self.0.send(());
    }
}

struct LogWriter {
    path: PathBuf,
}

impl LogWriter {
    fn open(app_dir: &Path) -> Result<Self> {
        let log_dir = log_dir_for_app(app_dir);
        std::fs::create_dir_all(&log_dir)?;
        Ok(Self {
            path: log_dir.join("update-helper.log"),
        })
    }

    fn line(&mut self, msg: &str) -> Result<()> {
        let mut file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.path)?;
        let now = chrono_lite_timestamp();
        writeln!(file, "[{now}] {msg}")?;
        Ok(())
    }
}

fn chrono_lite_timestamp() -> String {
    use std::time::SystemTime;
    let dur = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .unwrap_or_default();
    format!("{}", dur.as_secs())
}

fn wait_for_process(pid: u32, timeout: Duration) -> Result<()> {
    unsafe {
        let handle: HANDLE = OpenProcess(PROCESS_SYNCHRONIZE, false, pid)?;
        if handle.is_invalid() {
            anyhow::bail!("OpenProcess failed for pid {pid}");
        }
        let start = Instant::now();
        loop {
            let wait = WaitForSingleObject(handle, 250);
            if wait == WAIT_OBJECT_0 {
                CloseHandle(handle)?;
                return Ok(());
            }
            if start.elapsed() > timeout {
                CloseHandle(handle)?;
                anyhow::bail!("timed out waiting for pid {pid}");
            }
        }
    }
}

fn wait_for_single_instance_release(log: &mut LogWriter, timeout: Duration) -> Result<()> {
    let user = std::env::var("USERNAME").unwrap_or_else(|_| "default".into());
    let pipe = format!(r"\\.\pipe\photonix-single-instance-{}", user);
    let pipe_u16: Vec<u16> = pipe.encode_utf16().chain(std::iter::once(0)).collect();
    let start = Instant::now();
    loop {
        if !pipe_server_alive(&pipe_u16) {
            log.line("single-instance pipe released")?;
            return Ok(());
        }
        if start.elapsed() > timeout {
            log.line("single-instance wait timed out; continuing")?;
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

fn pipe_server_alive(pipe_name: &[u16]) -> bool {
    #[link(name = "kernel32")]
    extern "system" {
        fn WaitNamedPipeW(lpNamedPipeName: *const u16, nTimeOut: u32) -> i32;
    }
    unsafe { WaitNamedPipeW(pipe_name.as_ptr(), 50) != 0 }
}

fn restart_manager_shutdown(app_dir: &Path, log: &mut LogWriter) -> Result<()> {
    let exe = app_dir.join("photonix.exe");
    if !exe.is_file() {
        return Ok(());
    }

    unsafe {
        let mut session_key = [0u16; CCH_RM_SESSION_KEY as usize + 1];
        let mut session_handle = 0u32;
        let start = RmStartSession(&mut session_handle, 0, PWSTR(session_key.as_mut_ptr()));
        if start != ERROR_SUCCESS {
            log.line(&format!("RmStartSession failed: {start:?}"))?;
            return Ok(());
        }

        let exe_wide: Vec<u16> = exe
            .as_os_str()
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        let files = [windows::core::PCWSTR(exe_wide.as_ptr())];
        let register = RmRegisterResources(session_handle, Some(&files), None, None);
        if register != ERROR_SUCCESS {
            log.line(&format!("RmRegisterResources failed: {register:?}"))?;
            let _ = RmEndSession(session_handle);
            return Ok(());
        }

        log_restart_manager_apps(session_handle, log)?;

        let graceful = RmShutdown(session_handle, 0, None);
        log.line(&format!("RmShutdown graceful: {graceful:?}"))?;
        if graceful != ERROR_SUCCESS {
            let forced = RmShutdown(session_handle, RmForceShutdown.0 as u32, None);
            log.line(&format!("RmShutdown forced: {forced:?}"))?;
        }
        let _ = RmEndSession(session_handle);
    }

    Ok(())
}

fn log_restart_manager_apps(session_handle: u32, log: &mut LogWriter) -> Result<()> {
    unsafe {
        let mut needed = 0u32;
        let mut count = 0u32;
        let mut reboot_reasons = 0u32;
        let first = RmGetList(
            session_handle,
            &mut needed,
            &mut count,
            None,
            &mut reboot_reasons,
        );
        if first != ERROR_SUCCESS || needed == 0 {
            log.line(&format!("RmGetList probe: {first:?}, needed={needed}"))?;
            return Ok(());
        }

        let mut apps = vec![RM_PROCESS_INFO::default(); needed as usize];
        count = needed;
        let second = RmGetList(
            session_handle,
            &mut needed,
            &mut count,
            Some(apps.as_mut_ptr()),
            &mut reboot_reasons,
        );
        if second != ERROR_SUCCESS {
            log.line(&format!("RmGetList failed: {second:?}"))?;
            return Ok(());
        }

        apps.truncate(count as usize);
        if apps.is_empty() {
            log.line("RmGetList: no affected applications")?;
            return Ok(());
        }

        for app in apps {
            let name = String::from_utf16_lossy(
                &app.strAppName
                    .iter()
                    .take_while(|&&ch| ch != 0)
                    .copied()
                    .collect::<Vec<_>>(),
            );
            log.line(&format!(
                "RmGetList affected app: {name} (pid {})",
                app.Process.dwProcessId
            ))?;
        }
    }

    Ok(())
}

fn swap_portable_tree(app_dir: &Path, install_dir: &Path, log: &mut LogWriter) -> Result<()> {
    let old_dir = app_dir.join(".photonix-old");
    if old_dir.exists() {
        std::fs::remove_dir_all(&old_dir)?;
    }
    std::fs::create_dir_all(&old_dir)?;

    let mut backups: Vec<(PathBuf, PathBuf)> = Vec::new();
    let result = (|| -> Result<()> {
        for entry in std::fs::read_dir(install_dir)? {
            let entry = entry?;
            let name = entry.file_name();
            let name_str = name.to_string_lossy();
            if name_str == "data" {
                continue;
            }
            let src = entry.path();
            let dst = app_dir.join(&name);
            if (name_str == "themes" || name_str == "locales") && src.is_dir() && dst.is_dir() {
                merge_dir_all(&src, &dst)?;
                log.line(&format!("merged {}", name_str))?;
                continue;
            }
            if dst.exists() {
                let backup = old_dir.join(&name);
                backup_existing(&dst, &backup)?;
                backups.push((backup, dst.clone()));
            }
            if src.is_dir() {
                copy_dir_all(&src, &dst)?;
            } else {
                if let Some(parent) = dst.parent() {
                    std::fs::create_dir_all(parent)?;
                }
                std::fs::copy(&src, &dst)?;
            }
            log.line(&format!("installed {}", name_str))?;
        }
        anyhow::ensure!(
            app_dir.join("photonix.exe").exists(),
            "photonix.exe missing after swap"
        );
        Ok(())
    })();

    if let Err(err) = result {
        log.line("rolling back failed swap")?;
        for (backup, dst) in backups.into_iter().rev() {
            restore_backup(&backup, &dst);
        }
        return Err(err);
    }
    Ok(())
}

fn backup_existing(dst: &Path, backup: &Path) -> Result<()> {
    if dst.is_dir() {
        if backup.exists() {
            std::fs::remove_dir_all(backup)?;
        }
        std::fs::rename(dst, backup)?;
    } else {
        if backup.exists() {
            std::fs::remove_file(backup)?;
        }
        std::fs::rename(dst, backup)?;
    }
    Ok(())
}

fn restore_backup(backup: &Path, dst: &Path) {
    if !backup.exists() {
        return;
    }
    if dst.exists() {
        if dst.is_dir() {
            let _ = std::fs::remove_dir_all(dst);
        } else {
            let _ = std::fs::remove_file(dst);
        }
    }
    let _ = std::fs::rename(backup, dst);
}

fn merge_dir_all(src: &Path, dst: &Path) -> Result<()> {
    std::fs::create_dir_all(dst)?;
    for entry in std::fs::read_dir(src)? {
        let entry = entry?;
        let ty = entry.file_type()?;
        let from = entry.path();
        let to = dst.join(entry.file_name());
        if ty.is_dir() {
            merge_dir_all(&from, &to)?;
        } else {
            if let Some(parent) = to.parent() {
                std::fs::create_dir_all(parent)?;
            }
            std::fs::copy(&from, &to)?;
        }
    }
    Ok(())
}

fn copy_dir_all(src: &Path, dst: &Path) -> Result<()> {
    std::fs::create_dir_all(dst)?;
    for entry in std::fs::read_dir(src)? {
        let entry = entry?;
        let ty = entry.file_type()?;
        let from = entry.path();
        let to = dst.join(entry.file_name());
        if ty.is_dir() {
            copy_dir_all(&from, &to)?;
        } else {
            std::fs::copy(&from, &to)?;
        }
    }
    Ok(())
}

fn cleanup_dir(path: &Path) -> Result<()> {
    if path.exists() {
        std::fs::remove_dir_all(path).ok();
    }
    Ok(())
}

#[derive(Serialize, Deserialize)]
struct PendingNotify {
    version: String,
    #[serde(default)]
    notes_url: Option<String>,
}

fn write_pending_notify(app_dir: &Path, work_dir: &Path) -> Result<()> {
    let version = std::fs::read_to_string(work_dir.join("pending.flag"))
        .unwrap_or_default()
        .trim()
        .to_string();
    let notes_url = std::fs::read_to_string(work_dir.join("notes_url.txt"))
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    let payload = PendingNotify { version, notes_url };
    let kvp_dir = kvp_dir_for_app(app_dir);
    std::fs::create_dir_all(&kvp_dir)?;
    std::fs::write(
        kvp_dir.join("update-pending-notify.json"),
        serde_json::to_vec(&payload)?,
    )?;
    Ok(())
}

fn sync_uninstall_display_version(new_version: &str, log: &mut LogWriter) {
    unsafe {
        let subkey: Vec<u16> = "Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\Photonix"
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect();
        let mut hkey = HKEY::default();
        let res = RegOpenKeyExW(
            HKEY_CURRENT_USER,
            windows::core::PCWSTR(subkey.as_ptr()),
            0,
            KEY_SET_VALUE,
            &mut hkey,
        );
        if res != ERROR_SUCCESS {
            let _ = log.line("uninstall registry key not found (portable mode or not installed via NSIS)");
            return;
        }

        let ver_u16: Vec<u16> = new_version
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect();
        let val_name: Vec<u16> = "DisplayVersion"
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect();

        let slice = std::slice::from_raw_parts(
            ver_u16.as_ptr() as *const u8,
            ver_u16.len() * std::mem::size_of::<u16>(),
        );
        let set_res = RegSetValueExW(
            hkey,
            windows::core::PCWSTR(val_name.as_ptr()),
            0,
            REG_SZ,
            Some(slice),
        );
        if set_res == ERROR_SUCCESS {
            let _ = log.line(&format!("updated registry DisplayVersion to {new_version}"));
        } else {
            let _ = log.line(&format!("failed to update DisplayVersion: {set_res:?}"));
        }

        let date_name: Vec<u16> = "InstallDate"
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect();
        let today = chrono_lite_date();
        let date_u16: Vec<u16> = today.encode_utf16().chain(std::iter::once(0)).collect();
        let date_slice = std::slice::from_raw_parts(
            date_u16.as_ptr() as *const u8,
            date_u16.len() * std::mem::size_of::<u16>(),
        );
        let _ = RegSetValueExW(
            hkey,
            windows::core::PCWSTR(date_name.as_ptr()),
            0,
            REG_SZ,
            Some(date_slice),
        );

        let _ = RegCloseKey(hkey);
    }
}

fn chrono_lite_date() -> String {
    use std::time::SystemTime;
    let secs = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    let mut days = (secs / 86400) as i64;
    days += 719468;
    let era = if days >= 0 { days } else { days - 146096 } / 146097;
    let doe = (days - era * 146097) as u32;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    format!("{y:04}{m:02}{d:02}")
}

fn is_windows_app_tree(app_dir: &Path) -> bool {
    app_dir.join("photonix.exe").is_file() && app_dir.join("photonix-update-helper.exe").is_file()
}

fn kvp_dir_for_app(app_dir: &Path) -> PathBuf {
    if is_windows_app_tree(app_dir) {
        app_dir.join("data")
    } else {
        dirs::config_dir()
            .map(|d| d.join("Photonix"))
            .unwrap_or_else(|| app_dir.join("data"))
    }
}

fn log_dir_for_app(app_dir: &Path) -> PathBuf {
    if is_windows_app_tree(app_dir) {
        app_dir.join("data").join("logs")
    } else {
        dirs::data_local_dir()
            .map(|d| d.join("Photonix").join("logs"))
            .unwrap_or_else(|| app_dir.join("data").join("logs"))
    }
}

fn clear_work_session_flags(work_dir: &Path) {
    let _ = std::fs::remove_file(work_dir.join("helper-spawned.flag"));
    if let Ok(entries) = std::fs::read_dir(work_dir) {
        for entry in entries.flatten() {
            if !entry.file_type().map(|t| t.is_file()).unwrap_or(false) {
                continue;
            }
            let name = entry.file_name();
            let name_str = name.to_string_lossy();
            if name_str.starts_with("helper-run") && name_str.ends_with(".exe") {
                let _ = std::fs::remove_file(entry.path());
            }
        }
    }
}

fn show_message(title: &str, body: &str, error: bool) {
    let title: Vec<u16> = title.encode_utf16().chain(std::iter::once(0)).collect();
    let body: Vec<u16> = body.encode_utf16().chain(std::iter::once(0)).collect();
    unsafe {
        let _ = MessageBoxW(
            None,
            windows::core::PCWSTR(body.as_ptr()),
            windows::core::PCWSTR(title.as_ptr()),
            if error {
                MB_OK | MB_ICONERROR | MB_TOPMOST
            } else {
                MB_OK | MB_TOPMOST
            },
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_launch_flag() {
        assert!(
            parse_args(["--launch", "true"].into_iter().map(OsString::from))
                .unwrap()
                .launch
        );
        assert!(
            !parse_args(["--launch", "false"].into_iter().map(OsString::from))
                .unwrap()
                .launch
        );
        assert!(
            !parse_args(["--launch=false"].into_iter().map(OsString::from))
                .unwrap()
                .launch
        );
    }

    #[test]
    fn write_pending_notify_uses_app_data_without_portable_env() {
        let root = tempfile::tempdir().unwrap();
        let app = root.path().join("app");
        let work = root.path().join("work");
        std::fs::create_dir_all(&app).unwrap();
        std::fs::write(app.join("photonix.exe"), b"x").unwrap();
        std::fs::write(app.join("photonix-update-helper.exe"), b"h").unwrap();
        std::fs::create_dir_all(&work).unwrap();
        std::fs::write(work.join("pending.flag"), b"1.2.3").unwrap();
        write_pending_notify(&app, &work).unwrap();
        assert!(app.join("data/update-pending-notify.json").is_file());
    }

    #[test]
    fn parse_app_and_work_dirs() {
        let args = parse_args(
            [
                "--app-dir=C:\\app",
                "--work-dir=C:\\app\\.photonix-update",
                "--launch=false",
            ]
            .into_iter()
            .map(OsString::from),
        )
        .unwrap();
        assert_eq!(args.app_dir, PathBuf::from(r"C:\app"));
        assert_eq!(args.work_dir, PathBuf::from(r"C:\app\.photonix-update"));
        assert!(!args.launch);
    }
}
