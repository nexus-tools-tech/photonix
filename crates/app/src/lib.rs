mod actions;
mod agent_doc_bridge;
mod agent_host;
mod agent_permissions;
mod agent_runner;
mod agent_scope_confirm;
mod agent_session_store;
mod agent_workspace;
pub mod ai_config;
mod ai_confirm;
pub mod ai_help_dialog;
mod ai_style;
mod assets;
pub mod async_util;
pub mod backup_store;
mod bottom_panel;
mod caret;
mod chat_panel;
pub mod chrome;
mod chrome_entities;
pub mod color_util;
pub mod command_palette;
mod completion_pack;
pub mod design;
mod documents;
pub mod editor;
mod export;
mod file_dialog;
mod file_tree;
mod file_watch;
pub mod fs_io;
pub mod gpui_sla;
pub mod host;
pub mod icons;
mod idle_guard;
mod idle_scheduler;
mod idle_typing_pause;
mod inline_input;
mod keymap;
pub mod keystroke_path;
mod locale_ui;
mod lsp_format;
mod lsp_panel;
mod macro_rec;
pub mod markdown;
mod menu_bar;
pub mod navigation;
mod outline;
mod pdf_export;
pub mod pdf_view;
pub mod image_view;
pub mod perf_counters;
mod permission_prompt;
pub mod platform;
mod plugin_bridge;
mod preview;
mod preview_select;
pub mod process_mem;
mod prompt;
pub mod root;
mod root_invalidation;
pub mod root_wake;
mod scroll_panel;
mod scrollbar;
pub mod search;
pub mod session_store;
pub mod settings_panel;
pub mod settings_ui;
mod sidebar;
pub mod single_instance;
mod snippets;
mod spike_sample;
pub mod startup_prefetch;
pub mod startup_timing;
mod status_bar;

#[cfg(target_os = "windows")]
pub fn prewarm_windows_startup() {
    gpui::prewarm_windows_startup();
}
pub mod subscription;
mod subtitle_panel;
mod tail_follow;
mod templates;
mod text_prompt;
mod text_util;
pub mod theme_manager;
pub mod ui;
mod update_service;
mod update_ui;
mod virtual_list;
mod welcome;

pub use ai_config::completion_from_user;
pub use completion_pack::{
    build_completion_pack, completion_length_tier, style_suffix_for_completion,
};
pub use editor::{
    consume_ghost_pending, line_height_for_scale, register_editor_bindings, EditorContextMenu,
    EditorView, FileScale, HUGE_FILE_LINE_THRESHOLD, LARGE_FILE_LINE_THRESHOLD,
};
use gpui::{point, px, size, App, AppContext, Application, Bounds, WindowBounds, WindowOptions};
use photonix_settings::load_user_settings;
use photonix_syntax::load_custom_languages;
use photonix_theme::ThemeId;

pub(crate) fn system_prefers_dark() -> bool {
    #[cfg(windows)]
    {
        #[link(name = "advapi32")]
        extern "system" {
            fn RegOpenKeyExW(
                hKey: isize,
                lpSubKey: *const u16,
                ulOptions: u32,
                samDesired: u32,
                phkResult: *mut isize,
            ) -> i32;
            fn RegQueryValueExW(
                hKey: isize,
                lpValueName: *const u16,
                lpReserved: *mut u32,
                lpType: *mut u32,
                lpData: *mut u8,
                lpcbData: *mut u32,
            ) -> i32;
            fn RegCloseKey(hKey: isize) -> i32;
        }

        const HKEY_CURRENT_USER: isize = -2147483647i32 as isize; // 0x80000001
        const KEY_QUERY_VALUE: u32 = 0x0001;

        let subkey: Vec<u16> =
            "Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize\0"
                .encode_utf16()
                .collect();
        let val_name: Vec<u16> = "AppsUseLightTheme\0".encode_utf16().collect();

        unsafe {
            let mut hkey: isize = 0;
            if RegOpenKeyExW(
                HKEY_CURRENT_USER,
                subkey.as_ptr(),
                0,
                KEY_QUERY_VALUE,
                &mut hkey,
            ) == 0
            {
                let mut val: u32 = 0;
                let mut val_size: u32 = std::mem::size_of::<u32>() as u32;
                let mut val_type: u32 = 0;
                let ret = RegQueryValueExW(
                    hkey,
                    val_name.as_ptr(),
                    std::ptr::null_mut(),
                    &mut val_type,
                    &mut val as *mut u32 as *mut u8,
                    &mut val_size,
                );
                RegCloseKey(hkey);
                if ret == 0 {
                    return val == 0;
                }
            }
        }
    }
    #[cfg(target_os = "macos")]
    {
        use std::process::Command;
        if let Ok(out) = Command::new("defaults")
            .args(["read", "-g", "AppleInterfaceStyle"])
            .output()
        {
            let text = String::from_utf8_lossy(&out.stdout);
            return text.trim() == "Dark";
        }
        return false;
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        use std::process::Command;
        if let Ok(out) = Command::new("gsettings")
            .args(["get", "org.gnome.desktop.interface", "color-scheme"])
            .output()
        {
            let text = String::from_utf8_lossy(&out.stdout);
            if text.contains("dark") {
                return true;
            }
        }
        if let Ok(out) = Command::new("gsettings")
            .args(["get", "org.gnome.desktop.interface", "gtk-theme"])
            .output()
        {
            let text = String::from_utf8_lossy(&out.stdout).to_ascii_lowercase();
            return text.contains("dark");
        }
    }
    true
}

