//! Chrome widgets: tooltip, clicks, and window controls.
//! Visual recipes live in [`crate::ui::style`]; this module re-exports them.

use gpui::{
    div, point, prelude::*, px, Context, InteractiveElement, IntoElement, MouseButton,
    ParentElement, Pixels, Point, Render, StatefulInteractiveElement, Styled, Window,
};

use crate::color_util::theme_token;
use crate::icons::{self, IconName};
use crate::sidebar::SidebarTab;
use crate::ui::style::{
    activity_icon_tile, ai_rail_tile, chat_action_button_shell, chat_icon_action_shell,
    ghost_icon_button_base, titlebar_app_icon_tile, window_control_tile,
};
use photonix_i18n::t;

pub struct TooltipLabel(pub String);

impl Render for TooltipLabel {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        crate::ui::style::tooltip_shell()
            .text_xs()
            .text_color(theme_token("fg.primary"))
            .child(self.0.clone())
    }
}

pub use crate::ui::style::{
    document_tab, file_tree_row, file_tree_row_height, menu_dropdown_item,
    menu_dropdown_item_disabled, menu_dropdown_item_with_shortcut, menu_top_item_state, modal_backdrop, modal_panel,
    panel_close_button, primary_button, statusbar_bg, tab_close_button_visible, tab_dirty_close,
    tab_scroll_button, tool_button, tool_separator,
};

pub fn attach_tooltip(el: gpui::Div, tip: String) -> gpui::Stateful<gpui::Div> {
    let id_key = tip.len();
    el.id(("chrome-tooltip", id_key))
        .tooltip(move |_, cx| cx.new(|_| TooltipLabel(tip.clone())).into())
}

pub fn icon_button(icon: IconName, tooltip: impl Into<String>) -> gpui::Stateful<gpui::Div> {
    let tip = tooltip.into();
    ghost_icon_button_base()
        .cursor_pointer()
        .hover(|s| s.bg(theme_token("button.ghost.hover")))
        .id(("chrome-tooltip", icon as usize))
        .tooltip(move |_, cx| cx.new(|_| TooltipLabel(tip.clone())).into())
        .child(icons::icon(icon))
}

pub fn icon_button_tinted(
    icon: IconName,
    tooltip: impl Into<String>,
    color: gpui::Hsla,
) -> gpui::Stateful<gpui::Div> {
    let tip = tooltip.into();
    ghost_icon_button_base()
        .cursor_pointer()
        .hover(|s| s.bg(theme_token("button.ghost.hover")))
        .id(("chrome-tooltip-tinted", icon as usize))
        .tooltip(move |_, cx| cx.new(|_| TooltipLabel(tip.clone())).into())
        .child(icons::icon_sized(icon, crate::ui::metrics::icon_md(), color))
}

pub fn icon_button_disabled(
    icon: IconName,
    tooltip: impl Into<String>,
) -> gpui::Stateful<gpui::Div> {
    let tip = tooltip.into();
    ghost_icon_button_base()
        .opacity(0.4)
        .cursor_default()
        .id(("chrome-tooltip-disabled", icon as usize))
        .tooltip(move |_, cx| cx.new(|_| TooltipLabel(tip.clone())).into())
        .child(icons::icon_muted(icon))
}

#[allow(dead_code)]
pub fn right_rail_tab(active: bool, tooltip: impl Into<String>) -> gpui::Stateful<gpui::Div> {
    attach_tooltip(ai_rail_tile(active), tooltip.into())
}

pub fn activity_tab(
    tab: SidebarTab,
    active: bool,
    tooltip: impl Into<String>,
) -> gpui::Stateful<gpui::Div> {
    attach_tooltip(activity_icon_tile(tab.icon(), active), tooltip.into())
}

fn window_control_button(icon: IconName, kind: WindowCtrlKind) -> gpui::Stateful<gpui::Div> {
    let id = match kind {
        WindowCtrlKind::Min => "win-ctrl-min",
        WindowCtrlKind::Max => "win-ctrl-max",
        WindowCtrlKind::Close => "win-ctrl-close",
    };
    // Do not use WindowControlArea for Min/Max/Close — on Windows that routes hit-tests
    // to system caption buttons and GPUI hover styles never fire.
    window_control_tile(icon, matches!(kind, WindowCtrlKind::Close))
        .id(id)
        .on_mouse_down(MouseButton::Left, move |_, window, _| match kind {
            WindowCtrlKind::Min => window.minimize_window(),
            WindowCtrlKind::Max => window.zoom_window(),
            WindowCtrlKind::Close => window.remove_window(),
        })
}

