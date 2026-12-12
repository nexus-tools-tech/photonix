//! Shared vertical scrollbar metrics, thumb painting, and drag interaction.

use std::cell::RefCell;
use std::collections::HashMap;

use gpui::{
    div, point, prelude::*, px, size, Bounds, MouseButton, MouseMoveEvent, Pixels, ScrollHandle,
    ScrollWheelEvent, Window,
};

use crate::color_util::theme_token_alpha;
use crate::ui::metrics::{
    metrics, scrollbar_min_thumb, scrollbar_thumb_opacity, scrollbar_thumb_opacity_hover,
    scrollbar_width, scrollbar_width_hover, wheel_line,
};

pub fn scrollbar_width_px() -> Pixels {
    scrollbar_width()
}

pub fn scrollbar_width_hover_px() -> Pixels {
    scrollbar_width_hover()
}

pub fn scrollbar_width_hover_f32() -> f32 {
    metrics().scrollbar_width_hover
}

pub fn scrollbar_min_thumb_f32() -> f32 {
    crate::ui::metrics::scrollbar_min_thumb_f32()
}

fn thumb_opacity() -> f32 {
    scrollbar_thumb_opacity()
}

fn thumb_opacity_hover() -> f32 {
    scrollbar_thumb_opacity_hover()
}

thread_local! {
    static SCROLLBAR_DRAGS: RefCell<HashMap<String, ScrollbarDrag>> =
        RefCell::new(HashMap::new());
}

pub fn scrollbar_drag_begin(key: &str, drag: ScrollbarDrag) {
    SCROLLBAR_DRAGS.with(|m| {
        m.borrow_mut().insert(key.to_string(), drag);
    });
}

pub fn scrollbar_drag_get(key: &str) -> Option<ScrollbarDrag> {
    SCROLLBAR_DRAGS.with(|m| m.borrow().get(key).copied())
}

pub fn scrollbar_drag_end(key: &str) {
    SCROLLBAR_DRAGS.with(|m| {
        m.borrow_mut().remove(key);
    });
}

pub fn next_scroll_offset(current: f32, delta_y: f32, max: f32) -> f32 {
    (current - delta_y).clamp(0.0, max.max(0.0))
}

pub fn apply_scroll_wheel(scroll: &ScrollHandle, event: &ScrollWheelEvent, line_height: Pixels) {
    let max = scroll.max_offset().height;
    if max <= px(0.) {
        return;
    }
    let current = (-scroll.offset().y).max(px(0.));
    let delta = event.delta.pixel_delta(line_height);
    let new_off = next_scroll_offset(f32::from(current), f32::from(delta.y), f32::from(max));
    scroll.set_offset(point(px(0.), px(-new_off)));
}

#[derive(Debug, Clone, Copy)]
pub struct ScrollbarDrag {
    pub start_y: f32,
    pub start_offset: f32,
    pub thumb_height: f32,
}

pub fn apply_scroll_drag(scroll: &ScrollHandle, event: &MouseMoveEvent, drag: ScrollbarDrag) {
    let max = f32::from(scroll.max_offset().height.max(px(0.)));
    let viewport = f32::from(scroll.bounds().size.height.max(px(0.)));
    let travel = (viewport - drag.thumb_height).max(0.0);
    if travel <= 0.0 || max <= 0.0 {
        return;
    }
    let ratio = max / travel;
    let dy = f32::from(event.position.y) - drag.start_y;
    let new_off = (drag.start_offset + dy * ratio).clamp(0.0, max);
    scroll.set_offset(point(px(0.), px(-new_off)));
}

#[derive(Debug, Clone, Copy)]
pub struct ScrollbarThumb {
    pub thumb_top: Pixels,
    pub thumb_height: Pixels,
    pub scrollable: bool,
}

pub fn scrollbar_thumb_metrics(
    offset_y: Pixels,
    max_offset_y: Pixels,
    viewport_height: Pixels,
) -> ScrollbarThumb {
    let viewport = viewport_height.max(px(0.));
    let max_y = max_offset_y.max(px(0.));
    let content_extent = viewport + max_y;
    let scrollable = max_y > px(0.) && viewport > px(0.);
    let thumb_height = if scrollable {
        (viewport * (viewport / content_extent)).max(scrollbar_min_thumb())
    } else {
        viewport
    };
    let thumb_travel = (viewport - thumb_height).max(px(0.));
    let thumb_top = if max_y > px(0.) {
        thumb_travel * (offset_y / max_y)
    } else {
        px(0.)
    };
    ScrollbarThumb {
        thumb_top,
        thumb_height,
        scrollable,
    }
}

pub fn h_scrollbar_thumb_metrics(
    scroll_x: f32,
    max_scroll: f32,
    track_width: f32,
) -> ScrollbarThumb {
    scrollbar_thumb_metrics(
        px(scroll_x),
        px(max_scroll.max(0.0)),
        px(track_width.max(0.0)),
    )
}

