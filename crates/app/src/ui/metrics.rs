//! Resolved layout metrics — forwards to photonix-theme effective metrics.

use gpui::{px, Pixels};

pub fn metrics() -> photonix_theme::ThemeMetrics {
    photonix_theme::effective_metrics()
}

pub fn titlebar_h() -> Pixels {
    px(metrics().titlebar_h)
}

pub fn toolbar_h() -> Pixels {
    px(metrics().toolbar_h)
}

pub fn tab_h() -> f32 {
    metrics().tab_h
}

pub fn status_h() -> f32 {
    metrics().status_h
}

pub fn activity_w() -> Pixels {
    px(metrics().activity_w)
}

pub fn activity_tab_h() -> Pixels {
    px(metrics().activity_tab_h)
}

pub fn tree_row_h() -> f32 {
    metrics().tree_row_h
}

pub fn island_gap() -> Pixels {
    px(metrics().island_gap)
}

pub fn island_radius() -> Pixels {
    px(metrics().island_radius)
}

pub fn scrollbar_width() -> Pixels {
    px(metrics().scrollbar_width)
}

pub fn scrollbar_width_hover() -> Pixels {
    px(metrics().scrollbar_width_hover)
}

pub fn scrollbar_thumb_opacity() -> f32 {
    metrics().scrollbar_thumb_opacity
}

pub fn scrollbar_thumb_opacity_hover() -> f32 {
    metrics().scrollbar_thumb_opacity_hover
}

pub fn space_xs() -> Pixels {
    px(metrics().space_xs)
}

pub fn space_sm() -> Pixels {
    px(metrics().space_sm)
}

pub fn space_md() -> Pixels {
    px(metrics().space_md)
}

pub fn space_lg() -> Pixels {
    px(metrics().space_lg)
}

pub fn space_xl() -> Pixels {
    px(metrics().space_xl)
}

pub fn icon_sm() -> Pixels {
    px(metrics().icon_sm)
}

pub fn icon_md() -> Pixels {
    px(metrics().icon_md)
}

pub fn icon_lg() -> Pixels {
    px(metrics().icon_lg)
}

pub fn toolbar_btn() -> Pixels {
    px(metrics().toolbar_btn)
}

pub fn tab_min_w() -> Pixels {
    px(metrics().tab_min_w)
}

pub fn tab_max_w() -> Pixels {
    px(metrics().tab_max_w)
}

pub fn file_tree_indent() -> Pixels {
    px(metrics().file_tree_indent)
}

pub fn resize_handle() -> Pixels {
    px(metrics().resize_handle)
}

pub fn window_ctrl_w() -> Pixels {
    px(metrics().window_ctrl_w)
}

pub fn radius_sm() -> Pixels {
    px(metrics().radius_sm)
}

pub fn radius_md() -> Pixels {
    px(metrics().radius_md)
}

pub fn radius_lg() -> Pixels {
    px(metrics().radius_lg)
}

pub fn chat_send() -> Pixels {
    px(metrics().chat_send)
}

pub fn close_icon() -> Pixels {
    px(metrics().close_icon)
}

pub fn menu_item_h() -> Pixels {
    px(metrics().menu_item_h)
}

pub fn menu_bar_height() -> f32 {
    metrics().toolbar_h
}

pub fn ui_font_size() -> f32 {
    photonix_theme::effective_typography().ui_size
}

pub fn editor_font_size() -> f32 {
    photonix_theme::effective_typography().editor_size
}

pub fn titlebar_icon_size() -> Pixels {
    px(metrics().toolbar_btn)
}

pub fn empty_state_icon_size() -> Pixels {
    px(metrics().icon_lg * 2.5)
}

pub fn tab_scroll_btn_width() -> Pixels {
    px(metrics().toolbar_btn)
}

pub fn modal_sm_w() -> Pixels {
    px(metrics().modal_sm_w)
}

pub fn modal_md_w() -> Pixels {
    px(metrics().modal_md_w)
}

pub fn modal_lg_w() -> Pixels {
    px(metrics().modal_lg_w)
}

pub fn modal_lg_h() -> Pixels {
    px(metrics().modal_lg_h)
}

pub fn search_dialog_w() -> Pixels {
    px(metrics().search_dialog_w)
}

pub fn search_dialog_h() -> Pixels {
    px(metrics().search_dialog_h)
}

pub fn input_h() -> Pixels {
    px(metrics().input_h)
}

pub fn bottom_panel_h() -> f32 {
    metrics().bottom_panel_h
}

pub fn island_header_h() -> Pixels {
    px(metrics().island_header_h)
}

/// Compact path crumbs under the editor tab strip (not PSI).
pub fn crumb_h() -> f32 {
    (metrics().island_header_h - 6.).clamp(18., 24.)
}

pub fn search_label_w() -> Pixels {
    px(metrics().search_label_w)
}

pub fn search_chip_indent() -> Pixels {
    px(metrics().search_chip_indent)
}

pub fn search_action_col_w() -> Pixels {
    px(metrics().search_action_col_w)
}

pub fn palette_list_max_h() -> Pixels {
    px(metrics().palette_list_max_h)
}

pub fn context_menu_min_w() -> Pixels {
    px(metrics().context_menu_min_w)
}

pub fn settings_nav_w() -> Pixels {
    px(metrics().settings_nav_w)
}

pub fn menu_label_min_w() -> Pixels {
    px(metrics().menu_label_min_w)
}

pub fn tool_separator_h() -> Pixels {
    px(metrics().tool_separator_h)
}

pub fn file_tree_guide_x() -> Pixels {
    px(metrics().file_tree_guide_x)
}

pub fn floating_menu_min_w() -> Pixels {
    px(metrics().floating_menu_min_w)
}

pub fn work_area_min_h() -> Pixels {
    px(metrics().work_area_min_h)
}

pub fn chat_bubble_max_w() -> Pixels {
    px(metrics().chat_bubble_max_w)
}

pub fn chat_stream_line_min() -> Pixels {
    px(metrics().chat_stream_line_min)
}

pub fn tab_scroll_step() -> Pixels {
    px(metrics().tab_scroll_step)
}

pub fn preview_heading_size(level: u8) -> Pixels {
    let m = metrics();
    px(match level {
        1 => m.preview_h1,
        2 => m.preview_h2,
        3 => m.preview_h3,
        _ => m.preview_h4,
    })
}

pub fn window_default_w() -> Pixels {
    px(metrics().window_default_w)
}

pub fn window_default_h() -> Pixels {
    px(metrics().window_default_h)
}

pub fn scrollbar_min_thumb() -> Pixels {
    px(metrics().scrollbar_min_thumb)
}

pub fn scrollbar_min_thumb_f32() -> f32 {
    metrics().scrollbar_min_thumb
}

pub fn wheel_line() -> Pixels {
    px(metrics().wheel_line)
}

pub fn dirty_dot() -> Pixels {
    px(metrics().dirty_dot)
}
