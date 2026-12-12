//! Component style recipes — islands layout and ghost controls.

use std::cell::RefCell;
use std::path::Path;

use gpui::{div, prelude::*, px, Hsla, IntoElement, ParentElement, Styled, TextSystem};

use crate::color_util::{theme_token, theme_token_alpha};
use crate::design::typography;
use crate::icons::{self, IconName};
use crate::ui::metrics::{
    activity_tab_h, activity_w, close_icon, dirty_dot, file_tree_guide_x,
    file_tree_indent, floating_menu_min_w, icon_lg, icon_md, icon_sm, input_h, island_gap,
    island_header_h, island_radius, menu_bar_height, menu_item_h, menu_label_min_w,
    preview_heading_size, radius_md, radius_sm, tab_h, tab_max_w, tab_min_w,
    tab_scroll_btn_width, titlebar_icon_size, tool_separator_h, toolbar_btn, tree_row_h,
    window_ctrl_w,
};

thread_local! {
    static RESOLVED_EDITOR_FAMILY: RefCell<Option<String>> = const { RefCell::new(None) };
}

/// Root canvas behind island panels.
pub fn main_canvas_bg() -> Hsla {
    theme_token("main.bg")
}

/// Island panel background (editor, side tool windows).
pub fn island_bg() -> Hsla {
    theme_token("island.bg")
}

pub fn island_border() -> Hsla {
    theme_token("island.border")
}

/// Hairline used for headers / menus / dialogs — not island outer frames.
pub fn faint_separator() -> Hsla {
    theme_token("border.subtle")
}

/// Wrap content in a rounded island panel.
pub fn island_panel(content: impl IntoElement) -> gpui::Div {
    island_panel_shell().child(content)
}

pub fn island_panel_shell() -> gpui::Div {
    div()
        .flex()
        .flex_col()
        .min_h_0()
        .min_w_0()
        .bg(island_bg())
}

/// Tool-window title row inside an island (title + trailing controls).
pub fn island_header_shell() -> gpui::Div {
    div()
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .flex_shrink_0()
        .h(island_header_h())
        .px_2()
        .border_b_1()
        .border_color(faint_separator())
}

pub fn island_header_title(title: impl Into<String>) -> gpui::Div {
    div()
        .flex_1()
        .min_w_0()
        .text_size(px(crate::ui::metrics::ui_font_size()))
        .font_weight(gpui::FontWeight::MEDIUM)
        .child(title.into())
}

/// Tool-window title row with a label; callers append trailing controls.
pub fn island_header_bar(title: impl Into<String>) -> gpui::Div {
    island_header_shell().child(island_header_title(title))
}

pub fn island_spacer() -> gpui::Div {
    div().w(island_gap()).flex_shrink_0()
}

/// Vertical gap between islands in a column.
pub fn island_spacer_v() -> gpui::Div {
    div().h(island_gap()).flex_shrink_0()
}

/// Flat toolbar row background (merged titlebar + tools).
pub fn toolbar_row_bg() -> Hsla {
    theme_token("toolbar.bg")
}

/// Ghost icon button — no border, transparent until hover.
pub fn ghost_icon_button_base() -> gpui::Div {
    div()
        .min_w(toolbar_btn())
        .h(toolbar_btn())
        .flex()
        .items_center()
        .justify_center()
        .px_1()
        .rounded(radius_sm())
}

/// Accent wash for a dirty-document toolbar control (no extra border).
pub fn ghost_icon_dirty_bg() -> Hsla {
    theme_token_alpha("accent.primary", 0.22)
}

/// Focus ring token (inputs, menus, dialogs).
pub fn focus_ring() -> Hsla {
    theme_token("focus.ring")
}

pub fn chrome_border() -> Hsla {
    theme_token("chrome.border")
}

pub fn tab_active_bg() -> Hsla {
    theme_token("tab.active")
}

pub fn statusbar_bg() -> Hsla {
    theme_token("statusbar.bg")
}

pub fn muted_fg() -> Hsla {
    theme_token("chrome.muted")
}

pub fn primary_fg() -> Hsla {
    theme_token("fg.primary")
}

pub fn list_hover_bg() -> Hsla {
    theme_token("list.hover")
}

/// Horizontal gap between islands in the main row.
pub fn menu_surface_bg() -> Hsla {
    theme_token("menu.bg")
}

pub fn menu_hover_bg() -> Hsla {
    theme_token("menu.hover")
}

/// Status bar chip widget.
pub fn status_widget(label: impl Into<String>) -> gpui::Div {
    status_widget_state(label, false)
}

/// Quiet status-bar chip (encoding, EOL, theme, locale).
pub fn status_widget_muted(label: impl Into<String>) -> gpui::Div {
    status_widget(label).text_color(theme_token("fg.muted"))
}

/// Status bar chip with an optional selected background (no ASCII brackets).
pub fn status_widget_state(label: impl Into<String>, selected: bool) -> gpui::Div {
    div()
        .flex_shrink_0()
        .px_1()
        .py_0p5()
        .text_xs()
        .whitespace_nowrap()
        .cursor_pointer()
        .when(selected, |el| el.bg(theme_token("list.selected")))
        .hover(|s| s.bg(theme_token("list.hover")).rounded(radius_sm()))
        .child(label.into())
}

/// Separator between status bar widgets.
pub fn status_separator() -> gpui::Div {
    div()
        .w(px(1.))
        .h(px(10.))
        .mx(px(2.))
        .bg(theme_token("border.subtle"))
}

/// Checkbox row (settings / search / confirm lists).
pub fn checkbox_option(label: impl Into<String>, checked: bool, enabled: bool) -> gpui::Div {
    let icon = if checked {
        IconName::Check
    } else {
        IconName::Square
    };
    let icon_color = if checked {
        theme_token("accent.primary")
    } else {
        theme_token("chrome.muted")
    };
    div()
        .flex()
        .flex_row()
        .items_center()
        .gap_2()
        .px_2()
        .py_1()
        .text_sm()
        .rounded_sm()
        .when(enabled, |el| el.cursor_pointer())
        .when(!enabled, |el| el.opacity(0.45))
        .hover(|s| s.bg(theme_token("list.hover")))
        .child(icons::icon_sized(
            icon,
            crate::ui::metrics::icon_sm(),
            icon_color,
        ))
        .child(div().flex_1().min_w_0().child(label.into()))
}

/// Radio row (settings / search).
pub fn radio_option(label: impl Into<String>, selected: bool) -> gpui::Div {
    let icon = if selected {
        IconName::CircleCheck
    } else {
        IconName::Circle
    };
    let icon_color = if selected {
        theme_token("accent.primary")
    } else {
        theme_token("chrome.muted")
    };
    div()
        .flex()
        .flex_row()
        .items_center()
        .gap_2()
        .w_full()
        .min_w_0()
        .overflow_hidden()
        .px_2()
        .py_1()
        .text_sm()
        .rounded_sm()
        .cursor_pointer()
        .when(selected, |el| el.bg(theme_token("list.selected")))
        .hover(|s| s.bg(theme_token("list.hover")))
        .child(icons::icon_sized(
            icon,
            crate::ui::metrics::icon_sm(),
            icon_color,
        ))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .overflow_hidden()
                .child(label.into()),
        )
}

