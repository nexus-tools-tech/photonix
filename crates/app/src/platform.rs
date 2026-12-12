//! Platform helpers (open folder, terminal, window pin).

use std::path::Path;

pub fn open_url(url: &str) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        // `cmd /C start URL` splits on `&`. Quote the whole URL so session_id, app,
        // and api_url all reach the browser.
        let escaped = url.replace('"', "");
        let cmdline = format!("start \"\" \"{escaped}\"");
        let _ = std::process::Command::new("cmd")
            .raw_arg("/C")
            .raw_arg(&cmdline)
            .creation_flags(CREATE_NO_WINDOW)
            .spawn();
    }
    #[cfg(target_os = "macos")]
    {
        let _ = std::process::Command::new("open").arg(url).spawn();
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let _ = std::process::Command::new("xdg-open").arg(url).spawn();
    }
}

pub fn open_folder(path: &Path) {
    #[cfg(windows)]
    {
        let _ = std::process::Command::new("explorer").arg(path).spawn();
    }
    #[cfg(target_os = "macos")]
    {
        let _ = std::process::Command::new("open").arg(path).spawn();
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let _ = std::process::Command::new("xdg-open").arg(path).spawn();
    }
}

pub fn open_terminal_in(path: &Path) {
    #[cfg(windows)]
    {
        let dir = path.to_string_lossy();
        let _ = std::process::Command::new("wt")
            .args(["-d", &dir])
            .spawn()
            .or_else(|_| {
                std::process::Command::new("cmd")
                    .args(["/C", "start", "cmd", "/K", &format!("cd /d {dir}")])
                    .spawn()
            });
    }
    #[cfg(target_os = "macos")]
    {
        let _ = std::process::Command::new("open")
            .args(["-a", "Terminal", path])
            .spawn()
            .or_else(|_| std::process::Command::new("open").arg(path).spawn());
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        for term in [
            "x-terminal-emulator",
            "gnome-terminal",
            "konsole",
            "xfce4-terminal",
        ] {
            if std::process::Command::new(term)
                .arg("--working-directory")
                .arg(path)
                .spawn()
                .is_ok()
            {
                return;
            }
        }
        let _ = std::process::Command::new("xdg-open").arg(path).spawn();
    }
}

/// Apply the embedded executable icon to the window (taskbar + Alt+Tab).
pub fn set_window_icon(window: &gpui::Window) {
    #[cfg(windows)]
    {
        use raw_window_handle::{HasWindowHandle, RawWindowHandle};
        if let Ok(handle) = HasWindowHandle::window_handle(window) {
            if let RawWindowHandle::Win32(win) = handle.as_raw() {
                let hwnd = win.hwnd.get() as *mut std::ffi::c_void;
                set_win32_window_icon(hwnd);
            }
        }
    }
}

pub fn set_window_always_on_top(window: &gpui::Window, on_top: bool) {
    #[cfg(windows)]
    {
        use raw_window_handle::{HasWindowHandle, RawWindowHandle};
        if let Ok(handle) = HasWindowHandle::window_handle(window) {
            if let RawWindowHandle::Win32(win) = handle.as_raw() {
                let hwnd = win.hwnd.get() as *mut std::ffi::c_void;
                set_win32_topmost(hwnd, on_top);
            }
        }
    }
    #[cfg(target_os = "macos")]
    {
        use raw_window_handle::{HasWindowHandle, RawWindowHandle};
        if let Ok(handle) = HasWindowHandle::window_handle(window) {
            if let RawWindowHandle::AppKit(appkit) = handle.as_raw() {
                set_macos_floating(appkit.ns_view.as_ptr(), on_top);
            }
        }
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        use raw_window_handle::{HasDisplayHandle, HasWindowHandle, RawDisplayHandle, RawWindowHandle};
        if let Ok(handle) = HasWindowHandle::window_handle(window) {
            // raw-window-handle 0.6: XlibWindowHandle carries only the XID
            // (`window: c_ulong`); the Display connection lives on the separate
            // RawDisplayHandle::Xlib. XID is 32-bit, hence the `as u32` cast.
            let display_ptr = HasDisplayHandle::display_handle(window)
                .ok()
                .and_then(|dh| match dh.as_raw() {
                    RawDisplayHandle::Xlib(xlib_display) => xlib_display.display.map(|d| d.as_ptr()),
                    _ => None,
                });
            match (handle.as_raw(), display_ptr) {
                (RawWindowHandle::Xlib(xlib), Some(display)) => {
                    set_x11_above(display, xlib.window as u32, on_top);
                }
                _ => {
                    let flag = if on_top { "add" } else { "remove" };
                    let _ = std::process::Command::new("wmctrl")
                        .args(["-r", ":ACTIVE:", "-b", &format!("{flag},above")])
                        .spawn();
                }
            }
        }
    }
}

