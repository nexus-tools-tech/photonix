//! Caret-aligned inline prompt for instruction-driven ghost completion.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InlinePromptKind {
    /// Ctrl+K / Ctrl+Space — insert infill at caret.
    Infill,
    /// Right-click AI modify — rewrite selection in place.
    Rewrite,
}

pub const PROMPT_MAX_WIDTH_PX: f32 = 520.0;
pub const PROMPT_MARGIN_PX: f32 = 8.0;
pub const PROMPT_VISIBLE_LINES: u32 = 2;
/// Two input lines + compact padding; used to flip the box above the caret.
pub const PROMPT_ESTIMATED_HEIGHT_PX: f32 = 64.0;

/// Origin `(left, top)` in pixels relative to the editor container.
#[allow(clippy::too_many_arguments)]
pub fn ghost_prompt_origin(
    caret_x: f32,
    caret_y: f32,
    line_h: f32,
    prompt_h: f32,
    prompt_w: f32,
    editor_left: f32,
    editor_top: f32,
    editor_w: f32,
    editor_h: f32,
    pin_left: bool,
) -> (f32, f32) {
    let content_left = editor_left + PROMPT_MARGIN_PX;
    let content_right = editor_left + editor_w - PROMPT_MARGIN_PX;
    let content_top = editor_top + PROMPT_MARGIN_PX;
    let content_bottom = editor_top + editor_h - PROMPT_MARGIN_PX;

    let prompt_w = prompt_w.min((editor_w - 2.0 * PROMPT_MARGIN_PX).max(160.0));

    let mut x = if pin_left { content_left } else { caret_x };
    let mut y = caret_y + line_h + PROMPT_MARGIN_PX;
    if y + prompt_h > content_bottom {
        y = caret_y - prompt_h - PROMPT_MARGIN_PX;
    }
    if y < content_top {
        y = content_top;
    }

    x = x.max(content_left);
    x = x.min(content_right - prompt_w);

    (x - editor_left, y - editor_top)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn places_prompt_below_caret_when_room() {
        let (left, top) = ghost_prompt_origin(
            100.0, 50.0, 20.0, 80.0, 400.0, 0.0, 0.0, 800.0, 600.0, false,
        );
        assert!(top > 50.0);
        assert!(left >= PROMPT_MARGIN_PX);
    }

    #[test]
    fn flips_above_when_near_bottom() {
        let (left, top) = ghost_prompt_origin(
            100.0, 550.0, 20.0, 80.0, 400.0, 0.0, 0.0, 800.0, 600.0, false,
        );
        assert!(top < 550.0);
        assert!(left >= PROMPT_MARGIN_PX);
    }

    #[test]
    fn two_line_box_is_compact() {
        assert_eq!(PROMPT_VISIBLE_LINES, 2);
        const { assert!(PROMPT_ESTIMATED_HEIGHT_PX <= 72.0) };
        const { assert!(PROMPT_ESTIMATED_HEIGHT_PX >= 48.0) };
        let (left, top) = ghost_prompt_origin(
            100.0,
            50.0,
            20.0,
            PROMPT_ESTIMATED_HEIGHT_PX,
            400.0,
            0.0,
            0.0,
            800.0,
            600.0,
            false,
        );
        assert!(top > 50.0);
        assert!(left >= PROMPT_MARGIN_PX);
    }

    #[test]
    fn rewrite_prompt_pins_to_editor_left() {
        let (left, _) = ghost_prompt_origin(
            320.0,
            50.0,
            20.0,
            PROMPT_ESTIMATED_HEIGHT_PX,
            400.0,
            0.0,
            0.0,
            800.0,
            600.0,
            true,
        );
        assert_eq!(left, PROMPT_MARGIN_PX);
    }
}