/// Elevated floating surface (menus, modals, command palette).
pub fn elevated_panel_shell() -> gpui::Div {
    div()
        .bg(menu_surface_bg())
        .rounded(radius_md())
        .border_1()
        .border_color(faint_separator())
}

/// Dropdown menu panel aligned under the menu bar.
pub fn floating_menu_shell() -> gpui::Div {
    elevated_panel_shell()
        .bg(menu_surface_bg())
        .min_w(floating_menu_min_w())
        .p_1()
        .shadow_lg()
        .border_1()
        .border_color(faint_separator())
        .flex()
        .flex_col()
        .occlude()
}

/// Tooltip surface for chrome controls.
pub fn tooltip_shell() -> gpui::Div {
    elevated_panel_shell().px_2().py_1().shadow_lg()
}

/// Menu section divider.
pub fn menu_separator() -> gpui::Div {
    div()
        .h(px(1.))
        .my_1()
        .mx_2()
        .bg(theme_token("border.subtle"))
}

/// UI font family from active theme typography.
pub fn ui_font_family() -> gpui::SharedString {
    photonix_theme::current()
        .typography
        .ui_family
        .clone()
        .into()
}

/// Clear cached editor font family after theme / density changes.
pub fn invalidate_editor_font_cache() {
    RESOLVED_EDITOR_FAMILY.with(|cache| *cache.borrow_mut() = None);
}

fn resolve_editor_family(text_system: &TextSystem) -> String {
    if let Some(cached) = RESOLVED_EDITOR_FAMILY.with(|cache| cache.borrow().clone()) {
        return cached;
    }
    let families = &photonix_theme::current().typography.editor_families;
    for name in families {
        if text_system.has_font_family(name) {
            RESOLVED_EDITOR_FAMILY.with(|cache| *cache.borrow_mut() = Some(name.clone()));
            return name.clone();
        }
    }
    let fallback = typography::editor_font_family().to_string();
    RESOLVED_EDITOR_FAMILY.with(|cache| *cache.borrow_mut() = Some(fallback.clone()));
    fallback
}

/// Editor font — first installed family from theme list, else platform default.
pub fn editor_font(base: &gpui::Font, text_system: &TextSystem) -> gpui::Font {
    let mut font = base.clone();
    font.family = resolve_editor_family(text_system).into();
    font
}

/// Effective editor pixel size: theme `editor_size` × user font scale.
pub fn effective_editor_font_size(scale: f32) -> f32 {
    crate::ui::metrics::editor_font_size() * scale
}

/// Bottom dock panel (search results, AI preview bar, terminal chrome) — island on canvas.
pub fn bottom_panel_shell() -> gpui::Div {
    div().bg(island_bg()).rounded(island_radius()).shadow_sm()
}

/// Tool-window tab strip inside a bottom / side island (IDEA Terminal-style pills).
pub fn tool_window_tab_bar() -> gpui::Div {
    div()
        .flex()
        .flex_row()
        .items_center()
        .flex_shrink_0()
        .h(island_header_h())
        .px_2()
        .gap_1()
        .border_b_1()
        .border_color(faint_separator())
}

pub fn tool_window_tab(label: impl Into<String>, active: bool) -> gpui::Div {
    div()
        .px_2()
        .h(px(
            (crate::ui::metrics::metrics().island_header_h - 8.).max(18.)
        ))
        .flex()
        .items_center()
        .gap_1()
        .text_xs()
        .rounded(radius_sm())
        .cursor_pointer()
        .when(active, |el| el.bg(theme_token("tab.selected.bg")))
        .when(!active, |el| {
            el.hover(|s| s.bg(theme_token("button.ghost.hover")))
        })
        .child(label.into())
}

/// Slightly recessed cwd strip inside the Terminal island (no PTY).
pub fn terminal_cwd_shell() -> gpui::Div {
    div()
        .flex_1()
        .min_h_0()
        .w_full()
        .m_2()
        .p_2()
        .rounded(radius_sm())
        .bg(theme_token_alpha("chrome.overlay", 0.18))
        .font_family(typography::editor_font_family())
        .text_sm()
        .flex()
        .flex_col()
        .gap_1()
}

/// Compact filter field wrapper (tree / lists).
pub fn filter_field_shell() -> gpui::Div {
    div().flex_shrink_0().w_full().px_2().pb_1()
}

/// Title-bar project/workspace widget (read-only name + chevron).
pub fn workspace_widget(
    name: impl Into<String>,
    has_workspace: bool,
    icon: IconName,
) -> gpui::Div {
    let name = name.into();
    let accent = theme_token("accent.primary");
    let icon_color = if has_workspace { accent } else { muted_fg() };
    let name_color = if has_workspace {
        accent
    } else {
        theme_token("fg.primary")
    };
    div()
        .flex()
        .flex_row()
        .items_center()
        .gap_1()
        .h(toolbar_btn())
        .max_w(px(180.))
        .px_2()
        .rounded(radius_sm())
        .cursor_pointer()
        .hover(|s| s.bg(theme_token("button.ghost.hover")))
        .child(icons::icon_sized(icon, icon_sm(), icon_color))
        .child(
            div()
                .min_w_0()
                .flex_1()
                .overflow_hidden()
                .whitespace_nowrap()
                .truncate()
                .text_sm()
                .text_color(name_color)
                .when(has_workspace, |el| el.font_weight(gpui::FontWeight::MEDIUM))
                .child(name),
        )
        .child(icons::icon_sized(
            IconName::ChevronDown,
            icon_sm(),
            muted_fg(),
        ))
}

/// Chat composer bar (card sits inside; mode dropdown + send live in the card).
pub fn chat_input_bar() -> gpui::Div {
    div()
        .flex_shrink_0()
        .w_full()
        .px(px(6.))
        .pt(px(4.))
        .pb(px(4.))
        .border_t_1()
        .border_color(faint_separator())
}

pub fn chat_composer_shell(focused: bool) -> gpui::Div {
    div()
        .w_full()
        .flex()
        .flex_col()
        .gap(px(3.))
        .px(px(6.))
        .pt(px(5.))
        .pb(px(5.))
        .bg(theme_token("chrome.elevated"))
        .rounded(radius_sm())
        .border_1()
        .border_color(if focused {
            focus_ring()
        } else {
            theme_token("chrome.border")
        })
}

