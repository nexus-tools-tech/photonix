//! Viewport-only list rendering (GPUI `uniform_list` equivalent for fixed-height rows).

use gpui::{div, prelude::*, px, ScrollHandle};

const OVERSCAN_ROWS: usize = 2;

/// Render only rows visible in the scroll viewport (plus overscan).
pub fn virtual_fixed_list(
    scroll: &ScrollHandle,
    item_count: usize,
    row_height: f32,
    mut build_row: impl FnMut(usize) -> gpui::Div,
) -> impl IntoElement {
    if item_count == 0 {
        return div().w_full().into_any_element();
    }
    let row_h = row_height.max(1.0);
    let total_height = row_h * item_count as f32;
    let offset_y = f32::from((-scroll.offset().y).max(px(0.)));
    let viewport_h = f32::from(scroll.bounds().size.height.max(px(1.)));
    let start = ((offset_y / row_h).floor() as usize).saturating_sub(OVERSCAN_ROWS);
    let visible = (viewport_h / row_h).ceil() as usize + OVERSCAN_ROWS * 2 + 1;
    let end = (start + visible).min(item_count);

    div()
        .w_full()
        .h(px(total_height))
        .relative()
        .children((start..end).map(|index| {
            div()
                .absolute()
                .top(px(row_h * index as f32))
                .left_0()
                .right_0()
                .h(px(row_h))
                .child(build_row(index))
        }))
        .into_any_element()
}
