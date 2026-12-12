//! Editor semantic signals for fine-grained RootView invalidation.

use std::cell::Cell;

#[derive(Debug, Default)]
pub struct EditorSignals {
    pub buffer_rev: Cell<u64>,
    pub cursor_rev: Cell<u64>,
    pub selection_rev: Cell<u64>,
    pub dirty_rev: Cell<u64>,
}

impl EditorSignals {
    pub fn bump_buffer(&self) {
        self.buffer_rev.set(self.buffer_rev.get().wrapping_add(1));
        self.dirty_rev.set(self.dirty_rev.get().wrapping_add(1));
    }

    pub fn bump_cursor(&self) {
        self.cursor_rev.set(self.cursor_rev.get().wrapping_add(1));
    }

    pub fn bump_selection(&self) {
        self.selection_rev
            .set(self.selection_rev.get().wrapping_add(1));
        self.bump_cursor();
    }

    pub fn snapshot(&self) -> EditorSignalSnapshot {
        EditorSignalSnapshot {
            buffer_rev: self.buffer_rev.get(),
            cursor_rev: self.cursor_rev.get(),
            selection_rev: self.selection_rev.get(),
            dirty_rev: self.dirty_rev.get(),
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct EditorSignalSnapshot {
    pub buffer_rev: u64,
    pub cursor_rev: u64,
    pub selection_rev: u64,
    pub dirty_rev: u64,
}

#[derive(Debug, Default, Clone, Copy)]
pub struct PanelRenderState {
    pub last_buffer_rev: u64,
    pub last_cursor_rev: u64,
    pub last_selection_rev: u64,
}

impl PanelRenderState {
    pub fn needs_aux_panels(&self, signals: EditorSignalSnapshot) -> bool {
        signals.buffer_rev != self.last_buffer_rev
    }

    pub fn needs_status_bar(&self, signals: EditorSignalSnapshot) -> bool {
        signals.cursor_rev != self.last_cursor_rev || signals.buffer_rev != self.last_buffer_rev
    }

    pub fn mark_aux(&mut self, signals: EditorSignalSnapshot) {
        self.last_buffer_rev = signals.buffer_rev;
    }

    pub fn mark_status(&mut self, signals: EditorSignalSnapshot) {
        self.last_buffer_rev = signals.buffer_rev;
        self.last_cursor_rev = signals.cursor_rev;
    }
}