pub fn chat_mode_dropdown_trigger(
    label: impl Into<String>,
    open: bool,
    agent_mode: bool,
) -> gpui::Div {
    let icon = if agent_mode {
        IconName::Sparkles
    } else {
        IconName::MessageSquare
    };
    let icon_color = if agent_mode {
        theme_token("sem.ai")
    } else {
        theme_token("accent.primary")
    };
    div()
        .flex()
        .flex_row()
        .items_center()
        .gap_1()
        .h(px(26.))
        .px_2()
        .rounded(radius_sm())
        .border_1()
        .border_color(theme_token("chrome.button.border"))
        .bg(if open {
            theme_token("list.selected")
        } else {
            theme_token("chrome.button.bg")
        })
        .cursor_pointer()
        .hover(|s| s.bg(theme_token("chrome.button.hover")))
        .child(icons::icon_sized(icon, icon_sm(), icon_color))
        .child(
            div()
                .text_xs()
                .font_weight(gpui::FontWeight::MEDIUM)
                .text_color(theme_token("fg.primary"))
                .child(label.into()),
        )
        .child(icons::icon_sized(
            IconName::ChevronDown,
            icon_sm(),
            muted_fg(),
        ))
}

pub fn chat_composer_footer() -> gpui::Div {
    div()
        .w_full()
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .gap(px(2.))
        .pt(px(2.))
}

pub fn settings_nav_pill(label: impl Into<String>, icon: IconName, active: bool) -> gpui::Div {
    div()
        .flex()
        .flex_row()
        .items_center()
        .gap_2p5()
        .w_full()
        .min_w_0()
        .overflow_hidden()
        .px_3()
        .h(px(32.))
        .text_sm()
        .rounded(radius_sm())
        .cursor_pointer()
        .when(active, |el| {
            el.bg(theme_token("list.selected"))
                .text_color(primary_fg())
                .font_weight(gpui::FontWeight::MEDIUM)
        })
        .when(!active, |el| {
            el.text_color(muted_fg())
                .hover(|s| s.bg(menu_hover_bg()).text_color(primary_fg()))
        })
        .child(icons::icon_sized(
            icon,
            icon_sm(),
            if active { primary_fg() } else { muted_fg() },
        ))
        .child(div().flex_1().min_w_0().child(label.into()))
}

/// Compact pill for search history / option chips.
pub fn search_chip_shell() -> gpui::Div {
    div()
        .cursor_pointer()
        .text_xs()
        .px_2()
        .py(px(1.))
        .rounded(radius_sm())
        .border_1()
        .border_color(faint_separator())
        .hover(|s| s.bg(theme_token("list.hover")))
}

/// Framed section inside the search dialog.
pub fn search_section_shell() -> gpui::Div {
    div()
        .flex()
        .flex_col()
        .gap_1()
        .p_2()
        .bg(theme_token_alpha("island.bg", 0.55))
        .border_1()
        .border_color(faint_separator())
        .rounded(radius_md())
}

pub fn tool_separator() -> gpui::Div {
    div()
        .w(px(1.))
        .h(tool_separator_h())
        .mx_1()
        .bg(theme_token("chrome.border"))
}

/// Visible, clickable toolbar control (text label).
pub fn tool_button(label: impl Into<String>) -> gpui::Div {
    div()
        .px_2()
        .py_1()
        .text_sm()
        .rounded(radius_sm())
        .cursor_pointer()
        .hover(|s| s.bg(theme_token("button.ghost.hover")))
        .child(label.into())
}

/// Primary action button (save, confirm).
pub fn primary_button(label: impl Into<String>) -> gpui::Div {
    div()
        .px_3()
        .py_1()
        .text_sm()
        .rounded(radius_sm())
        .bg(theme_token("accent.primary"))
        .text_color(gpui::white())
        .cursor_pointer()
        .hover(|s| s.opacity(0.9))
        .child(label.into())
}

pub fn menu_top_item(label: impl Into<String>) -> gpui::Div {
    menu_top_item_state(label, false, false)
}

pub fn menu_top_item_state(label: impl Into<String>, hovered: bool, open: bool) -> gpui::Div {
    div()
        .px(crate::ui::metrics::space_md())
        .h_full()
        .flex()
        .items_center()
        .justify_center()
        .text_sm()
        .cursor_pointer()
        .flex_shrink_0()
        .rounded_sm()
        .when(open || hovered, |el| el.bg(menu_hover_bg()))
        .when(!open && !hovered, |el| el.hover(|s| s.bg(menu_hover_bg())))
        .child(label.into())
}

pub fn menu_dropdown_item(label: impl Into<String>, icon: Option<IconName>) -> gpui::Div {
    menu_dropdown_item_with_shortcut(label, icon, None)
}

pub fn menu_dropdown_item_disabled(label: impl Into<String>, icon: Option<IconName>) -> gpui::Div {
    let label = label.into();
    let mut row = div()
        .flex()
        .flex_row()
        .items_center()
        .gap_2()
        .px_3()
        .h(menu_item_h())
        .text_sm()
        .rounded_sm()
        .opacity(0.4)
        .cursor_default()
        .border_l_2()
        .border_color(theme_token_alpha("focus.ring", 0.));

    if let Some(icon) = icon {
        row = row
            .child(
                div()
                    .w(icon_md())
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(icons::icon_sized(
                        icon,
                        icon_sm(),
                        theme_token("chrome.muted"),
                    )),
            )
            .child(
                div()
                    .flex_1()
                    .min_w(menu_label_min_w())
                    .overflow_hidden()
                    .text_ellipsis()
                    .child(label),
            );
    } else {
        row = row.child(
            div()
                .flex_1()
                .min_w(menu_label_min_w())
                .overflow_hidden()
                .text_ellipsis()
                .child(label),
        );
    }
    row
}

pub fn menu_dropdown_item_with_shortcut(
    label: impl Into<String>,
    icon: Option<IconName>,
    shortcut: Option<String>,
) -> gpui::Div {
    let label = label.into();
    let mut row = div()
        .flex()
        .flex_row()
        .items_center()
        .gap_2()
        .px_3()
        .h(menu_item_h())
        .text_sm()
        .rounded_sm()
        .cursor_pointer()
        .border_l_2()
        .border_color(theme_token_alpha("focus.ring", 0.))
        .focus(|s| s.border_color(focus_ring()))
        .hover(|s| s.bg(menu_hover_bg()));

    if let Some(icon) = icon {
        row = row
            .child(
                div()
                    .w(icon_md())
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(icons::icon_sized(
                        icon,
                        icon_sm(),
                        theme_token("chrome.muted"),
                    )),
            )
            .child(
                div()
                    .flex_1()
                    .min_w(menu_label_min_w())
                    .overflow_hidden()
                    .text_ellipsis()
                    .child(label),
            );
    } else {
        row = row.child(
            div()
                .flex_1()
                .min_w(menu_label_min_w())
                .overflow_hidden()
                .text_ellipsis()
                .child(label),
        );
    }
    if let Some(shortcut) = shortcut {
        row = row.child(
            div()
                .flex_shrink_0()
                .ml_4()
                .text_xs()
                .text_color(theme_token("fg.muted"))
                .child(shortcut),
        );
    }
    row
}

