//! Shared spacing, radius, and size constants for UI layout.
//! Values resolve from the active theme metrics via [`crate::ui::metrics`].

use gpui::{px, Font, Pixels, SharedString};

pub mod spacing {
    use super::*;

    pub fn xs() -> Pixels {
        crate::ui::metrics::space_xs()
    }
    pub fn sm() -> Pixels {
        crate::ui::metrics::space_sm()
    }
    pub fn md() -> Pixels {
        crate::ui::metrics::space_md()
    }
    pub fn lg() -> Pixels {
        crate::ui::metrics::space_lg()
    }
    pub fn xl() -> Pixels {
        crate::ui::metrics::space_xl()
    }
}

/// Unified semantic color palette. All views and components reference these tokens.
pub mod color {
    use gpui::Hsla;
    use crate::color_util::theme_token;

    pub fn bg_canvas() -> Hsla { theme_token("surface.canvas") }
    pub fn bg_panel() -> Hsla { theme_token("surface.panel") }
    pub fn bg_subtle() -> Hsla { theme_token("surface.subtle") }
    pub fn bg_hover() -> Hsla { theme_token("surface.hover") }
    pub fn bg_selected() -> Hsla { theme_token("surface.selected") }

    pub fn border_subtle() -> Hsla { theme_token("border.subtle") }
    pub fn border_default() -> Hsla { theme_token("border.default") }

    pub fn text_primary() -> Hsla { theme_token("text.primary") }
    pub fn text_secondary() -> Hsla { theme_token("text.secondary") }
    pub fn text_muted() -> Hsla { theme_token("text.muted") }

    pub fn accent_primary() -> Hsla { theme_token("accent.primary") }
}

pub mod radius {
    use super::*;

    pub fn sm() -> Pixels {
        crate::ui::metrics::radius_sm()
    }
    pub fn md() -> Pixels {
        crate::ui::metrics::radius_md()
    }
    pub fn lg() -> Pixels {
        crate::ui::metrics::radius_lg()
    }
    pub fn xl() -> Pixels {
        px(crate::ui::metrics::metrics().radius_lg + 4.)
    }
}

pub mod size {
    use super::*;

    pub fn icon_sm() -> Pixels {
        crate::ui::metrics::icon_sm()
    }
    pub fn icon_md() -> Pixels {
        crate::ui::metrics::icon_md()
    }
    pub fn icon_lg() -> Pixels {
        crate::ui::metrics::icon_lg()
    }
    pub fn toolbar_btn() -> Pixels {
        crate::ui::metrics::toolbar_btn()
    }
    pub fn activity_tab() -> Pixels {
        crate::ui::metrics::activity_w()
    }
    pub fn activity_tab_height() -> Pixels {
        crate::ui::metrics::activity_tab_h()
    }
    pub fn menu_bar_height() -> Pixels {
        px(crate::ui::metrics::menu_bar_height())
    }
    pub fn window_ctrl_width() -> Pixels {
        crate::ui::metrics::window_ctrl_w()
    }
    pub fn chat_send() -> Pixels {
        crate::ui::metrics::chat_send()
    }
    pub fn close_icon() -> Pixels {
        crate::ui::metrics::close_icon()
    }
    pub fn resize_handle() -> Pixels {
        crate::ui::metrics::resize_handle()
    }
    pub fn file_tree_indent() -> Pixels {
        crate::ui::metrics::file_tree_indent()
    }
    pub fn empty_state_icon() -> Pixels {
        crate::ui::metrics::empty_state_icon_size()
    }
    pub fn titlebar_icon() -> Pixels {
        crate::ui::metrics::titlebar_icon_size()
    }
    pub fn tab_scroll_btn_width() -> Pixels {
        crate::ui::metrics::tab_scroll_btn_width()
    }
}

/// System font stacks (GPUI loads platform fonts by family name; no embedded files).
pub mod typography {
    use super::*;

    pub const UI_SANS: &str =
        "'Segoe UI', system-ui, -apple-system, BlinkMacSystemFont, sans-serif";
    pub const EDITOR_MONO: &str =
        "Consolas, 'Cascadia Code', 'Courier New', monospace";

    /// Active theme UI font (falls back to GPUI system token).
    pub fn ui_font_family() -> SharedString {
        crate::ui::style::ui_font_family()
    }

    /// Platform-preferred monospace family for the editor.
    pub fn editor_font_family() -> SharedString {
        let families = &photonix_theme::current().typography.editor_families;
        if let Some(first) = families.first() {
            return first.clone().into();
        }
        platform_editor_font()
    }

    fn platform_editor_font() -> SharedString {
        #[cfg(windows)]
        {
            "Consolas".into()
        }
        #[cfg(target_os = "macos")]
        {
            return "Menlo".into();
        }
        #[cfg(target_os = "linux")]
        {
            return "DejaVu Sans Mono".into();
        }
        #[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
        {
            "monospace".into()
        }
    }

    pub fn editor_font(base: &Font, text_system: &gpui::TextSystem) -> Font {
        crate::ui::style::editor_font(base, text_system)
    }
}
