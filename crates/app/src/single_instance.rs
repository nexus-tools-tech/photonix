//! Single-instance application guard and IPC forwarder.
//!
//! On Windows, uses Named Pipes (\\.\pipe\photonix-single-instance-<user>).
//! On Unix, uses Unix Domain Sockets (/tmp/photonix-<uid>.sock).

use std::path::PathBuf;
use std::sync::OnceLock;
use tokio::sync::mpsc::UnboundedSender;

static IPC_ASYNC_TX: OnceLock<UnboundedSender<Vec<PathBuf>>> = OnceLock::new();
static DEEPLINK_ASYNC_TX: OnceLock<UnboundedSender<String>> = OnceLock::new();

pub fn register_async_ipc_sender(tx: UnboundedSender<Vec<PathBuf>>) {
    let _ = IPC_ASYNC_TX.set(tx);
}

pub fn register_deeplink_sender(tx: UnboundedSender<String>) {
    let _ = DEEPLINK_ASYNC_TX.set(tx);
}

fn dispatch_paths(paths: Vec<PathBuf>) {
    if let Some(tx) = IPC_ASYNC_TX.get() {
        let _ = tx.send(paths);
    }
}

fn dispatch_deeplink(token: String) {
    bring_app_window_to_front();
    if let Some(tx) = DEEPLINK_ASYNC_TX.get() {
        let _ = tx.send(token);
    }
}

pub fn extract_deeplink_from_startup_args() -> Option<String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    extract_deeplink_from_args(&args)
}

pub fn extract_deeplink_from_args(args: &[String]) -> Option<String> {
    args.iter()
        .find_map(|a| { let t = a.trim_matches('"').trim_matches('\'').trim(); crate::host::app_host().accept_deeplink_url(t).then(|| t.to_string()) })
}

fn split_ipc_args(args: Vec<String>) -> (Option<String>, Vec<PathBuf>) {
    for arg in &args {
        let trimmed_arg = arg.trim_matches('"').trim_matches('\'').trim(); if crate::host::app_host().accept_deeplink_url(trimmed_arg) { return (Some(trimmed_arg.to_string()), Vec::new()); }
    }
    let paths = args
        .into_iter()
        .filter(|a| {
            let t = a.trim_matches('"').trim_matches('\'').trim();
            !t.starts_with("photonix://") && !t.starts_with('-') && !t.is_empty()
        })
        .map(clean_arg_to_path)
        .collect();
    (None, paths)
}

// ---------------------------------------------------------------------------
// Windows Implementation (Win32 Named Pipe)
// ---------------------------------------------------------------------------
#[cfg(windows)]
fn pipe_name() -> String {
    let user = std::env::var("USERNAME").unwrap_or_else(|_| "default".into());
    if cfg!(debug_assertions) {
        format!(r"\\.\pipe\photonix-single-instance-dev-{}", user)
    } else {
        format!(r"\\.\pipe\photonix-single-instance-{}", user)
    }
}

#[cfg(windows)]
pub fn try_forward_to_existing(args: &[String]) -> bool {
    #[link(name = "kernel32")]
    extern "system" {
        fn CallNamedPipeW(
            lpNamedPipeName: *const u16,
            lpInBuffer: *const u8,
            nInBufferSize: u32,
            lpOutBuffer: *mut u8,
            nOutBufferSize: u32,
            lpBytesRead: *mut u32,
            nTimeOut: u32,
        ) -> i32;
        fn WaitNamedPipeW(lpNamedPipeName: *const u16, nTimeOut: u32) -> i32;
        fn GetLastError() -> u32;
    }
    #[link(name = "user32")]
    extern "system" {
        fn AllowSetForegroundWindow(dwProcessId: u32) -> i32;
    }

    let pipe_path: Vec<u16> = pipe_name()
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    let payload = match serde_json::to_vec(args) {
        Ok(p) => p,
        Err(_) => return false,
    };
    let mut resp = [0u8; 16];
    let mut bytes_read: u32 = 0;

    const NMPWAIT_NOWAIT: u32 = 0x0000_0001;
    const ERROR_PIPE_BUSY: u32 = 231;

    unsafe {
        // Cold start: if no server exists, WaitNamedPipe(NOWAIT) fails immediately
        // instead of blocking on CallNamedPipe's timeout.
        let ready = WaitNamedPipeW(pipe_path.as_ptr(), NMPWAIT_NOWAIT);
        if ready == 0 && GetLastError() != ERROR_PIPE_BUSY {
            return false;
        }
        let ret = CallNamedPipeW(
            pipe_path.as_ptr(),
            payload.as_ptr(),
            payload.len() as u32,
            resp.as_mut_ptr(),
            resp.len() as u32,
            &mut bytes_read,
            250,
        );
        if ret != 0 {
            const ASFW_ANY: u32 = 0xFFFFFFFF;
            AllowSetForegroundWindow(ASFW_ANY);
            return true;
        }
    }
    false
}