pub fn account_menu_user_row(username: impl Into<String>, plan: impl Into<String>) -> gpui::Div {
    div()
        .flex()
        .flex_row()
        .items_center()
        .gap_2()
        .px_3()
        .h(menu_item_h())
        .text_sm()
        .child(
            div()
                .w(icon_md())
                .flex_shrink_0()
                .flex()
                .items_center()
                .justify_center()
                .child(icons::icon_sized(
                    IconName::CircleUser,
                    icon_sm(),
                    theme_token("chrome.muted"),
                )),
        )
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap_2()
                .flex_1()
                .min_w_0()
                .overflow_hidden()
                .child(
                    div()
                        .overflow_hidden()
                        .text_ellipsis()
                        .child(username.into()),
                )
                .child(
                    div()
                        .flex_shrink_0()
                        .text_xs()
                        .text_color(theme_token("chrome.muted"))
                        .child(plan.into()),
                ),
        )
}

/// Activity / right-rail icon tile (chrome attaches tooltip).
pub fn activity_icon_tile(icon: IconName, active: bool) -> gpui::Div {
    activity_icon_tile_with_color(
        icon,
        active,
        if active {
            theme_token("fg.primary")
        } else {
            theme_token("fg.muted")
        },
    )
}

pub fn activity_icon_tile_with_color(icon: IconName, active: bool, color: Hsla) -> gpui::Div {
    div()
        .w_full()
        .h(activity_tab_h())
        .flex()
        .items_center()
        .justify_center()
        .cursor_pointer()
        .relative()
        .when(active, |el| {
            el.border_l_2()
                .border_color(theme_token("accent.primary"))
        })
        .when(!active, |el| el.hover(|s| s.bg(theme_token("list.hover"))))
        .child(icons::icon_sized(icon, icon_lg(), color))
}

/// Right-rail AI control: the AI mark lives inside the same icon button.
pub fn ai_rail_tile(active: bool) -> gpui::Div {
    activity_icon_tile_with_color(IconName::Ai, active, theme_token("accent.primary"))
}

pub fn activity_bar_icon_tile(icon: IconName) -> gpui::Div {
    div()
        .w_full()
        .h(activity_tab_h())
        .flex()
        .items_center()
        .justify_center()
        .cursor_pointer()
        .rounded_md()
        .hover(|s| s.bg(theme_token("list.hover")))
        .child(icons::icon_sized(icon, icon_lg(), theme_token("fg.muted")))
}

pub fn document_tab(
    label: impl Into<String>,
    active: bool,
    dirty: bool,
    path: Option<&Path>,
) -> gpui::Div {
    let _ = dirty;
    let label = label.into();
    div()
        .group("document-tab")
        .relative()
        .flex()
        .flex_row()
        .items_center()
        .h(px(tab_h()))
        .min_w(tab_min_w())
        .max_w(tab_max_w())
        .flex_shrink_0()
        .px_3()
        .cursor_pointer()
        .when(active, |el| {
            el.bg(theme_token("tab.active"))
                .text_color(theme_token("text.primary"))
                .child(
                    div()
                        .absolute()
                        .top_0()
                        .left_0()
                        .right_0()
                        .h(px(2.))
                        .bg(theme_token("accent.primary")),
                )
        })
        .when(!active, |el| {
            el.bg(theme_token("tab.inactive"))
                .border_r_1()
                .border_color(faint_separator())
                .text_color(theme_token("text.muted"))
                .hover(|s| s.text_color(theme_token("text.primary")).bg(theme_token("tab.hover")))
        })
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap_1p5()
                .flex_1()
                .min_w_0()
                .when(path.is_some(), |el| {
                    el.child(
                        div()
                            .w(px(16.))
                            .h(px(16.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .flex_shrink_0()
                            .child(crate::ui::icons::file_icon_element(
                                path.unwrap(),
                                false,
                                false,
                                px(14.),
                            )),
                    )
                })
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .truncate()
                        .text_xs()
                        .child(label),
                ),
        )
}

/// Tab close control. Inactive tabs reveal it on row hover.
pub fn tab_close_button() -> gpui::Div {
    tab_close_button_visible(true)
}

pub fn tab_close_button_visible(always_visible: bool) -> gpui::Div {
    div()
        .ml_1()
        .w(close_icon())
        .h(close_icon())
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_center()
        .rounded_sm()
        .cursor_pointer()
        .when(!always_visible, |el| {
            el.opacity(0.)
                .group_hover("document-tab", |s| s.opacity(1.))
        })
        .hover(|s| s.bg(theme_token("chrome.button.hover")))
        .child(icons::icon_sized(
            IconName::Close,
            close_icon(),
            theme_token("chrome.muted"),
        ))
}

/// Dirty marker that replaces the close control (click still closes).
pub fn tab_dirty_close() -> gpui::Div {
    div()
        .ml_1()
        .w(close_icon())
        .h(close_icon())
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_center()
        .rounded_full()
        .cursor_pointer()
        .child(
            div()
                .w(dirty_dot())
                .h(dirty_dot())
                .rounded_full()
                .bg(theme_token("accent.primary")),
        )
}

pub fn tool_card_status_icon(running: bool, ok: bool) -> gpui::AnyElement {
    let (icon, color) = if running {
        (IconName::Sparkles, theme_token("sem.ai"))
    } else if ok {
        (IconName::Check, theme_token("sem.success"))
    } else {
        (IconName::CircleAlert, theme_token("sem.error"))
    };
    icons::icon_sized(icon, icon_sm(), color).into_any_element()
}

pub fn file_tree_row_height() -> f32 {
    tree_row_h()
}

pub fn file_tree_row_height_px() -> gpui::Pixels {
    px(file_tree_row_height())
}