#[cfg(target_os = "macos")]
fn set_macos_floating(ns_view: *mut std::ffi::c_void, on_top: bool) {
    use objc::runtime::Object;
    use objc::{msg_send, sel, sel_impl};
    unsafe {
        let view = ns_view as *mut Object;
        let window: *mut Object = msg_send![view, window];
        if !window.is_null() {
            let level: i64 = if on_top { 3 } else { 0 };
            let _: () = msg_send![window, setLevel: level];
        }
    }
}

#[cfg(all(unix, not(target_os = "macos")))]
fn set_x11_above(display: *mut std::ffi::c_void, window: u32, on_top: bool) {
    #[link(name = "X11")]
    extern "C" {
        fn XRaiseWindow(display: *mut std::ffi::c_void, window: u32);
        fn XFlush(display: *mut std::ffi::c_void);
    }
    unsafe {
        if on_top {
            XRaiseWindow(display, window);
            XFlush(display);
        }
    }
}

#[cfg(windows)]
fn set_win32_window_icon(hwnd: *mut std::ffi::c_void) {
    #[link(name = "user32")]
    extern "system" {
        fn SendMessageW(
            hWnd: *mut std::ffi::c_void,
            Msg: u32,
            wParam: usize,
            lParam: isize,
        ) -> isize;
    }
    #[link(name = "user32")]
    extern "system" {
        fn LoadImageW(
            hInst: *mut std::ffi::c_void,
            name: *const u16,
            type_: u32,
            cx: i32,
            cy: i32,
            fuLoad: u32,
        ) -> *mut std::ffi::c_void;
    }
    #[link(name = "kernel32")]
    extern "system" {
        fn GetModuleHandleW(lpModuleName: *const u16) -> *mut std::ffi::c_void;
    }

    const WM_SETICON: u32 = 0x0080;
    const ICON_BIG: usize = 1;
    const ICON_SMALL: usize = 0;
    const IMAGE_ICON: u32 = 1;
    const LR_SHARED: u32 = 0x8000;

    unsafe {
        let module = GetModuleHandleW(std::ptr::null());
        if module.is_null() {
            return;
        }
        // Win32 `LoadImageW` expects integer resource IDs cast to pointer (MAKEINTRESOURCE).
        #[allow(clippy::manual_dangling_ptr)]
        let resource_id = 1usize as *const u16;
        let big = LoadImageW(module, resource_id, IMAGE_ICON, 32, 32, LR_SHARED);
        let small = LoadImageW(module, resource_id, IMAGE_ICON, 16, 16, LR_SHARED);
        if !big.is_null() {
            SendMessageW(hwnd, WM_SETICON, ICON_BIG, big as isize);
        }
        if !small.is_null() {
            SendMessageW(hwnd, WM_SETICON, ICON_SMALL, small as isize);
        }
    }
}

#[cfg(windows)]
fn set_win32_topmost(hwnd: *mut std::ffi::c_void, on_top: bool) {
    #[link(name = "user32")]
    extern "system" {
        fn SetWindowPos(
            hWnd: *mut std::ffi::c_void,
            hWndInsertAfter: *mut std::ffi::c_void,
            X: i32,
            Y: i32,
            cx: i32,
            cy: i32,
            uFlags: u32,
        ) -> i32;
    }
    const HWND_TOPMOST: *mut std::ffi::c_void = -1isize as *mut _;
    const HWND_NOTOPMOST: *mut std::ffi::c_void = -2isize as *mut _;
    const SWP_NOMOVE: u32 = 0x0002;
    const SWP_NOSIZE: u32 = 0x0001;
    unsafe {
        SetWindowPos(
            hwnd,
            if on_top { HWND_TOPMOST } else { HWND_NOTOPMOST },
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE,
        );
    }
}
