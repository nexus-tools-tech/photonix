//! Editor semantic events for chrome `cx.subscribe` wiring.

use gpui::EventEmitter;

#[derive(Clone, Debug)]
pub enum EditorUiEvent {
    CursorOrSelection,
    BufferEdit,
    SaveRequested,
    SaveAsRequested,
    GotoDefinitionRequested,
    CtrlHoverChanged(Option<(usize, usize, String)>),
}

impl EventEmitter<EditorUiEvent> for crate::editor::EditorView {}