pub fn file_tree_row(
    label: impl Into<String>,
    depth: usize,
    path: &Path,
    selected: bool,
    expanded: bool,
    is_dir: bool,
) -> gpui::Div {
    let mut row = div()
        .flex()
        .flex_row()
        .items_center()
        .w_full()
        .h(file_tree_row_height_px())
        .overflow_hidden()
        .px(crate::ui::metrics::space_sm())
        .rounded_md()
        .cursor_pointer()
        .when(selected, |el| el.bg(theme_token("list.selected")))
        .when(!selected, |el| el.hover(|s| s.bg(list_hover_bg())));
    for _ in 0..depth {
        row = row.child(
            div()
                .w(file_tree_indent())
                .h_full()
                .flex_shrink_0()
                .relative()
                .child(
                    div()
                        .absolute()
                        .left(file_tree_guide_x())
                        .top(px(0.))
                        .bottom(px(0.))
                        .w(px(1.))
                        .bg(theme_token("border.subtle")),
                ),
        );
    }
    let label = label.into();
    let chevron_cell = div()
        .w(px(16.))
        .h(file_tree_row_height_px())
        .flex()
        .items_center()
        .justify_center()
        .flex_shrink_0()
        .when(is_dir, |el| {
            el.child(icons::icon_sized(
                if expanded {
                    IconName::ChevronDown
                } else {
                    IconName::ChevronRight
                },
                px(12.),
                muted_fg(),
            ))
        });
    let icon_cell = div()
        .w(px(16.))
        .h(file_tree_row_height_px())
        .flex()
        .items_center()
        .justify_center()
        .flex_shrink_0()
        .child(crate::ui::icons::file_icon_element(
            path,
            is_dir,
            expanded,
            px(14.),
        ));
    row.child(chevron_cell)
        .child(icon_cell)
        .child(
            div()
                .ml(px(6.))
                .flex_1()
                .min_w_0()
                .text_sm()
                .text_color(primary_fg())
                .overflow_hidden()
                .whitespace_nowrap()
                .truncate()
                .child(label),
        )
}

pub fn file_tree_row_simple(label: impl Into<String>, depth: usize, is_dir: bool) -> gpui::Div {
    let icon = if is_dir {
        IconName::FolderOpen
    } else {
        IconName::Files
    };
    let mut row = div()
        .flex()
        .flex_row()
        .items_center()
        .w_full()
        .h(file_tree_row_height_px())
        .overflow_hidden()
        .px(crate::ui::metrics::space_sm())
        .rounded_sm()
        .cursor_pointer()
        .hover(|s| s.bg(list_hover_bg()));
    for _ in 0..depth {
        row = row.child(
            div()
                .w(file_tree_indent())
                .h_full()
                .flex_shrink_0()
                .relative()
                .child(
                    div()
                        .absolute()
                        .left(file_tree_guide_x())
                        .top(px(0.))
                        .bottom(px(0.))
                        .w(px(1.))
                        .bg(theme_token("border.subtle")),
                ),
        );
    }
    row.child(icons::icon_sized(icon, icon_sm(), muted_fg()))
        .child(label.into())
}

pub fn window_control_tile(icon: IconName, close: bool) -> gpui::Div {
    if close {
        div()
            .w(window_ctrl_w())
            .h(px(menu_bar_height()))
            .flex()
            .items_center()
            .justify_center()
            .cursor_pointer()
            .bg(gpui::rgb(0xe81123))
            .hover(|s| s.bg(gpui::rgb(0xc4101e)))
            .child(icons::icon_sized(icon, icon_sm(), gpui::rgb(0xffffff).into()))
    } else {
        div()
            .w(window_ctrl_w())
            .h(px(menu_bar_height()))
            .flex()
            .items_center()
            .justify_center()
            .cursor_pointer()
            .hover(|s| s.bg(theme_token("surface.hover")))
            .child(icons::icon_sized(icon, icon_sm(), muted_fg()))
    }
}

pub fn titlebar_app_icon_tile() -> gpui::Div {
    div()
        .w(titlebar_icon_size())
        .h(px(menu_bar_height()))
        .flex()
        .items_center()
        .justify_center()
        .flex_shrink_0()
        .mr_2()
        .child(icons::app_icon(px(f32::from(titlebar_icon_size()) * 0.78)))
}

pub fn panel_resize_handle_v(active: bool) -> gpui::Div {
    let bar_color = if active {
        theme_token("accent.primary")
    } else {
        theme_token("chrome.border")
    };
    let bar_w = if active { px(3.) } else { px(1.) };

    div()
        .w(px(5.))
        .mx(px(-2.))
        .flex_shrink_0()
        .h_full()
        .cursor(gpui::CursorStyle::ResizeLeftRight)
        .flex()
        .items_center()
        .justify_center()
        .group("panel-resize-v")
        .child(
            div()
                .w(bar_w)
                .h_full()
                .bg(bar_color)
                .when(!active, |el| {
                    el.group_hover("panel-resize-v", |s| {
                        s.w(px(3.)).bg(theme_token("accent.primary"))
                    })
                }),
        )
}

pub fn panel_resize_handle_h_shell(active: bool) -> gpui::Div {
    let bar_color = if active {
        theme_token("accent.primary")
    } else {
        theme_token("chrome.border")
    };
    let bar_h = if active { px(3.) } else { px(1.) };

    div()
        .h(px(5.))
        .my(px(-2.))
        .flex_shrink_0()
        .w_full()
        .cursor(gpui::CursorStyle::ResizeUpDown)
        .flex()
        .items_center()
        .justify_center()
        .group("panel-resize-h")
        .child(
            div()
                .h(bar_h)
                .w_full()
                .bg(bar_color)
                .when(!active, |el| {
                    el.group_hover("panel-resize-h", |s| {
                        s.h(px(3.)).bg(theme_token("accent.primary"))
                    })
                }),
        )
}

pub fn panel_close_button() -> gpui::Div {
    dialog_close_button()
}

/// Dialog / settings close: Lucide `x` at a readable size, not a muted 12px glyph.
pub fn dialog_close_button() -> gpui::Div {
    div()
        .w(px(24.))
        .h(px(24.))
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_center()
        .rounded_sm()
        .cursor_pointer()
        .hover(|s| s.bg(gpui::rgb(0xe81123)).text_color(gpui::rgb(0xffffff)))
        .child(icons::icon_sized(
            IconName::Close,
            icon_sm(),
            theme_token("fg.primary"),
        ))
}

pub fn danger_close_button() -> gpui::Div {
    div()
        .px_1()
        .flex()
        .items_center()
        .justify_center()
        .rounded_sm()
        .cursor_pointer()
        .hover(|s| s.bg(theme_token("sem.error").opacity(0.12)))
        .child(icons::icon_sized(
            IconName::Close,
            close_icon(),
            theme_token("sem.error"),
        ))
}

pub fn chat_icon_action_shell() -> gpui::Div {
    div()
        .flex_shrink_0()
        .p(px(2.))
        .rounded_sm()
        .cursor_pointer()
        .opacity(0.55)
        .hover(|s| s.opacity(1.).bg(theme_token("chrome.button.hover")))
}

pub fn chat_action_button_shell(busy: bool, spinner_frame: u8) -> gpui::Div {
    let (icon, bg) = if busy {
        (icons::loader_for_frame(spinner_frame), theme_token("sem.error"))
    } else {
        (IconName::Send, theme_token("accent.primary"))
    };
    div()
        .w(px(24.))
        .h(px(24.))
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_center()
        .rounded(radius_sm())
        .bg(bg)
        .cursor_pointer()
        .hover(|s| s.opacity(0.85))
        .child(icons::icon_sized(icon, icon_sm(), gpui::rgb(0xffffff).into()))
}