#[derive(Clone, Copy)]
enum WindowCtrlKind {
    Min,
    Max,
    Close,
}

pub fn titlebar_app_icon() -> impl IntoElement {
    titlebar_app_icon_tile().id("titlebar-app-icon")
}

pub fn titlebar_window_controls() -> impl IntoElement {
    div()
        .flex()
        .flex_row()
        .items_center()
        .child(window_control_button(
            IconName::Minimize,
            WindowCtrlKind::Min,
        ))
        .child(window_control_button(IconName::Square, WindowCtrlKind::Max))
        .child(window_control_button(
            IconName::Close,
            WindowCtrlKind::Close,
        ))
}

/// Vertical drag handle between main layout columns.
pub fn panel_resize_handle(id: impl Into<gpui::ElementId>, active: bool) -> gpui::Stateful<gpui::Div> {
    crate::ui::style::panel_resize_handle_v(active).id(id)
}

/// Horizontal drag handle between stacked layout rows (bottom tool window).
pub fn panel_resize_handle_h(id: impl Into<gpui::ElementId>, active: bool) -> gpui::Stateful<gpui::Div> {
    crate::ui::style::panel_resize_handle_h_shell(active).id(id)
}

/// Compact copy control that sits on the last line of a chat bubble, flush right.
#[allow(dead_code)]
pub fn chat_copy_button(content: impl Into<String>) -> gpui::Stateful<gpui::Div> {
    let text = content.into();
    attach_tooltip(
        div()
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_center()
            .p(px(1.))
            .rounded_sm()
            .cursor_pointer()
            .opacity(0.55)
            .hover(|s| s.opacity(1.).bg(theme_token("chrome.button.hover")))
            .on_mouse_down(MouseButton::Left, move |_, _, cx| {
                crate::text_util::write_clipboard_text(cx, text.clone());
            })
            .child(icons::icon_sized(
                IconName::Copy,
                crate::ui::metrics::icon_sm(),
                theme_token("chrome.muted"),
            )),
        t("action.copy"),
    )
}

/// Body + copy on one row: copy sits on the last line, aligned to the right edge.
#[allow(dead_code)]
pub fn chat_message_with_copy(copy_text: impl Into<String>, body: impl IntoElement) -> gpui::Div {
    div()
        .w_full()
        .flex()
        .flex_row()
        .items_end()
        .gap_1()
        .child(div().flex_1().min_w_0().child(body))
        .child(chat_copy_button(copy_text))
}

/// Compact ghost icon (chat composer leftover; still used by ghost prompt).
pub fn chat_composer_icon(icon: IconName, tooltip: impl Into<String>) -> gpui::Stateful<gpui::Div> {
    attach_tooltip(
        chat_icon_action_shell().child(icons::icon_sized(
            icon,
            crate::ui::metrics::icon_sm(),
            theme_token("chrome.muted"),
        )),
        tooltip.into(),
    )
}

/// Circular send / stop button for the chat panel.
pub fn chat_action_button(tooltip: impl Into<String>, busy: bool, spinner_frame: u8) -> gpui::Stateful<gpui::Div> {
    attach_tooltip(chat_action_button_shell(busy, spinner_frame), tooltip.into())
}

fn modal_shell(content: impl IntoElement) -> gpui::Div {
    div()
        .occlude()
        .on_mouse_down(MouseButton::Left, |_, _, cx| {
            cx.stop_propagation();
        })
        .child(content)
}

/// Centered modal overlay: dimmed backdrop with main UI still visible behind.
pub fn modal_overlay(content: impl IntoElement) -> gpui::Div {
    modal_backdrop()
        .flex()
        .items_center()
        .justify_center()
        .child(modal_shell(content))
}

/// Positioned dialog shell (caller supplies full-screen `modal_backdrop`).
pub fn modal_positioned_shell(content: impl IntoElement, position: Point<Pixels>) -> gpui::Div {
    div()
        .absolute()
        .left(position.x)
        .top(position.y)
        .occlude()
        .child(modal_shell(content))
}

/// Full-screen centered modal host (single layer, avoids stacked overlay hit-test issues).
pub fn modal_dialog(content: impl IntoElement) -> gpui::Div {
    modal_overlay(content)
}

pub fn centered_modal_position(window: &Window, width: Pixels, height: Pixels) -> Point<Pixels> {
    let bounds = window.bounds();
    point(
        (bounds.size.width - width) / 2.,
        (bounds.size.height - height) / 2.,
    )
}

pub fn modal_frame() -> gpui::Div {
    modal_panel()
        .w(crate::ui::metrics::modal_lg_w())
        .h(crate::ui::metrics::modal_lg_h())
}