#[cfg(windows)]
pub fn init_server_listener() {
    std::thread::Builder::new()
        .name("photonix-ipc-server".into())
        .spawn(move || {
            #[link(name = "kernel32")]
            extern "system" {
                fn CreateNamedPipeW(
                    lpName: *const u16,
                    dwOpenMode: u32,
                    dwPipeMode: u32,
                    nMaxInstances: u32,
                    nOutBufferSize: u32,
                    nInBufferSize: u32,
                    nDefaultTimeOut: u32,
                    lpSecurityAttributes: *mut std::ffi::c_void,
                ) -> isize;
                fn ConnectNamedPipe(hNamedPipe: isize, lpOverlapped: *mut std::ffi::c_void) -> i32;
                fn DisconnectNamedPipe(hNamedPipe: isize) -> i32;
                fn ReadFile(
                    hFile: isize,
                    lpBuffer: *mut u8,
                    nNumberOfBytesToRead: u32,
                    lpNumberOfBytesRead: *mut u32,
                    lpOverlapped: *mut std::ffi::c_void,
                ) -> i32;
                fn WriteFile(
                    hFile: isize,
                    lpBuffer: *const u8,
                    nNumberOfBytesToWrite: u32,
                    lpNumberOfBytesWritten: *mut u32,
                    lpOverlapped: *mut std::ffi::c_void,
                ) -> i32;
                fn CloseHandle(hObject: isize) -> i32;
                fn GetLastError() -> u32;
            }

            const PIPE_ACCESS_DUPLEX: u32 = 0x00000003;
            const PIPE_TYPE_MESSAGE: u32 = 0x00000004;
            const PIPE_READMODE_MESSAGE: u32 = 0x00000002;
            const PIPE_WAIT: u32 = 0x00000000;
            const INVALID_HANDLE_VALUE: isize = -1;
            const ERROR_PIPE_CONNECTED: u32 = 535;

            let pipe_path: Vec<u16> = pipe_name()
                .encode_utf16()
                .chain(std::iter::once(0))
                .collect();

            loop {
                let hpipe = unsafe {
                    CreateNamedPipeW(
                        pipe_path.as_ptr(),
                        PIPE_ACCESS_DUPLEX,
                        PIPE_TYPE_MESSAGE | PIPE_READMODE_MESSAGE | PIPE_WAIT,
                        1,
                        65536,
                        65536,
                        0,
                        std::ptr::null_mut(),
                    )
                };
                if hpipe == INVALID_HANDLE_VALUE {
                    std::thread::sleep(std::time::Duration::from_millis(500));
                    continue;
                }

                let connected = unsafe { ConnectNamedPipe(hpipe, std::ptr::null_mut()) };
                if connected != 0 || unsafe { GetLastError() } == ERROR_PIPE_CONNECTED {
                    let mut buf = vec![0u8; 65536];
                    let mut bytes_read = 0u32;
                    let read_ok = unsafe {
                        ReadFile(
                            hpipe,
                            buf.as_mut_ptr(),
                            buf.len() as u32,
                            &mut bytes_read,
                            std::ptr::null_mut(),
                        )
                    };
                    if read_ok != 0 && bytes_read > 0 {
                        buf.truncate(bytes_read as usize);
                        if let Ok(args) = serde_json::from_slice::<Vec<String>>(&buf) {
                            let (deeplink, paths) = split_ipc_args(args);
                            if let Some(token) = deeplink {
                                dispatch_deeplink(token);
                            } else if !paths.is_empty() {
                                dispatch_paths(paths);
                            } else {
                                bring_app_window_to_front();
                            }
                        }
                        let ack = b"OK";
                        let mut written = 0u32;
                        unsafe {
                            WriteFile(
                                hpipe,
                                ack.as_ptr(),
                                ack.len() as u32,
                                &mut written,
                                std::ptr::null_mut(),
                            );
                        }
                    }
                }
                unsafe {
                    DisconnectNamedPipe(hpipe);
                    CloseHandle(hpipe);
                }
            }
        })
        .expect("spawn ipc listener");
}