pub fn editor_empty_state() -> impl IntoElement {
    empty_state_shell().child(
        div()
            .text_sm()
            .child(photonix_i18n::t("welcome.get_started")),
    )
}

pub fn empty_state_shell() -> gpui::Div {
    div()
        .flex_1()
        .min_h_0()
        .w_full()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .text_color(muted_fg())
}

/// Inner column for welcome / empty states: left-aligned text inside a centered block.
pub fn empty_state_content() -> gpui::Div {
    div()
        .flex()
        .flex_col()
        .items_start()
        .gap(crate::ui::metrics::space_sm())
        .w(px(520.))
        .max_w_full()
}

/// App mark + title + subtitle for empty / first-run surfaces.
pub fn empty_state_hero(title: impl Into<String>, subtitle: impl Into<String>) -> gpui::Div {
    div()
        .flex()
        .flex_col()
        .items_start()
        .gap_2()
        .mb_2()
        .child(startup_brand_mark())
        .child(
            div()
                .text_lg()
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .text_color(primary_fg())
                .child(title.into()),
        )
        .child(
            div()
                .text_sm()
                .text_color(muted_fg())
                .child(subtitle.into()),
        )
}

fn startup_brand_mark() -> gpui::Div {
    div()
        .w(px(56.))
        .h(px(56.))
        .rounded(island_radius())
        .bg(theme_token_alpha("accent.primary", 0.16))
        .border_1()
        .border_color(theme_token_alpha("accent.primary", 0.28))
        .flex()
        .items_center()
        .justify_center()
        .child(icons::app_icon(px(34.)))
}

/// Full-window branded splash while the first session frame restores.
pub fn startup_splash(title: impl Into<String>, status: impl Into<String>) -> gpui::Div {
    div()
        .absolute()
        .top_0()
        .left_0()
        .right_0()
        .bottom_0()
        .occlude()
        .bg(main_canvas_bg())
        .flex()
        .items_center()
        .justify_center()
        .child(
            elevated_panel_shell()
                .flex()
                .flex_col()
                .items_center()
                .gap_3()
                .px(px(36.))
                .py(px(28.))
                .min_w(px(280.))
                .border_1()
                .border_color(island_border())
                .shadow_lg()
                .child(startup_brand_mark())
                .child(
                    div()
                        .text_lg()
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(primary_fg())
                        .child(title.into()),
                )
                .child(div().text_xs().text_color(muted_fg()).child(status.into())),
        )
}

pub fn empty_state_action_row(icon: IconName, label: impl Into<String>) -> gpui::Div {
    div()
        .flex()
        .flex_row()
        .items_center()
        .gap_2()
        .px_3()
        .py_2()
        .w_full()
        .max_w(px(520.))
        .rounded(radius_sm())
        .border_1()
        .border_color(theme_token("chrome.border"))
        .bg(theme_token("surface.subtle"))
        .cursor_pointer()
        .hover(|s| {
            s.bg(list_hover_bg())
                .border_color(theme_token("accent.primary"))
        })
        .child(icons::icon_sized(
            icon,
            icon_md(),
            theme_token("accent.primary"),
        ))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .text_sm()
                .text_color(primary_fg())
                .child(label.into()),
        )
}

pub fn empty_state_heading(label: impl Into<String>) -> gpui::Div {
    div()
        .w_full()
        .max_w(px(520.))
        .pt_2()
        .text_xs()
        .font_weight(gpui::FontWeight::MEDIUM)
        .text_color(muted_fg())
        .child(label.into())
}

/// Grey composer chip for an attached editor selection (line range, not body).
pub fn chat_quote_chip(label: impl Into<String>) -> gpui::Div {
    chat_quote_chip_with_icon(IconName::FileText, label)
}

pub fn chat_quote_chip_with_icon(icon: IconName, label: impl Into<String>) -> gpui::Div {
    let _remove = photonix_i18n::t("chat.quote.remove");
    div()
        .max_w_full()
        .min_w_0()
        .overflow_hidden()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(3.))
        .px_2()
        .py(px(2.5))
        .rounded(radius_sm())
        .bg(theme_token("surface.subtle"))
        .border_1()
        .border_color(theme_token("chrome.border"))
        .cursor_pointer()
        .hover(|s| s.bg(theme_token("surface.hover")))
        .child(icons::icon_sized(icon, px(11.), muted_fg()))
        .child(
            div()
                .min_w_0()
                .truncate()
                .text_xs()
                .text_color(muted_fg())
                .child(label.into()),
        )
        .child(icons::icon_sized(IconName::Close, close_icon(), muted_fg()))
}

pub fn chat_quote_chip_static(label: impl Into<String>) -> gpui::Div {
    chat_quote_chip_static_with_icon(IconName::FileText, label)
}

pub fn chat_quote_chip_static_with_icon(icon: IconName, label: impl Into<String>) -> gpui::Div {
    div()
        .max_w_full()
        .min_w_0()
        .overflow_hidden()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(3.))
        .px_2()
        .py(px(2.5))
        .rounded(radius_sm())
        .bg(theme_token("surface.subtle"))
        .border_1()
        .border_color(theme_token("chrome.border"))
        .child(icons::icon_sized(icon, px(11.), muted_fg()))
        .child(
            div()
                .min_w_0()
                .truncate()
                .text_xs()
                .text_color(muted_fg())
                .child(label.into()),
        )
}

pub fn chat_quote_chip_static_with_tip(
    label: impl Into<String>,
    tooltip: impl Into<String>,
) -> gpui::Stateful<gpui::Div> {
    chat_quote_chip_static_with_icon_and_tip(IconName::FileText, label, tooltip)
}

pub fn chat_quote_chip_static_with_icon_and_tip(
    icon: IconName,
    label: impl Into<String>,
    tooltip: impl Into<String>,
) -> gpui::Stateful<gpui::Div> {
    crate::chrome::attach_tooltip(chat_quote_chip_static_with_icon(icon, label), tooltip.into())
}

pub fn sidebar_plain_row(label: impl Into<String>) -> gpui::Div {
    div()
        .w_full()
        .px_2()
        .h(file_tree_row_height_px())
        .flex()
        .flex_row()
        .items_center()
        .rounded_md()
        .cursor_pointer()
        .hover(|s| s.bg(list_hover_bg()))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .overflow_hidden()
                .whitespace_nowrap()
                .truncate()
                .text_sm()
                .child(label.into()),
        )
}

pub fn activity_stripe_shell() -> gpui::Div {
    div()
        .w(activity_w())
        .h_full()
        .flex_shrink_0()
        .bg(theme_token("sidebar.bg"))
        .border_r_1()
        .border_color(faint_separator())
        .flex()
        .flex_col()
        .py(px(4.))
        .gap(px(2.))
}

