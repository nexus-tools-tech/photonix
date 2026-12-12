//! Fine-grained RootView invalidation driven by editor semantic signals.

use crate::editor::{EditorSignalSnapshot, PanelRenderState};
use crate::sidebar::SidebarTab;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct RootInvalidateMask {
    pub status_bar: bool,
    pub tabs: bool,
    pub sidebar_aux: bool,
}

#[derive(Debug, Clone)]
pub struct StatusBarCache {
    pub left: String,
    pub center: String,
    pub right: String,
    cursor_rev: u64,
    buffer_rev: u64,
    dirty_rev: u64,
    doc_dirty: bool,
    host_epoch: u64,
}

impl StatusBarCache {
    pub fn needs_refresh(
        &self,
        signals: EditorSignalSnapshot,
        doc_dirty: bool,
        host_epoch: u64,
    ) -> bool {
        signals.cursor_rev != self.cursor_rev
            || signals.buffer_rev != self.buffer_rev
            || signals.dirty_rev != self.dirty_rev
            || doc_dirty != self.doc_dirty
            || host_epoch != self.host_epoch
    }

    pub fn store(
        &mut self,
        left: String,
        center: String,
        right: String,
        signals: EditorSignalSnapshot,
        doc_dirty: bool,
        host_epoch: u64,
    ) {
        self.left = left;
        self.center = center;
        self.right = right;
        self.cursor_rev = signals.cursor_rev;
        self.buffer_rev = signals.buffer_rev;
        self.dirty_rev = signals.dirty_rev;
        self.doc_dirty = doc_dirty;
        self.host_epoch = host_epoch;
    }

    pub fn invalidate(&mut self) {
        self.cursor_rev = u64::MAX;
    }
}

impl Default for StatusBarCache {
    fn default() -> Self {
        Self {
            left: String::new(),
            center: String::new(),
            right: String::new(),
            cursor_rev: u64::MAX,
            buffer_rev: u64::MAX,
            dirty_rev: u64::MAX,
            doc_dirty: false,
            host_epoch: u64::MAX,
        }
    }
}

pub fn invalidate_mask_for_event(
    event: crate::root_wake::RootWakeEvent,
    panel_state: &PanelRenderState,
    signals: EditorSignalSnapshot,
    dirty_flipped: bool,
    sidebar_tab: SidebarTab,
) -> RootInvalidateMask {
    match event {
        crate::root_wake::RootWakeEvent::CursorOrSelection => RootInvalidateMask {
            status_bar: panel_state.needs_status_bar(signals),
            tabs: false,
            sidebar_aux: false,
        },
        crate::root_wake::RootWakeEvent::BufferEdit => RootInvalidateMask {
            status_bar: dirty_flipped || panel_state.needs_status_bar(signals),
            tabs: dirty_flipped,
            sidebar_aux: panel_state.needs_aux_panels(signals)
                && matches!(
                    sidebar_tab,
                    SidebarTab::Outline | SidebarTab::Preview | SidebarTab::Subtitles
                ),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::root_wake::RootWakeEvent;

    #[test]
    fn buffer_edit_invalidates_status_when_dirty_flips() {
        let panel = PanelRenderState::default();
        let signals = EditorSignalSnapshot {
            buffer_rev: 1,
            cursor_rev: 0,
            selection_rev: 0,
            dirty_rev: 1,
        };
        let mask = invalidate_mask_for_event(
            RootWakeEvent::BufferEdit,
            &panel,
            signals,
            true,
            SidebarTab::Files,
        );
        assert!(mask.status_bar);
        assert!(mask.tabs);
        assert!(
            !mask.sidebar_aux,
            "Files sidebar must not rebuild on editor BufferEdit"
        );
    }

    #[test]
    fn buffer_edit_skips_files_sidebar_aux() {
        let panel = PanelRenderState::default();
        let signals = EditorSignalSnapshot {
            buffer_rev: 2,
            cursor_rev: 1,
            selection_rev: 0,
            dirty_rev: 2,
        };
        let mask = invalidate_mask_for_event(
            RootWakeEvent::BufferEdit,
            &panel,
            signals,
            false,
            SidebarTab::Files,
        );
        assert!(!mask.sidebar_aux);
        assert!(!mask.tabs);
    }

    #[test]
    fn buffer_edit_still_marks_outline_sidebar_aux() {
        let panel = PanelRenderState::default();
        let signals = EditorSignalSnapshot {
            buffer_rev: 2,
            cursor_rev: 1,
            selection_rev: 0,
            dirty_rev: 2,
        };
        let mask = invalidate_mask_for_event(
            RootWakeEvent::BufferEdit,
            &panel,
            signals,
            false,
            SidebarTab::Outline,
        );
        assert!(mask.sidebar_aux);
    }
}
