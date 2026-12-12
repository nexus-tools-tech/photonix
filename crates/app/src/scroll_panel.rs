//! Scroll container with a always-visible vertical scrollbar (GPUI only reserves space).

use gpui::{div, prelude::*, px, MouseButton, ScrollHandle};

use crate::scrollbar::{
    apply_scroll_drag, apply_scroll_wheel, scrollbar_drag_end, scrollbar_drag_get,
    scrollbar_thumb_metrics, scrollbar_track_interactive,
};

pub fn vertical_scroll_panel(
    id: impl Into<gpui::ElementId>,
    scroll: ScrollHandle,
    content: impl IntoElement,
) -> gpui::Div {
    let panel_id: gpui::ElementId = id.into();
    let offset_y = (-scroll.offset().y).max(px(0.));
    let max_y = scroll.max_offset().height.max(px(0.));
    let viewport = scroll.bounds().size.height.max(px(0.));
    let thumb = scrollbar_thumb_metrics(offset_y, max_y, viewport);
    let scroll_wheel = scroll.clone();
    let drag_key = format!("{panel_id:?}");
    let drag_key_move = drag_key.clone();
    let drag_key_up = drag_key.clone();
    let drag_key_out = drag_key.clone();
    let scroll_move = scroll.clone();

    div()
        .flex_1()
        .min_h_0()
        .min_w_0()
        .w_full()
        .h_full()
        .overflow_hidden()
        .flex()
        .flex_row()
        .on_scroll_wheel(move |event, _, cx| {
            apply_scroll_wheel(&scroll_wheel, event, crate::ui::metrics::wheel_line());
            cx.stop_propagation();
        })
        .on_mouse_move(move |event, _, _| {
            if let Some(d) = scrollbar_drag_get(&drag_key_move) {
                apply_scroll_drag(&scroll_move, event, d);
            }
        })
        .on_mouse_up(MouseButton::Left, move |_, _, _| {
            scrollbar_drag_end(&drag_key_up);
        })
        .on_mouse_up_out(MouseButton::Left, move |_, _, _| {
            scrollbar_drag_end(&drag_key_out);
        })
        .child(
            div()
                .id(panel_id.clone())
                .flex_1()
                .min_h_0()
                .min_w_0()
                .h_full()
                .overflow_y_scroll()
                .overflow_x_hidden()
                .track_scroll(&scroll)
                .child(content),
        )
        .child(scrollbar_track_interactive(
            (panel_id, "scrollbar-vtrack"),
            thumb,
            scroll,
            drag_key,
        ))
}