#[cfg(windows)]
pub fn bring_app_window_to_front() {
    #[link(name = "user32")]
    extern "system" {
        fn GetCurrentProcessId() -> u32;
        fn EnumWindows(
            lpEnumFunc: unsafe extern "system" fn(isize, isize) -> i32,
            lParam: isize,
        ) -> i32;
        fn GetWindowThreadProcessId(hWnd: isize, lpdwProcessId: *mut u32) -> u32;
        fn ShowWindow(hWnd: isize, nCmdShow: i32) -> i32;
        fn SetForegroundWindow(hWnd: isize) -> i32;
        fn IsWindowVisible(hWnd: isize) -> i32;
        fn IsIconic(hWnd: isize) -> i32;
    }

    const SW_SHOW: i32 = 5;
    const SW_RESTORE: i32 = 9;

    unsafe extern "system" fn enum_proc(hwnd: isize, lparam: isize) -> i32 {
        let target_pid = lparam as u32;
        let mut pid: u32 = 0;
        GetWindowThreadProcessId(hwnd, &mut pid);
        if pid == target_pid && IsWindowVisible(hwnd) != 0 {
            // SW_RESTORE un-maximizes. Only restore when the window is minimized.
            let cmd = if IsIconic(hwnd) != 0 {
                SW_RESTORE
            } else {
                SW_SHOW
            };
            ShowWindow(hwnd, cmd);
            SetForegroundWindow(hwnd);
            return 0; // stop enumerating
        }
        1
    }

    unsafe {
        let current_pid = GetCurrentProcessId();
        EnumWindows(enum_proc, current_pid as isize);
    }
}

// ---------------------------------------------------------------------------
// Unix Implementation (Unix Domain Socket)
// ---------------------------------------------------------------------------
#[cfg(not(windows))]
fn unix_sock_path() -> PathBuf {
    let uid = unsafe { libc::getuid() };
    if cfg!(debug_assertions) {
        std::env::temp_dir().join(format!("photonix-dev-{}.sock", uid))
    } else {
        std::env::temp_dir().join(format!("photonix-{}.sock", uid))
    }
}

#[cfg(not(windows))]
pub fn try_forward_to_existing(args: &[String]) -> bool {
    use std::io::{Read, Write};
    use std::os::unix::net::UnixStream;
    let sock = unix_sock_path();
    if let Ok(mut stream) = UnixStream::connect(&sock) {
        if let Ok(payload) = serde_json::to_vec(args) {
            if stream.write_all(&payload).is_ok() {
                let mut resp = [0u8; 2];
                let _ = stream.read(&mut resp);
                return true;
            }
        }
    }
    false
}

#[cfg(not(windows))]
pub fn init_server_listener() {
    use std::io::{Read, Write};
    use std::os::unix::net::UnixListener;
    let sock = unix_sock_path();
    let _ = std::fs::remove_file(&sock);
    if let Ok(listener) = UnixListener::bind(&sock) {
        std::thread::Builder::new()
            .name("photonix-ipc-server".into())
            .spawn(move || {
                for stream in listener.incoming().flatten() {
                    let mut s = stream;
                    let mut buf = Vec::new();
                    if s.read_to_end(&mut buf).is_ok() {
                        if let Ok(args) = serde_json::from_slice::<Vec<String>>(&buf) {
                            let (deeplink, paths) = split_ipc_args(args);
                            if let Some(token) = deeplink {
                                dispatch_deeplink(token);
                            } else if !paths.is_empty() {
                                dispatch_paths(paths);
                            } else {
                                bring_app_window_to_front();
                            }
                        }
                    }
                    let _ = s.write_all(b"OK");
                }
            })
            .expect("spawn unix ipc listener");
    }
}

#[cfg(windows)]
pub fn release_single_instance_socket() {}

#[cfg(not(windows))]
pub fn release_single_instance_socket() {
    let sock = unix_sock_path();
    let _ = std::fs::remove_file(sock);
}

#[cfg(target_os = "macos")]
pub fn bring_app_window_to_front() {
    let _ = std::process::Command::new("osascript")
        .args(["-e", "tell application \"Photonix\" to activate"])
        .status();
}

#[cfg(all(unix, not(target_os = "macos")))]
pub fn bring_app_window_to_front() {
    if std::process::Command::new("wmctrl")
        .args(["-xa", "photonix.Photonix"])
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
    {
        return;
    }
    let _ = std::process::Command::new("xdotool")
        .args(["search", "--class", "photonix", "windowactivate"])
        .status();
}

// ---------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------
pub fn clean_arg_to_path(arg: String) -> PathBuf {
    let trimmed = arg.trim_matches('"').trim_matches('\'').trim();
    let raw = PathBuf::from(trimmed);
    if raw.is_absolute() {
        raw
    } else if let Ok(cwd) = std::env::current_dir() {
        cwd.join(&raw)
    } else {
        raw
    }
}