pub fn apply_workspace_theme_overlay(overlay: &photonix_workspace::WorkspaceThemeOverlay) {
    let _ = ui::UiManager::apply_workspace_overlay(overlay);
}

/// Load settings, i18n, and theme without starting GPUI (for benches and tests).
pub fn prepare_startup() -> (photonix_settings::UserSettings, ThemeId) {
    let user = load_user_settings();
    photonix_i18n::init_from_setting(&user.locale);
    let theme = ui::UiManager::apply_or_fallback(&user);
    (user, theme)
}

fn preload_syntax_packs() {
    let _ = std::thread::Builder::new()
        .name("photonix-syntax-preload".into())
        .spawn(|| {
            load_custom_languages();
            if let Some(dir) = photonix_settings::user_config_dir() {
                photonix_syntax::load_user_grammars(&dir);
            }
        });
}

pub fn run() {
    run_with_host(
        std::sync::Arc::new(photonix_host_api::OssHost),
        None,
    );
}

pub fn run_with_host(
    host: std::sync::Arc<dyn photonix_host_api::HostExtension>,
    ui_bridge: Option<std::sync::Arc<dyn host::AppHostUiBridge>>,
) {
    host::set_app_host(std::sync::Arc::clone(&host));
    if let Some(bridge) = ui_bridge {
        host::set_app_ui_bridge(bridge);
    }
    let startup_host = std::sync::Arc::clone(&host);
    std::thread::spawn(move || {
        let _ = &*crate::icons::APP_ICON_RENDER;
        startup_host.on_startup();
    });
    preload_syntax_packs();
    let (_user, _theme) = prepare_startup();
    async_util::init();

    Application::new()
        .with_assets(assets::AppAssetSource)
        .run(|cx: &mut App| {
            cx.on_window_closed(|cx| {
                if cx.windows().is_empty() {
                    cx.quit();
                }
            })
            .detach();

            let preset = keymap::KeymapPreset::parse(&load_user_settings().keymap);
            keymap::register_all_bindings(cx, preset);
            let session = session_store::load_app_session();
            let default_bounds = Bounds::centered(
                None,
                size(ui::window_default_w(), ui::window_default_h()),
                cx,
            );
            let window_bounds = if session.window.maximized {
                WindowBounds::Maximized(default_bounds)
            } else {
                WindowBounds::Windowed(Bounds {
                    origin: point(px(session.window.x), px(session.window.y)),
                    size: size(px(session.window.width), px(session.window.height)),
                })
            };
            cx.open_window(
                WindowOptions {
                    window_bounds: Some(window_bounds),
                    titlebar: Some(gpui::TitlebarOptions {
                        title: Some(photonix_i18n::t("app.title").into()),
                        appears_transparent: true,
                        ..Default::default()
                    }),
                    ..Default::default()
                },
                move |window, cx| {
                    crate::platform::set_window_icon(window);
                    cx.new(|cx| root::RootView::new(session, cx))
                },
            )
            .expect("open window");
            crate::startup_timing::mark_window_created();
            cx.activate(true);
        });
}

pub fn toggle_theme() {
    let _ = ui::UiManager::quick_cycle_appearance();
}

pub fn set_appearance_mode(appearance: &str) {
    let _ = ui::UiManager::set_appearance(appearance);
}

pub fn apply_theme_from_draft(user: &photonix_settings::UserSettings) {
    let _ = ui::UiManager::apply_from_settings_fanout(user, false);
}

pub fn apply_theme_from_user_settings() {
    let user = load_user_settings();
    let _ = ui::UiManager::apply_from_settings_fanout(&user, false);
}

pub fn persist_and_apply_locale(setting: &str) {
    locale_ui::persist_locale_setting(setting);
}

pub fn apply_locale_setting(setting: &str) {
    locale_ui::apply_locale_setting(setting);
}

pub fn theme_label() -> String {
    let user = load_user_settings();
    theme_manager::theme_status_label(&user)
}

pub fn locale_label() -> String {
    locale_ui::active_locale_label()
}
