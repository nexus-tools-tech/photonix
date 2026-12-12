//! Shared caret geometry and blink phase for the editor and inline inputs.

use std::time::Duration;

use gpui::{fill, point, px, size, Bounds, Context, Pixels, Point, Window};

use crate::color_util::theme_token;

pub const BLINK_INTERVAL: Duration = Duration::from_millis(530);
pub const CARET_WIDTH: f32 = 1.5;

pub fn caret_bounds(origin: Point<Pixels>, line_height: Pixels) -> Bounds<Pixels> {
    let line_h = f32::from(line_height);
    let inset = (line_h * 0.12).clamp(1.5, 3.0);
    let height = (line_h - inset * 2.).max(8.);
    Bounds::new(
        point(origin.x, origin.y + px(inset)),
        size(px(CARET_WIDTH), px(height)),
    )
}

pub fn paint_caret(window: &mut Window, origin: Point<Pixels>, line_height: Pixels) {
    window.paint_quad(fill(
        caret_bounds(origin, line_height),
        theme_token("editor.cursor"),
    ));
}

#[derive(Debug)]
pub struct CaretBlink {
    visible: bool,
    armed: bool,
    running: bool,
    generation: u64,
    last_polled_generation: u64,
}

impl Default for CaretBlink {
    fn default() -> Self {
        Self {
            visible: true,
            armed: false,
            running: false,
            generation: 0,
            last_polled_generation: 0,
        }
    }
}

impl CaretBlink {
    pub fn visible(&self) -> bool {
        self.visible
    }

    pub fn reset(&mut self) {
        self.visible = true;
        self.generation = self.generation.wrapping_add(1);
    }

    pub fn on_focus_change(&mut self, focused: bool) {
        if focused {
            if !self.armed {
                self.armed = true;
                self.visible = true;
                self.generation = self.generation.wrapping_add(1);
            }
        } else if self.armed {
            self.armed = false;
            self.visible = true;
        }
    }

    pub fn tick(&mut self) -> bool {
        if !self.armed {
            self.running = false;
            self.visible = true;
            return false;
        }
        if self.generation != self.last_polled_generation {
            self.last_polled_generation = self.generation;
            self.visible = true;
            return true;
        }
        self.visible = !self.visible;
        true
    }

    pub fn poll<V: 'static>(&mut self, cx: &mut Context<V>) -> bool {
        let keep = self.tick();
        cx.notify();
        keep
    }

    pub fn start_if_needed<V: 'static>(
        &mut self,
        cx: &mut Context<V>,
        project: fn(&mut V) -> &mut CaretBlink,
    ) {
        if self.running || !self.armed {
            return;
        }
        self.running = true;
        cx.spawn(async move |view, cx| loop {
            crate::async_util::sleep(BLINK_INTERVAL).await;
            let keep = view
                .update(cx, |this, cx| project(this).poll(cx))
                .unwrap_or(false);
            if !keep {
                break;
            }
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{point, px};

    #[test]
    fn caret_is_inset_and_thinner_than_legacy_bar() {
        let b = caret_bounds(point(px(10.), px(0.)), px(20.));
        assert!(f32::from(b.size.width) <= 1.5);
        assert!(f32::from(b.size.height) < 20.);
        assert!(f32::from(b.origin.y) > 0.);
        assert_eq!(f32::from(b.origin.x), 10.);
    }

    #[test]
    fn focused_caret_toggles() {
        let mut blink = CaretBlink::default();
        blink.on_focus_change(true);
        assert!(blink.visible());
        assert!(blink.tick());
        assert!(blink.visible());
        assert!(blink.tick());
        assert!(!blink.visible());
        assert!(blink.tick());
        assert!(blink.visible());
    }

    #[test]
    fn reset_keeps_caret_visible_for_a_cycle() {
        let mut blink = CaretBlink::default();
        blink.on_focus_change(true);
        blink.tick();
        blink.tick();
        assert!(!blink.visible());
        blink.reset();
        assert!(blink.visible());
        assert!(blink.tick());
        assert!(blink.visible());
        assert!(blink.tick());
        assert!(!blink.visible());
    }

    #[test]
    fn blur_stops_blink_and_shows_caret() {
        let mut blink = CaretBlink::default();
        blink.on_focus_change(true);
        blink.tick();
        blink.tick();
        blink.on_focus_change(false);
        assert!(!blink.tick());
        assert!(blink.visible());
    }
}
