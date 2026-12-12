pub mod buffer_search;
mod element;
mod events;
mod ghost;
mod ghost_prompt;
pub mod gpui_shape;
mod large_file;
pub(crate) mod layout;
pub mod line_shape_cache;
mod movement;
mod position_cache;
pub mod prepaint_proxy;
mod signals;
mod text_bridge;
mod view;

pub use events::EditorUiEvent;

pub use buffer_search::materialize_if_small;
pub use text_bridge::{
    lines_text, materialize_for_export, materialize_for_lsp, prefix_chars, selection_byte_range,
    ExportTooLarge, EXPORT_MATERIALIZE_CAP,
};

pub use gpui_shape::{viewport_shape_line_work, viewport_shape_line_work_with_overscan};
pub use large_file::{
    minimap_bar_count, FeatureOverrideKind, FeatureOverrides, FileScale, GateContext, MinimapBar,
    MinimapSnapshot, HUGE_FILE_LINE_THRESHOLD, WARN_FILE_BYTE_THRESHOLD,
};
pub use prepaint_proxy::{
    keystroke_cpu_work, shape_cold_line_cpu_work, viewport_prepaint_cpu_work,
    viewport_prepaint_cpu_work_with_overscan, wrap_ranges_for_line,
};
pub use signals::{EditorSignalSnapshot, EditorSignals, PanelRenderState};
pub use view::{
    consume_ghost_pending, line_height_for_scale, register_editor_bindings, EditorContextMenu,
    EditorView, SemanticHighlightMode, SemanticHighlightSpan, LARGE_FILE_LINE_THRESHOLD,
};