pub fn inactive_canvas_veil() -> gpui::Div {
    // Islands inactiveAlpha ≈ 0.44 on the canvas behind opaque islands.
    div()
        .absolute()
        .top_0()
        .left_0()
        .right_0()
        .bottom_0()
        .bg(theme_token_alpha("main.bg", 0.44))
}

pub fn tab_strip_shell() -> gpui::Div {
    div()
        .flex()
        .flex_row()
        .items_center()
        .w_full()
        .min_w_0()
        .h(px(tab_h()))
        .flex_shrink_0()
        .overflow_hidden()
        .bg(theme_token("tab.bar.bg"))
        .border_b_1()
        .border_color(faint_separator())
}

pub fn tab_scroll_button(icon: IconName, enabled: bool) -> gpui::Div {
    ghost_icon_button_base()
        .w(tab_scroll_btn_width())
        .flex_shrink_0()
        .when(enabled, |el| el.cursor_pointer())
        .when(!enabled, |el| el.opacity(0.35).cursor_default())
        .hover(|s| s.bg(theme_token("button.ghost.hover")))
        .child(icons::icon_muted(icon))
}

pub fn modal_panel() -> gpui::Div {
    elevated_panel_shell()
        .shadow_lg()
        .overflow_hidden()
        .border_1()
        .border_color(faint_separator())
}

pub fn modal_backdrop() -> gpui::Div {
    div()
        .absolute()
        .top_0()
        .left_0()
        .right_0()
        .bottom_0()
        .occlude()
        .bg(theme_token_alpha("chrome.overlay", 0.45))
}

pub fn chat_tool_card_shell() -> gpui::Div {
    div()
        .w_full()
        .flex()
        .flex_col()
        .gap(px(2.))
        .border_1()
        .border_color(faint_separator())
        .rounded(radius_sm())
        .p_1()
}

pub fn chat_assistant_bubble_shell() -> gpui::Div {
    div()
        .flex_shrink_0()
        .px(crate::ui::metrics::space_lg())
        .py(crate::ui::metrics::space_sm())
        .rounded(radius_sm())
        .bg(theme_token("chat.assistant"))
        .text_color(primary_fg())
        .flex()
        .flex_col()
        .gap_1()
}

pub fn settings_inline_frame() -> gpui::Div {
    div()
        .flex()
        .flex_col()
        .gap_2()
        .p_2()
        .rounded(radius_sm())
        .border_1()
        .border_color(faint_separator())
}

pub fn settings_modal_header() -> gpui::Div {
    div()
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .flex_shrink_0()
        .p_2()
        .border_b_1()
        .border_color(faint_separator())
}

pub fn settings_modal_nav() -> gpui::Div {
    div()
        .w(crate::ui::metrics::settings_nav_w())
        .flex_shrink_0()
        .min_h_0()
        .overflow_hidden()
        .border_r_1()
        .border_color(faint_separator())
        .p_1()
        .flex()
        .flex_col()
}

pub fn settings_modal_footer() -> gpui::Div {
    div()
        .flex_shrink_0()
        .p_2()
        .border_t_1()
        .border_color(faint_separator())
}

/// Clean section inside settings (Cursor style).
pub fn settings_section_shell() -> gpui::Div {
    div()
        .flex()
        .flex_col()
        .gap_2()
        .w_full()
        .min_w_0()
        .overflow_hidden()
        .py_2()
}

pub fn settings_section_title(text: impl Into<String>) -> gpui::Div {
    div()
        .text_sm()
        .font_weight(gpui::FontWeight::SEMIBOLD)
        .text_color(primary_fg())
        .child(text.into())
}

pub fn settings_section_hint(text: impl Into<String>) -> gpui::Div {
    div()
        .w_full()
        .min_w_0()
        .text_xs()
        .text_color(muted_fg())
        .child(text.into())
}

/// Horizontal segmented control row for 2–4 options.
pub fn settings_segmented_item(label: impl Into<String>, selected: bool) -> gpui::Div {
    div()
        .flex_1()
        .min_w_0()
        .px_2()
        .py_1()
        .text_xs()
        .text_center()
        .cursor_pointer()
        .rounded(radius_sm())
        .when(selected, |el| {
            el.bg(theme_token("list.selected")).text_color(primary_fg())
        })
        .when(!selected, |el| {
            el.text_color(muted_fg())
                .hover(|s| s.bg(theme_token("list.hover")))
        })
        .child(label.into())
}

pub fn settings_segmented_row() -> gpui::Div {
    div()
        .flex()
        .flex_row()
        .gap_1()
        .p_1()
        .rounded(radius_sm())
        .border_1()
        .border_color(faint_separator())
}

/// Mini theme preview card (sidebar + editor + accent).
pub fn settings_theme_preview_card(theme_name: impl Into<String>) -> gpui::Div {
    let name = theme_name.into();
    div()
        .flex()
        .flex_col()
        .gap_1()
        .p_2()
        .rounded(radius_md())
        .border_1()
        .border_color(faint_separator())
        .bg(theme_token_alpha("island.bg", 0.4))
        .child(div().text_xs().text_color(muted_fg()).child(name))
        .child(
            div()
                .flex()
                .flex_row()
                .gap_1()
                .h(px(48.))
                .child(
                    div()
                        .w(px(28.))
                        .h_full()
                        .rounded(radius_sm())
                        .bg(theme_token("sidebar.bg")),
                )
                .child(
                    div()
                        .flex_1()
                        .h_full()
                        .rounded(radius_sm())
                        .border_1()
                        .border_color(faint_separator())
                        .bg(theme_token("editor.bg"))
                        .child(
                            div()
                                .mt_2()
                                .ml_2()
                                .w(px(32.))
                                .h(px(3.))
                                .rounded(px(1.))
                                .bg(theme_token("accent.primary")),
                        ),
                ),
        )
}

/// Read-only keymap row (command label + shortcut).
pub fn settings_keymap_row(command: impl Into<String>, shortcut: impl Into<String>) -> gpui::Div {
    div()
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .gap_2()
        .px_2()
        .py_1()
        .text_sm()
        .rounded_sm()
        .hover(|s| s.bg(theme_token("list.hover")))
        .child(div().flex_1().min_w_0().child(command.into()))
        .child(
            div()
                .text_xs()
                .text_color(muted_fg())
                .child(shortcut.into()),
        )
}

pub fn settings_content_scroll_area() -> gpui::Div {
    div()
        .flex_1()
        .min_h_0()
        .min_w_0()
        .h_full()
        .overflow_hidden()
}

pub fn preview_heading(level: u8, text: String) -> gpui::Div {
    div()
        .w_full()
        .text_size(preview_heading_size(level))
        .whitespace_normal()
        .font_weight(gpui::FontWeight::SEMIBOLD)
        .text_color(primary_fg())
        .child(text)
}

