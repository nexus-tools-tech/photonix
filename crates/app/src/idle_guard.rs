//! Guards against running idle work during editor prepaint (plan §3.4).

use std::cell::Cell;

thread_local! {
    static IN_EDITOR_PREPARENT: Cell<bool> = const { Cell::new(false) };
}

pub fn enter_editor_prepaint() {
    IN_EDITOR_PREPARENT.with(|f| f.set(true));
}

pub fn exit_editor_prepaint() {
    IN_EDITOR_PREPARENT.with(|f| f.set(false));
}

pub fn in_editor_prepaint() -> bool {
    IN_EDITOR_PREPARENT.with(|f| f.get())
}

/// `poll_idle` must never run while `EditorElement::prepaint` is active.
pub fn assert_idle_not_during_prepaint() {
    debug_assert!(
        !in_editor_prepaint(),
        "poll_idle must not run during EditorElement::prepaint"
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prepaint_guard_tracks_nested_scope() {
        assert!(!in_editor_prepaint());
        enter_editor_prepaint();
        assert!(in_editor_prepaint());
        exit_editor_prepaint();
        assert!(!in_editor_prepaint());
    }
}