pub fn paint_scrollbar_thumb_horizontal(
    window: &mut Window,
    track_left: Pixels,
    track_bottom: Pixels,
    thumb: ScrollbarThumb,
    hovered: bool,
) {
    if !thumb.scrollable {
        return;
    }
    let height = if hovered {
        scrollbar_width_hover_px()
    } else {
        scrollbar_width_px()
    };
    let opacity = if hovered {
        thumb_opacity_hover()
    } else {
        thumb_opacity()
    };
    let thumb_bounds = Bounds {
        origin: gpui::point(track_left + thumb.thumb_top, track_bottom - height + px(1.)),
        size: size(thumb.thumb_height, height - px(2.)),
    };
    window.paint_quad(gpui::fill(
        thumb_bounds,
        theme_token_alpha("chrome.muted", opacity),
    ));
}

pub fn paint_scrollbar_thumb(
    window: &mut Window,
    track_right: Pixels,
    track_top: Pixels,
    thumb: ScrollbarThumb,
    hovered: bool,
) {
    if !thumb.scrollable {
        return;
    }
    let width = if hovered {
        scrollbar_width_hover_px()
    } else {
        scrollbar_width_px()
    };
    let opacity = if hovered {
        thumb_opacity_hover()
    } else {
        thumb_opacity()
    };
    let thumb_bounds = Bounds {
        origin: gpui::point(track_right - width + px(1.), track_top + thumb.thumb_top),
        size: size(width - px(2.), thumb.thumb_height),
    };
    window.paint_quad(gpui::fill(
        thumb_bounds,
        theme_token_alpha("chrome.muted", opacity),
    ));
}

pub fn scrollbar_track_element(
    id: impl Into<gpui::ElementId>,
    thumb: ScrollbarThumb,
) -> gpui::Stateful<gpui::Div> {
    let element_id: gpui::ElementId = id.into();
    let group_id = format!("scrollbar-vtrack-{element_id:?}");
    let width = scrollbar_width_px();
    let width_hover = scrollbar_width_hover_px();
    let opacity = thumb_opacity();
    let opacity_hover = thumb_opacity_hover();
    div()
        .id(element_id)
        .cursor_default()
        .group(group_id.clone())
        .w(width)
        .flex_shrink_0()
        .h_full()
        .hover(|s| s.w(width_hover))
        .child(
            div()
                .relative()
                .size_full()
                .bg(theme_token_alpha("chrome.muted", 0.06))
                .when(thumb.scrollable, |track| {
                    track.child(
                        div()
                            .absolute()
                            .top(thumb.thumb_top)
                            .left(px(0.))
                            .right(px(0.))
                            .h(thumb.thumb_height)
                            .bg(theme_token_alpha("chrome.muted", opacity))
                            .rounded_sm()
                            .group_hover(group_id, |s| {
                                s.bg(theme_token_alpha("chrome.muted", opacity_hover))
                            }),
                    )
                }),
        )
}

pub fn scrollbar_track_interactive(
    id: impl Into<gpui::ElementId>,
    thumb: ScrollbarThumb,
    scroll: ScrollHandle,
    drag_key: String,
) -> gpui::Stateful<gpui::Div> {
    let key_down = drag_key.clone();
    let scroll_down = scroll.clone();
    let scroll_wheel = scroll.clone();
    let thumb_h = f32::from(thumb.thumb_height);

    scrollbar_track_element(id, thumb)
        .on_scroll_wheel(move |event, _, cx| {
            apply_scroll_wheel(&scroll_wheel, event, wheel_line());
            cx.stop_propagation();
        })
        .on_mouse_down(MouseButton::Left, move |event, _window, cx| {
            let max = f32::from(scroll_down.max_offset().height.max(px(0.)));
            if max <= 0.0 {
                return;
            }
            let start_offset = f32::from((-scroll_down.offset().y).max(px(0.)));
            scrollbar_drag_begin(
                &key_down,
                ScrollbarDrag {
                    start_y: f32::from(event.position.y),
                    start_offset,
                    thumb_height: thumb_h,
                },
            );
            cx.stop_propagation();
        })
}

#[cfg(test)]
mod scrollbar_tests {
    use super::next_scroll_offset;

    #[test]
    fn wheel_down_increases_offset() {
        assert_eq!(next_scroll_offset(10.0, -22.0, 100.0), 32.0);
    }

    #[test]
    fn wheel_up_decreases_offset() {
        assert_eq!(next_scroll_offset(10.0, 22.0, 100.0), 0.0);
    }

    #[test]
    fn offset_clamps_to_max() {
        assert_eq!(next_scroll_offset(90.0, -50.0, 100.0), 100.0);
    }
}