pub fn preview_list_item(text: String) -> gpui::Div {
    div()
        .w_full()
        .flex()
        .flex_row()
        .items_start()
        .gap_2()
        .pl(crate::ui::metrics::space_sm())
        .text_sm()
        .text_color(primary_fg())
        .child(
            div()
                .mt(crate::ui::metrics::space_xs())
                .w(dirty_dot())
                .h(dirty_dot())
                .rounded_full()
                .bg(muted_fg())
                .flex_shrink_0(),
        )
        .child(div().flex_1().min_w_0().whitespace_normal().child(text))
}

pub fn preview_code_block(lang: String, code: String) -> gpui::Div {
    div()
        .w_full()
        .overflow_x_hidden()
        .p_2()
        .rounded_md()
        .bg(theme_token("editor.bg"))
        .border_1()
        .border_color(faint_separator())
        .child(
            div()
                .text_xs()
                .text_color(muted_fg())
                .child(if lang.is_empty() {
                    photonix_i18n::t("preview.code")
                } else {
                    lang
                }),
        )
        .child(
            div()
                .w_full()
                .text_xs()
                .whitespace_normal()
                .text_color(theme_token("syntax.string"))
                .child(code),
        )
}

pub fn preview_blockquote(text: String) -> gpui::Div {
    div()
        .w_full()
        .pl_2()
        .border_l_2()
        .border_color(faint_separator())
        .text_sm()
        .whitespace_normal()
        .text_color(muted_fg())
        .child(text)
}

pub fn preview_rule() -> gpui::Div {
    div().w_full().my_1().h(px(1.)).bg(faint_separator())
}

pub fn dialog_chrome_row() -> gpui::Div {
    div()
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .p_2()
        .border_b_1()
        .border_color(faint_separator())
}

pub fn dialog_status_row() -> gpui::Div {
    div()
        .p_2()
        .border_t_1()
        .border_color(faint_separator())
        .text_xs()
        .text_color(muted_fg())
}

/// Label + control row used by settings form fields.
pub fn settings_form_row(label: impl Into<String>, control: impl IntoElement) -> gpui::Div {
    div()
        .flex()
        .flex_row()
        .items_start()
        .gap_3()
        .w_full()
        .min_w_0()
        .child(
            div()
                .w(px(112.))
                .h(input_h())
                .flex_shrink_0()
                .flex()
                .items_center()
                .text_sm()
                .child(label.into()),
        )
        .child(div().flex_1().min_w_0().child(control))
}

pub fn settings_select_trigger(value: impl Into<String>) -> gpui::Div {
    div()
        .w_full()
        .min_w_0()
        .h(input_h())
        .px_2()
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .gap_2()
        .rounded_md()
        .border_1()
        .border_color(theme_token("chrome.border"))
        .bg(theme_token("chrome.bg"))
        .cursor_pointer()
        .hover(|s| s.border_color(theme_token("accent.primary")))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .overflow_hidden()
                .whitespace_nowrap()
                .truncate()
                .text_sm()
                .child(value.into()),
        )
        .child(icons::icon_sized(
            IconName::ChevronDown,
            icon_sm(),
            muted_fg(),
        ))
}

pub fn settings_select_menu() -> gpui::Div {
    div()
        .w_full()
        .mt_1()
        .flex()
        .flex_col()
        .rounded_md()
        .border_1()
        .border_color(faint_separator())
        .bg(theme_token("chrome.bg"))
        .overflow_hidden()
}

pub fn settings_select_item(label: impl Into<String>, selected: bool) -> gpui::Div {
    div()
        .w_full()
        .min_w_0()
        .px_2()
        .py_1()
        .text_sm()
        .cursor_pointer()
        .when(selected, |el| {
            el.bg(theme_token("list.selected")).text_color(primary_fg())
        })
        .when(!selected, |el| {
            el.hover(|s| s.bg(theme_token("list.hover")))
        })
        .child(label.into())
}

/// Cursor-style iOS/Tailwind toggle switch.
pub fn cursor_switch(checked: bool) -> gpui::Div {
    let bg = if checked {
        theme_token("sem.success")
    } else {
        theme_token_alpha("separator", 0.7)
    };
    div()
        .w(px(36.))
        .h(px(20.))
        .rounded(px(10.))
        .bg(bg)
        .p(px(2.))
        .flex()
        .items_center()
        .cursor_pointer()
        .child(
            div()
                .size(px(16.))
                .rounded(px(8.))
                .bg(gpui::rgb(0xffffff))
                .shadow_sm()
                .when(checked, |el| el.ml(px(16.))),
        )
}

/// Cursor-style secondary action button (e.g. "Open ↗", "Import", "Show").
pub fn cursor_secondary_btn(label: impl Into<String>) -> gpui::Div {
    div()
        .px_3()
        .py_1()
        .text_xs()
        .font_weight(gpui::FontWeight::MEDIUM)
        .rounded(radius_sm())
        .bg(theme_token("chrome.button.bg"))
        .border_1()
        .border_color(theme_token("chrome.button.border"))
        .text_color(theme_token("fg.primary"))
        .hover(|s| s.bg(theme_token("chrome.button.hover")))
        .cursor_pointer()
        .child(label.into())
}

/// Cursor-style notification banner (blue announcement card).
pub fn cursor_banner(text: impl Into<String>, action_label: impl Into<String>) -> gpui::Div {
    div()
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .p_3()
        .mb_4()
        .rounded(radius_md())
        .bg(theme_token_alpha("accent.primary", 0.08))
        .border_1()
        .border_color(theme_token_alpha("accent.primary", 0.25))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .text_sm()
                .text_color(theme_token("fg.primary"))
                .child(text.into()),
        )
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap_2()
                .child(cursor_secondary_btn(action_label)),
        )
}

/// Cursor-style settings row with Left: Title + Subtitle, Right: Control.
pub fn cursor_settings_row(
    title: impl Into<String>,
    hint: Option<impl Into<String>>,
    control: impl IntoElement,
) -> gpui::Div {
    div()
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .py_3()
        .border_b_1()
        .border_color(faint_separator())
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap_0p5()
                .child(
                    div()
                        .text_sm()
                        .font_weight(gpui::FontWeight::MEDIUM)
                        .text_color(theme_token("fg.primary"))
                        .child(title.into()),
                )
                .when_some(hint, |el, h| {
                    el.child(
                        div()
                            .text_xs()
                            .text_color(theme_token("fg.muted"))
                            .child(h.into()),
                    )
                }),
        )
        .child(
            div()
                .flex_shrink_0()
                .ml_4()
                .child(control),
        )
}

/// Cursor-style status badge (e.g. `Pro Plan`, `DONE 17`).
pub fn cursor_badge(label: impl Into<String>, color: gpui::Hsla, bg: gpui::Hsla) -> gpui::Div {
    div()
        .px_2()
        .py(px(1.))
        .rounded(radius_sm())
        .bg(bg)
        .text_xs()
        .font_weight(gpui::FontWeight::SEMIBOLD)
        .text_color(color)
        .child(label.into())
}
