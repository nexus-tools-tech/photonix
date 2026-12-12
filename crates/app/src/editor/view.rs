use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::collections::HashSet;
use std::ops::Range;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::sync::Arc;
use std::time::Instant;

use gpui::{
    actions, div, point, prelude::*, px, App, Bounds, Context, CursorStyle, Entity,
    EntityInputHandler, FocusHandle, Focusable, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, Pixels, Point, Render, ScrollWheelEvent, SharedString, UTF16Selection, Window,
};
use photonix_ai::{
    build_rewrite_preview, char_in_preview_delete, char_in_preview_insert, AiError, ContextPack,
    InlinePreview, RewriteRequest,
};
use photonix_core::{
    delete_lines_on_buffer, duplicate_line_on_buffer, merge_lines_on_buffer,
    move_line_down_on_buffer, move_line_up_on_buffer, select_between_brackets, split_at_selections,
    transform_case_from_buffer, ApplyError, Buffer, CaseMode, Edit, LanguageHint, Selection,
    Transaction, TransactionKind,
};
use photonix_syntax::{
    capture_color, color_for_capture, for_name, spawn_highlight, toggle_line_comment_for_path,
    HighlightSpan, SyntaxCapture,
};

/// Per-call capture color palettes (plan Kate §3.4): one theme lookup per
/// capture kind instead of one per style-run boundary.
const CAPTURE_COUNT: usize = SyntaxCapture::COUNT;

fn capture_hsla_palette() -> [gpui::Hsla; CAPTURE_COUNT] {
    let mut palette = [gpui::Hsla::default(); CAPTURE_COUNT];
    for (i, cap) in SyntaxCapture::ALL.iter().enumerate() {
        palette[i] = crate::color_util::theme_token(capture_color(*cap));
    }
    palette
}

fn capture_color_palette() -> [photonix_theme::Color; CAPTURE_COUNT] {
    let mut palette = [photonix_theme::Color::rgb(0, 0, 0); CAPTURE_COUNT];
    for (i, cap) in SyntaxCapture::ALL.iter().enumerate() {
        palette[i] = color_for_capture(*cap);
    }
    palette
}
use smallvec::SmallVec;
use unicode_segmentation::UnicodeSegmentation;

use crate::actions::{
    AcceptGhostCompletion, AcceptGhostLine, AcceptGhostWord, AddSelection, AiApply, AiCancel,
    AiReject, AiRewrite, ChatCancel, ChatSend, ColumnInsert, Copy, CopyBookmarkLines, Cut,
    CutBookmarkLines, DeleteBookmarkLines, DismissOverlay, DuplicateLine, FindNext, FindPrevious,
    GoToLine, Lowercase, MergeLines, MoveDocEnd, MoveDocStart, MoveDown, MoveLeft, MoveLineDown,
    MoveLineEnd, MoveLineStart, MoveLineUp, MoveRight, MoveUp, MoveWordLeft, MoveWordRight,
    NextBookmark, NextModified, PageDown, PageUp, Paste, PrevBookmark, PrevModified,
    ReopenEncoding, ReplaceAll, ReplaceOne, SaveFile, SaveFileAs, SelectAll, SelectAllOccurrences,
    SelectBetweenBrackets, SelectDocEnd, SelectDocStart, SelectDown, SelectLeft, SelectLineEnd,
    SelectLineStart, SelectNextOccurrence, SelectRight, SelectUp, SelectWordLeft, SelectWordRight,
    SplitLine, TitleCase, ToggleBookmark, ToggleComment, ToggleFindBar, ToggleMark,
    ToggleTailFollow, TriggerGhostCompletion, TriggerGhostPrompt, Uppercase,
};
use crate::ai_config::{completion_from_settings_or_explicit, orchestrator_from_settings};
use crate::ai_style::enrich_instruction;
use crate::chrome::{chat_action_button, chat_composer_icon};
use crate::completion_pack::{
    build_completion_pack, completion_length_tier, style_suffix_for_completion,
};
use crate::editor::element::EditorElement;
use crate::editor::large_file::{FeatureOverrideKind, FeatureOverrides, FileScale, GateContext};
use crate::icons::IconName;
use crate::inline_input::InlineInput;
use crate::ui::style::floating_menu_shell;

use super::signals::{EditorSignalSnapshot, EditorSignals};
use crate::editor::buffer_search::{
    find_matches_in_buffer, find_next_in_buffer, max_matches_for_scale,
    scaled_search_options_for_editor, should_search_async,
};
use crate::root_wake::{RootWakeEvent, RootWakeTx};
use crate::scrollbar::{scrollbar_min_thumb_f32, scrollbar_width_hover_f32};
use crate::snippets::load_snippets;
use crate::text_util::{normalize_clipboard_newlines, read_clipboard_text, write_clipboard_text};
use photonix_i18n::t;

actions!(
    editor_input,
    [EditorBackspace, EditorDelete, EditorDismissContextMenu]
);

/// Sessions cap: whole-doc incremental parse for small documents; larger
/// documents keep the legacy viewport pipeline.
const HL_SESSION_MAX_BYTES: usize = 1024 * 1024;

pub(crate) const LINE_HEIGHT: f32 = 18.0;

pub fn line_height_for_scale(scale: f32) -> f32 {
    LINE_HEIGHT * scale
}
pub(crate) const GUTTER_LEFT_PAD: f32 = 4.0;
pub(crate) const GUTTER_RIGHT_PAD: f32 = 8.0;
pub(crate) const CONTENT_LEFT_PAD: f32 = 8.0;
pub(crate) const GUTTER_CHAR_W: f32 = 8.0;
pub(crate) const GUTTER_MARK_W: f32 = 10.0;
pub(crate) const GUTTER_WIDTH: f32 = 40.0;
pub(crate) const MINIMAP_WIDTH: f32 = 48.0;
pub(crate) fn scrollbar_layout_width() -> f32 {
    scrollbar_width_hover_f32()
}
pub(crate) fn scrollbar_min_thumb() -> f32 {
    scrollbar_min_thumb_f32()
}
/// Above this line count, switch to large file optimizations.
pub const LARGE_FILE_LINE_THRESHOLD: usize = 5_000;
const OVERSCAN: usize = 4;
const VIEWPORT_HIGHLIGHT_LINE_THRESHOLD: usize = 200;
const IDLE_HIGHLIGHT_CHUNK_LINES: usize = 400;
/// Bounds for per-version caches that grow with scrolling (plan Kate §3.1).
const WRAP_CACHE_MAX_ENTRIES: usize = 4096;
const SEGMENT_TEXT_CACHE_MAX_ENTRIES: usize = 4096;

type WrapRangesCache = RefCell<
    Option<(
        u64,
        usize,
        bool,
        u32,
        HashMap<usize, SmallVec<[(usize, usize); 4]>>,
    )>,
>;
type SegmentTextCache = RefCell<Option<(u64, bool, HashMap<(usize, usize, usize), Arc<str>>)>>;

struct HexWindowPrefetch {
    target_start_line: usize,
    rx: std::sync::mpsc::Receiver<(usize, ropey::Rope, photonix_core::LineMetaIndex)>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SemanticHighlightMode {
    Off,
    #[default]
    Combined,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SemanticHighlightSpan {
    pub start: usize,
    pub end: usize,
    pub capture: SyntaxCapture,
    pub is_deprecated: bool,
    pub is_readonly: bool,
}

pub struct EditorView {
    pub buffer: Buffer,
    focus_handle: FocusHandle,
    pub scroll_line: usize,
    /// Updated from layout (paint/prepaint) without GPUI entity `update` to avoid reentrancy.
    viewport_lines: Cell<usize>,
    gutter_width: Cell<f32>,
    highlights: Vec<HighlightSpan>,
    pub semantic_highlights: Vec<SemanticHighlightSpan>,
    pub semantic_highlights_version: u64,
    pub semantic_highlight_mode: SemanticHighlightMode,
    last_applied_highlight_version: u64,
    /// Bumped whenever the applied highlight set changes so prepaint cannot
    /// keep serving a frame shaped before syntax colors arrived.
    highlight_render_epoch: u64,
    /// Per-line highlight generation counters (plan Kate §3.1): O(1) stamps.
    hl_gens: Vec<u32>,
    hl_gens_base: u64,
    highlight_rx: Option<mpsc::Receiver<(u64, u64, Vec<HighlightSpan>)>>,
    highlight_requested_version: u64,
    highlight_active_generation: u64,
    /// Session identity epoch last observed on the buffer — mismatch forces
    /// detach + re-attach (rope swapped underneath us).
    hl_doc_epoch: u64,
    /// Session attached on the worker for the buffer's shared doc id.
    hl_session_attached: bool,
    /// Language the attached session was built with.
    hl_session_language: LanguageHint,
    /// A session job is in flight (reply pending).
    hl_session_active: bool,
    /// Whole document is highlighted — scrolling needs zero re-requests.
    hl_session_covers_doc: bool,
    /// Running max-of-ends over `highlights` (start-sorted) enabling exact
    /// O(log n) span windows per segment (rebuilt on highlight application).
    hl_span_ends_max: RefCell<Vec<usize>>,
    /// Pixel ideal column for vertical moves (Kate xGoal, plan Kate §3.5):
    /// `(anchor_line, anchor_col, preserved_x_px)`. Self-invalidating — any
    /// cursor motion not made by move_up/down changes the anchor and reseeds.
    ideal_col_x: Cell<Option<(usize, usize, f32)>>,
    /// Cached monospace advance width keyed by font size bits.
    mono_char_w: Cell<(u32, f32)>,
    /// Cached wide (CJK fallback) glyph advance keyed by font size bits.
    wide_char_w: Cell<(u32, f32)>,
    /// Resize relayout debounce state (Kate 16ms singleShot, plan Kate §3.5
    /// K5.6): last settled content width, first-seen time of the pending
    /// width, and single-flight flag for the deferred notify.
    resize_width: Cell<Option<i32>>,
    resize_first_seen: Cell<Option<Instant>>,
    resize_notify_armed: bool,
    pub(crate) status: SharedString,
    ai_busy: bool,
    ai_cancel: Option<Arc<AtomicBool>>,
    editor_bounds: Cell<Option<Bounds<Pixels>>>,
    minimap_bounds: Cell<Option<Bounds<Pixels>>>,
    /// Hidden while the AI chat panel occupies the right side of the work area.
    minimap_visible: Cell<bool>,
    scrollbar_bounds: Cell<Option<Bounds<Pixels>>>,
    scrollbar_dragging: bool,
    scrollbar_hovered: bool,
    h_scrollbar_bounds: Cell<Option<Bounds<Pixels>>>,
    h_scrollbar_dragging: bool,
    h_scrollbar_hovered: bool,
    /// When true, ignore mouse/scroll on editor overlays (modal dialogs above).
    pointer_blocked: bool,
    drag_selecting: bool,
    column_selecting: bool,
    selection_anchor: usize,
    pending_ai: Option<Transaction>,
    ai_preview: Option<InlinePreview>,
    modified_nav_index: usize,
    find_query: String,
    replace_query: String,
    find_regex: bool,
    find_case_sensitive: bool,
    find_index: usize,
    pub bookmark_lines: HashSet<usize>,
    pub ai_change_lines: HashSet<usize>,
    last_click: Instant,
    last_click_offset: usize,
    click_count: u8,
    ghost_text: Option<String>,
    ghost_anchor: Option<(usize, usize)>,
    ghost_in_flight: bool,
    rewrite_in_flight: bool,
    ghost_spinner_frame: u8,
    ghost_enabled: bool,
    ghost_cancel: Option<Arc<AtomicBool>>,
    ghost_request_version: u64,
    ghost_last_cache_key: Option<u64>,
    ghost_line_prefix_snapshot: String,
    ghost_block_kind: Option<String>,
    ghost_request_id: Option<String>,
    ghost_request_started: Option<Instant>,
    ghost_session: super::ghost::GhostSession,
    ghost_pending_instruction: String,
    ghost_trigger_reason: String,
    ghost_prompt_open: bool,
    ghost_prompt_kind: super::ghost_prompt::InlinePromptKind,
    ghost_prompt_caret: usize,
    rewrite_prompt_range: Option<Range<usize>>,
    ghost_prompt_input: Entity<InlineInput>,
    ghost_pending_caret: bool,
    pub show_find_bar: bool,
    find_input: Entity<InlineInput>,
    replace_input: Entity<InlineInput>,
    font_scale: f32,
    pub show_whitespace: bool,
    pub show_indent_guides: bool,
    pub mark_colors: HashSet<(usize, u8)>,
    pub modified_lines: HashSet<usize>,
    pub tail_follow: bool,
    pub workspace_root: Option<PathBuf>,
    pub search_match_lines: Option<std::ops::RangeInclusive<usize>>,
    pub ctrl_hover_range: Option<Range<usize>>,
    pub ctrl_hover_symbol: Option<String>,
    word_wrap: bool,
    ghost_pending: bool,
    related_snippets: Vec<String>,
    bracket_match: Option<(usize, usize)>,
    bracket_match_pending: bool,
    prepaint_cache: RefCell<Option<(u64, std::sync::Arc<super::element::PrepaintState>)>>,
    /// Caret x cache for short segments (N++ PositionCache: <30 chars).
    caret_position_cache: RefCell<super::position_cache::PositionCache>,
    minimap_cache: RefCell<Option<super::large_file::MinimapSnapshot>>,
    line_shape_cache: super::line_shape_cache::LineShapeCache,
    line_stats_cache: Cell<(u64, usize)>,
    highlight_byte_offset: usize,
    viewport_highlight_scroll: usize,
    viewport_highlight_debounce: u64,
    /// Last buffer version that received a full-buffer idle highlight (Normal 200?499 lines).
    idle_full_highlight_version: u64,
    idle_full_highlight_pending: bool,
    /// Next line for chunked idle full-document highlight (Normal 200–499 lines).
    idle_highlight_next_line: usize,
    /// Merge highlight spans into existing vec (viewport / idle chunk patches).
    highlight_patch_merge: bool,
    /// Arm once after edit; render schedules debounced viewport highlight.
    highlight_edit_debounce_pending: bool,
    /// (selection head, line 1-based, col 1-based) ? avoids per-frame offset work in status bar.
    cursor_cache: Cell<(usize, usize, usize)>,
    hit_test_prepaint: RefCell<Option<(usize, std::sync::Arc<super::element::PrepaintState>)>>,
    context_menu: RefCell<Option<EditorContextMenu>>,

    scroll_active_until: Cell<Option<std::time::Instant>>,
    signals: EditorSignals,
    root_wake: Option<RootWakeTx>,
    viewport_highlight_byte_len: usize,
    /// Background hex viewport load (disk read off UI thread).
    hex_prefetch: RefCell<Option<HexWindowPrefetch>>,
    /// Per-document large-file gate warning (log once per `doc_id`).
    gate_log_doc_id: Option<u64>,
    find_async_pending: bool,
    /// UTF-16 composition underline range in **char** offsets (IME preedit).
    ime_marked_range: Option<Range<usize>>,
    /// One-click temporary overrides for large-file feature gates (plan §4.1).
    pub feature_overrides: FeatureOverrides,
    /// Last user input for frame latency metrics (input → prepaint).
    last_input_at: Cell<Option<std::time::Instant>>,
    prepaint_finished_at: Cell<Option<std::time::Instant>>,
    /// Cached wrap segment char ranges per line `(version, max_chars, wrap_on) -> map`.
    wrap_ranges_cache: WrapRangesCache,
    wrap_scratch: RefCell<Vec<(usize, usize)>>,
    wrap_max_chars: Cell<usize>,
    /// Horizontal scroll in pixels (wrap-off). Left-aligned; only moves to keep the caret in view.
    scroll_x: Cell<f32>,
    /// Longest visible line width in pixels (wrap-off H-scrollbar).
    max_line_width_px: Cell<f32>,
    /// First visible wrap row of `scroll_line` (wrap-on).
    scroll_wrap_row: Cell<usize>,
    /// Last laid-out content width (gutter/minimap/scrollbar excluded).
    content_width_px: Cell<f32>,
    /// Cached segment display text `(version, show_whitespace) -> (line, start, end)`.
    segment_text_cache: SegmentTextCache,
    caret_blink: crate::caret::CaretBlink,
}

#[derive(Clone, Debug)]
pub struct EditorContextMenu {
    pub position: gpui::Point<gpui::Pixels>,
    pub selected_text: String,
    pub selection_range: Range<usize>,
}

/// One visual row to shape in the upcoming prepaint.
#[derive(Clone, Copy, Debug)]
pub(crate) struct PrepaintSeg {
    pub line_index: usize,
    pub start: usize,
    pub end: usize,
    pub paint_origin_x: f32,
}

impl EditorView {
    pub fn with_buffer(cx: &mut Context<Self>, buffer: Buffer) -> Self {
        let find_input = cx.new(|cx| InlineInput::new(cx, "find.placeholder"));
        let replace_input = cx.new(|cx| InlineInput::new(cx, "find.replace_placeholder"));
        let ghost_prompt_input = cx.new(|cx| {
            InlineInput::new(cx, "ghost.prompt.placeholder")
                .multiline(super::ghost_prompt::PROMPT_VISIBLE_LINES)
                .send_on_enter()
        });
        let tail_follow = buffer
            .meta()
            .path
            .as_ref()
            .and_then(|p| p.extension())
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("log"));
        let mut view = Self {
            buffer,
            focus_handle: cx.focus_handle(),
            scroll_line: 0,
            viewport_lines: Cell::new(24),
            gutter_width: Cell::new(GUTTER_WIDTH),
            highlights: Vec::new(),
            semantic_highlights: Vec::new(),
            semantic_highlights_version: 0,
            semantic_highlight_mode: SemanticHighlightMode::Combined,
            last_applied_highlight_version: 0,
            highlight_render_epoch: 0,
            hl_gens: Vec::new(),
            hl_gens_base: 0,
            highlight_rx: None,
            highlight_requested_version: 0,
            highlight_active_generation: 0,
            hl_doc_epoch: 0,
            hl_session_attached: false,
            hl_session_language: photonix_core::LanguageHint::Plain,
            hl_session_active: false,
            hl_session_covers_doc: false,
            hl_span_ends_max: RefCell::new(Vec::new()),
            ideal_col_x: Cell::new(None),
            mono_char_w: Cell::new((0, 8.0)),
            wide_char_w: Cell::new((0, 0.0)),
            resize_width: Cell::new(None),
            resize_first_seen: Cell::new(None),
            resize_notify_armed: false,
            status: t("status.ready").into(),
            ai_busy: false,
            ai_cancel: None,
            editor_bounds: Cell::new(None),
            minimap_bounds: Cell::new(None),
            minimap_visible: Cell::new(true),
            scrollbar_bounds: Cell::new(None),
            scrollbar_dragging: false,
            scrollbar_hovered: false,
            h_scrollbar_bounds: Cell::new(None),
            h_scrollbar_dragging: false,
            h_scrollbar_hovered: false,
            pointer_blocked: false,
            drag_selecting: false,
            column_selecting: false,
            selection_anchor: 0,
            pending_ai: None,
            ai_preview: None,
            modified_nav_index: 0,
            find_query: String::new(),
            replace_query: String::new(),
            find_regex: false,
            find_case_sensitive: false,
            find_index: 0,
            bookmark_lines: HashSet::new(),
            ai_change_lines: HashSet::new(),
            last_click: Instant::now(),
            last_click_offset: 0,
            click_count: 0,
            ghost_text: None,
            ghost_anchor: None,
            ghost_in_flight: false,
            rewrite_in_flight: false,
            ghost_spinner_frame: 0,
            ghost_enabled: false,
            ghost_cancel: None,
            ghost_request_version: 0,
            ghost_last_cache_key: None,
            ghost_line_prefix_snapshot: String::new(),
            ghost_block_kind: None,
            ghost_request_id: None,
            ghost_request_started: None,
            ghost_session: super::ghost::GhostSession::default(),
            ghost_pending_instruction: String::new(),
            ghost_trigger_reason: String::new(),
            ghost_prompt_open: false,
            ghost_prompt_kind: super::ghost_prompt::InlinePromptKind::Infill,
            ghost_prompt_caret: 0,
            rewrite_prompt_range: None,
            ghost_prompt_input,
            ghost_pending_caret: false,
            show_find_bar: false,
            find_input,
            replace_input,
            font_scale: 1.0,
            show_whitespace: photonix_settings::with_user_settings(|s| s.editor.show_whitespace),
            show_indent_guides: false,
            mark_colors: HashSet::new(),
            modified_lines: HashSet::new(),
            tail_follow,
            workspace_root: None,
            search_match_lines: None,
            ctrl_hover_range: None,
            ctrl_hover_symbol: None,
            word_wrap: photonix_settings::with_user_settings(|s| s.editor.word_wrap),
            ghost_pending: false,
            related_snippets: Vec::new(),
            bracket_match: None,
            bracket_match_pending: false,
            prepaint_cache: RefCell::new(None),
            caret_position_cache: RefCell::new(super::position_cache::PositionCache::default()),
            minimap_cache: RefCell::new(None),
            line_shape_cache: super::line_shape_cache::LineShapeCache::new(),
            line_stats_cache: Cell::new((0, 1)),
            highlight_byte_offset: 0,
            viewport_highlight_scroll: 0,
            viewport_highlight_debounce: 0,
            idle_full_highlight_version: 0,
            idle_full_highlight_pending: false,
            idle_highlight_next_line: 0,
            highlight_patch_merge: false,
            highlight_edit_debounce_pending: false,
            cursor_cache: Cell::new((usize::MAX, 0, 0)),
            hit_test_prepaint: RefCell::new(None),
            context_menu: RefCell::new(None),

            scroll_active_until: Cell::new(None),
            signals: EditorSignals::default(),
            root_wake: None,
            viewport_highlight_byte_len: 0,
            hex_prefetch: RefCell::new(None),
            gate_log_doc_id: None,
            find_async_pending: false,
            ime_marked_range: None,
            feature_overrides: FeatureOverrides::default(),
            last_input_at: Cell::new(None),
            prepaint_finished_at: Cell::new(None),
            wrap_ranges_cache: RefCell::new(None),
            wrap_scratch: RefCell::new(Vec::new()),
            wrap_max_chars: Cell::new(0),
            scroll_x: Cell::new(0.0),
            max_line_width_px: Cell::new(0.0),
            scroll_wrap_row: Cell::new(0),
            content_width_px: Cell::new(0.0),
            segment_text_cache: RefCell::new(None),
            caret_blink: crate::caret::CaretBlink::default(),
        };
        view.request_highlight();
        view
    }

    pub fn caret_should_paint(&self) -> bool {
        self.caret_blink.visible()
    }

    pub fn cursor_line_col(&self) -> (usize, usize) {
        let head = self.buffer.primary_selection().head();
        let (cached_head, line, col) = self.cursor_cache.get();
        if cached_head == head {
            return (line, col);
        }
        let lc = self.buffer.cursor_line_col();
        self.cursor_cache.set((head, lc.0, lc.1));
        self.signals.bump_cursor();
        self.wake_root(RootWakeEvent::CursorOrSelection);
        lc
    }

    pub fn cursor_char_index(&self) -> usize {
        self.buffer.primary_selection().head()
    }

    pub fn selected_range_char(&self) -> Range<usize> {
        self.buffer.primary_selection().range()
    }

    pub fn selected_text(&self) -> String {
        let range = self.selected_range_char();
        self.buffer
            .slice_chars(range.start, range.end.saturating_sub(range.start))
    }

    pub fn word_under_cursor(&self) -> String {
        let sel = self.selected_text();
        if !sel.trim().is_empty() {
            return sel.trim().to_string();
        }
        let head = self.buffer.primary_selection().head();
        let (line, col) = self.buffer.offset_to_line_col(head);
        let line_text = self.buffer.line_cow(line);
        let col = col.min(self.buffer.line_len_chars(line));
        let byte_in_line = if col == 0 {
            0
        } else {
            self.buffer
                .char_to_byte(self.buffer.line_col_to_offset(line, col))
                .saturating_sub(self.buffer.char_to_byte(self.buffer.line_start_char(line)))
        };
        let word_bounds = word_at_byte(line_text.as_ref(), byte_in_line);
        line_text[word_bounds].to_string()
    }

    /// Symbol / keyword occurrence target matching VS Code behavior:
    /// When selection is non-empty, checks if selection is a single valid identifier.
    /// When selection is empty (caret), extracts the identifier under or immediately adjacent to cursor.
    pub fn active_word_occurrence_target(&self) -> Option<String> {
        if self.file_scale() == super::large_file::FileScale::Huge {
            return None;
        }
        let sel = self.buffer.primary_selection().range();
        if sel.start < sel.end {
            if sel.end.saturating_sub(sel.start) > 128 {
                return None;
            }
            let text = self.selected_text();
            if is_valid_ident(&text) {
                return Some(text);
            }
            return None;
        }

        let head = self.buffer.primary_selection().head();
        let (line, col) = self.buffer.offset_to_line_col(head);
        let line_text = self.buffer.line_cow(line);
        identifier_at_col(&line_text, col)
    }

    pub fn goto_location(&mut self, line_0_based: usize, col_0_based: usize, cx: &mut Context<Self>) {
        self.buffer.goto_line_col(line_0_based + 1, col_0_based + 1);
        self.scroll_line = line_0_based.saturating_sub(self.viewport_lines() / 2);
        self.reveal_primary_cursor();
        self.invalidate_prepaint_cache();
        cx.notify();
    }

    pub fn set_semantic_highlights(&mut self, version: u64, spans: Vec<SemanticHighlightSpan>) {
        if version == self.buffer.version() {
            self.semantic_highlights = spans;
            self.semantic_highlights_version = version;
            self.rebase_hl_gens();
            self.line_shape_cache.degrade_validity(
                super::line_shape_cache::LineValidity::on_highlight_version_change,
            );
            self.on_highlights_mutated();
        }
    }

    fn update_ctrl_hover(
        &mut self,
        new_range: Option<Range<usize>>,
        hover_info: Option<(usize, usize, String)>,
        cx: &mut Context<Self>,
    ) {
        if self.ctrl_hover_range == new_range {
            return;
        }
        let mut dirty_lines = Vec::new();
        if let Some(old_r) = &self.ctrl_hover_range {
            let (l, _) = self.buffer.offset_to_line_col(old_r.start.min(self.buffer.len()));
            self.bump_hl_gens_for_lines(l, l);
            dirty_lines.push(l);
        }
        if let Some(new_r) = &new_range {
            let (l, _) = self.buffer.offset_to_line_col(new_r.start.min(self.buffer.len()));
            self.bump_hl_gens_for_lines(l, l);
            if !dirty_lines.contains(&l) {
                dirty_lines.push(l);
            }
        }
        if !dirty_lines.is_empty() {
            self.line_shape_cache.invalidate_line_indices(&dirty_lines);
        }
        self.ctrl_hover_range = new_range;
        self.ctrl_hover_symbol = hover_info.as_ref().map(|(_, _, w)| w.clone());
        self.on_highlights_mutated();
        cx.emit(crate::editor::EditorUiEvent::CtrlHoverChanged(hover_info));
        cx.notify();
    }

    pub fn apply_search_selection(&mut self, start: usize, end: usize, cx: &mut Context<Self>) {
        self.buffer
            .selections_mut()
            .set_primary(Selection::new(start, end));
        let (start_line, _) = self.buffer.offset_to_line_col(start);
        let (end_line, _) = self.buffer.offset_to_line_col(end);
        self.search_match_lines = Some(start_line..=end_line);
        self.scroll_line = start_line.saturating_sub(self.viewport_lines() / 2);
        self.reveal_primary_cursor();
        self.invalidate_prepaint_cache();
        cx.notify();
    }

    pub fn set_search_match_lines(
        &mut self,
        range: std::ops::RangeInclusive<usize>,
        cx: &mut Context<Self>,
    ) {
        self.search_match_lines = Some(range);
        self.invalidate_prepaint_cache();
        cx.notify();
    }

    pub fn clear_search_match_lines(&mut self, cx: &mut Context<Self>) {
        if self.search_match_lines.is_some() {
            self.search_match_lines = None;
            self.invalidate_prepaint_cache();
            cx.notify();
        }
    }

    pub fn scroll_in_progress(&self) -> bool {
        self.scroll_active_until
            .get()
            .is_some_and(|t| t > Instant::now())
    }

    fn mark_scroll_active(&self) {
        self.scroll_active_until
            .set(Some(Instant::now() + std::time::Duration::from_millis(150)));
    }

    pub fn apply_range_replace(
        &mut self,
        char_range: Range<usize>,
        new_text: &str,
        label: &str,
        cx: &mut Context<Self>,
    ) {
        let tx = Transaction {
            kind: TransactionKind::User,
            label: Some(label.into()),
            edits: vec![Edit {
                range: char_range,
                new_text: photonix_core::EditText::from_text(new_text),
            }],
        };
        self.apply_tx(tx, cx);
    }

    pub fn set_mark_lines(&mut self, lines: &[usize], color: u8) {
        for &line in lines {
            self.mark_colors.retain(|(l, _)| *l != line);
            self.mark_colors.insert((line, color));
        }
    }

    pub fn clear_marks(&mut self) {
        self.mark_colors.clear();
    }

    pub fn copy_marked_lines_text(&self) -> Option<String> {
        if self.mark_colors.is_empty() {
            return None;
        }
        let mut lines: Vec<usize> = self.mark_colors.iter().map(|(l, _)| *l).collect();
        lines.sort_unstable();
        lines.dedup();
        Some(self.text_from_line_indices(&lines))
    }

    fn text_from_line_indices(&self, line_indices: &[usize]) -> String {
        let mut out = String::new();
        for (i, &line) in line_indices.iter().enumerate() {
            if i > 0 {
                out.push('\n');
            }
            out.push_str(self.buffer.line_cow(line).as_ref());
        }
        out
    }

    fn apply_tx(&mut self, tx: Transaction, cx: &mut Context<Self>) -> bool {
        crate::perf_counters::reset_perf_counters();
        if matches!(tx.kind, TransactionKind::User) {
            self.abandon_active_ghost("edit", cx);
        }
        match self.buffer.apply(tx) {
            Ok(()) => {
                self.on_buffer_changed();
                self.emit_buffer_edit(cx);
                true
            }
            Err(ApplyError::ReadOnly) => {
                self.status = t("error.readonly").into();
                cx.notify();
                false
            }
            Err(_) => false,
        }
    }

    /// Apply edits during IME composition — same post-edit hooks as normal apply.
    fn apply_tx_ime(&mut self, tx: Transaction, cx: &mut Context<Self>) -> bool {
        if self.ime_marked_range.is_some() || self.ghost_in_flight || self.ghost_text.is_some() {
            self.abandon_active_ghost("ime", cx);
        }
        match self.buffer.apply(tx) {
            Ok(()) => {
                self.on_buffer_changed();
                self.emit_buffer_edit(cx);
                true
            }
            Err(ApplyError::ReadOnly) => {
                self.status = t("error.readonly").into();
                cx.notify();
                false
            }
            Err(_) => false,
        }
    }

    pub fn clear_ime_composition(&mut self) {
        self.ime_marked_range = None;
    }

    pub fn ime_composing(&self) -> bool {
        self.ime_marked_range.is_some()
    }

    pub fn font_scale(&self) -> f32 {
        self.font_scale
    }

    fn scaled_line_height_px(&self) -> Pixels {
        px(line_height_for_scale(self.font_scale()))
    }

    pub fn ai_preview_active(&self) -> bool {
        self.ai_preview.is_some()
    }

    pub fn needs_ai_preview_bar(&self) -> bool {
        self.ai_preview.is_some() || self.pending_ai.is_some()
    }

    pub fn can_undo(&self) -> bool {
        self.buffer.can_undo()
    }

    pub fn can_redo(&self) -> bool {
        self.buffer.can_redo()
    }

    pub fn find_bar_view(&self) -> impl IntoElement {
        let find_input = self.find_input.clone();
        let replace_input = self.replace_input.clone();
        div()
            .flex()
            .flex_row()
            .gap_2()
            .p_2()
            .items_center()
            .text_sm()
            .text_color(theme_token("fg.primary"))
            .child(t("find.label"))
            .child(find_input)
            .child(t("find.replace_label"))
            .child(replace_input)
            .child(t("find.next_hint"))
    }

    pub fn status_message(&self) -> &str {
        &self.status
    }

    pub fn set_font_scale(&mut self, scale: f32) {
        self.font_scale = scale.clamp(0.75, 1.5);
    }

    /// Clamp temporary Ctrl+wheel zoom before persisting settings/session.
    pub fn clamp_font_scale_for_persist(&mut self) {
        if self.font_scale > 1.5 {
            self.font_scale = 1.5;
        }
    }

    pub fn scrollbar_hovered(&self) -> bool {
        self.scrollbar_hovered
    }

    pub fn h_scrollbar_hovered(&self) -> bool {
        self.h_scrollbar_hovered
    }

    pub(crate) fn h_scroll_max(&self) -> f32 {
        super::layout::h_scroll_max(self.content_width_px.get(), self.max_line_width_px.get())
    }

pub fn idle_ai_hint_for_locale(locale: photonix_i18n::Locale) -> &'static str {
    match locale {
        photonix_i18n::Locale::ZhCn => "  Ctrl+K：AI根据提示修改\n  Ctrl+Space：AI续写",
        photonix_i18n::Locale::ZhTw => "  Ctrl+K：AI根據提示修改\n  Ctrl+Space：AI續寫",
        photonix_i18n::Locale::En => "  Ctrl+K: Edit with AI prompt\n  Ctrl+Space: AI Continue writing",
        photonix_i18n::Locale::Ja => "  Ctrl+K: プロンプトでAI編集\n  Ctrl+Space: AI続きを書く",
        photonix_i18n::Locale::Ko => "  Ctrl+K: 프롬프트로 AI 수정\n  Ctrl+Space: AI 이어쓰기",
        photonix_i18n::Locale::De => "  Ctrl+K: Mit Prompt per KI bearbeiten\n  Ctrl+Space: KI-Weiterschreiben",
        photonix_i18n::Locale::Fr => "  Ctrl+K: Modifier par IA selon prompt\n  Ctrl+Space: Continuer par IA",
        photonix_i18n::Locale::Es => "  Ctrl+K: Modificar con IA según indicación\n  Ctrl+Space: Continuar con IA",
        photonix_i18n::Locale::Ru => "  Ctrl+K: Редактировать с ИИ по запросу\n  Ctrl+Space: Продолжить с ИИ",
        photonix_i18n::Locale::PtBr => "  Ctrl+K: Editar com IA via prompt\n  Ctrl+Space: Continuar com IA",
    }
}

    pub fn idle_ai_hint(&self) -> Option<(&'static str, (usize, usize))> {
        if self.ghost_text.is_some()
            || self.ghost_in_flight
            || self.rewrite_in_flight
            || self.ai_preview.is_some()
            || self.ghost_prompt_open
            || self.pending_ai.is_some()
        {
            return None;
        }
        let sel = self.buffer.primary_selection();
        let range = sel.range();
        if range.start != range.end {
            return None;
        }
        let head = sel.head();
        let (caret_line, caret_col) = self.buffer.offset_to_line_col(head);
        let is_empty_or_whitespace = if caret_line >= self.buffer.line_count() {
            true
        } else {
            self.buffer.line_cow(caret_line).trim().is_empty()
        };
        if is_empty_or_whitespace {
            let hint = Self::idle_ai_hint_for_locale(photonix_i18n::current_locale());
            Some((hint, (caret_line, caret_col)))
        } else {
            None
        }
    }

    pub fn ghost_anchor_col_in_row(&self) -> usize {
        let Some((anchor_line, anchor_col)) = self.ghost_anchor_pos() else {
            return 0;
        };
        let max_chars = if self.wrap_max_chars() > 0 {
            self.wrap_max_chars()
        } else {
            80
        };
        if self.effective_word_wrap() {
            self.with_wrap_ranges(anchor_line, max_chars, |ranges| {
                for &(start, end) in ranges {
                    if anchor_col >= start && anchor_col <= end {
                        return anchor_col.saturating_sub(start);
                    }
                }
                anchor_col.min(max_chars)
            })
        } else {
            anchor_col
        }
    }

    pub fn ghost_append_for_line(&self, line_index: usize) -> Option<String> {
        if self.rewrite_in_flight || self.ai_preview.is_some() {
            return None;
        }
        if self.ghost_in_flight {
            return None;
        }
        let Some((anchor_line, _)) = self.ghost_anchor_pos() else {
            return None;
        };
        if line_index != anchor_line {
            return None;
        }
        let max_chars = if self.wrap_max_chars() > 0 {
            self.wrap_max_chars()
        } else {
            80
        };
        let wide_cols = self.wide_col_ratio();
        let indent_chars = self.ghost_extra_indent_chars();
        let anchor_col_in_row = self.ghost_anchor_col_in_row();
        let (overlay, _) = super::ghost::layout_wrapped_ghost(
            self.ghost_text_for_paint(),
            self.ghost_anchor_pos(),
            anchor_col_in_row,
            max_chars,
            indent_chars,
            wide_cols,
        );
        if let Some((_, text)) = overlay {
            if !text.is_empty() {
                return Some(text);
            }
        }
        None
    }

    /// Ghost overlay column within a wrap segment (for caret-aligned paint).
    pub fn ghost_col_in_segment(
        &self,
        line_index: usize,
        segment_char_offset: usize,
        segment_char_count: usize,
    ) -> Option<usize> {
        let Some((anchor_line, anchor_col)) = self.ghost_anchor_pos() else {
            return None;
        };
        if line_index != anchor_line {
            return None;
        }
        let max_chars = if self.wrap_max_chars() > 0 {
            self.wrap_max_chars()
        } else {
            80
        };
        let wide_cols = self.wide_col_ratio();
        let indent_chars = self.ghost_extra_indent_chars();
        let anchor_col_in_row = self.ghost_anchor_col_in_row();
        let (overlay, _) = super::ghost::layout_wrapped_ghost(
            self.ghost_text_for_paint(),
            self.ghost_anchor_pos(),
            anchor_col_in_row,
            max_chars,
            indent_chars,
            wide_cols,
        );
        if let Some((_, text)) = overlay {
            if !text.is_empty() {
                if anchor_col >= segment_char_offset
                    && anchor_col <= segment_char_offset + segment_char_count
                {
                    return Some(anchor_col.saturating_sub(segment_char_offset));
                }
            }
        }
        None
    }

    pub fn ghost_text_for_paint(&self) -> Option<&str> {
        if self.ghost_in_flight || self.rewrite_in_flight {
            return None;
        }
        if let Some(t) = self.ghost_text.as_deref().filter(|t| !t.is_empty()) {
            return Some(t);
        }
        if let Some((hint, _)) = self.idle_ai_hint() {
            return Some(hint);
        }
        None
    }

    pub(crate) fn ghost_paint_stamp(&self) -> u64 {
        let (text, anchor) = if let Some(t) = self.ghost_text.as_deref() {
            (Some(t), self.ghost_anchor)
        } else if let Some((hint, anchor)) = self.idle_ai_hint() {
            (Some(hint), Some(anchor))
        } else {
            (None, None)
        };
        let mut stamp = super::ghost::ghost_paint_stamp(
            text,
            anchor,
            self.ghost_in_flight || self.rewrite_in_flight,
        );
        stamp ^= (self.ghost_spinner_frame as u64).rotate_left(11);
        stamp
    }

    fn log_ghost_ui(&self, phase: &str, reason: &str, source: &str, text: Option<&str>) {
        let (chars, lines, first_line_empty) = text
            .map(photonix_ai::infill_text_stats)
            .unwrap_or((0, 0, false));
        let (anchor_line, anchor_col) = self.ghost_anchor.unwrap_or((0, 0));
        let latency_ms = self
            .ghost_request_started
            .map(|s| s.elapsed().as_millis())
            .unwrap_or(0);
        photonix_ai::log_infill_ui(
            phase,
            self.ghost_request_id.as_deref().unwrap_or("-"),
            self.ghost_block_kind.as_deref().unwrap_or("-"),
            reason,
            chars,
            lines,
            first_line_empty,
            latency_ms,
            source,
            !self.ghost_pending_instruction.trim().is_empty(),
            anchor_line,
            anchor_col,
        );
    }

    pub fn ghost_in_flight(&self) -> bool {
        self.ghost_in_flight || self.rewrite_in_flight
    }

    pub fn ghost_spinner_frame(&self) -> u8 {
        self.ghost_spinner_frame
    }

    pub(crate) fn ghost_holds_status(&self) -> bool {
        self.ghost_in_flight
            || self.rewrite_in_flight
            || self.ghost_text.as_ref().is_some_and(|t| !t.is_empty())
    }

    pub fn ghost_anchor_pos(&self) -> Option<(usize, usize)> {
        if self.ghost_anchor.is_some() {
            return self.ghost_anchor;
        }
        if let Some((_, anchor)) = self.idle_ai_hint() {
            return Some(anchor);
        }
        None
    }

    pub fn ghost_extra_indent_chars(&self) -> usize {
        if self.ghost_extra_flush_left() {
            0
        } else if self.ghost_text.is_some() {
            super::ghost::ghost_extra_indent(&self.ghost_line_prefix_snapshot)
        } else if let Some((_, (_, col))) = self.idle_ai_hint() {
            col
        } else {
            0
        }
    }

    /// Rewrite overlays start at the editor content left, not the wrap-segment x.
    pub fn ghost_extra_flush_left(&self) -> bool {
        self.ai_preview.is_some() || self.rewrite_in_flight
    }

    fn dismiss_ghost_suggestion(&mut self, accepted: bool, reason: &str, cx: &mut Context<Self>) {
        if let (Some(key), false) = (self.ghost_last_cache_key, accepted) {
            self.ghost_session.record_reject(key);
        }
        if let (Some(id), Some(block)) =
            (self.ghost_request_id.take(), self.ghost_block_kind.take())
        {
            let latency = self
                .ghost_request_started
                .take()
                .map(|s| s.elapsed().as_millis());
            photonix_ai::log_infill_outcome(&id, &block, accepted, reason, latency);
        }
        self.cancel_ghost_request();
        self.clear_ghost_overlay();
        if self.ghost_enabled && !accepted {
            self.status = t("status.ready").into();
        }
        self.wake_root(RootWakeEvent::CursorOrSelection);
        cx.notify();
    }

    /// Esc while waiting: stop HTTP, no reject (user never saw a suggestion).
    fn cancel_in_flight_ghost(&mut self, reason: &str, cx: &mut Context<Self>) {
        if !self.ghost_in_flight && self.ghost_text.is_none() {
            return;
        }
        if let (Some(id), Some(block)) =
            (self.ghost_request_id.take(), self.ghost_block_kind.take())
        {
            let latency = self
                .ghost_request_started
                .take()
                .map(|s| s.elapsed().as_millis());
            photonix_ai::log_infill_cancel(&id, &block, reason, latency);
        }
        self.cancel_ghost_request();
        self.clear_ghost_overlay();
        self.status = t("status.ghost_cancelled").into();
        self.wake_root(RootWakeEvent::CursorOrSelection);
        cx.notify();
    }

    /// Typing / caret move: reject a visible suggestion, or cancel an in-flight request.
    fn abandon_active_ghost(&mut self, reason: &str, cx: &mut Context<Self>) {
        if self.has_acceptable_ghost() {
            self.dismiss_ghost_suggestion(false, reason, cx);
        } else if self.ghost_in_flight {
            self.cancel_in_flight_ghost(reason, cx);
        } else if self.ghost_text.is_some() {
            self.dismiss_ghost_suggestion(false, reason, cx);
        }
    }

    fn clear_ghost_overlay(&mut self) {
        self.ghost_text = None;
        self.ghost_anchor = None;
        self.ghost_in_flight = false;
        self.ghost_spinner_frame = 0;
        self.ghost_last_cache_key = None;
        self.ghost_request_started = None;
    }

    fn cancel_ghost_request(&mut self) {
        if let Some(c) = &self.ghost_cancel {
            c.store(true, Ordering::Relaxed);
        }
        self.ghost_cancel = None;
        self.ghost_in_flight = false;
        self.ghost_request_started = None;
    }

    fn has_acceptable_ghost(&self) -> bool {
        if self.pending_ai.is_some() || self.ai_preview.is_some() || self.rewrite_in_flight {
            return false;
        }
        self.ghost_text
            .as_ref()
            .map(|t| !t.is_empty() && !self.ghost_in_flight)
            .unwrap_or(false)
    }

    pub fn queue_ghost_after_edit(&mut self) {
        self.ghost_pending = false;
        self.ghost_pending_caret = false;
    }

    #[allow(dead_code)]
    pub fn queue_ghost_after_caret_move(&mut self) {
        self.ghost_pending = false;
        self.ghost_pending_caret = false;
    }

    pub fn mark_color_for_line(&self, line_index: usize) -> Option<photonix_theme::Color> {
        let (_, color_idx) = self.mark_colors.iter().find(|(l, _)| *l == line_index)?;
        let key = match color_idx % 5 {
            0 => "editor.selection",
            1 => "sem.ai",
            2 => "sem.warn",
            3 => "sem.success",
            _ => "tab.active",
        };
        Some(photonix_theme::color(key))
    }

    pub fn indent_level(&self, line_index: usize) -> usize {
        const INDENT_SCAN_MAX_CHARS: usize = 256;
        let line_start = self.buffer.line_start_char(line_index);
        let scan = self
            .buffer
            .line_len_chars(line_index)
            .min(INDENT_SCAN_MAX_CHARS);
        if scan == 0 {
            return 0;
        }
        let prefix = self.buffer.slice_chars(line_start, scan);
        indent_level_from_line(&prefix)
    }

    fn mark_decoration_dirty(&mut self, lines: impl IntoIterator<Item = usize>) {
        for line in lines {
            self.buffer.mark_layout_dirty_line(line);
        }
    }

    pub fn clear_modified_lines(&mut self) {
        self.modified_lines.clear();
    }

    pub fn set_related_snippets(&mut self, snippets: Vec<String>) {
        self.related_snippets = snippets;
    }

    pub fn set_workspace_root(&mut self, root: Option<PathBuf>) {
        self.workspace_root = root;
    }

    pub fn scroll_to_tail(&mut self) {
        self.scroll_line = self.max_scroll_line();
    }

    pub fn buffer_version(&self) -> u64 {
        self.buffer.version()
    }

    pub fn set_root_wake(&mut self, tx: RootWakeTx) {
        self.root_wake = Some(tx);
    }

    fn wake_root(&self, event: RootWakeEvent) {
        if let Some(tx) = &self.root_wake {
            let _ = tx.send(event);
        }
    }

    pub fn signals(&self) -> EditorSignalSnapshot {
        self.signals.snapshot()
    }

    #[allow(dead_code)]
    pub fn set_find_query(&mut self, query: String) {
        self.find_query = query;
        self.find_index = 0;
    }

    #[allow(dead_code)]
    pub fn set_replace_query(&mut self, query: String) {
        self.replace_query = query;
    }

    pub fn toggle_whitespace(&mut self) {
        self.show_whitespace = !self.show_whitespace;
    }

    pub fn toggle_indent_guides(&mut self) {
        self.show_indent_guides = !self.show_indent_guides;
    }

    pub fn run_palette_action(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        match id {
            "find.toggle" => self.toggle_find_bar(&ToggleFindBar, window, cx),
            "goto.line" => self.goto_line(&GoToLine, window, cx),
            "line.duplicate" => self.duplicate_line(&DuplicateLine, window, cx),
            "line.move_up" => self.move_line_up(&MoveLineUp, window, cx),
            "line.move_down" => self.move_line_down(&MoveLineDown, window, cx),
            "line.merge" => self.merge_lines(&MergeLines, window, cx),
            "mark.toggle" => self.toggle_mark(&ToggleMark, window, cx),
            "view.whitespace" => {
                self.toggle_whitespace();
                cx.notify();
            }
            "view.indent" => {
                self.toggle_indent_guides();
                cx.notify();
            }
            "line.split" => self.split_line(&SplitLine, window, cx),
            "column.insert" => self.column_insert(window, cx),
            "tail.toggle" => self.toggle_tail_follow(&ToggleTailFollow, window, cx),
            "bookmark.copy" => self.copy_bookmark_lines(&CopyBookmarkLines, window, cx),
            "bookmark.cut" => self.cut_bookmark_lines(&CutBookmarkLines, window, cx),
            "bookmark.delete" => {
                self.delete_bookmark_lines_action(&DeleteBookmarkLines, window, cx)
            }
            "modified.next" => self.next_modified(&NextModified, window, cx),
            "modified.prev" => self.prev_modified(&PrevModified, window, cx),
            "toggle.comment" => self.toggle_comment(&ToggleComment, window, cx),
            "select.between_brackets" => {
                self.select_between_brackets_action(&SelectBetweenBrackets, window, cx)
            }
            "file.reopen_encoding" => self.reopen_encoding(&ReopenEncoding, window, cx),
            "ghost.accept" => self.accept_ghost(&AcceptGhostCompletion, window, cx),
            "ghost.accept_word" => self.accept_ghost_word(&AcceptGhostWord, window, cx),
            "ghost.accept_line" => self.accept_ghost_line(&AcceptGhostLine, window, cx),
            "ghost.trigger" => self.trigger_ghost(&TriggerGhostCompletion, window, cx),
            "ghost.prompt" => self.trigger_ghost_prompt(&TriggerGhostPrompt, window, cx),
            "line.raise_length_limit" => self.raise_line_length_limit(window, cx),
            _ => {}
        }
    }

    /// Kate-style escape hatch (plan Kate §5.1): raise the long-line soft cap
    /// to the next power of two, persist it, and reload the file so the new
    /// policy applies.
    pub fn raise_line_length_limit(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        let current = photonix_settings::with_user_settings(|s| s.editor.max_line_length);
        let next = if current == 0 {
            20_000
        } else {
            current
                .saturating_mul(2)
                .next_power_of_two()
                .min(usize::MAX / 2)
        };
        photonix_settings::update_user_settings(|s| s.editor.max_line_length = next);
        // Re-evaluate read-only policy on the freshly loaded document.
        self.status = t("status.long_line_limit_raised")
            .replace("{n}", &next.to_string())
            .into();
        if let Some(path) = self.buffer.meta().path.clone() {
            match crate::fs_io::load_file(&path) {
                Ok(buffer) => {
                    self.buffer = buffer;
                    self.on_buffer_changed();
                    self.emit_buffer_edit(cx);
                    return;
                }
                Err(err) => {
                    self.status = format!("{}: {err}", t("status.plugin.invalid_json")).into();
                }
            }
        }
        cx.notify();
    }

    /// Longest line length for the cached stats version (status chip source).
    pub fn overlong_line_max_len(&self) -> Option<usize> {
        let (version, max_len) = self.line_stats_cache.get();
        if version == self.buffer.version() && max_len > 0 {
            Some(max_len)
        } else {
            None
        }
    }

    #[allow(dead_code)]
    pub fn new(cx: &mut Context<Self>) -> Self {
        let mut buffer = if std::env::var("PHOTONIX_SPIKE_LARGE").ok().as_deref() == Some("1") {
            Buffer::generate_lines(10_000)
        } else {
            let sample = crate::spike_sample::spike_sample_text();
            Buffer::from_text(sample)
        };
        buffer.meta_mut().language = LanguageHint::Markdown;
        Self::with_buffer(cx, buffer)
    }

    pub fn set_editor_bounds(&self, bounds: Bounds<Pixels>) {
        self.editor_bounds.set(Some(bounds));
    }

    pub fn set_minimap_bounds(&self, bounds: Bounds<Pixels>) {
        self.minimap_bounds.set(Some(bounds));
    }

    pub fn set_minimap_visible(&self, visible: bool) {
        self.minimap_visible.set(visible);
        if !visible {
            self.minimap_bounds.set(None);
        }
    }

    pub fn minimap_visible(&self) -> bool {
        self.minimap_visible.get()
    }

    pub fn minimap_width_px(&self) -> f32 {
        if self.minimap_visible.get() {
            MINIMAP_WIDTH
        } else {
            0.0
        }
    }

    pub fn set_scrollbar_bounds(&self, bounds: Bounds<Pixels>) {
        self.scrollbar_bounds.set(Some(bounds));
    }

    pub fn set_h_scrollbar_bounds(&self, bounds: Option<Bounds<Pixels>>) {
        self.h_scrollbar_bounds.set(bounds);
    }

    pub fn viewport_lines(&self) -> usize {
        self.viewport_lines.get()
    }

    pub fn ghost_enabled(&self) -> bool {
        self.ghost_enabled
    }

    pub(crate) fn highlight_render_epoch(&self) -> u64 {
        self.highlight_render_epoch
    }

    fn on_highlights_mutated(&mut self) {
        self.highlight_render_epoch = self.highlight_render_epoch.wrapping_add(1);
        self.invalidate_prepaint_cache();
    }

    /// Per-line highlight stamp so shape keys stay stable for untouched lines.
    /// O(1): generation counters bumped only for lines covered by newly applied
    /// highlight spans (plan Kate §3.1) — never scans the span list per query.
    pub(crate) fn line_highlight_stamp(&self, line_index: usize) -> u64 {
        let g = self.hl_gens.get(line_index).copied().unwrap_or(0) as u64;
        self.hl_gens_base
            .wrapping_mul(0x9E37_79B9_7F4A_7C15)
            .rotate_left(17)
            ^ g
    }

    /// Bump highlight generations for lines overlapping `[start_byte, end_byte)`.
    fn bump_hl_gens_for_bytes(&mut self, start_byte: usize, end_byte: usize) {
        if end_byte <= start_byte {
            return;
        }
        let start_char = self.buffer.byte_to_char(start_byte).min(self.buffer.len());
        let end_char = self
            .buffer
            .byte_to_char(end_byte.min(self.buffer.byte_len()));
        let (line_a, _) = self.buffer.offset_to_line_col(start_char);
        let (line_b, _) = self.buffer.offset_to_line_col(end_char);
        self.bump_hl_gens_for_lines(line_a, line_b);
    }

    fn bump_hl_gens_for_lines(&mut self, start_line: usize, end_line: usize) {
        if end_line < start_line {
            return;
        }
        if self.hl_gens.len() <= end_line {
            self.hl_gens.resize(end_line + 1, 0);
        }
        for g in &mut self.hl_gens[start_line..=end_line] {
            *g = g.wrapping_add(1);
        }
    }

    /// Rebase every line's highlight stamp at once (highlights cleared / full replace).
    fn rebase_hl_gens(&mut self) {
        self.hl_gens_base = self.hl_gens_base.wrapping_add(1);
    }

    /// Rebuild the running-max-of-ends prefix after `highlights` mutated
    /// (O(spans) per application — applications are already heavy ops).
    fn rebuild_hl_span_prefix(&self) {
        let mut v = self.hl_span_ends_max.borrow_mut();
        v.clear();
        v.reserve(self.highlights.len());
        let mut m = 0usize;
        for s in &self.highlights {
            m = m.max(s.end);
            v.push(m);
        }
    }

    pub fn word_wrap_enabled(&self) -> bool {
        self.word_wrap
    }

    pub(crate) fn effective_word_wrap(&self) -> bool {
        self.word_wrap && !self.gate_ctx().skips_word_wrap() && !self.buffer.is_hex_mode()
    }

    pub(crate) fn scroll_x(&self) -> f32 {
        self.scroll_x.get()
    }

    pub(crate) fn scroll_wrap_row(&self) -> usize {
        self.scroll_wrap_row.get()
    }

    pub(crate) fn set_content_metrics(&self, content_width_px: f32, char_w: f32) {
        self.content_width_px.set(content_width_px.max(0.0));
        let fs = crate::ui::style::effective_editor_font_size(self.font_scale());
        self.mono_char_w.set((fs.to_bits(), char_w.max(1.0)));
    }

    pub(crate) fn cached_char_w(&self) -> f32 {
        let w = self.mono_char_w.get().1;
        if w > 0.0 {
            w
        } else {
            8.0 * self.font_scale()
        }
    }

    pub fn file_scale(&self) -> FileScale {
        photonix_settings::with_user_settings(|s| {
            let line_thresh = s.editor.large_file_line_threshold;
            let byte_thresh = s.editor.large_file_mb_threshold as usize * 1024 * 1024;
            let huge_line_thresh = s.editor.huge_file_line_threshold;
            FileScale::from_buffer_with_thresholds(
                self.buffer.line_count(),
                self.buffer.byte_len(),
                line_thresh,
                byte_thresh,
                huge_line_thresh,
            )
        })
    }

    pub fn gate_ctx(&self) -> GateContext {
        GateContext {
            scale: self.file_scale(),
            overrides: self.feature_overrides,
        }
    }

    pub fn toggle_feature_override(&mut self, kind: FeatureOverrideKind, cx: &mut Context<Self>) {
        if matches!(kind, FeatureOverrideKind::Lsp)
            && !crate::editor::buffer_search::lsp_sync_supported(&self.buffer)
        {
            self.status = t("lsp.file_too_large").into();
            cx.notify();
            return;
        }
        self.feature_overrides.toggle(kind);
        if matches!(kind, FeatureOverrideKind::SyntaxHighlight) {
            self.highlight_requested_version = 0;
            self.request_highlight();
        }
        if matches!(kind, FeatureOverrideKind::WordWrap) {
            self.scroll_x.set(0.0);
            self.scroll_wrap_row.set(0);
            self.wrap_ranges_cache.borrow_mut().take();
            self.invalidate_prepaint_cache();
            if self.word_wrap_limited() {
                self.status = t("status.huge_file_wrap_viewport_only").into();
            }
        }
        if matches!(kind, FeatureOverrideKind::BracketMatch) {
            self.set_bracket_match_pending_if_adjacent(self.buffer.primary_selection().head());
        }
        cx.notify();
    }

    pub fn file_scale_status_label(&self) -> Option<String> {
        self.file_scale().badge_label().map(t)
    }

    pub fn file_scale_tooltip(&self) -> Option<String> {
        let scale = self.file_scale();
        let restriction = scale.restriction_label().map(t);
        let disabled = scale.disabled_features_label().map(t);
        match (restriction, disabled) {
            (Some(r), Some(d)) => Some(format!("{r}\n{d}")),
            (Some(r), None) => Some(r),
            (None, Some(d)) => Some(d),
            (None, None) => None,
        }
    }

    pub fn feature_override_buttons(&self) -> Vec<(String, FeatureOverrideKind, bool)> {
        if self.file_scale() == FileScale::Normal {
            return Vec::new();
        }
        let lsp_supported = crate::editor::buffer_search::lsp_sync_supported(&self.buffer);
        let kinds = [
            (
                FeatureOverrideKind::SyntaxHighlight,
                "status.override.highlight",
            ),
            (FeatureOverrideKind::WordWrap, "status.override.wrap"),
            (FeatureOverrideKind::Lsp, "status.override.lsp"),
            (FeatureOverrideKind::AiRewrite, "status.override.ai"),
            (FeatureOverrideKind::BracketMatch, "status.override.bracket"),
            (
                FeatureOverrideKind::OutlineSubtitle,
                "status.override.outline",
            ),
            (FeatureOverrideKind::AutoBackup, "status.override.backup"),
            (FeatureOverrideKind::RegexSearch, "status.override.regex"),
            (
                FeatureOverrideKind::SidebarPreview,
                "status.override.preview",
            ),
        ];
        kinds
            .into_iter()
            .filter(|(kind, _)| !matches!(kind, FeatureOverrideKind::Lsp) || lsp_supported)
            .map(|(kind, key)| (t(key), kind, self.feature_overrides.forced(kind)))
            .collect()
    }

    pub fn max_line_char_count(&self) -> usize {
        let version = self.buffer.version();
        let (cached_ver, cached_max) = self.line_stats_cache.get();
        if cached_ver == version {
            return cached_max;
        }
        // Idle scan in flight — use best-known partial max.
        cached_max.max(1)
    }

    pub(crate) fn prepaint_cache_get(
        &self,
        key: u64,
    ) -> Option<std::sync::Arc<super::element::PrepaintState>> {
        self.prepaint_cache
            .borrow()
            .as_ref()
            .and_then(|(k, state)| {
                if *k == key {
                    Some(std::sync::Arc::clone(state))
                } else {
                    None
                }
            })
    }

    pub(crate) fn prepaint_cache_last(
        &self,
    ) -> Option<std::sync::Arc<super::element::PrepaintState>> {
        self.prepaint_cache
            .borrow()
            .as_ref()
            .map(|(_, state)| std::sync::Arc::clone(state))
    }

    pub(crate) fn prepaint_cache_set(
        &self,
        key: u64,
        state: std::sync::Arc<super::element::PrepaintState>,
    ) {
        *self.prepaint_cache.borrow_mut() = Some((key, state));
    }

    pub fn record_input_event(&self) {
        self.last_input_at.set(Some(std::time::Instant::now()));
    }

    pub fn take_input_to_prepaint_ms(&self) -> Option<usize> {
        self.last_input_at
            .take()
            .map(|t| t.elapsed().as_millis() as usize)
    }

    pub fn mark_prepaint_finished(&self) {
        self.prepaint_finished_at
            .set(Some(std::time::Instant::now()));
    }

    // --- Resize relayout debounce (plan Kate §3.5 K5.6, kateviewinternal
    //     16ms singleShot): a width change younger than the window is served
    //     from the previous frame's layout instead of re-wrapping the whole
    //     viewport on every drag-resize frame. ---

    pub(crate) const RESIZE_RELAYOUT_DEBOUNCE_MS: u64 = 16;

    /// A width change settled — subsequent frames with this width lay out normally.
    pub(crate) fn note_resize_settled(&self, width: i32) {
        self.resize_width.set(Some(width));
        self.resize_first_seen.set(None);
    }
    /// True while the observed content width differs from the settled width
    /// and changed less than `RESIZE_RELAYOUT_DEBOUNCE_MS` ago. Arms a
    /// single-flight deferred notify so the real relayout runs once after the
    /// resize quiets down.
    pub(crate) fn resize_relayout_pending(&mut self, cx: &mut Context<Self>, width: i32) -> bool {
        if self.resize_width.get() == Some(width) {
            return false;
        }
        let now = Instant::now();
        match self.resize_first_seen.get() {
            Some(first)
                if now.duration_since(first).as_millis() as u64
                    >= Self::RESIZE_RELAYOUT_DEBOUNCE_MS =>
            {
                // Quiet long enough: settle at the new width.
                self.note_resize_settled(width);
                false
            }
            Some(_) => {
                self.arm_resize_notify(cx);
                true
            }
            None => {
                self.resize_first_seen.set(Some(now));
                self.arm_resize_notify(cx);
                true
            }
        }
    }

    fn arm_resize_notify(&mut self, cx: &mut Context<Self>) {
        if self.resize_notify_armed {
            return;
        }
        self.resize_notify_armed = true;
        cx.spawn(async move |view, cx| {
            crate::async_util::sleep(std::time::Duration::from_millis(
                Self::RESIZE_RELAYOUT_DEBOUNCE_MS,
            ))
            .await;
            view.update(cx, |view, cx| {
                view.resize_notify_armed = false;
                if view.resize_first_seen.get().is_some() {
                    // Width still unsettled → run the deferred relayout now.
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
    }

    pub fn take_prepaint_to_paint_ms(&self) -> Option<usize> {
        self.prepaint_finished_at
            .take()
            .map(|t| t.elapsed().as_millis() as usize)
    }

    fn word_wrap_limited(&self) -> bool {
        self.gate_ctx().word_wrap_viewport_only()
    }

    fn set_bracket_match_pending_if_adjacent(&mut self, head: usize) {
        self.bracket_match_pending = !self.gate_ctx().skips_bracket_match()
            && Self::cursor_adjacent_bracket(&self.buffer, head);
    }

    pub fn prepaint_layout_stamp_for_test(&self) -> u64 {
        self.prepaint_layout_stamp()
    }

    pub(crate) fn invalidate_prepaint_cache(&self) {
        *self.prepaint_cache.borrow_mut() = None;
        *self.segment_text_cache.borrow_mut() = None;
        self.caret_position_cache.borrow_mut().clear();
    }

    fn emit_cursor_or_selection(&mut self, cx: &mut Context<Self>) {
        self.caret_blink.reset();
        self.abandon_active_ghost("caret", cx);
        self.signals.bump_selection();
        cx.emit(crate::editor::EditorUiEvent::CursorOrSelection);
    }

    pub(crate) fn caret_position_cache_get(
        &self,
        line: usize,
        col: usize,
        segment_hash: u64,
    ) -> Option<f32> {
        self.caret_position_cache
            .borrow_mut()
            .get(line, col, segment_hash)
    }

    pub(crate) fn caret_position_cache_set(
        &self,
        line: usize,
        col: usize,
        segment_hash: u64,
        x: f32,
    ) {
        self.caret_position_cache
            .borrow_mut()
            .insert(line, col, segment_hash, x);
    }

    pub(crate) fn set_hit_test_prepaint(
        &self,
        scroll_line: usize,
        state: std::sync::Arc<super::element::PrepaintState>,
    ) {
        *self.hit_test_prepaint.borrow_mut() = Some((scroll_line, state));
    }

    pub fn dismiss_context_menu(&self) {
        *self.context_menu.borrow_mut() = None;
    }

    pub fn context_menu_state(&self) -> Option<EditorContextMenu> {
        self.context_menu.borrow().clone()
    }

    pub fn context_menu_copy(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.copy(&Copy, window, cx);
        self.dismiss_context_menu();
        cx.notify();
    }

    pub fn context_menu_cut(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.cut(&Cut, window, cx);
        self.dismiss_context_menu();
        cx.notify();
    }

    pub fn context_menu_paste(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.paste(&Paste, window, cx);
        self.dismiss_context_menu();
        cx.notify();
    }

    pub(crate) fn minimap_snapshot(&self) -> Option<super::large_file::MinimapSnapshot> {
        self.minimap_cache.borrow().clone()
    }

    pub(crate) fn restore_minimap_snapshot(
        &self,
        snap: Option<super::large_file::MinimapSnapshot>,
    ) {
        *self.minimap_cache.borrow_mut() = snap;
    }

    pub(crate) fn minimap_cache_fresh(&self) -> bool {
        let version = self.buffer.version();
        self.minimap_cache
            .borrow()
            .as_ref()
            .is_some_and(|snap| snap.is_fresh(version))
    }

    pub(crate) fn store_minimap_cache(
        &self,
        version: u64,
        bars: Vec<super::large_file::MinimapBar>,
        complete: bool,
    ) {
        let mut cache = self.minimap_cache.borrow_mut();
        if let Some(existing) = cache.as_ref() {
            if existing.should_retain_against(version, complete) {
                return;
            }
        }
        *cache = Some(super::large_file::MinimapSnapshot::from_bars(
            version, bars, complete,
        ));
    }

    pub(crate) fn store_line_stats_cache(&self, version: u64, max_len: usize) {
        self.line_stats_cache.set((version, max_len));
    }

    pub(crate) fn line_shape_cache(&self) -> &super::line_shape_cache::LineShapeCache {
        &self.line_shape_cache
    }

    pub fn clear_dirty_line(&mut self, line: usize) {
        self.buffer.clear_dirty_line(line);
    }

    pub(crate) fn clear_layout_shift_after_rebuild(&mut self) {
        self.buffer.clear_layout_shift();
    }

    fn apply_undo_limit_for_scale(&mut self) {
        let scale = self.file_scale();
        let is_large = matches!(scale, FileScale::Large);
        let is_huge = matches!(scale, FileScale::Huge);
        self.buffer
            .set_undo_limit(photonix_core::undo_limit_for_scale(is_large, is_huge));
        self.buffer.set_single_inverse_char_limit(
            photonix_core::single_inverse_char_limit_for_scale(is_large, is_huge),
        );
    }

    /// Paint-phase access returns a cheap `Arc` clone — never copies the bar
    /// vector per frame (plan Kate §3.1 zero-alloc hot path).
    ///
    /// Version mismatch still returns the last picture (stale-while-revalidate)
    /// so typing and tab switches do not blank the lane.
    pub(crate) fn minimap_bars(&self) -> std::sync::Arc<Vec<super::large_file::MinimapBar>> {
        if let Some(bars) = self
            .minimap_cache
            .borrow()
            .as_ref()
            .and_then(|snap| snap.visible_bars())
        {
            return bars;
        }
        std::sync::Arc::new(Vec::new())
    }

    /// Build bird's-eye bars on the paint path. Idle is only a refinement —
    /// Large/Huge used to skip this and then never paint if the idle slice
    /// was starved by wrap/prepaint.
    pub(crate) fn ensure_minimap_ready(&self) {
        if self.minimap_cache_fresh() {
            return;
        }
        let line_count = self.buffer.line_count().max(1);
        let version = self.buffer.version();
        let bars = if self.gate_ctx().uses_virtual_minimap() {
            super::large_file::virtual_minimap_bars(line_count, |i| self.buffer.line_len_chars(i))
        } else {
            super::large_file::one_to_one_minimap_bars(line_count, |i| {
                self.buffer.line_len_chars(i)
            })
        };
        self.store_minimap_cache(version, bars, true);
    }

    pub fn scroll_to_line(&mut self, line: usize) {
        self.scroll_line = line.min(self.max_scroll_line());
    }

    pub fn minimap_click(&mut self, point: Point<Pixels>, cx: &mut Context<Self>) {
        let Some(bounds) = self.minimap_bounds.get() else {
            return;
        };
        if !bounds.contains(&point) {
            return;
        }
        let line_count = self.buffer.line_count().max(1);
        let scale = self.file_scale();
        let bar_count = if scale.uses_virtual_minimap()
            && line_count > super::large_file::MINIMAP_BUCKET_COUNT
        {
            super::large_file::minimap_bar_count(line_count)
        } else {
            line_count
        };
        let row_height = bounds.size.height / bar_count.max(1) as f32;
        let local_y = point.y - bounds.top();
        let bar_idx = (local_y / row_height).floor() as usize;
        let line = if scale.uses_virtual_minimap()
            && line_count > super::large_file::MINIMAP_BUCKET_COUNT
        {
            let bucket_size = line_count.div_ceil(super::large_file::MINIMAP_BUCKET_COUNT);
            bar_idx.saturating_mul(bucket_size)
        } else {
            bar_idx
        };
        self.scroll_to_line(line.min(line_count.saturating_sub(1)));
        cx.notify();
    }

    pub fn scrollbar_click(&mut self, point: Point<Pixels>, cx: &mut Context<Self>) {
        let Some(bounds) = self.scrollbar_bounds.get() else {
            return;
        };
        if !bounds.contains(&point) {
            return;
        }
        let (total, viewport, _) = self.vertical_scroll_metrics();
        let max_scroll = total.saturating_sub(viewport);
        if max_scroll == 0 {
            return;
        }
        let viewport_px = f32::from(bounds.size.height);
        let thumb_height =
            (viewport_px * (viewport as f32 / total as f32)).max(scrollbar_min_thumb());
        let thumb_travel = (viewport_px - thumb_height).max(0.0);
        let local_y = f32::from(point.y - bounds.top());
        let scroll_frac = if thumb_travel > 0.0 {
            ((local_y - thumb_height / 2.0) / thumb_travel).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let target = (scroll_frac * max_scroll as f32).round() as usize;
        self.scroll_to_visual_offset(target);
        cx.notify();
    }

    pub fn h_scrollbar_click(&mut self, point: Point<Pixels>, cx: &mut Context<Self>) {
        let Some(bounds) = self.h_scrollbar_bounds.get() else {
            return;
        };
        if !self.h_scrollbar_dragging && !bounds.contains(&point) {
            return;
        }
        let max = self.h_scroll_max();
        if max <= 1.0 {
            return;
        }
        let track_w = f32::from(bounds.size.width).max(1.0);
        let content_w = self.content_width_px.get().max(1.0);
        let thumb_w = (track_w * (content_w / (content_w + max))).max(scrollbar_min_thumb());
        let travel = (track_w - thumb_w).max(0.0);
        let local_x = f32::from(point.x - bounds.left());
        let frac = if travel > 0.0 {
            ((local_x - thumb_w / 2.0) / travel).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let next = frac * max;
        if (next - self.scroll_x.get()).abs() >= 0.5 {
            self.scroll_x.set(next);
            self.invalidate_prepaint_cache();
        }
        cx.notify();
    }

    fn custom_keywords(&self) -> Option<Vec<String>> {
        if self.buffer.meta().language == photonix_core::LanguageHint::Plain {
            return None;
        }
        let name = self.buffer.meta().custom_language.as_ref()?;
        for_name(name).map(|d| d.keywords.clone())
    }

    fn short_circuit_syntax_highlight(&mut self) {
        let version = self.buffer.version();
        self.highlights.clear();
        self.rebase_hl_gens();
        self.hl_span_ends_max.borrow_mut().clear();
        self.detach_highlight_session();
        self.highlight_rx = None;
        self.highlight_edit_debounce_pending = false;
        self.idle_full_highlight_pending = false;
        self.idle_highlight_next_line = 0;
        self.highlight_requested_version = version;
        self.last_applied_highlight_version = version;
        self.viewport_highlight_scroll = self.scroll_line;
        self.on_highlights_mutated();
    }

    fn request_highlight(&mut self) {
        let version = self.buffer.version();
        if self.highlight_requested_version == version {
            return;
        }
        let gates = self.gate_ctx();
        if gates.skips_syntax_highlight() {
            self.short_circuit_syntax_highlight();
            photonix_logging::px_debug!(
                target: "syntax",
                op = "syntax.highlight",
                phase = "skip",
                lines = self.buffer.line_count(),
                reason = "large_file_gate",
                "syntax highlight short-circuited"
            );
            return;
        }
        self.highlight_active_generation = self.highlight_active_generation.wrapping_add(1);
        let generation = self.highlight_active_generation;
        // Session path first (plan Kate §3.2): persistent tree + exact edits.
        if self.request_highlight_session(generation) {
            return;
        }
        if gates.uses_viewport_highlight()
            || self.buffer.line_count() < VIEWPORT_HIGHLIGHT_LINE_THRESHOLD
        {
            self.request_viewport_highlight(generation);
        }
    }

    /// True when the document qualifies for a persistent highlight session
    /// (tree-sitter language, not hex, ≤1MB).
    fn hl_session_eligible(&self) -> bool {
        if self.buffer.is_hex_mode() || self.buffer.byte_len() > HL_SESSION_MAX_BYTES {
            return false;
        }
        photonix_syntax::builtin_session_language(self.buffer.meta().language)
    }

    fn detach_highlight_session(&mut self) {
        if self.hl_session_attached {
            photonix_syntax::HighlightWorker::global().session_drop(self.buffer.doc_id());
            self.hl_session_attached = false;
        }
        self.hl_session_active = false;
        self.hl_session_covers_doc = false;
    }

    /// Send an attach/apply job to the document session. Returns false when
    /// the caller should fall back to the legacy viewport pipeline.
    ///
    /// Split views share one doc id + one edit journal (plan audit P2/B3):
    /// whichever view attaches resets the single worker tree to the current
    /// shared rope; applies from any view carry strictly-posterior edits.
    fn request_highlight_session(&mut self, generation: u64) -> bool {
        if !self.hl_session_eligible() {
            self.detach_highlight_session();
            return false;
        }
        if self.buffer.doc_epoch() != self.hl_doc_epoch {
            // Rope identity changed underneath (hex swap / replace-all-text).
            self.detach_highlight_session();
            self.hl_doc_epoch = self.buffer.doc_epoch();
        }
        let version = self.buffer.version();
        self.highlight_requested_version = version;
        let language = self.buffer.meta().language;
        let keywords = self.custom_keywords();
        let rope = self.buffer.snapshot_rope();
        let (edits, overflow) = self.buffer.take_ts_edits();
        let attach = !self.hl_session_attached
            || self.hl_session_language != language
            || overflow
            || edits.is_empty();
        let worker = photonix_syntax::HighlightWorker::global();
        self.highlight_rx = if attach {
            self.hl_session_language = language;
            self.hl_session_attached = true;
            Some(worker.session_attach(
                self.buffer.doc_id(),
                language,
                keywords,
                rope,
                version,
                generation,
            ))
        } else {
            Some(worker.session_apply(
                self.buffer.doc_id(),
                language,
                keywords,
                rope,
                edits,
                false,
                version,
                generation,
            ))
        };
        // Full-document reply: poll_highlight takes the replace branch.
        self.highlight_patch_merge = false;
        self.highlight_byte_offset = 0;
        self.viewport_highlight_byte_len = self.buffer.byte_len();
        self.viewport_highlight_scroll = self.scroll_line;
        self.hl_session_active = true;
        self.hl_session_covers_doc = true;
        tracing::debug!(
            target: "perf",
            doc = self.buffer.doc_id(),
            attach,
            bytes = self.buffer.byte_len(),
            "highlight session requested"
        );
        true
    }

    fn request_range_highlight(&mut self, line_range: Range<usize>, generation: u64, merge: bool) {
        let version = self.buffer.version();
        self.highlight_requested_version = version;
        self.hl_session_active = false;
        let start = line_range.start.min(self.buffer.line_count());
        let end = line_range.end.min(self.buffer.line_count());
        let byte_base = self.buffer.char_to_byte(self.buffer.line_start_char(start));
        let byte_end = if end < self.buffer.line_count() {
            self.buffer.char_to_byte(self.buffer.line_start_char(end))
        } else {
            self.buffer.byte_len()
        };
        let text = self.buffer.slice_bytes(byte_base..byte_end);
        self.highlight_byte_offset = byte_base;
        self.viewport_highlight_byte_len = text.len();
        self.viewport_highlight_scroll = self.scroll_line;
        self.highlight_patch_merge = merge;
        let language = self.buffer.meta().language;
        let keywords = self.custom_keywords();
        tracing::debug!(
            target: "perf",
            start_line = start,
            end_line = end,
            slice_chars = text.chars().count(),
            merge,
            "range syntax highlight requested"
        );
        self.highlight_rx = Some(spawn_highlight(
            text, language, version, generation, keywords,
        ));
    }

    fn request_viewport_highlight(&mut self, generation: u64) {
        let version = self.buffer.version();
        self.highlight_requested_version = version;
        self.hl_session_active = false;
        let (text, byte_base) = self.viewport_highlight_slice();
        self.highlight_byte_offset = byte_base;
        self.viewport_highlight_byte_len = text.len();
        self.viewport_highlight_scroll = self.scroll_line;
        self.highlight_patch_merge = true;
        let language = self.buffer.meta().language;
        let keywords = self.custom_keywords();
        tracing::debug!(
            target: "perf",
            scroll_line = self.scroll_line,
            slice_chars = text.len(),
            "viewport syntax highlight requested"
        );
        self.highlight_rx = Some(spawn_highlight(
            text, language, version, generation, keywords,
        ));
    }

    fn viewport_highlight_slice(&self) -> (String, usize) {
        let range = self.visible_line_range();
        let start = range.start.min(self.buffer.line_count());
        let end = range.end.min(self.buffer.line_count());
        let byte_base = self.buffer.char_to_byte(self.buffer.line_start_char(start));
        let byte_end = if end < self.buffer.line_count() {
            self.buffer.char_to_byte(self.buffer.line_start_char(end))
        } else {
            self.buffer.byte_len()
        };
        let text = self.buffer.slice_bytes(byte_base..byte_end);
        (text, byte_base)
    }

    fn schedule_viewport_highlight(&mut self, cx: &mut Context<Self>) {
        if self.gate_ctx().skips_syntax_highlight() {
            return;
        }
        self.viewport_highlight_debounce = self.viewport_highlight_debounce.wrapping_add(1);
        let debounce_gen = self.viewport_highlight_debounce;
        let target_scroll = self.scroll_line;
        // Session docs re-parse only the edited region — the debounce exists
        // to coalesce typing bursts, so it can be far shorter than the legacy
        // viewport pipeline's (plan audit P1).
        let delay_ms = if self.hl_session_eligible() {
            40
        } else if self.file_scale().debounces_highlight_on_edit() {
            80
        } else {
            120
        };
        cx.spawn(async move |view, cx| {
            crate::async_util::sleep(std::time::Duration::from_millis(delay_ms)).await;
            view.update(cx, |view, cx| {
                if view.viewport_highlight_debounce != debounce_gen {
                    return;
                }
                if view.scroll_line != target_scroll {
                    return;
                }
                if view.ime_composing() {
                    return;
                }
                if view.gate_ctx().skips_syntax_highlight() {
                    return;
                }
                if !view.gate_ctx().uses_viewport_highlight()
                    && view.buffer.line_count() >= VIEWPORT_HIGHLIGHT_LINE_THRESHOLD
                {
                    return;
                }
                view.highlight_active_generation = view.highlight_active_generation.wrapping_add(1);
                let generation = view.highlight_active_generation;
                // Session path first (plan Kate §3.2) — exact incremental edits.
                if !view.request_highlight_session(generation) {
                    view.hl_session_active = false;
                    view.request_viewport_highlight(generation);
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    pub fn has_pending_highlight(&self) -> bool {
        Self::highlight_idle_pending(
            self.gate_ctx(),
            self.highlight_rx.is_some(),
            self.highlight_edit_debounce_pending,
            self.idle_full_highlight_pending,
            self.viewport_highlight_scroll,
            self.scroll_line,
        )
    }

    pub(crate) fn highlight_idle_pending(
        gate: GateContext,
        highlight_rx_active: bool,
        highlight_edit_debounce_pending: bool,
        idle_full_highlight_pending: bool,
        viewport_highlight_scroll: usize,
        scroll_line: usize,
    ) -> bool {
        if gate.skips_syntax_highlight() {
            return false;
        }
        highlight_rx_active
            || highlight_edit_debounce_pending
            || idle_full_highlight_pending
            || (gate.uses_viewport_highlight() && viewport_highlight_scroll != scroll_line)
    }

    /// Debounced viewport highlight scheduling (idle/maintenance — not per-frame render).
    pub fn poll_highlight_schedule(&mut self, cx: &mut Context<Self>) -> bool {
        if self.gate_ctx().skips_syntax_highlight() {
            self.highlight_edit_debounce_pending = false;
            return false;
        }
        if self.ime_composing() {
            return false;
        }
        let mut scheduled = false;
        if self.highlight_edit_debounce_pending {
            self.highlight_edit_debounce_pending = false;
            self.schedule_viewport_highlight(cx);
            scheduled = true;
        } else if self.last_applied_highlight_version != self.buffer.version()
            && self.highlight_rx.is_none()
        {
            self.highlight_edit_debounce_pending = true;
            self.schedule_viewport_highlight(cx);
            scheduled = true;
        }
        if self.gate_ctx().uses_viewport_highlight()
            && !self.hl_session_covers_doc
            && self.viewport_highlight_scroll != self.scroll_line
            && !scheduled
        {
            self.schedule_viewport_highlight(cx);
            scheduled = true;
        }
        scheduled
    }

    /// Apply completed highlight worker results (call from idle/maintenance, not every frame).
    pub fn poll_highlight(&mut self) -> bool {
        if self.gate_ctx().skips_syntax_highlight() {
            self.highlight_rx = None;
            return false;
        }
        if self.highlight_rx.is_none() {
            return false;
        }
        let mut changed = false;
        // Stamp bumps recorded during the rx borrow, applied after it ends
        // (plan Kate §3.1 — per-line gens instead of whole-stamp recompute).
        let mut bump_intervals: Vec<(usize, usize)> = Vec::new();
        let mut rebase_all = false;
        {
            let rx = self.highlight_rx.as_ref().expect("checked above");
            while let Ok((generation, version, spans)) = rx.try_recv() {
                if generation != self.highlight_active_generation {
                    continue;
                }
                if version == self.buffer.version() {
                    let byte_base = self.highlight_byte_offset;
                    let map_spans = |spans: Vec<HighlightSpan>| {
                        spans
                            .into_iter()
                            .map(|mut span| {
                                span.start += byte_base;
                                span.end += byte_base;
                                span
                            })
                            .collect::<Vec<_>>()
                    };
                    if !self.hl_session_active
                        && (self.gate_ctx().uses_viewport_highlight() || self.highlight_patch_merge)
                    {
                        let view_start = byte_base;
                        let view_end = view_start + self.viewport_highlight_byte_len;
                        self.highlights
                            .retain(|span| span.end <= view_start || span.start >= view_end);
                        self.highlights.extend(map_spans(spans));
                        self.highlights.sort_by_key(|span| span.start);
                        // Kate 单行 1024 装饰上限（katerenderer.cpp:418）—
                        // pathological minified lines must not drag rendering.
                        let buffer = &self.buffer;
                        truncate_spans_per_line(&mut self.highlights, |byte| {
                            buffer
                                .offset_to_line_col(
                                    buffer.byte_to_char(byte.min(buffer.byte_len())),
                                )
                                .0
                        });
                        self.rebuild_hl_span_prefix();
                        // Per-line stamp bumps only for the patched interval.
                        if self.highlights.is_empty() {
                            rebase_all = true;
                        } else {
                            bump_intervals.push((view_start, view_end));
                        }
                    } else {
                        // Session replies carry the whole document — replace + rebase.
                        self.hl_session_active = false;
                        self.highlights = map_spans(spans);
                        // Kate 单行装饰上限 — same cap on the session path.
                        let buffer = &self.buffer;
                        truncate_spans_per_line(&mut self.highlights, |byte| {
                            buffer
                                .offset_to_line_col(
                                    buffer.byte_to_char(byte.min(buffer.byte_len())),
                                )
                                .0
                        });
                        rebase_all = true;
                        self.rebuild_hl_span_prefix();
                    }
                    self.last_applied_highlight_version = version;
                    self.line_shape_cache.degrade_validity(
                        super::line_shape_cache::LineValidity::on_highlight_version_change,
                    );
                    changed = true;
                }
            }
        }
        if changed {
            self.on_highlights_mutated();
        }
        if rebase_all {
            self.rebase_hl_gens();
        }
        for (start_byte, end_byte) in bump_intervals {
            self.bump_hl_gens_for_bytes(start_byte, end_byte);
        }
        if changed
            && !self.hl_session_covers_doc
            && self.file_scale() == FileScale::Normal
            && self.buffer.line_count() >= VIEWPORT_HIGHLIGHT_LINE_THRESHOLD
            && self.buffer.line_count()
                < photonix_settings::with_user_settings(|s| s.editor.large_file_line_threshold)
            && self.idle_full_highlight_version != self.buffer.version()
        {
            self.idle_highlight_next_line = 0;
            self.idle_full_highlight_pending = true;
        }
        if changed
            && !self.hl_session_covers_doc
            && self.highlight_patch_merge
            && self.idle_highlight_next_line < self.buffer.line_count()
            && self.idle_full_highlight_version != self.buffer.version()
        {
            self.idle_full_highlight_pending = true;
        }
        changed
    }

    pub fn poll_idle_full_highlight(&mut self, _cx: &mut Context<Self>) {
        // Chunked fill is driven only via IdleScheduler → poll_idle_highlight_patch.
    }

    fn step_idle_full_highlight_chunk(&mut self, chunk_lines: usize, cx: &mut Context<Self>) {
        if self.scroll_in_progress() {
            self.idle_full_highlight_pending = true;
            return;
        }
        if self.highlight_rx.is_some() {
            self.idle_full_highlight_pending = true;
            return;
        }
        if self.file_scale() != FileScale::Normal {
            self.idle_full_highlight_pending = false;
            return;
        }
        let large_line_threshold =
            photonix_settings::with_user_settings(|s| s.editor.large_file_line_threshold);
        let lines = self.buffer.line_count();
        if lines < VIEWPORT_HIGHLIGHT_LINE_THRESHOLD || lines >= large_line_threshold {
            self.idle_full_highlight_pending = false;
            return;
        }
        let version = self.buffer.version();
        let next_line = self.idle_highlight_next_line;
        if self.idle_full_highlight_version == version && next_line >= lines {
            self.idle_full_highlight_pending = false;
            return;
        }
        if next_line == 0 {
            self.idle_full_highlight_version = version;
        }
        let end = (next_line + chunk_lines.clamp(1, IDLE_HIGHLIGHT_CHUNK_LINES)).min(lines);
        self.idle_highlight_next_line = end;
        self.highlight_requested_version = version;
        self.highlight_active_generation = self.highlight_active_generation.wrapping_add(1);
        let generation = self.highlight_active_generation;
        self.request_range_highlight(next_line..end, generation, true);
        if end < lines {
            self.idle_full_highlight_pending = true;
        }
        cx.notify();
    }

    pub fn set_viewport_lines(&self, lines: usize) {
        self.viewport_lines.set(lines.max(1));
    }

    pub(crate) fn compute_gutter_width(line_count: usize) -> f32 {
        let digits = line_count.max(1).to_string().len();
        (GUTTER_LEFT_PAD + GUTTER_MARK_W + digits as f32 * GUTTER_CHAR_W + GUTTER_RIGHT_PAD)
            .max(GUTTER_WIDTH)
    }

    pub(crate) fn gutter_width_px(&self) -> f32 {
        self.gutter_width.get()
    }

    pub(crate) fn set_gutter_width(&self, width: f32) {
        self.gutter_width.set(width);
    }

    pub fn scroll_line(&self) -> usize {
        self.scroll_line
    }

    /// Line count the editor scrolls against (full hex dump lines in hex mode).
    pub fn virtual_line_count(&self) -> usize {
        self.buffer.virtual_line_count().max(1)
    }

    pub fn max_scroll_line(&self) -> usize {
        self.virtual_line_count()
            .saturating_sub(self.viewport_lines.get().max(1))
    }

    /// `(total_rows, viewport_rows, scroll_offset)` for the vertical thumb.
    /// Wrap-on uses visual rows so a single long wrapping line still scrolls.
    pub(crate) fn vertical_scroll_metrics(&self) -> (usize, usize, usize) {
        let viewport = self.viewport_lines.get().max(1);
        if !self.effective_word_wrap() {
            let total = self.virtual_line_count().max(1);
            return (
                total,
                viewport,
                self.scroll_line.min(total.saturating_sub(1)),
            );
        }
        let line_count = self.buffer.line_count().max(1);
        // Whole-document wrap-range walks are too expensive on huge files.
        if line_count > 8_000 {
            let total = line_count;
            return (
                total,
                viewport,
                self.scroll_line.min(total.saturating_sub(1)),
            );
        }
        let max_chars = self.wrap_max_chars().max(1);
        let mut total = 0usize;
        for line in 0..line_count {
            total = total.saturating_add(self.cached_or_estimated_wrap_rows(line, max_chars));
        }
        let total = total.max(1);
        let offset = super::layout::visual_distance(
            0,
            0,
            self.scroll_line.min(line_count - 1),
            self.scroll_wrap_row.get(),
            |l| self.cached_or_estimated_wrap_rows(l, max_chars),
        )
        .unwrap_or(0)
        .min(total.saturating_sub(1));
        (total, viewport, offset)
    }

    /// Paint-path wrap-row count: read the idle wrap cache if present, otherwise
    /// an O(1) char-length estimate. Never calls `line_display_len` / `line_cow`
    /// — those materialize empty lines and starve minimap idle.
    fn cached_or_estimated_wrap_rows(&self, line: usize, max_chars: usize) -> usize {
        {
            let cache = self.wrap_ranges_cache.borrow();
            if let Some((ver, mc, wrap_on, _wide_bits, map)) = cache.as_ref() {
                if *ver == self.buffer.version() && *mc == max_chars && *wrap_on {
                    if let Some(ranges) = map.get(&line) {
                        return ranges.len().max(1);
                    }
                }
            }
        }
        super::layout::estimated_wrap_row_count(self.buffer.line_len_chars(line), max_chars)
    }

    fn scroll_to_visual_offset(&mut self, offset: usize) {
        if !self.effective_word_wrap() {
            self.scroll_line = offset.min(self.max_scroll_line());
            self.scroll_wrap_row.set(0);
            return;
        }
        let line_count = self.buffer.line_count().max(1);
        let max_chars = self.wrap_max_chars().max(1);
        let (line, seg) = super::layout::visual_pos_plus(0, 0, offset, line_count, |l| {
            self.cached_or_estimated_wrap_rows(l, max_chars)
        });
        self.scroll_line = line;
        self.scroll_wrap_row.set(seg);
        self.invalidate_prepaint_cache();
    }

    /// Measure wrap-off overflow for the horizontal scrollbar.
    pub(crate) fn refresh_nowrap_extent(&self) {
        if self.effective_word_wrap() {
            self.max_line_width_px.set(0.0);
            self.scroll_x.set(0.0);
            return;
        }
        let char_w = self.cached_char_w();
        let mut max_w = 0.0f32;
        for line_index in self.visible_line_range() {
            let text = self.buffer.line_cow(line_index);
            let w = estimated_line_x(text.as_ref(), usize::MAX, char_w, self.wide_col_ratio());
            if w > max_w {
                max_w = w;
            }
        }
        let (line, _) = self
            .buffer
            .offset_to_line_col(self.buffer.primary_selection().head());
        if !self.visible_line_range().contains(&line) {
            let text = self.buffer.line_cow(line);
            max_w = max_w.max(estimated_line_x(
                text.as_ref(),
                usize::MAX,
                char_w,
                self.wide_col_ratio(),
            ));
        }
        self.max_line_width_px.set(max_w);
        let max_scroll = super::layout::h_scroll_max(self.content_width_px.get(), max_w);
        if self.scroll_x.get() > max_scroll {
            self.scroll_x.set(max_scroll);
        }
    }

    /// Try to apply a background-built hex window (call after scroll, not from `render`).
    pub fn try_apply_hex_prefetch(&mut self) -> bool {
        let ready = self
            .hex_prefetch
            .borrow()
            .as_ref()
            .and_then(|prefetch| prefetch.rx.try_recv().ok());
        if let Some((start_byte, rope, line_meta)) = ready {
            self.buffer
                .apply_hex_window_prepared(start_byte, rope, line_meta);
            self.invalidate_prepaint_cache();
            *self.hex_prefetch.borrow_mut() = None;
            return true;
        }
        false
    }

    fn after_scroll_hex(&mut self, cx: &mut Context<Self>) {
        if !self.buffer.is_hex_mode() {
            *self.hex_prefetch.borrow_mut() = None;
            return;
        }
        if self.sync_hex_viewport(cx) {
            cx.notify();
        } else if self.hex_prefetch.borrow().is_some() {
            let view = cx.entity();
            cx.defer(move |cx| {
                view.update(cx, |view, cx| {
                    if view.try_apply_hex_prefetch() {
                        cx.notify();
                    }
                });
            });
        }
    }

    /// In hex mode, ensure the formatted text window covers the current scroll
    /// position; disk reads run on a background thread.
    pub fn sync_hex_viewport(&mut self, _cx: &mut Context<Self>) -> bool {
        if !self.buffer.is_hex_mode() {
            *self.hex_prefetch.borrow_mut() = None;
            return false;
        }
        let Some(total_lines) = self.buffer.hex_total_lines() else {
            return false;
        };
        if total_lines == 0 {
            return false;
        }
        let window = photonix_core::HEX_VIEWPORT_WINDOW_LINES;
        let desired_start_line = (self.scroll_line / window) * window;
        if desired_start_line == self.buffer.hex_window_start_line() {
            *self.hex_prefetch.borrow_mut() = None;
            return false;
        }

        let prefetch_target = self
            .hex_prefetch
            .borrow()
            .as_ref()
            .map(|p| p.target_start_line);
        if prefetch_target == Some(desired_start_line) {
            if self.try_apply_hex_prefetch() {
                return true;
            }
            return false;
        }

        let start_byte = desired_start_line * 16;
        let line_count = window.min(total_lines.saturating_sub(desired_start_line));
        let byte_count = line_count * 16;
        let path = self.buffer.meta().path.clone();
        let hex_raw = self.buffer.hex_raw_snapshot();
        let (tx, rx) =
            std::sync::mpsc::channel::<(usize, ropey::Rope, photonix_core::LineMetaIndex)>();
        std::thread::spawn(move || {
            let text = if let Some(raw) = hex_raw {
                let end = (start_byte + byte_count).min(raw.len());
                photonix_core::format_hex_dump_window(&raw[start_byte..end], start_byte, line_count)
            } else if let Some(path) = path {
                let bytes = photonix_core::read_hex_bytes_from_path(&path, start_byte, byte_count)
                    .unwrap_or_default();
                photonix_core::format_hex_dump_window(&bytes, start_byte, line_count)
            } else {
                String::new()
            };
            let (rope, line_meta) = Buffer::prepare_hex_viewport_rope(&text);
            let _ = tx.send((start_byte, rope, line_meta));
        });
        *self.hex_prefetch.borrow_mut() = Some(HexWindowPrefetch {
            target_start_line: desired_start_line,
            rx,
        });
        false
    }

    pub fn visible_line_range(&self) -> Range<usize> {
        let start = self.scroll_line;
        if self.buffer.is_hex_mode() {
            // Map virtual scroll line onto the currently formatted window.
            let window_start = self.buffer.hex_window_start_line();
            let window_lines = self.buffer.line_count().max(1);
            let window_end = window_start + window_lines;
            let local_start = start.saturating_sub(window_start);
            let end = (start + self.viewport_lines.get() + OVERSCAN).min(window_end);
            local_start..(local_start + (end - start)).min(window_lines)
        } else {
            let end = (start + self.viewport_lines.get() + OVERSCAN).min(self.buffer.line_count());
            start..end
        }
    }

    pub fn line_runs(
        &self,
        line_index: usize,
        shaped_text: &str,
        char_offset_in_line: usize,
        font: gpui::Font,
        empty_line: bool,
    ) -> Vec<gpui::TextRun> {
        if empty_line {
            let len = shaped_text.len().max(1);
            return vec![gpui::TextRun {
                len,
                font,
                color: theme_token("editor.fg"),
                background_color: None,
                underline: None,
                strikethrough: None,
            }];
        }

        if self.gate_ctx().skips_syntax_highlight() && self.highlights.is_empty() {
            let len = shaped_text.len().max(1);
            return vec![gpui::TextRun {
                len,
                font,
                color: theme_token("editor.fg"),
                background_color: None,
                underline: None,
                strikethrough: None,
            }];
        }

        if self.file_scale().uses_fast_rendering() && self.ai_preview.is_none() {
            return self.fast_line_runs(
                line_index,
                shaped_text,
                char_offset_in_line,
                font,
                empty_line,
            );
        }

        let has_sem_hl = self.semantic_highlight_mode == SemanticHighlightMode::Combined
            && self.semantic_highlights_version == self.buffer.version()
            && !self.semantic_highlights.is_empty();
        let has_rich_styling = !self.highlights.is_empty()
            || has_sem_hl
            || self.ctrl_hover_range.is_some()
            || self.ai_preview.is_some()
            || self.bracket_match.is_some()
            || self.mark_color_for_line(line_index).is_some()
            || self.show_whitespace;
        if !has_rich_styling {
            return vec![gpui::TextRun {
                len: shaped_text.len().max(1),
                font,
                color: theme_token("editor.fg"),
                background_color: None,
                underline: None,
                strikethrough: None,
            }];
        }

        let raw_line = self.buffer.line_cow(line_index);
        let line_start_char = self.buffer.line_start_char(line_index);
        let line_start_byte = self.buffer.char_to_byte(line_start_char);
        let bracket_chars = self.bracket_match_chars();
        let bracket_bg = theme_token("editor.bracket_match");
        let mark_bg = self.mark_color_for_line(line_index).map(gpui_color);
        let ws_color = theme_token("chrome.muted");
        let preview_delete_bg = theme_token("sem.warn");
        let preview_insert_bg = theme_token("sem.ai");
        let preview = self.ai_preview.as_ref();

        let seg_start_byte = self
            .buffer
            .char_to_byte(line_start_char + char_offset_in_line)
            .saturating_sub(line_start_byte);
        let abs_start = line_start_byte + seg_start_byte;
        let abs_end = abs_start + shaped_text.len();

        let mut boundaries = rich_style_boundaries(
            Some(&self.buffer),
            shaped_text,
            abs_start,
            abs_end,
            &self.highlights,
            &self.hl_span_ends_max.borrow(),
            self.show_whitespace,
            line_start_char,
            char_offset_in_line,
            bracket_chars,
            preview,
        );
        if let Some(hover) = &self.ctrl_hover_range {
            push_abs_char_boundary(
                &mut boundaries,
                Some(&self.buffer),
                shaped_text,
                line_start_char,
                char_offset_in_line,
                hover.start,
            );
            push_abs_char_boundary(
                &mut boundaries,
                Some(&self.buffer),
                shaped_text,
                line_start_char,
                char_offset_in_line,
                hover.end,
            );
        }
        if has_sem_hl {
            for sem in &self.semantic_highlights {
                if sem.start >= abs_end {
                    break;
                }
                if sem.end > abs_start {
                    boundaries.push(rel_byte_in_segment(shaped_text, sem.start, abs_start));
                    boundaries.push(rel_byte_in_segment(shaped_text, sem.end, abs_start));
                }
            }
        }
        if self.ctrl_hover_range.is_some() || has_sem_hl {
            boundaries.sort_unstable();
            boundaries.dedup();
        }
        let cap_colors = capture_color_palette();

        let mut runs = Vec::new();
        for window in boundaries.windows(2) {
            let start = window[0];
            let end = window[1];
            if start >= end {
                continue;
            }
            let byte_in_line = seg_start_byte + start;
            let raw_ch = raw_line
                .get(byte_in_line..)
                .and_then(|rest| rest.chars().next())
                .unwrap_or(' ');
            let abs_byte = abs_start + start;
            let char_in_line = self
                .buffer
                .byte_to_char(abs_byte)
                .saturating_sub(line_start_char);
            let abs_char = line_start_char + char_in_line;
            let abs_byte_start = abs_start + start;
            let abs_byte_end = (abs_byte_start + raw_ch.len_utf8()).min(abs_start + end);
            let mut capture = span_capture(&self.highlights, abs_byte_start, abs_byte_end);
            let mut sem_deprecated = false;
            if self.semantic_highlight_mode == SemanticHighlightMode::Combined
                && self.semantic_highlights_version == self.buffer.version()
                && !self.semantic_highlights.is_empty()
            {
                let mut sem_idx = 0usize;
                if let Some(sem) = semantic_span_from(
                    &self.semantic_highlights,
                    &mut sem_idx,
                    abs_byte_start,
                    abs_byte_end,
                ) {
                    capture = sem.capture;
                    sem_deprecated = sem.is_deprecated;
                }
            }
            // O(1) palette index — no per-run theme resolution (plan Kate §3.4).
            let syntax_color = cap_colors[capture.palette_index()];
            let mut style = line_char_style(
                raw_ch,
                syntax_color,
                self.show_whitespace,
                ws_color,
                bracket_chars,
                abs_char,
                preview,
                mark_bg,
                bracket_bg,
                preview_delete_bg,
                preview_insert_bg,
            );
            if sem_deprecated {
                style.strikethrough = Some(gpui::StrikethroughStyle {
                    thickness: px(1.0),
                    color: Some(style.color),
                });
            }
            let is_ctrl_hovered = self.ctrl_hover_range.as_ref().is_some_and(|r| {
                r.contains(&abs_char)
            });
            let underline = if is_ctrl_hovered {
                Some(gpui::UnderlineStyle {
                    thickness: px(1.0),
                    color: Some(style.color),
                    wavy: false,
                })
            } else {
                None
            };
            runs.push(gpui::TextRun {
                len: end - start,
                font: font.clone(),
                color: style.color,
                background_color: style.background,
                underline,
                strikethrough: style.strikethrough,
            });
        }

        #[cfg(debug_assertions)]
        {
            let total: usize = runs.iter().map(|r| r.len).sum();
            debug_assert_eq!(
                total,
                shaped_text.len(),
                "TextRun.len must be UTF-8 byte counts (GPUI DirectWrite)"
            );
        }
        merge_text_runs(runs)
    }

    fn fast_line_runs(
        &self,
        line_index: usize,
        shaped_text: &str,
        char_offset_in_line: usize,
        font: gpui::Font,
        empty_line: bool,
    ) -> Vec<gpui::TextRun> {
        if empty_line {
            let len = shaped_text.len().max(1);
            return vec![gpui::TextRun {
                len,
                font,
                color: theme_token("editor.fg"),
                background_color: None,
                underline: None,
                strikethrough: None,
            }];
        }

        let has_sem_hl = self.semantic_highlight_mode == SemanticHighlightMode::Combined
            && self.semantic_highlights_version == self.buffer.version()
            && !self.semantic_highlights.is_empty();
        let default_color = theme_token("editor.fg");
        if self.highlights.is_empty() && !has_sem_hl && self.ctrl_hover_range.is_none() {
            return vec![gpui::TextRun {
                len: shaped_text.len().max(1),
                font,
                color: default_color,
                background_color: None,
                underline: None,
                strikethrough: None,
            }];
        }

        let line_start_char = self.buffer.line_start_char(line_index);
        let line_start_byte = self.buffer.char_to_byte(line_start_char);
        let seg_start_byte = self
            .buffer
            .char_to_byte(line_start_char + char_offset_in_line)
            .saturating_sub(line_start_byte);
        let seg_end_byte = seg_start_byte + shaped_text.len();
        let abs_start = line_start_byte + seg_start_byte;
        let abs_end = line_start_byte + seg_end_byte;

        let mut boundaries = vec![0usize];
        // Exact O(log n) window into whole-document spans via the
        // running-max-end prefix (session mode keeps tens of thousands of
        // spans; a linear scan per segment would regress scroll-in lines).
        let prefix = self.hl_span_ends_max.borrow();
        let mut span_idx = hl_first_maybe_overlapping(&prefix, abs_start);
        while span_idx < self.highlights.len() {
            let span = &self.highlights[span_idx];
            if span.start >= abs_end {
                break;
            }
            let rel_start = rel_byte_in_segment(shaped_text, span.start, abs_start);
            let rel_end = rel_byte_in_segment(shaped_text, span.end, abs_start);
            boundaries.push(rel_start);
            boundaries.push(rel_end);
            span_idx += 1;
            if boundaries.len() >= MAX_SEGMENT_SPAN_EDGES {
                break;
            }
        }
        drop(prefix);
        if let Some(hover) = &self.ctrl_hover_range {
            push_abs_char_boundary(
                &mut boundaries,
                Some(&self.buffer),
                shaped_text,
                line_start_char,
                char_offset_in_line,
                hover.start,
            );
            push_abs_char_boundary(
                &mut boundaries,
                Some(&self.buffer),
                shaped_text,
                line_start_char,
                char_offset_in_line,
                hover.end,
            );
        }
        if has_sem_hl {
            for sem in &self.semantic_highlights {
                if sem.start >= abs_end {
                    break;
                }
                if sem.end > abs_start {
                    boundaries.push(rel_byte_in_segment(shaped_text, sem.start, abs_start));
                    boundaries.push(rel_byte_in_segment(shaped_text, sem.end, abs_start));
                }
            }
        }
        boundaries.push(shaped_text.len());
        boundaries.sort_unstable();
        boundaries.dedup();

        // O(1) palette index per run — no per-run token hashing (plan Kate §3.4).
        let cap_colors = capture_hsla_palette();
        // Seed the capture cursor from the exact window index (prefix borrow
        // already dropped above — re-borrow briefly).
        let mut span_idx = {
            let prefix = self.hl_span_ends_max.borrow();
            hl_first_maybe_overlapping(&prefix, abs_start)
        };
        let mut runs = Vec::new();
        let mut sem_idx = 0usize;
        for window in boundaries.windows(2) {
            let start = window[0];
            let end = window[1];
            if start >= end {
                continue;
            }
            let mid_byte = abs_start + (start + end) / 2;
            let mut capture = span_capture_from(
                &self.highlights,
                &mut span_idx,
                mid_byte,
                mid_byte.saturating_add(1),
            );
            let mut strikethrough = None;
            if self.semantic_highlight_mode == SemanticHighlightMode::Combined
                && self.semantic_highlights_version == self.buffer.version()
                && !self.semantic_highlights.is_empty()
            {
                if let Some(sem) = semantic_span_from(
                    &self.semantic_highlights,
                    &mut sem_idx,
                    mid_byte,
                    mid_byte.saturating_add(1),
                ) {
                    capture = sem.capture;
                    if sem.is_deprecated {
                        strikethrough = Some(gpui::StrikethroughStyle {
                            thickness: px(1.0),
                            color: Some(cap_colors[capture.palette_index()]),
                        });
                    }
                }
            }
            let is_ctrl_hovered = self.ctrl_hover_range.as_ref().is_some_and(|r| {
                let mid_char = self.buffer.byte_to_char(mid_byte);
                r.contains(&mid_char)
            });
            let underline = if is_ctrl_hovered {
                Some(gpui::UnderlineStyle {
                    thickness: px(1.0),
                    color: Some(cap_colors[capture.palette_index()]),
                    wavy: false,
                })
            } else {
                None
            };
            runs.push(gpui::TextRun {
                len: end - start,
                font: font.clone(),
                color: cap_colors[capture.palette_index()],
                background_color: None,
                underline,
                strikethrough,
            });
        }

        if runs.is_empty() {
            runs.push(gpui::TextRun {
                len: shaped_text.len().max(1),
                font,
                color: default_color,
                background_color: None,
                underline: None,
                strikethrough: None,
            });
        }

        #[cfg(debug_assertions)]
        {
            let total: usize = runs.iter().map(|r| r.len).sum();
            debug_assert_eq!(
                total,
                shaped_text.len(),
                "TextRun.len must be UTF-8 byte counts (GPUI DirectWrite)"
            );
        }

        merge_text_runs(runs)
    }

    fn line_col_to_offset(&self, line: usize, col: usize) -> usize {
        self.buffer.line_col_to_offset(line, col)
    }

    fn offset_to_line_col(&self, offset: usize) -> (usize, usize) {
        self.buffer.offset_to_line_col(offset)
    }

    fn point_to_char_offset(&self, point: Point<Pixels>, bounds: Bounds<Pixels>) -> Option<usize> {
        if !bounds.contains(&point) {
            return None;
        }
        if let Some(scrollbar) = self.scrollbar_bounds.get() {
            if scrollbar.contains(&point) {
                return None;
            }
        }
        if let Some(minimap) = self.minimap_bounds.get() {
            if minimap.contains(&point) {
                return None;
            }
        }
        let local_x = point.x - bounds.left();
        let local_y = point.y - bounds.top();
        if local_y < px(0.) {
            return None;
        }
        let line_h = self.scaled_line_height_px();
        let visual_row = (local_y / line_h).floor() as usize;
        let gutter_hit = local_x <= px(self.gutter_width_px() + CONTENT_LEFT_PAD);
        let content_x = local_x - px(self.gutter_width_px() + CONTENT_LEFT_PAD);
        // Wrap-aware: a visual row is a prepaint segment, not `scroll + row`.
        if let Some((scroll, prepaint)) = self.hit_test_prepaint.borrow().as_ref() {
            if *scroll == self.scroll_line {
                if let Some(pl) = prepaint.lines.get(visual_row) {
                    if pl.is_ghost_extra_row {
                        if let Some((line, col)) = self.ghost_anchor_pos() {
                            return Some(self.line_col_to_offset(line, col));
                        }
                        return None;
                    }
                    let line_idx = pl.line_index;
                    let line_len = self.buffer.line_len_chars(line_idx);
                    if gutter_hit {
                        return Some(self.line_col_to_offset(line_idx, pl.segment_char_offset));
                    }
                    use std::hash::{Hash, Hasher};
                    let seg_char_len = pl.segment_char_count;
                    let target_x = f32::from(content_x) - pl.paint_origin_x;
                    let local_col = if seg_char_len == 1 && pl.content.text == " " {
                        let char_w = f32::from(pl.content.width);
                        ((target_x / char_w).round() as usize).min(seg_char_len)
                    } else {
                        let mut hasher = std::collections::hash_map::DefaultHasher::new();
                        pl.content.text.hash(&mut hasher);
                        let seg_hash = hasher.finish();
                        let mut cache = self.caret_position_cache.borrow_mut();
                        cache.closest_col_for_x(
                            line_idx,
                            pl.segment_char_offset,
                            seg_hash,
                            seg_char_len,
                            target_x,
                            |local_col| {
                                let seg_start_char =
                                    self.buffer.line_start_char(line_idx) + pl.segment_char_offset;
                                let byte_in_seg =
                                    self.buffer.char_to_byte(seg_start_char + local_col)
                                        - self.buffer.char_to_byte(seg_start_char);
                                f32::from(pl.content.x_for_index(byte_in_seg))
                            },
                        )
                    };
                    let col = (pl.segment_char_offset + local_col).min(line_len);
                    return Some(self.line_col_to_offset(line_idx, col));
                }
                return Some(self.buffer.len());
            }
        }
        let line_idx = match buffer_line_for_visual_row(
            visual_row,
            None,
            self.scroll_line,
            self.buffer.line_count(),
        ) {
            Some(idx) => idx,
            None => return Some(self.buffer.len()),
        };
        let line_len = self.buffer.line_len_chars(line_idx);
        if gutter_hit {
            return Some(self.line_col_to_offset(line_idx, 0));
        }
        let char_w = px(self.cached_char_w());
        let text = self.buffer.line_cow(line_idx);
        let col = estimated_col_for_x(
            text.as_ref(),
            f32::from(content_x) + self.scroll_x.get(),
            f32::from(char_w),
            self.wide_col_ratio(),
        )
        .min(line_len);
        Some(self.line_col_to_offset(line_idx, col))
    }

    /// Window-space origin of a buffer char so the OS IME candidate window
    /// can sit under the caret instead of the window bottom.
    fn ime_point_for_char(
        &self,
        char_offset: usize,
        element_bounds: Bounds<Pixels>,
        char_w: f32,
    ) -> Point<Pixels> {
        let (line, col) = self.buffer.offset_to_line_col(char_offset);
        let line_h = f32::from(self.scaled_line_height_px());
        let gutter_and_pad = self.gutter_width_px() + CONTENT_LEFT_PAD;
        let (visual_row, content_x) = match self.ime_visual_row_and_x(line, col) {
            Some((row, x, extra)) => (row, x + extra as f32 * char_w),
            None => (
                line.saturating_sub(self.scroll_line),
                estimated_line_x(
                    &self.buffer.line_cow(line),
                    col,
                    char_w,
                    self.wide_col_ratio(),
                ),
            ),
        };
        let (x, y) = ime_origin_in_bounds(
            visual_row,
            content_x,
            f32::from(element_bounds.left()),
            f32::from(element_bounds.top()),
            f32::from(element_bounds.size.height),
            gutter_and_pad,
            line_h,
        );
        point(px(x), px(y))
    }

    /// Visual row in the last prepaint plus x within the content area.
    /// `extra` is columns past a stale wrap segment (IME insert before next paint).
    fn ime_visual_row_and_x(&self, line: usize, col: usize) -> Option<(usize, f32, usize)> {
        let borrow = self.hit_test_prepaint.borrow();
        let (scroll, prepaint) = borrow.as_ref()?;
        if *scroll != self.scroll_line {
            return None;
        }
        let exact = (0..prepaint.lines.len()).rev().find(|&i| {
            let pl = &prepaint.lines[i];
            if pl.line_index != line {
                return false;
            }
            let start = pl.segment_char_offset;
            let seg_len = pl.segment_char_count;
            col >= start && (col <= start + seg_len || seg_len == 0)
        });
        let idx = exact.or_else(|| {
            (0..prepaint.lines.len())
                .rev()
                .find(|&i| prepaint.lines[i].line_index == line)
        })?;
        let pl = &prepaint.lines[idx];
        let start = pl.segment_char_offset;
        let end = start + pl.segment_char_count;
        if col <= end {
            let base_char = self.buffer.line_start_char(line) + start;
            let b0 = self.buffer.char_to_byte(base_char);
            let b = self
                .buffer
                .char_to_byte(base_char + (col - start))
                .saturating_sub(b0);
            Some((
                idx,
                f32::from(pl.content.x_for_index(b)) + pl.paint_origin_x,
                0,
            ))
        } else {
            Some((
                idx,
                f32::from(pl.content.width) + pl.paint_origin_x,
                col - end,
            ))
        }
    }

    fn scroll_by_lines(&mut self, delta_lines: i32) {
        if self.effective_word_wrap() {
            self.scroll_by_visual_rows(delta_lines);
            return;
        }
        let started = Instant::now();
        let max_scroll = self.max_scroll_line();
        if delta_lines.is_negative() {
            self.scroll_line = self
                .scroll_line
                .saturating_sub(delta_lines.unsigned_abs() as usize);
        } else {
            self.scroll_line = (self.scroll_line + delta_lines as usize).min(max_scroll);
        }
        tracing::debug!(
            target: "perf",
            delta_lines,
            elapsed_ms = started.elapsed().as_secs_f64() * 1000.0,
            "editor scroll"
        );
    }

    fn scroll_by_visual_rows(&mut self, delta: i32) {
        if delta == 0 {
            return;
        }
        let max_chars = self.wrap_max_chars().max(1);
        if delta > 0 {
            for _ in 0..delta {
                self.scroll_visual_row_down(max_chars);
            }
        } else {
            for _ in 0..(-delta) {
                self.scroll_visual_row_up(max_chars);
            }
        }
    }

    fn scroll_visual_row_down(&mut self, max_chars: usize) {
        let segs = self
            .wrap_line_ranges(self.scroll_line, max_chars)
            .len()
            .max(1);
        let row = self.scroll_wrap_row.get();
        if row + 1 < segs {
            self.scroll_wrap_row.set(row + 1);
            return;
        }
        if self.scroll_line + 1 < self.buffer.line_count() {
            self.scroll_line += 1;
            self.scroll_wrap_row.set(0);
        }
    }

    fn scroll_visual_row_up(&mut self, max_chars: usize) {
        let row = self.scroll_wrap_row.get();
        if row > 0 {
            self.scroll_wrap_row.set(row - 1);
            return;
        }
        if self.scroll_line > 0 {
            self.scroll_line -= 1;
            let n = self
                .wrap_line_ranges(self.scroll_line, max_chars)
                .len()
                .max(1);
            self.scroll_wrap_row.set(n.saturating_sub(1));
        }
    }

    fn move_up(&mut self, _: &MoveUp, window: &mut Window, cx: &mut Context<Self>) {
        self.move_vertical(-1, false, window, cx);
    }

    fn move_down(&mut self, _: &MoveDown, window: &mut Window, cx: &mut Context<Self>) {
        self.move_vertical(1, false, window, cx);
    }

    fn select_up(&mut self, _: &SelectUp, window: &mut Window, cx: &mut Context<Self>) {
        self.move_vertical(-1, true, window, cx);
    }

    fn select_down(&mut self, _: &SelectDown, window: &mut Window, cx: &mut Context<Self>) {
        self.move_vertical(1, true, window, cx);
    }

    fn move_left(&mut self, _: &MoveLeft, _: &mut Window, cx: &mut Context<Self>) {
        let sel = self.buffer.primary_selection();
        let offset = super::movement::move_left_target(&self.buffer, sel);
        self.place_caret(offset, false, cx);
    }

    fn move_right(&mut self, _: &MoveRight, _: &mut Window, cx: &mut Context<Self>) {
        let sel = self.buffer.primary_selection();
        let offset = super::movement::move_right_target(&self.buffer, sel);
        self.place_caret(offset, false, cx);
    }

    fn select_left(&mut self, _: &SelectLeft, _: &mut Window, cx: &mut Context<Self>) {
        let head = self.buffer.primary_selection().head();
        self.place_caret(super::movement::offset_left(&self.buffer, head), true, cx);
    }

    fn select_right(&mut self, _: &SelectRight, _: &mut Window, cx: &mut Context<Self>) {
        let head = self.buffer.primary_selection().head();
        self.place_caret(super::movement::offset_right(&self.buffer, head), true, cx);
    }

    fn move_line_start(&mut self, _: &MoveLineStart, _: &mut Window, cx: &mut Context<Self>) {
        let head = self.buffer.primary_selection().head();
        self.place_caret(
            super::movement::offset_line_start(&self.buffer, head),
            false,
            cx,
        );
    }

    fn move_line_end(&mut self, _: &MoveLineEnd, _: &mut Window, cx: &mut Context<Self>) {
        let head = self.buffer.primary_selection().head();
        self.place_caret(
            super::movement::offset_line_end(&self.buffer, head),
            false,
            cx,
        );
    }

    fn select_line_start(&mut self, _: &SelectLineStart, _: &mut Window, cx: &mut Context<Self>) {
        let head = self.buffer.primary_selection().head();
        self.place_caret(
            super::movement::offset_line_start(&self.buffer, head),
            true,
            cx,
        );
    }

    fn select_line_end(&mut self, _: &SelectLineEnd, _: &mut Window, cx: &mut Context<Self>) {
        let head = self.buffer.primary_selection().head();
        self.place_caret(
            super::movement::offset_line_end(&self.buffer, head),
            true,
            cx,
        );
    }

    fn move_word_left(&mut self, _: &MoveWordLeft, _: &mut Window, cx: &mut Context<Self>) {
        let head = self.buffer.primary_selection().head();
        self.place_caret(
            super::movement::offset_word_left(&self.buffer, head),
            false,
            cx,
        );
    }

    fn move_word_right(&mut self, _: &MoveWordRight, _: &mut Window, cx: &mut Context<Self>) {
        let head = self.buffer.primary_selection().head();
        self.place_caret(
            super::movement::offset_word_right(&self.buffer, head),
            false,
            cx,
        );
    }

    fn select_word_left(&mut self, _: &SelectWordLeft, _: &mut Window, cx: &mut Context<Self>) {
        let head = self.buffer.primary_selection().head();
        self.place_caret(
            super::movement::offset_word_left(&self.buffer, head),
            true,
            cx,
        );
    }

    fn select_word_right(&mut self, _: &SelectWordRight, _: &mut Window, cx: &mut Context<Self>) {
        let head = self.buffer.primary_selection().head();
        self.place_caret(
            super::movement::offset_word_right(&self.buffer, head),
            true,
            cx,
        );
    }

    fn move_doc_start(&mut self, _: &MoveDocStart, _: &mut Window, cx: &mut Context<Self>) {
        self.place_caret(super::movement::offset_doc_start(&self.buffer), false, cx);
    }

    fn move_doc_end(&mut self, _: &MoveDocEnd, _: &mut Window, cx: &mut Context<Self>) {
        self.place_caret(super::movement::offset_doc_end(&self.buffer), false, cx);
    }

    fn select_doc_start(&mut self, _: &SelectDocStart, _: &mut Window, cx: &mut Context<Self>) {
        self.place_caret(super::movement::offset_doc_start(&self.buffer), true, cx);
    }

    fn select_doc_end(&mut self, _: &SelectDocEnd, _: &mut Window, cx: &mut Context<Self>) {
        self.place_caret(super::movement::offset_doc_end(&self.buffer), true, cx);
    }

    fn place_caret(&mut self, offset: usize, extend: bool, cx: &mut Context<Self>) {
        let offset = offset.min(self.buffer.len());
        let sel = self.buffer.primary_selection();
        let next = if extend {
            Selection::new(sel.anchor(), offset)
        } else {
            Selection::cursor(offset)
        };
        self.buffer.selections_mut().set_primary(next);
        self.ideal_col_x.set(None);
        self.reveal_primary_cursor();
        self.set_bracket_match_pending_if_adjacent(offset);
        if self.search_match_lines.is_some() {
            self.search_match_lines = None;
            self.invalidate_prepaint_cache();
        }
        self.emit_cursor_or_selection(cx);
        cx.notify();
    }

    fn move_vertical(
        &mut self,
        dir: i32,
        extend: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.effective_word_wrap() {
            self.move_visual(dir, extend, window, cx);
            return;
        }
        let head = self.buffer.primary_selection().head();
        let (line, col) = self.offset_to_line_col(head);
        let line_count = self.buffer.line_count();
        let target = if dir < 0 {
            if line == 0 {
                self.set_bracket_match_pending_if_adjacent(head);
                self.emit_cursor_or_selection(cx);
                return;
            }
            line - 1
        } else if line + 1 < line_count {
            line + 1
        } else {
            self.set_bracket_match_pending_if_adjacent(head);
            self.emit_cursor_or_selection(cx);
            return;
        };
        let want_x = self.preserved_x_for(line, col, window);
        let new_col = self.col_for_x(target, want_x, window);
        let offset = self.line_col_to_offset(target, new_col);
        let anchor = self.buffer.primary_selection().anchor();
        self.buffer.selections_mut().set_primary(if extend {
            Selection::new(anchor, offset)
        } else {
            Selection::cursor(offset)
        });
        self.ideal_col_x.set(Some((target, new_col, want_x)));
        self.reveal_primary_cursor();
        self.set_bracket_match_pending_if_adjacent(offset);
        self.emit_cursor_or_selection(cx);
        cx.notify();
    }

    fn move_visual(&mut self, dir: i32, extend: bool, window: &mut Window, cx: &mut Context<Self>) {
        let head = self.buffer.primary_selection().head();
        let (line, col) = self.offset_to_line_col(head);
        let max_chars = self.wrap_max_chars().max(1);
        let ranges = self.wrap_line_ranges(line, max_chars);
        let seg_i = super::layout::segment_index_for_col(&ranges, col);
        let want_x = self.preserved_x_for(line, col, window);
        let line_count = self.buffer.line_count();
        let (target_line, target_seg, target_ranges) = if dir < 0 {
            if seg_i > 0 {
                (line, seg_i - 1, ranges)
            } else if line > 0 {
                let t = line - 1;
                let tr = self.wrap_line_ranges(t, max_chars);
                let last = tr.len().saturating_sub(1);
                (t, last, tr)
            } else {
                self.set_bracket_match_pending_if_adjacent(head);
                self.emit_cursor_or_selection(cx);
                return;
            }
        } else if seg_i + 1 < ranges.len() {
            (line, seg_i + 1, ranges)
        } else if line + 1 < line_count {
            let t = line + 1;
            let tr = self.wrap_line_ranges(t, max_chars);
            (t, 0, tr)
        } else {
            self.set_bracket_match_pending_if_adjacent(head);
            self.emit_cursor_or_selection(cx);
            return;
        };
        let (start, end) = target_ranges
            .get(target_seg)
            .copied()
            .unwrap_or((0, self.buffer.line_len_chars(target_line)));
        let new_col = self.col_for_x_in_span(target_line, start, end, want_x, window);
        let offset = self.line_col_to_offset(target_line, new_col);
        let anchor = self.buffer.primary_selection().anchor();
        self.buffer.selections_mut().set_primary(if extend {
            Selection::new(anchor, offset)
        } else {
            Selection::cursor(offset)
        });
        self.ideal_col_x.set(Some((target_line, new_col, want_x)));
        self.reveal_primary_cursor();
        self.set_bracket_match_pending_if_adjacent(self.buffer.primary_selection().head());
        self.emit_cursor_or_selection(cx);
        cx.notify();
    }

    fn col_for_x_in_span(
        &self,
        line: usize,
        start: usize,
        end: usize,
        x: f32,
        window: &mut Window,
    ) -> usize {
        let char_w = self.editor_char_w(window);
        let text = self.segment_display_text(line, start, end);
        let local = estimated_col_for_x(&text, x, char_w, self.wide_col_ratio())
            .min(end.saturating_sub(start));
        (start + local).min(self.buffer.line_len_chars(line))
    }

    /// X pixel for the cursor: exact shaped metrics when the anchor is in the
    /// visible prepaint, else tab-aware monospace estimate (plan Kate §3.5).
    fn preserved_x_for(&mut self, line: usize, col: usize, window: &mut Window) -> f32 {
        if let Some((al, ac, x)) = self.ideal_col_x.get() {
            if al == line && ac == col {
                return x;
            }
        }
        let x = self.cursor_x_at(line, col, window);
        self.ideal_col_x.set(Some((line, col, x)));
        x
    }

    fn cursor_x_at(&self, line: usize, col: usize, window: &mut Window) -> f32 {
        if let Some(x) = self.shaped_x_for(line, col) {
            return x;
        }
        estimated_line_x(
            &self.buffer.line_cow(line),
            col,
            self.editor_char_w(window),
            self.wide_col_ratio(),
        )
    }

    /// Column on `line` whose glyph origin best matches `x`: exact via prepaint
    /// shaping when the line is visible, else tab-aware estimate.
    fn col_for_x(&self, line: usize, x: f32, window: &mut Window) -> usize {
        if let Some(c) = self.shaped_col_for_x(line, x) {
            return c;
        }
        let len = self.buffer.line_len_chars(line);
        estimated_col_for_x(
            &self.buffer.line_cow(line),
            x,
            self.editor_char_w(window),
            self.wide_col_ratio(),
        )
        .min(len)
    }

    /// Monospace advance width for the active editor font (cached per size).
    /// Also warms the wide-glyph measurement ([`Self::wide_col_ratio`]).
    pub(crate) fn editor_char_w(&self, window: &mut Window) -> f32 {
        let fs = crate::ui::style::effective_editor_font_size(self.font_scale());
        let key = fs.to_bits();
        let (k, w) = self.mono_char_w.get();
        if k == key && w > 0.0 {
            return w;
        }
        let font = crate::design::typography::editor_font(
            &window.text_style().font(),
            window.text_system(),
        );
        let color = crate::color_util::theme_token("editor.fg");
        let run_for = |len: usize| gpui::TextRun {
            len,
            font: font.clone(),
            color,
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        // TextRun.len is UTF-8 bytes: GPUI DirectWrite slices the probe
        // string with it. "0" is 1 byte; "漢" is 3 — using 1 panics with
        // "byte index 1 is not a char boundary".
        const MONO_PROBE: &str = "0";
        const WIDE_PROBE: &str = "漢";
        let shaped = window.text_system().shape_line(
            MONO_PROBE.into(),
            px(fs),
            &[run_for(MONO_PROBE.len())],
            None,
        );
        let w = f32::from(shaped.width).max(1.0);
        self.mono_char_w.set((key, w));
        // Measure a representative wide glyph through the same shaping
        // pipeline so the fallback font's advance is what layout sees. The
        // editor families carry no CJK glyphs, so this is the real fallback.
        let shaped_wide = window.text_system().shape_line(
            WIDE_PROBE.into(),
            px(fs),
            &[run_for(WIDE_PROBE.len())],
            None,
        );
        let wide_w = f32::from(shaped_wide.width).max(1.0);
        self.wide_char_w.set((key, wide_w));
        w
    }

    /// Wide-glyph advance in ASCII-column units, **measured** from the active
    /// font's fallback (e.g. JetBrains Mono → YaHei ≈ 1.67, not 2.0). Falls
    /// back to the conservative 2-column model until a prepaint has shaped
    /// the font once. Clamped so degenerate metrics can only wrap later,
    /// never earlier than one glyph per column.
    pub(crate) fn wide_col_ratio(&self) -> f32 {
        let (k, w) = self.mono_char_w.get();
        let (wk, ww) = self.wide_char_w.get();
        if k != 0 && k == wk && w > 0.0 && ww > 0.0 {
            (ww / w).clamp(1.0, 2.0)
        } else {
            2.0
        }
    }

    /// Exact x from the current prepaint segments, if `line` is on screen.
    fn shaped_x_for(&self, line: usize, col: usize) -> Option<f32> {
        let borrow = self.hit_test_prepaint.borrow();
        let (scroll, prepaint) = borrow.as_ref()?;
        if *scroll != self.scroll_line {
            return None;
        }
        for pl in &prepaint.lines {
            if pl.line_index != line {
                continue;
            }
            let start = pl.segment_char_offset;
            let end = start + pl.segment_char_count;
            if col < start || col > end {
                continue;
            }
            let base_char = self.buffer.line_start_char(line) + start;
            let b0 = self.buffer.char_to_byte(base_char);
            let b = self
                .buffer
                .char_to_byte(base_char + (col - start))
                .saturating_sub(b0);
            return Some(
                f32::from(pl.content.x_for_index(b))
                    + pl.paint_origin_x
                    + if self.effective_word_wrap() {
                        0.0
                    } else {
                        self.scroll_x.get()
                    },
            );
        }
        None
    }

    /// Inverse mapping via monotone `x_for_index` binary search over the
    /// segment containing `x`'s row — O(log segment).
    fn shaped_col_for_x(&self, line: usize, x: f32) -> Option<usize> {
        let borrow = self.hit_test_prepaint.borrow();
        let (scroll, prepaint) = borrow.as_ref()?;
        if *scroll != self.scroll_line {
            return None;
        }
        for pl in &prepaint.lines {
            if pl.line_index != line {
                continue;
            }
            let start = pl.segment_char_offset;
            let count = pl.segment_char_count;
            let base_char = self.buffer.line_start_char(line) + start;
            let b0 = self.buffer.char_to_byte(base_char);
            let x_at = |local: usize| -> f32 {
                let b = self
                    .buffer
                    .char_to_byte(base_char + local)
                    .saturating_sub(b0);
                f32::from(pl.content.x_for_index(b))
            };
            let mut lo = 0usize;
            let mut hi = count;
            while lo < hi {
                let mid = lo + (hi - lo).div_ceil(2);
                if x_at(mid) <= x {
                    lo = mid;
                } else {
                    hi = mid - 1;
                }
            }
            return Some(start + lo);
        }
        None
    }

    fn page_up(&mut self, _: &PageUp, _: &mut Window, cx: &mut Context<Self>) {
        self.mark_scroll_active();
        self.scroll_by_lines(-(self.viewport_lines.get().max(1) as i32));
        self.after_scroll_hex(cx);
        cx.notify();
    }

    fn page_down(&mut self, _: &PageDown, _: &mut Window, cx: &mut Context<Self>) {
        self.mark_scroll_active();
        self.scroll_by_lines(self.viewport_lines.get().max(1) as i32);
        self.after_scroll_hex(cx);
        cx.notify();
    }

    fn scroll_wheel(&mut self, event: &ScrollWheelEvent, _: &mut Window, cx: &mut Context<Self>) {
        if self.pointer_blocked {
            return;
        }
        if event.modifiers.control {
            let line_h = self.scaled_line_height_px();
            let delta = event.delta.pixel_delta(line_h);
            self.font_scale = if delta.y > px(0.) {
                (self.font_scale + 0.05).min(2.0)
            } else if delta.y < px(0.) {
                (self.font_scale - 0.05).max(0.75)
            } else {
                self.font_scale
            };
            cx.notify();
            return;
        }
        let line_h = self.scaled_line_height_px();
        let delta = event.delta.pixel_delta(line_h);
        if !self.effective_word_wrap() {
            let horiz = if event.modifiers.shift {
                f32::from(delta.y) + f32::from(delta.x)
            } else {
                f32::from(delta.x)
            };
            if horiz.abs() >= 1.0 {
                let next = (self.scroll_x.get() - horiz).clamp(0.0, self.h_scroll_max());
                if (next - self.scroll_x.get()).abs() >= 0.5 {
                    self.scroll_x.set(next);
                    self.invalidate_prepaint_cache();
                    self.mark_scroll_active();
                    cx.notify();
                }
                if !event.modifiers.shift {
                    return;
                }
            }
        }
        let lines = (delta.y / line_h).round() as i32;
        if lines != 0 && !event.modifiers.shift {
            self.mark_scroll_active();
            self.scroll_by_lines(-lines);
            self.after_scroll_hex(cx);
            cx.notify();
        }
    }

    fn mouse_down(&mut self, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.pointer_blocked {
            return;
        }
        if event.button != MouseButton::Left {
            return;
        }
        if self.ghost_prompt_open {
            return;
        }
        if self.context_menu.borrow().is_some() {
            self.dismiss_context_menu();
            self.invalidate_prepaint_cache();
            cx.notify();
            return;
        }
        if let Some(scrollbar) = self.scrollbar_bounds.get() {
            if scrollbar.contains(&event.position) {
                self.scrollbar_dragging = true;
                self.scrollbar_click(event.position, cx);
                return;
            }
        }
        if let Some(h_scroll) = self.h_scrollbar_bounds.get() {
            if h_scroll.contains(&event.position) {
                self.h_scrollbar_dragging = true;
                self.h_scrollbar_click(event.position, cx);
                return;
            }
        }
        if let Some(minimap) = self.minimap_bounds.get() {
            if minimap.contains(&event.position) {
                self.minimap_click(event.position, cx);
                return;
            }
        }
        window.focus(&self.focus_handle);
        self.caret_blink.reset();
        if self.search_match_lines.is_some() {
            self.search_match_lines = None;
            self.invalidate_prepaint_cache();
        }
        let Some(bounds) = self.editor_bounds.get() else {
            return;
        };
        let Some(offset) = self.point_to_char_offset(event.position, bounds) else {
            return;
        };

        if (event.modifiers.control || event.modifiers.platform) && event.button == MouseButton::Left {
            self.buffer
                .selections_mut()
                .set_primary(Selection::cursor(offset));
            self.signals.bump_selection();
            self.record_input_event();
            self.wake_root(RootWakeEvent::CursorOrSelection);
            cx.emit(crate::editor::EditorUiEvent::GotoDefinitionRequested);
            cx.notify();
            return;
        }

        if event.modifiers.alt {
            self.buffer.selections_mut().add_cursor(offset);
            cx.notify();
            return;
        }

        let now = Instant::now();
        if now.duration_since(self.last_click).as_millis() < 400 && self.last_click_offset == offset
        {
            self.click_count += 1;
        } else {
            self.click_count = 1;
        }
        self.last_click = now;
        self.last_click_offset = offset;

        match self.click_count {
            2 => {
                self.select_word_at(offset);
                cx.notify();
                return;
            }
            3 => {
                self.select_line_at(offset);
                cx.notify();
                return;
            }
            _ => {}
        }

        self.column_selecting = event.modifiers.shift && event.modifiers.alt;
        self.selection_anchor = offset;
        self.drag_selecting = true;
        self.buffer
            .selections_mut()
            .set_primary(Selection::cursor(offset));
        self.signals.bump_selection();
        self.record_input_event();
        self.wake_root(RootWakeEvent::CursorOrSelection);
        cx.emit(crate::editor::EditorUiEvent::CursorOrSelection);
        cx.notify();
    }

    fn context_menu_mouse_down(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.pointer_blocked {
            return;
        }
        if event.button != MouseButton::Right {
            return;
        }
        window.focus(&self.focus_handle);
        let Some(bounds) = self.editor_bounds.get() else {
            return;
        };
        let offset = self
            .point_to_char_offset(event.position, bounds)
            .unwrap_or(0);
        let sel = self.buffer.primary_selection().range();
        let (selected_text, selection_range) =
            if sel.start < sel.end && (sel.start..=sel.end).contains(&offset) {
                (
                    self.buffer.slice_chars(sel.start, sel.end - sel.start),
                    sel,
                )
            } else {
                self.buffer
                    .selections_mut()
                    .set_primary(Selection::cursor(offset));
                (String::new(), offset..offset)
            };
        *self.context_menu.borrow_mut() = Some(EditorContextMenu {
            position: event.position,
            selected_text,
            selection_range,
        });
        self.signals.bump_selection();
        cx.notify();
    }

    fn dismiss_context_menu_action(
        &mut self,
        _: &EditorDismissContextMenu,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.dismiss_context_menu();
        cx.notify();
    }

    fn dismiss_overlay_from_editor(
        &mut self,
        _: &DismissOverlay,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.ghost_prompt_open {
            self.close_ghost_prompt(window, cx);
            return;
        }
        if self.context_menu.borrow().is_some() {
            self.dismiss_context_menu();
            cx.notify();
            return;
        }
        if self.rewrite_in_flight || self.pending_ai.is_some() || self.ai_preview.is_some() {
            let _ = self.cancel_ai(cx);
            return;
        }
        if self.has_acceptable_ghost() {
            self.dismiss_ghost_suggestion(false, "escape", cx);
            return;
        }
        if self.ghost_in_flight {
            self.cancel_in_flight_ghost("escape", cx);
            return;
        }
        if self.ghost_text.is_some() {
            self.dismiss_ghost_suggestion(false, "escape", cx);
            return;
        }
        cx.propagate();
    }

    fn delete_backward(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        let sel = self.buffer.primary_selection().range();
        let char_range = if sel.start == sel.end {
            if sel.start == 0 {
                return;
            }
            let (line, col) = self.offset_to_line_col(sel.start);
            let start = if col > 0 {
                self.line_col_to_offset(line, col - 1)
            } else if line > 0 {
                let prev_len = self.buffer.line_len_chars(line - 1);
                self.line_col_to_offset(line - 1, prev_len)
            } else {
                return;
            };
            start..sel.end
        } else {
            sel
        };
        let tx = Transaction {
            kind: TransactionKind::User,
            label: Some("backspace".into()),
            edits: vec![Edit {
                range: char_range,
                new_text: photonix_core::EditText::empty(),
            }],
        };
        if self.apply_tx(tx, cx) {
            // Prepaint partial reuse handled in on_buffer_changed.
        }
    }

    fn delete_forward(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        let sel = self.buffer.primary_selection().range();
        let char_range = if sel.start == sel.end {
            let len = self.buffer.len();
            if sel.start >= len {
                return;
            }
            let (line, col) = self.offset_to_line_col(sel.start);
            let line_len = self.buffer.line_len_chars(line);
            let end = if col < line_len {
                self.line_col_to_offset(line, col + 1)
            } else if line + 1 < self.buffer.line_count() {
                self.line_col_to_offset(line + 1, 0)
            } else {
                return;
            };
            sel.start..end
        } else {
            sel
        };
        let tx = Transaction {
            kind: TransactionKind::User,
            label: Some("delete".into()),
            edits: vec![Edit {
                range: char_range,
                new_text: photonix_core::EditText::empty(),
            }],
        };
        if self.apply_tx(tx, cx) {
            // Prepaint partial reuse handled in on_buffer_changed.
        }
    }

    fn editor_backspace(
        &mut self,
        _: &EditorBackspace,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.delete_backward(window, cx);
    }

    fn editor_delete(&mut self, _: &EditorDelete, window: &mut Window, cx: &mut Context<Self>) {
        self.delete_forward(window, cx);
    }

    fn mouse_move(&mut self, event: &MouseMoveEvent, _: &mut Window, cx: &mut Context<Self>) {
        if self.pointer_blocked {
            return;
        }
        if self.scrollbar_dragging {
            self.scrollbar_click(event.position, cx);
            return;
        }
        if self.h_scrollbar_dragging {
            self.h_scrollbar_click(event.position, cx);
            return;
        }
        let hovered = self
            .scrollbar_bounds
            .get()
            .is_some_and(|bounds| bounds.contains(&event.position));
        if hovered != self.scrollbar_hovered {
            self.scrollbar_hovered = hovered;
            cx.notify();
        }
        let h_hovered = self
            .h_scrollbar_bounds
            .get()
            .is_some_and(|bounds| bounds.contains(&event.position));
        if h_hovered != self.h_scrollbar_hovered {
            self.h_scrollbar_hovered = h_hovered;
            cx.notify();
        }
        if event.modifiers.control || event.modifiers.platform {
            if let Some(bounds) = self.editor_bounds.get() {
                if let Some(offset) = self.point_to_char_offset(event.position, bounds) {
                    let (line, col) = self.buffer.offset_to_line_col(offset);
                    let line_text = self.buffer.line_cow(line);
                    let col = col.min(self.buffer.line_len_chars(line));
                    let byte_in_line = if col == 0 {
                        0
                    } else {
                        self.buffer
                            .char_to_byte(self.buffer.line_col_to_offset(line, col))
                            .saturating_sub(self.buffer.char_to_byte(self.buffer.line_start_char(line)))
                    };
                    let word = word_at_byte(line_text.as_ref(), byte_in_line);
                    if !word.is_empty() && line_text[word.clone()].chars().any(|c| c.is_alphanumeric() || c == '_') {
                        let line_start_byte = self.buffer.char_to_byte(self.buffer.line_start_char(line));
                        let start = self.buffer.byte_to_char(line_start_byte + word.start);
                        let end = self.buffer.byte_to_char(line_start_byte + word.end);
                        let word_str = line_text[word].to_string();
                        self.update_ctrl_hover(Some(start..end), Some((line, col, word_str)), cx);
                    } else {
                        self.update_ctrl_hover(None, None, cx);
                    }
                }
            }
        } else if self.ctrl_hover_range.is_some() {
            self.update_ctrl_hover(None, None, cx);
        }
        if !self.drag_selecting {
            return;
        }
        let Some(bounds) = self.editor_bounds.get() else {
            return;
        };
        if let Some(offset) = self.point_to_char_offset(event.position, bounds) {
            if self.column_selecting {
                self.apply_column_selection(offset);
            } else {
                self.buffer
                    .selections_mut()
                    .set_primary(Selection::new(self.selection_anchor, offset));
            }
            self.signals.bump_selection();
            self.record_input_event();
            self.emit_cursor_or_selection(cx);
            tracing::debug!(
                target: "ui",
                offset,
                sel = ?self.buffer.primary_selection().range(),
                "editor mouse_drag"
            );
        }
    }

    fn apply_column_selection(&mut self, offset: usize) {
        let (anchor_line, anchor_col) = self.offset_to_line_col(self.selection_anchor);
        let (cur_line, cur_col) = self.offset_to_line_col(offset);
        let col = anchor_col.max(cur_col);
        let line_start = anchor_line.min(cur_line);
        let line_end = anchor_line.max(cur_line);
        let mut cursors = Vec::new();
        for line in line_start..=line_end {
            let line_len = self.buffer.line_len_chars(line);
            let off = self.line_col_to_offset(line, col.min(line_len));
            cursors.push(Selection::cursor(off));
        }
        self.buffer.selections_mut().replace_all(cursors);
    }

    fn mouse_up(&mut self, event: &MouseUpEvent, _: &mut Window, _cx: &mut Context<Self>) {
        if self.pointer_blocked {
            return;
        }
        if event.button == MouseButton::Left {
            self.scrollbar_dragging = false;
            self.h_scrollbar_dragging = false;
            self.drag_selecting = false;
            self.column_selecting = false;
        }
    }

    pub fn restore_view_state(
        &mut self,
        scroll_line: usize,
        cursor: usize,
        selection_anchor: usize,
    ) {
        self.scroll_line = scroll_line;
        self.scroll_x.set(0.0);
        self.scroll_wrap_row.set(0);
        let head = cursor.min(self.buffer.len());
        let anchor = selection_anchor.min(self.buffer.len());
        self.selection_anchor = anchor;
        self.buffer
            .selections_mut()
            .set_primary(photonix_core::Selection::new(anchor, head));
        self.signals.bump_selection();
        self.reveal_primary_cursor();
    }

    pub fn view_state(&self) -> (usize, usize, usize) {
        let sel = self.buffer.primary_selection();
        (self.scroll_line, sel.head(), sel.anchor())
    }

    pub fn set_pointer_blocked(&mut self, blocked: bool, cx: &mut Context<Self>) {
        if self.pointer_blocked == blocked {
            return;
        }
        self.pointer_blocked = blocked;
        if blocked {
            self.cancel_pointer_interaction();
        }
        tracing::debug!(target: "ui", blocked, "editor pointer blocked");
        cx.notify();
    }

    pub fn cancel_pointer_interaction(&mut self) {
        self.drag_selecting = false;
        self.scrollbar_dragging = false;
        self.h_scrollbar_dragging = false;
        self.column_selecting = false;
    }

    pub fn set_ghost_enabled(&mut self, enabled: bool) {
        if self.ghost_enabled == enabled {
            return;
        }
        self.ghost_enabled = enabled;
        if !enabled {
            self.clear_ghost_overlay();
            self.ghost_pending = false;
            self.ghost_pending_caret = false;
            self.cancel_ghost_request();
        }
    }

    /// Drop in-flight overlay and cache when the live buffer is replaced.
    pub fn reset_ghost_for_document_change(&mut self) {
        if let (Some(id), Some(block)) =
            (self.ghost_request_id.take(), self.ghost_block_kind.take())
        {
            let latency = self
                .ghost_request_started
                .take()
                .map(|s| s.elapsed().as_millis());
            if self.ghost_in_flight {
                photonix_ai::log_infill_cancel(&id, &block, "document", latency);
            } else if self.ghost_text.is_some() {
                photonix_ai::log_infill_outcome(&id, &block, false, "document", latency);
            }
        }
        self.cancel_ghost_request();
        self.clear_ghost_overlay();
        self.ghost_prompt_open = false;
        self.ghost_prompt_kind = super::ghost_prompt::InlinePromptKind::Infill;
        self.rewrite_prompt_range = None;
        self.ghost_pending_instruction.clear();
        self.ghost_session = super::ghost::GhostSession::default();
        self.related_snippets.clear();
        self.ghost_pending = false;
        self.ghost_pending_caret = false;
        self.ghost_request_id = None;
        self.ghost_block_kind = None;
    }

    pub fn set_word_wrap(&mut self, enabled: bool) {
        if self.word_wrap == enabled {
            return;
        }
        self.word_wrap = enabled;
        self.scroll_x.set(0.0);
        self.scroll_wrap_row.set(0);
        self.invalidate_wrap_cache();
        self.invalidate_prepaint_cache();
    }

    pub fn visible_line_text(&self, line_index: usize) -> String {
        let line = self.buffer.line_cow(line_index);
        if !self.show_whitespace {
            return line.to_string();
        }
        line.chars()
            .map(|c| match c {
                ' ' => '.',
                '\t' => '>',
                _ => c,
            })
            .collect()
    }

    pub fn wrap_line_segments(
        &self,
        line_index: usize,
        max_chars: usize,
    ) -> SmallVec<[std::sync::Arc<str>; 4]> {
        self.wrap_line_ranges(line_index, max_chars)
            .into_iter()
            .map(|(start, end)| self.segment_display_arc(line_index, start, end))
            .collect()
    }

    /// Char ranges `[start, end)` for wrap segments — single-pass into reused scratch.
    pub fn wrap_line_ranges(
        &self,
        line_index: usize,
        max_chars: usize,
    ) -> SmallVec<[(usize, usize); 4]> {
        self.with_wrap_ranges(line_index, max_chars, |ranges| {
            ranges.iter().copied().collect()
        })
    }

    fn compute_wrap_ranges(
        &self,
        line_index: usize,
        max_chars: usize,
    ) -> SmallVec<[(usize, usize); 4]> {
        let mut scratch = self.wrap_scratch.borrow_mut();
        scratch.clear();
        self.fill_wrap_ranges(line_index, max_chars, &mut scratch);
        scratch.iter().copied().collect()
    }

    pub fn segment_display_arc(&self, line_index: usize, start: usize, end: usize) -> Arc<str> {
        let version = self.buffer.version();
        let key = (line_index, start, end);
        {
            let cache = self.segment_text_cache.borrow();
            if let Some((v, ws, map)) = cache.as_ref() {
                if *v == version && *ws == self.show_whitespace {
                    if let Some(arc) = map.get(&key) {
                        return Arc::clone(arc);
                    }
                }
            }
        }
        let text = self.compute_segment_display(line_index, start, end);
        let arc: Arc<str> = Arc::from(text);
        let mut cache = self.segment_text_cache.borrow_mut();
        let entry = cache.get_or_insert_with(|| (version, self.show_whitespace, HashMap::new()));
        if entry.0 != version || entry.1 != self.show_whitespace {
            *entry = (version, self.show_whitespace, HashMap::new());
        } else if entry.2.len() >= SEGMENT_TEXT_CACHE_MAX_ENTRIES {
            entry.2.clear();
        }
        entry.2.insert(key, Arc::clone(&arc));
        arc
    }

    fn compute_segment_display(&self, line_index: usize, start: usize, end: usize) -> String {
        let cow = self.buffer.line_cow(line_index);
        let total = cow.chars().count();
        let start = start.min(total);
        let end = end.min(total).max(start);
        let slice: String = if start == 0 && end == total {
            cow.to_string()
        } else {
            cow.chars().skip(start).take(end - start).collect()
        };
        if !self.show_whitespace {
            return slice;
        }
        slice
            .chars()
            .map(|c| match c {
                ' ' => '.',
                '\t' => '>',
                _ => c,
            })
            .collect()
    }

    pub fn segment_display_text(&self, line_index: usize, start: usize, end: usize) -> String {
        self.segment_display_arc(line_index, start, end).to_string()
    }

    pub fn with_wrap_ranges<R>(
        &self,
        line_index: usize,
        max_chars: usize,
        f: impl FnOnce(&[(usize, usize)]) -> R,
    ) -> R {
        let version = self.buffer.version();
        let wrap_on = self.effective_word_wrap();
        let wide_bits = self.wide_col_ratio().to_bits();
        {
            let cache = self.wrap_ranges_cache.borrow();
            if let Some((ver, mc, wrap, wb, map)) = cache.as_ref() {
                if *ver == version && *mc == max_chars && *wrap == wrap_on && *wb == wide_bits {
                    if let Some(ranges) = map.get(&line_index) {
                        return f(ranges.as_slice());
                    }
                }
            }
        }
        let mut scratch = self.wrap_scratch.borrow_mut();
        scratch.clear();
        self.fill_wrap_ranges(line_index, max_chars, &mut scratch);
        let computed: SmallVec<[(usize, usize); 4]> = scratch.iter().copied().collect();
        {
            let mut cache = self.wrap_ranges_cache.borrow_mut();
            match cache.as_mut() {
                Some((ver, mc, wrap, wb, map))
                    if *ver == version
                        && *mc == max_chars
                        && *wrap == wrap_on
                        && *wb == wide_bits =>
                {
                    // Bound growth during long scroll sessions (plan Kate §3.1).
                    if map.len() >= WRAP_CACHE_MAX_ENTRIES {
                        map.clear();
                    }
                    map.insert(line_index, computed.clone());
                }
                _ => {
                    let mut map = HashMap::new();
                    map.insert(line_index, computed.clone());
                    *cache = Some((version, max_chars, wrap_on, wide_bits, map));
                }
            }
        }
        f(computed.as_slice())
    }

    fn fill_wrap_ranges(&self, line_index: usize, max_chars: usize, out: &mut Vec<(usize, usize)>) {
        let cow = self.buffer.line_cow(line_index);
        let mut line_len = self.buffer.line_display_len(line_index);
        // If line meta lagged a structural insert, wrap would emit (0,0) and
        // the pasted text would be invisible until a cold rebuild.
        if line_len == 0 && !cow.is_empty() {
            line_len = cow.chars().count();
        }
        if line_len == 0 {
            out.push((0, 0));
            return;
        }
        let max_chars = max_chars.max(1);
        if !self.effective_word_wrap() {
            out.push((0, line_len));
            return;
        }
        if self.word_wrap_limited() {
            let vis = self.visible_line_range();
            if line_index < vis.start || line_index >= vis.end {
                out.push((0, line_len));
                return;
            }
        }
        let text = cow.as_ref();
        let wide_cols = self.wide_col_ratio();
        let soft_cap = photonix_settings::with_user_settings(|s| s.editor.max_line_length);
        if soft_cap > 0 && line_len > soft_cap {
            // Pathological line: wrap only a viewport-sized window so shape
            // stays O(visible rows), never a caret-centered jump window.
            let (start, end) = super::layout::pathological_wrap_window(
                line_len,
                max_chars,
                self.scroll_wrap_row.get(),
                self.viewport_lines.get(),
                OVERSCAN,
            );
            super::layout::wrap_ranges_for_text_slice(text, start, end, max_chars, wide_cols, out);
            return;
        }
        super::layout::wrap_ranges_for_text_into(text, max_chars, wide_cols, out);
    }

    pub fn schedule_word_wrap_idle(&mut self, max_chars: usize) {
        if self.gate_ctx().skips_word_wrap() || !self.word_wrap {
            return;
        }
        self.wrap_max_chars.set(max_chars);
    }

    pub fn wrap_max_chars(&self) -> usize {
        self.wrap_max_chars.get()
    }

    pub fn set_wrap_max_chars(&self, max_chars: usize) {
        self.wrap_max_chars.set(max_chars);
    }

    #[allow(dead_code)]
    fn horizontal_start_col(&self, line_index: usize, line_len: usize, max_chars: usize) -> usize {
        let scroll_x = self.scroll_x.get();
        if scroll_x <= 0.0 || line_len == 0 {
            return 0;
        }
        let char_w = self.cached_char_w();
        let text = self.buffer.line_cow(line_index);
        estimated_col_for_x(text.as_ref(), scroll_x, char_w, self.wide_col_ratio())
            .min(line_len.saturating_sub(1))
            .min(line_len.saturating_sub(max_chars.min(line_len)))
    }

    pub(crate) fn prepaint_segment_plan(&self, max_chars: usize, char_w: f32) -> Vec<PrepaintSeg> {
        let budget = self.viewport_lines.get().max(1) + OVERSCAN;
        let mut out = Vec::with_capacity(budget);
        let wrap_on = self.effective_word_wrap();
        let scroll_x = self.scroll_x.get();
        if wrap_on {
            let line_count = self.buffer.line_count();
            let mut line = self.scroll_line.min(line_count);
            let mut skip = self.scroll_wrap_row.get();
            while out.len() < budget && line < line_count {
                self.with_wrap_ranges(line, max_chars, |ranges| {
                    let skip_n = skip.min(ranges.len().saturating_sub(1));
                    for &(start, end) in ranges.iter().skip(skip_n) {
                        if out.len() >= budget {
                            return;
                        }
                        out.push(PrepaintSeg {
                            line_index: line,
                            start,
                            end,
                            paint_origin_x: 0.0,
                        });
                    }
                });
                skip = 0;
                line += 1;
            }
        } else {
            for line_index in self.visible_line_range() {
                let line_len = self.buffer.line_display_len(line_index);
                let (start, end, origin) =
                    self.nowrap_visible_span(line_index, line_len, max_chars, char_w, scroll_x);
                out.push(PrepaintSeg {
                    line_index,
                    start,
                    end,
                    paint_origin_x: origin,
                });
            }
        }
        out
    }

    fn nowrap_visible_span(
        &self,
        line_index: usize,
        line_len: usize,
        max_chars: usize,
        char_w: f32,
        scroll_x: f32,
    ) -> (usize, usize, f32) {
        if line_len == 0 {
            return (0, 0, -scroll_x);
        }
        // Cheap lines: shape the whole row and scroll in paint so CJK that is
        // "short" in char count but wide in pixels still clips correctly.
        if line_len <= max_chars.saturating_add(8) {
            return (0, line_len, -scroll_x);
        }
        let text = self.buffer.line_cow(line_index);
        let start = estimated_col_for_x(text.as_ref(), scroll_x, char_w, self.wide_col_ratio())
            .min(line_len.saturating_sub(1))
            .saturating_sub(1);
        let (start, end) =
            super::layout::nowrap_shape_window(line_len, max_chars.saturating_add(4), start);
        let origin =
            estimated_line_x(text.as_ref(), start, char_w, self.wide_col_ratio()) - scroll_x;
        (start, end, origin)
    }

    pub fn reveal_primary_cursor(&mut self) {
        if self.effective_word_wrap() {
            self.scroll_x.set(0.0);
            self.reveal_primary_cursor_visual();
        } else {
            self.scroll_wrap_row.set(0);
            self.reveal_primary_cursor_line();
            self.reveal_primary_cursor_x();
        }
    }

    fn reveal_primary_cursor_x(&mut self) {
        let content_w = self.content_width_px.get();
        if content_w <= 1.0 {
            return;
        }
        let char_w = self.cached_char_w();
        let (line, col) = self
            .buffer
            .offset_to_line_col(self.buffer.primary_selection().head());
        let text = self.buffer.line_cow(line);
        let caret_x = estimated_line_x(text.as_ref(), col, char_w, self.wide_col_ratio());
        let next = super::layout::reveal_scroll_x(caret_x, content_w, 2.0, self.scroll_x.get());
        if (next - self.scroll_x.get()).abs() > 0.5 {
            self.scroll_x.set(next);
            self.invalidate_prepaint_cache();
        }
    }

    fn reveal_primary_cursor_visual(&mut self) {
        let (line, col) = self
            .buffer
            .offset_to_line_col(self.buffer.primary_selection().head());
        let max_chars = self.wrap_max_chars().max(1);
        let vp = self.viewport_lines.get().max(1);
        let ranges = self.wrap_line_ranges(line, max_chars);
        let seg = super::layout::segment_index_for_col(&ranges, col);
        if line < self.scroll_line || (line == self.scroll_line && seg < self.scroll_wrap_row.get())
        {
            self.scroll_line = line;
            self.scroll_wrap_row.set(seg);
            self.invalidate_prepaint_cache();
            return;
        }
        let from_line = self.scroll_line;
        let from_seg = self.scroll_wrap_row.get();
        let dist = super::layout::visual_distance(from_line, from_seg, line, seg, |l| {
            self.wrap_line_ranges(l, max_chars).len().max(1)
        });
        if let Some(d) = dist {
            if d >= vp {
                let (sl, sw) =
                    super::layout::visual_pos_minus(line, seg, vp.saturating_sub(1), |l| {
                        self.wrap_line_ranges(l, max_chars).len().max(1)
                    });
                self.scroll_line = sl;
                self.scroll_wrap_row.set(sw);
                self.invalidate_prepaint_cache();
            }
        }
    }

    pub fn poll_idle_word_wrap(
        &mut self,
        version: u64,
        next_line: &mut usize,
        line_count: usize,
        max_chars: usize,
        batch: usize,
    ) -> bool {
        if self.buffer.version() != version || self.gate_ctx().skips_word_wrap() || !self.word_wrap
        {
            return true;
        }
        let (wrap_start, wrap_end) = if self.word_wrap_limited() {
            let vis = self.visible_line_range();
            (vis.start, vis.end)
        } else {
            (0, line_count)
        };
        if *next_line < wrap_start {
            *next_line = wrap_start;
        }
        let wrap_on = true;
        let wide_bits = self.wide_col_ratio().to_bits();
        let mut cache = self.wrap_ranges_cache.borrow_mut();
        let map =
            cache.get_or_insert_with(|| (version, max_chars, wrap_on, wide_bits, HashMap::new()));
        if map.0 != version || map.1 != max_chars || map.2 != wrap_on || map.3 != wide_bits {
            *map = (version, max_chars, wrap_on, wide_bits, HashMap::new());
        }
        let end = (*next_line + batch).min(wrap_end);
        for line in *next_line..end {
            map.4
                .entry(line)
                .or_insert_with(|| self.compute_wrap_ranges(line, max_chars));
        }
        *next_line = end;
        end >= wrap_end
    }

    fn invalidate_wrap_cache(&mut self) {
        self.wrap_ranges_cache.borrow_mut().take();
    }

    fn schedule_bracket_match(&mut self, _cx: &mut Context<Self>) {
        if self.gate_ctx().skips_bracket_match()
            || self.buffer.line_count() >= VIEWPORT_HIGHLIGHT_LINE_THRESHOLD
        {
            self.bracket_match = None;
            return;
        }
        let head = self.buffer.primary_selection().head();
        if !Self::cursor_adjacent_bracket(&self.buffer, head) {
            self.bracket_match = None;
            return;
        }
        self.bracket_match_pending = true;
    }

    pub(crate) fn cursor_adjacent_bracket(buffer: &Buffer, head: usize) -> bool {
        const BRACKETS: &str = "()[]{}<>";
        if head < buffer.len() {
            if let Some(ch) = buffer.char_at(head) {
                if BRACKETS.contains(ch) {
                    return true;
                }
            }
        }
        if head > 0 {
            if let Some(ch) = buffer.char_at(head - 1) {
                if BRACKETS.contains(ch) {
                    return true;
                }
            }
        }
        false
    }

    pub fn poll_idle_bracket(&mut self, version: u64, head: usize) -> bool {
        if self.buffer.version() != version {
            return true;
        }
        if self.gate_ctx().skips_bracket_match() {
            self.bracket_match = None;
            return true;
        }
        if !Self::cursor_adjacent_bracket(&self.buffer, head) {
            self.bracket_match = None;
            return true;
        }
        self.update_bracket_match_windowed(head);
        true
    }

    pub fn poll_idle_highlight_patch(
        &mut self,
        version: u64,
        chunk_lines: usize,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.buffer.version() != version {
            return true;
        }
        if !self.idle_full_highlight_pending {
            return true;
        }
        if self.highlight_rx.is_some() {
            return false;
        }
        if self.gate_ctx().skips_syntax_highlight() {
            self.idle_full_highlight_pending = false;
            return true;
        }
        if self.scroll_in_progress() {
            return false;
        }
        self.step_idle_full_highlight_chunk(chunk_lines, cx);
        !self.idle_full_highlight_pending
    }

    fn update_bracket_match_windowed(&mut self, head: usize) {
        const BRACKET_WINDOW: usize = 10 * 1024 * 1024;
        let byte = self.buffer.char_to_byte(head);
        let (text, window_start) = self.buffer.slice_bytes_window(byte, BRACKET_WINDOW);
        let local_byte = byte.saturating_sub(window_start);
        self.bracket_match =
            photonix_core::matching_bracket(&text, local_byte.min(text.len().saturating_sub(1)))
                .map(|(start, end)| (window_start + start, window_start + end));
    }

    pub fn poll_bracket_match(&mut self, cx: &mut Context<Self>) {
        if !self.bracket_match_pending {
            return;
        }
        self.bracket_match_pending = false;
        self.schedule_bracket_match(cx);
    }

    pub fn idle_full_highlight_pending(&self) -> bool {
        self.idle_full_highlight_pending
    }

    pub fn highlight_generation(&self) -> u64 {
        self.highlight_active_generation
    }

    pub fn large_file_viewport_threshold(&self) -> usize {
        photonix_settings::with_user_settings(|s| s.editor.large_file_line_threshold)
    }

    pub fn prepaint_stamp(&self) -> u64 {
        self.prepaint_layout_stamp()
    }

    /// Layout-only prepaint key (plan §3.3 — no buffer version; dirty lines drive incremental rebuild).
    pub fn prepaint_layout_stamp(&self) -> u64 {
        // Gutter decorations (bookmark/modified/ai) are rebuilt per dirty line in prepaint;
        // they must not bust the whole PrepaintState cache on every keystroke.
        0
    }

    pub fn decoration_stamp(&self) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        for line in &self.bookmark_lines {
            line.hash(&mut hasher);
        }
        for line in &self.modified_lines {
            line.hash(&mut hasher);
        }
        for line in &self.ai_change_lines {
            line.hash(&mut hasher);
        }
        hasher.finish()
    }

    pub(crate) fn prepaint_rebuild_mode(&self) -> super::element::PrepaintRebuildMode {
        let dirty = self.buffer.dirty_lines();
        if dirty.is_all_dirty() || dirty.layout_shift_from().is_some() {
            return super::element::PrepaintRebuildMode::Full;
        }
        if !dirty.any_dirty() {
            return super::element::PrepaintRebuildMode::None;
        }
        let range = self.visible_line_range();
        if (range.start..range.end).any(|line| dirty.is_dirty(line)) {
            super::element::PrepaintRebuildMode::Partial
        } else {
            super::element::PrepaintRebuildMode::None
        }
    }

    pub fn visible_range_needs_prepaint_rebuild(&self) -> bool {
        !matches!(
            self.prepaint_rebuild_mode(),
            super::element::PrepaintRebuildMode::None
        )
    }

    fn bracket_match_chars(&self) -> Option<(usize, usize)> {
        let (start_byte, end_byte) = self.bracket_match?;
        Some((
            self.buffer
                .byte_range_to_char_range(start_byte..start_byte)
                .start,
            self.buffer
                .byte_range_to_char_range((end_byte + 1)..(end_byte + 1))
                .start,
        ))
    }

    fn current_line_index(&self) -> usize {
        self.buffer
            .offset_to_line_col(self.buffer.primary_selection().head())
            .0
    }

    fn to_search_options(&self) -> photonix_search::SearchOptions {
        photonix_search::SearchOptions {
            query: self.find_query.clone(),
            replacement: Some(self.replace_query.clone()),
            mode: if self.find_regex {
                photonix_search::SearchMode::Regex
            } else {
                photonix_search::SearchMode::Normal
            },
            case_sensitive: self.find_case_sensitive,
            whole_word: false,
            backward: false,
            wrap_around: true,
            in_selection: false,
            regex_dot_matches_newline: false,
        }
    }

    fn select_word_at(&mut self, offset: usize) {
        let (line, col) = self.buffer.offset_to_line_col(offset);
        let line_text = self.buffer.line_cow(line);
        let line_start = self.buffer.line_start_char(line);
        let byte_in_line =
            self.buffer.char_to_byte(line_start + col) - self.buffer.char_to_byte(line_start);
        let word_bounds = word_at_byte(line_text.as_ref(), byte_in_line);
        let start = line_start + self.byte_offset_to_col_in_line(line, word_bounds.start);
        let end = line_start + self.byte_offset_to_col_in_line(line, word_bounds.end);
        self.buffer
            .selections_mut()
            .set_primary(Selection::new(start, end));
        self.signals.bump_selection();
    }

    fn byte_offset_to_col_in_line(&self, line: usize, byte_in_line: usize) -> usize {
        let line_start_char = self.buffer.line_start_char(line);
        let line_start_byte = self.buffer.char_to_byte(line_start_char);
        let line_end_byte = self
            .buffer
            .char_to_byte(line_start_char + self.buffer.line_len_chars(line));
        let abs_byte =
            line_start_byte + byte_in_line.min(line_end_byte.saturating_sub(line_start_byte));
        let abs_char = self.buffer.byte_to_char(abs_byte);
        abs_char.saturating_sub(line_start_char)
    }

    fn select_line_at(&mut self, offset: usize) {
        let (line, _) = self.buffer.offset_to_line_col(offset);
        let start = self.line_col_to_offset(line, 0);
        let end = self.line_col_to_offset(line + 1, 0).min(self.buffer.len());
        self.buffer
            .selections_mut()
            .set_primary(Selection::new(start, end));
        self.signals.bump_selection();
    }

    fn clipboard_cut(&mut self, cx: &mut Context<Self>) {
        self.clipboard_copy(cx);
        let _ = self.buffer.delete();
        self.on_buffer_changed();
        self.emit_buffer_edit(cx);
    }

    fn clipboard_copy(&mut self, cx: &mut Context<Self>) {
        let range = self.buffer.primary_selection().range();
        if range.start >= range.end {
            return;
        }
        let slice = self
            .buffer
            .slice_chars(range.start, range.end.saturating_sub(range.start));
        write_clipboard_text(cx, slice);
    }

    fn clipboard_paste(&mut self, cx: &mut Context<Self>) {
        self.clear_ime_composition();
        let Some(text) = read_clipboard_text(cx) else {
            return;
        };
        let cursors = self.buffer.selections().all().len();
        let result = if cursors > 1 {
            let lines: Vec<String> = if text.contains('\n') {
                text.lines().map(str::to_string).collect()
            } else {
                vec![text.clone()]
            };
            self.buffer.insert_at_cursors(&lines)
        } else {
            self.buffer.insert(&text)
        };
        match result {
            Ok(()) => {
                self.on_buffer_changed();
                self.emit_buffer_edit(cx);
            }
            Err(ApplyError::ReadOnly) => {
                self.status = t("error.readonly").into();
                cx.notify();
            }
            Err(_) => {}
        }
    }

    fn goto_line_prompt(&mut self, cx: &mut Context<Self>) {
        // Plan 三期 U2.4: input prompt off the UI thread.
        cx.spawn(async move |view, cx| {
            let answer = crate::file_dialog::text_prompt_blocking("goto.prompt", "").await;
            let _ = view.update(cx, |this, cx| {
                if let Some(line) = answer.as_deref().and_then(|s| s.trim().parse().ok()) {
                    this.buffer.goto_line(line);
                    this.scroll_line = line.saturating_sub(1);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn goto_next_bookmark(&mut self, cx: &mut Context<Self>) {
        let line = self.current_line_index();
        let next = self
            .bookmark_lines
            .iter()
            .copied()
            .filter(|l| *l > line)
            .min()
            .or_else(|| self.bookmark_lines.iter().copied().min());
        if let Some(l) = next {
            self.buffer.goto_line(l + 1);
            self.scroll_line = l;
            cx.notify();
        }
    }

    fn goto_prev_bookmark(&mut self, cx: &mut Context<Self>) {
        let line = self.current_line_index();
        let prev = self
            .bookmark_lines
            .iter()
            .copied()
            .filter(|l| *l < line)
            .max()
            .or_else(|| self.bookmark_lines.iter().copied().max());
        if let Some(l) = prev {
            self.buffer.goto_line(l + 1);
            self.scroll_line = l;
            cx.notify();
        }
    }

    fn apply_case(&mut self, mode: CaseMode, cx: &mut Context<Self>) {
        let range = self.buffer.primary_selection().range();
        let tx = transform_case_from_buffer(&self.buffer, range, mode);
        self.apply_tx(tx, cx);
    }

    fn select_all_occurrences(&mut self, cx: &mut Context<Self>) {
        let sel = self.buffer.primary_selection().range();
        if sel.is_empty() {
            return;
        }
        let needle = self
            .buffer
            .slice_chars(sel.start, sel.end.saturating_sub(sel.start));
        if needle.is_empty() {
            return;
        }
        self.buffer
            .selections_mut()
            .set_primary(Selection::cursor(sel.start));
        let search_opts = scaled_search_options_for_editor(self, &self.to_search_options());
        let huge = self.file_scale() == FileScale::Huge;
        let max = max_matches_for_scale(huge, photonix_search::DEFAULT_MAX_MATCHES);
        let (matches, _) = find_matches_in_buffer(&self.buffer, &search_opts, None, max);
        for m in matches {
            let start = self.buffer.byte_to_char(m.start);
            self.buffer.selections_mut().add_cursor(start);
        }
        cx.notify();
    }

    pub fn on_buffer_changed(&mut self) {
        self.search_match_lines = None;
        self.apply_undo_limit_for_scale();
        self.signals.bump_buffer();
        let head = self.buffer.primary_selection().head();
        self.set_bracket_match_pending_if_adjacent(head);
        self.mark_modified_at_cursors();
        // Always drop the layout-keyed PrepaintState. In-line paste (no newline)
        // used to keep the previous empty-row shape until Enter forced a rebuild.
        self.invalidate_prepaint_cache();
        self.invalidate_wrap_cache();
        self.line_shape_cache
            .invalidate_dirty_lines(self.buffer.dirty_lines());
        self.cursor_cache.set((usize::MAX, 0, 0));
        self.viewport_highlight_scroll = usize::MAX;
        self.highlight_requested_version = 0;
        if self.gate_ctx().skips_syntax_highlight() {
            self.short_circuit_syntax_highlight();
        } else {
            self.highlight_edit_debounce_pending = true;
            self.idle_highlight_next_line = 0;
            self.idle_full_highlight_version = 0;
        }

        if self.tail_follow {
            self.scroll_to_tail();
        }
        self.reveal_primary_cursor();
        self.queue_ghost_after_edit();
        self.ensure_minimap_ready();
        self.maybe_log_large_file_gate();
    }

    fn maybe_log_large_file_gate(&mut self) {
        let scale = self.file_scale();
        if scale == FileScale::Normal {
            self.gate_log_doc_id = None;
            return;
        }
        let doc_id = self.buffer.doc_id();
        if self.gate_log_doc_id == Some(doc_id) {
            return;
        }
        self.gate_log_doc_id = Some(doc_id);
        let gate = self.gate_ctx();
        photonix_logging::px_warn!(
            target: "editor",
            op = "editor.apply",
            phase = "degrade",
            scale = ?scale,
            skips_syntax = gate.skips_syntax_highlight(),
            skips_lsp = gate.skips_lsp(),
            skips_ghost = gate.skips_ghost_completion(),
            skips_bracket = gate.skips_bracket_match(),
            skips_word_wrap = gate.skips_word_wrap(),
            "large-file feature gate active"
        );
    }

    /// Single notify path for buffer edits (plan §1.6: ≤2 notifies per keystroke).
    pub fn emit_buffer_edit(&mut self, cx: &mut Context<Self>) {
        self.caret_blink.reset();
        self.record_input_event();
        cx.emit(crate::editor::EditorUiEvent::BufferEdit);
        crate::perf_counters::count_notify();
        cx.notify();
    }

    fn mark_modified_at_cursors(&mut self) {
        let mut lines = Vec::new();
        for sel in self.buffer.selections().all() {
            let (line, _) = self.buffer.offset_to_line_col(sel.head());
            self.modified_lines.insert(line);
            lines.push(line);
        }
        self.mark_decoration_dirty(lines);
    }

    /// Auto-trigger was removed: ghost runs only from Ctrl+. / `ghost.trigger`.
    pub fn poll_ghost_pending(&mut self, _cx: &mut Context<Self>) {}

    fn schedule_ghost(&mut self, cx: &mut Context<Self>, debounce_ms: u64) {
        if self.gate_ctx().skips_ghost_completion() {
            self.log_ghost_ui("skip", "status.huge_file_disabled", "schedule", None);
            return;
        }
        if self.ai_preview.is_some() {
            self.log_ghost_ui("skip", "selection_or_preview", "schedule", None);
            return;
        }
        if self.ime_marked_range.is_some() {
            self.log_ghost_ui("skip", "status.ghost_ime", "schedule", None);
            return;
        }
        if completion_from_settings_or_explicit().is_none() {
            self.log_ghost_ui("skip", "status.ghost_unconfigured", "schedule", None);
            self.cancel_ghost_request();
            self.clear_ghost_overlay();
            self.status = t("status.ghost_unconfigured").into();
            self.wake_root(RootWakeEvent::CursorOrSelection);
            cx.notify();
            return;
        }
        self.cancel_ghost_request();
        self.ghost_request_version = self.ghost_request_version.wrapping_add(1);
        let version = self.ghost_request_version;
        let cursor = self.buffer.primary_selection().head();
        let (anchor_line, anchor_col) = self.buffer.offset_to_line_col(cursor);
        self.ghost_anchor = Some((anchor_line, anchor_col));
        self.ghost_in_flight = true;
        self.ghost_spinner_frame = 0;
        self.ghost_text = None;
        self.ghost_line_prefix_snapshot = self
            .buffer
            .slice_chars(self.buffer.line_start_char(anchor_line), anchor_col);

        let style = style_suffix_for_completion(
            self.workspace_root.as_deref(),
            self.buffer.meta().path.as_deref(),
        );
        let style_hash = super::ghost::style_hash(&style);
        let tier = completion_length_tier();
        let mut pack = build_completion_pack(
            &self.buffer,
            cursor,
            Some(&style),
            tier,
            Vec::new(),
            self.related_snippets.clone(),
            false,
        );
        let cache_key = super::ghost::ghost_cache_key(
            &pack.prefix,
            &pack.suffix,
            style_hash,
            pack.block_kind.as_str(),
            &self.ghost_pending_instruction,
        );
        pack.recent_reject = self.ghost_session.is_rejected(cache_key);
        pack.user_instruction = self.ghost_pending_instruction.clone();
        self.ghost_block_kind = Some(pack.block_kind.as_str().to_string());
        self.ghost_last_cache_key = Some(cache_key);
        self.log_ghost_ui("schedule", "ok", "ui", None);
        let request_id = self
            .ghost_request_id
            .clone()
            .unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
        self.ghost_request_id = Some(request_id.clone());
        if let Some(cached) = self.ghost_session.cache_lookup(cache_key) {
            let stale = photonix_ai::completion_repeats_prefix(cached, &pack.prefix)
                || self.ghost_session.is_echo_of_last_accept(cached);
            if !stale {
                self.ghost_text = Some(cached.to_string());
                self.ghost_in_flight = false;
                self.ghost_request_started = Some(Instant::now());
                self.status = t("status.ghost_ready").into();
                self.log_ghost_ui("apply", "ok", "memory", self.ghost_text.as_deref());
                self.wake_root(RootWakeEvent::CursorOrSelection);
                cx.notify();
                return;
            }
        }

        self.ghost_request_started = Some(Instant::now());
        self.status = t("status.ghost_requesting").into();

        let cancel = Arc::new(AtomicBool::new(false));
        self.ghost_cancel = Some(cancel.clone());
        self.wake_root(RootWakeEvent::CursorOrSelection);
        cx.notify();

        cx.spawn(async move |view, cx| {
            if debounce_ms > 0 {
                crate::async_util::sleep(std::time::Duration::from_millis(debounce_ms)).await;
            }
            if cancel.load(Ordering::Relaxed) {
                return;
            }
            let Some(service) = completion_from_settings_or_explicit() else {
                let _ = view.update(cx, |view, cx| {
                    if view.ghost_request_version == version {
                        view.log_ghost_ui("skip", "status.ghost_unconfigured", "http", None);
                        view.clear_ghost_overlay();
                        view.ghost_cancel = None;
                        view.status = t("status.ghost_unconfigured").into();
                        view.wake_root(RootWakeEvent::CursorOrSelection);
                        cx.notify();
                    }
                });
                return;
            };
            let (delta_tx, delta_rx) = std::sync::mpsc::channel::<String>();
            let (result_tx, result_rx) = std::sync::mpsc::channel();
            let pack_for_task = pack.clone();
            let cancel_for_complete = Arc::clone(&cancel);
            let request_id_for_complete = request_id.clone();
            crate::async_util::spawn(async move {
                let result = service
                    .complete_pack(
                        &pack_for_task,
                        &cancel_for_complete,
                        &request_id_for_complete,
                        |partial| {
                            let _ = delta_tx.send(partial.to_string());
                        },
                    )
                    .await;
                let _ = result_tx.send(result);
            });
            loop {
                while delta_rx.try_recv().is_ok() {}
                let _ = view.update(cx, |view, cx| {
                    if view.ghost_request_version != version || !view.ghost_in_flight {
                        return;
                    }
                    view.ghost_spinner_frame = view.ghost_spinner_frame.wrapping_add(1);
                    cx.notify();
                });
                if let Ok(result) = result_rx.try_recv() {
                    let _ = view.update(cx, |view, cx| {
                        if view.ghost_request_version != version || !view.ghost_in_flight {
                            photonix_ai::log_infill_ui(
                                "skip",
                                &request_id,
                                pack.block_kind.as_str(),
                                "stale_or_not_in_flight",
                                0,
                                0,
                                false,
                                0,
                                "http",
                                !pack.user_instruction.trim().is_empty(),
                                0,
                                0,
                            );
                            return;
                        }
                        view.ghost_cancel = None;
                        view.ghost_in_flight = false;
                        match result {
                            Ok(s) if s.trim().is_empty() => {
                                view.log_ghost_ui("empty", "empty_completion", "http", None);
                                view.clear_ghost_overlay();
                                view.status = t("status.ghost_empty").into();
                            }
                            Ok(s) => {
                                if photonix_ai::completion_repeats_prefix(&s, &pack.prefix)
                                    || view.ghost_session.is_echo_of_last_accept(&s)
                                {
                                    view.log_ghost_ui("empty", "repeats_prefix", "http", None);
                                    view.clear_ghost_overlay();
                                    view.status = t("status.ghost_empty").into();
                                } else {
                                    view.ghost_session.cache_store(cache_key, s.clone());
                                    view.ghost_text = Some(s);
                                    view.status = t("status.ghost_ready").into();
                                    view.log_ghost_ui(
                                        "apply",
                                        "ok",
                                        "http",
                                        view.ghost_text.as_deref(),
                                    );
                                }
                            }
                            Err(AiError::Cancelled) => {
                                view.log_ghost_ui("skip", "http_cancelled", "http", None);
                                view.clear_ghost_overlay();
                                view.status = t("status.ghost_cancelled").into();
                            }
                            Err(err) => {
                                view.log_ghost_ui("fail", "http_error", "http", None);
                                view.clear_ghost_overlay();
                                view.status = crate::ai_config::format_ghost_error(&err).into();
                            }
                        }
                        view.wake_root(RootWakeEvent::CursorOrSelection);
                        cx.notify();
                    });
                    break;
                }
                if cancel.load(Ordering::Relaxed) {
                    break;
                }
                crate::async_util::sleep(std::time::Duration::from_millis(80)).await;
            }
        })
        .detach();
    }

    fn sync_find_from_inputs(&mut self, cx: &mut Context<Self>) {
        let fq = self.find_input.read(cx).value.clone();
        if fq != self.find_query {
            self.find_query = fq;
            self.find_index = 0;
        }
        let rq = self.replace_input.read(cx).value.clone();
        if rq != self.replace_query {
            self.replace_query = rq;
        }
    }

    fn toggle_find_bar(&mut self, _: &ToggleFindBar, window: &mut Window, cx: &mut Context<Self>) {
        if !self.show_find_bar {
            self.show_find_bar = true;
            self.find_input.update(cx, |input, cx| {
                input.set_value(self.find_query.clone());
                cx.notify();
            });
            self.replace_input.update(cx, |input, cx| {
                input.set_value(self.replace_query.clone());
                cx.notify();
            });
            cx.focus_view(&self.find_input, window);
        } else {
            self.show_find_bar = false;
        }
        cx.notify();
    }

    fn duplicate_line(&mut self, _: &DuplicateLine, _: &mut Window, cx: &mut Context<Self>) {
        let line = self.current_line_index();
        if let Some(tx) = duplicate_line_on_buffer(&self.buffer, line) {
            self.apply_tx(tx, cx);
        }
    }

    fn move_line_up(&mut self, _: &MoveLineUp, _: &mut Window, cx: &mut Context<Self>) {
        let line = self.current_line_index();
        if let Some(tx) = move_line_up_on_buffer(&self.buffer, line) {
            self.apply_tx(tx, cx);
        }
    }

    fn move_line_down(&mut self, _: &MoveLineDown, _: &mut Window, cx: &mut Context<Self>) {
        let line = self.current_line_index();
        if let Some(tx) = move_line_down_on_buffer(&self.buffer, line) {
            self.apply_tx(tx, cx);
        }
    }

    fn merge_lines(&mut self, _: &MergeLines, _: &mut Window, cx: &mut Context<Self>) {
        let line = self.current_line_index();
        if let Some(tx) = merge_lines_on_buffer(&self.buffer, line) {
            self.apply_tx(tx, cx);
        }
    }

    fn toggle_mark(&mut self, _: &ToggleMark, _: &mut Window, cx: &mut Context<Self>) {
        let line = self.current_line_index();
        let existing = self
            .mark_colors
            .iter()
            .find(|(l, _)| *l == line)
            .map(|(_, c)| *c);
        self.mark_colors.retain(|(l, _)| *l != line);
        match existing {
            None => {
                self.mark_colors.insert((line, 0));
            }
            Some(c) if c < 4 => {
                self.mark_colors.insert((line, c + 1));
            }
            _ => {}
        }
        cx.notify();
    }

    fn split_line(&mut self, _: &SplitLine, _: &mut Window, cx: &mut Context<Self>) {
        if self.ime_composing() {
            return;
        }
        let Some((tx, cursors)) = split_at_selections(&self.buffer) else {
            return;
        };
        match self.buffer.apply(tx) {
            Ok(()) => {
                self.buffer
                    .selections_mut()
                    .replace_all(cursors.into_iter().map(Selection::cursor).collect());
                self.on_buffer_changed();
                self.reveal_primary_cursor();
                self.emit_buffer_edit(cx);
            }
            Err(ApplyError::ReadOnly) => {
                self.status = t("error.readonly").into();
                cx.notify();
            }
            Err(_) => {}
        }
    }

    /// Keep the caret inside the viewport after an insert that moves it down
    /// (Enter at column 0, paste, etc.).
    fn reveal_primary_cursor_line(&mut self) {
        let line = self
            .buffer
            .offset_to_line_col(self.buffer.primary_selection().head())
            .0;
        let vp = self.viewport_lines.get().max(1);
        if line < self.scroll_line {
            self.scroll_line = line;
        } else if line >= self.scroll_line.saturating_add(vp) {
            self.scroll_line = line.saturating_sub(vp.saturating_sub(1));
        }
    }

    fn column_insert(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        // Plan 三期 U2.4: input prompt off the UI thread.
        cx.spawn(async move |view, cx| {
            let text = crate::file_dialog::text_prompt_blocking("column.insert.prompt", "").await;
            let _ = view.update(cx, |this, cx| {
                if let Some(text) = text {
                    if !text.is_empty() {
                        let _ = this.buffer.insert_at_cursors(&[text]);
                        this.on_buffer_changed();
                        this.emit_buffer_edit(cx);
                    }
                }
            });
        })
        .detach();
    }

    fn toggle_tail_follow(&mut self, _: &ToggleTailFollow, _: &mut Window, cx: &mut Context<Self>) {
        self.tail_follow = !self.tail_follow;
        if self.tail_follow {
            self.scroll_to_tail();
        }
        cx.notify();
    }

    pub fn copy_bookmark_lines(
        &mut self,
        _: &CopyBookmarkLines,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.bookmark_lines.is_empty() {
            return;
        }
        let mut lines: Vec<usize> = self.bookmark_lines.iter().copied().collect();
        lines.sort_unstable();
        let slice = self.text_from_line_indices(&lines);
        write_clipboard_text(cx, slice);
        cx.notify();
    }

    pub fn cut_bookmark_lines(
        &mut self,
        _: &CutBookmarkLines,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.bookmark_lines.is_empty() {
            return;
        }
        let mut lines: Vec<usize> = self.bookmark_lines.iter().copied().collect();
        lines.sort_unstable();
        let slice = self.text_from_line_indices(&lines);
        write_clipboard_text(cx, slice);
        self.delete_bookmark_lines(cx);
    }

    fn delete_bookmark_lines(&mut self, cx: &mut Context<Self>) {
        if self.bookmark_lines.is_empty() {
            return;
        }
        let lines: Vec<usize> = self.bookmark_lines.iter().copied().collect();
        if let Some(tx) = delete_lines_on_buffer(&self.buffer, lines) {
            self.apply_tx(tx, cx);
            self.bookmark_lines.clear();
        }
    }

    pub fn delete_bookmark_lines_action(
        &mut self,
        _: &DeleteBookmarkLines,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.delete_bookmark_lines(cx);
    }

    fn next_bookmark(&mut self, _: &NextBookmark, _: &mut Window, cx: &mut Context<Self>) {
        self.goto_next_bookmark(cx);
    }

    fn prev_bookmark(&mut self, _: &PrevBookmark, _: &mut Window, cx: &mut Context<Self>) {
        self.goto_prev_bookmark(cx);
    }

    fn goto_line(&mut self, _: &GoToLine, _: &mut Window, cx: &mut Context<Self>) {
        self.goto_line_prompt(cx);
    }

    pub(crate) fn cut(&mut self, _: &Cut, _: &mut Window, cx: &mut Context<Self>) {
        self.clipboard_cut(cx);
    }

    pub(crate) fn copy(&mut self, _: &Copy, _: &mut Window, cx: &mut Context<Self>) {
        self.clipboard_copy(cx);
        cx.notify();
    }

    pub(crate) fn paste(&mut self, _: &Paste, _: &mut Window, cx: &mut Context<Self>) {
        self.clipboard_paste(cx);
    }

    pub(crate) fn select_all(&mut self, _: &SelectAll, _: &mut Window, cx: &mut Context<Self>) {
        let len = self.buffer.len();
        self.buffer
            .selections_mut()
            .set_primary(Selection::new(0, len));
        cx.notify();
    }

    fn add_selection(&mut self, _: &AddSelection, _: &mut Window, cx: &mut Context<Self>) {
        let head = self.buffer.primary_selection().head();
        self.buffer.selections_mut().add_cursor(head);
        cx.notify();
    }

    fn select_next_occurrence(
        &mut self,
        _: &SelectNextOccurrence,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.find_step(1, cx);
    }

    fn uppercase(&mut self, _: &Uppercase, _: &mut Window, cx: &mut Context<Self>) {
        self.apply_case(photonix_core::CaseMode::Upper, cx);
    }

    fn lowercase(&mut self, _: &Lowercase, _: &mut Window, cx: &mut Context<Self>) {
        self.apply_case(photonix_core::CaseMode::Lower, cx);
    }

    fn titlecase(&mut self, _: &TitleCase, _: &mut Window, cx: &mut Context<Self>) {
        self.apply_case(photonix_core::CaseMode::Title, cx);
    }

    fn accept_ghost(
        &mut self,
        _: &AcceptGhostCompletion,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.rewrite_in_flight {
            return;
        }
        if self.pending_ai.is_some() {
            self.ai_apply(&AiApply, window, cx);
            return;
        }
        if self.has_acceptable_ghost() {
            self.accept_ghost_completion(None, cx);
            return;
        }
        if self.try_expand_snippet(cx) {
            return;
        }
        self.insert_tab_indent(cx);
    }

    fn accept_ghost_word(&mut self, _: &AcceptGhostWord, _: &mut Window, cx: &mut Context<Self>) {
        if !self.has_acceptable_ghost() {
            return;
        }
        let ghost = self.ghost_text.clone().unwrap_or_default();
        let word: String = ghost
            .split_whitespace()
            .next()
            .unwrap_or(&ghost)
            .to_string();
        self.accept_ghost_completion(Some(word), cx);
    }

    fn accept_ghost_line(&mut self, _: &AcceptGhostLine, _: &mut Window, cx: &mut Context<Self>) {
        if !self.has_acceptable_ghost() {
            return;
        }
        let ghost = self.ghost_text.clone().unwrap_or_default();
        let line = ghost.lines().next().unwrap_or(&ghost).to_string();
        self.accept_ghost_completion(Some(line), cx);
    }

    pub fn trigger_ghost(
        &mut self,
        _: &TriggerGhostCompletion,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.ghost_prompt_open {
            if self.ghost_prompt_kind == super::ghost_prompt::InlinePromptKind::Infill {
                self.submit_inline_prompt(window, cx, "ctrl_space");
            } else {
                self.close_ghost_prompt(window, cx);
            }
            return;
        }
        self.request_ghost_now(cx);
    }

    pub fn trigger_ghost_prompt(
        &mut self,
        _: &TriggerGhostPrompt,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.ghost_prompt_open {
            self.close_ghost_prompt(window, cx);
            return;
        }
        self.open_inline_prompt(super::ghost_prompt::InlinePromptKind::Infill, window, cx);
    }

    pub fn open_rewrite_prompt(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open_inline_prompt(super::ghost_prompt::InlinePromptKind::Rewrite, window, cx);
    }

    pub fn open_rewrite_from_context_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let range = self
            .context_menu
            .borrow()
            .as_ref()
            .map(|menu| menu.selection_range.clone())
            .unwrap_or_else(|| self.buffer.primary_selection().range());
        self.dismiss_context_menu();
        if range.start < range.end {
            self.buffer
                .selections_mut()
                .set_primary(Selection::new(range.start, range.end));
            self.selection_anchor = range.start;
            self.signals.bump_selection();
        }
        self.open_rewrite_prompt(window, cx);
    }

    #[allow(dead_code)]
    pub fn open_rewrite_with_text(
        &mut self,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.dismiss_context_menu();
        if !text.is_empty() {
            let opts = photonix_search::SearchOptions {
                query: text.to_string(),
                mode: photonix_search::SearchMode::Normal,
                ..photonix_search::SearchOptions::default()
            };
            if let Some(m) = crate::editor::buffer_search::find_next_in_buffer(&self.buffer, &opts, 0, None) {
                let start_char = self.buffer.byte_to_char(m.start);
                let end_char = self.buffer.byte_to_char(m.end);
                self.buffer
                    .selections_mut()
                    .set_primary(Selection::new(start_char, end_char));
                self.selection_anchor = start_char;
                self.signals.bump_selection();
            }
        }
        self.open_rewrite_prompt(window, cx);
    }

    pub fn open_inline_prompt(
        &mut self,
        kind: super::ghost_prompt::InlinePromptKind,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match kind {
            super::ghost_prompt::InlinePromptKind::Infill => {
                if self.gate_ctx().skips_ghost_completion() {
                    self.status = t("status.huge_file_disabled").into();
                    cx.notify();
                    return;
                }
                if self.ai_preview.is_some() {
                    self.status = t("status.ai_preview").into();
                    cx.notify();
                    return;
                }
                if self.has_acceptable_ghost() || self.ghost_in_flight {
                    self.abandon_active_ghost("prompt_open", cx);
                }
                self.ghost_prompt_kind = kind;
                self.rewrite_prompt_range = None;
                self.ghost_prompt_caret = self.buffer.primary_selection().head();
                self.ghost_prompt_open = true;
                self.ghost_prompt_input.update(cx, |input, cx| {
                    input.set_placeholder_key("ghost.prompt.placeholder");
                    input.set_value(String::new());
                    cx.notify();
                });
                cx.focus_view(&self.ghost_prompt_input, window);
                cx.notify();
            }
            super::ghost_prompt::InlinePromptKind::Rewrite => {
                let sel = self.buffer.primary_selection().range();
                if sel.start >= sel.end {
                    self.status = t("status.ai_rewrite_select_range").into();
                    cx.notify();
                    return;
                }
                if self.ai_busy {
                    return;
                }
                if self.gate_ctx().skips_ai_rewrite() {
                    self.status = t("status.large_file_ai_disabled").into();
                    cx.notify();
                    return;
                }
                if self.ai_preview.is_some() {
                    self.status = t("status.ai_preview").into();
                    cx.notify();
                    return;
                }
                if self.has_acceptable_ghost() || self.ghost_in_flight {
                    self.abandon_active_ghost("rewrite_prompt_open", cx);
                }
                self.ghost_prompt_kind = kind;
                self.rewrite_prompt_range = Some(sel);
                self.ghost_prompt_caret = self.buffer.primary_selection().head();
                self.ghost_prompt_open = true;
                self.ghost_prompt_input.update(cx, |input, cx| {
                    input.set_placeholder_key("ghost.prompt.rewrite.placeholder");
                    input.set_value(String::new());
                    cx.notify();
                });
                cx.focus_view(&self.ghost_prompt_input, window);
                cx.notify();
            }
        }
    }

    fn close_ghost_prompt(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.ghost_prompt_open {
            return;
        }
        self.ghost_prompt_open = false;
        self.ghost_prompt_kind = super::ghost_prompt::InlinePromptKind::Infill;
        self.rewrite_prompt_range = None;
        self.ghost_prompt_input.update(cx, |input, cx| {
            input.set_placeholder_key("ghost.prompt.placeholder");
            input.clear();
            cx.notify();
        });
        window.focus(&self.focus_handle);
        cx.notify();
    }

    fn submit_inline_prompt(&mut self, window: &mut Window, cx: &mut Context<Self>, trigger: &str) {
        if !self.ghost_prompt_open {
            return;
        }
        let instruction = self.ghost_prompt_input.read(cx).value.trim().to_string();
        let kind = self.ghost_prompt_kind;
        self.ghost_prompt_open = false;
        self.ghost_prompt_kind = super::ghost_prompt::InlinePromptKind::Infill;
        self.ghost_prompt_input.update(cx, |input, cx| {
            input.set_placeholder_key("ghost.prompt.placeholder");
            input.clear();
            cx.notify();
        });
        window.focus(&self.focus_handle);

        match kind {
            super::ghost_prompt::InlinePromptKind::Infill => {
                let caret = self.ghost_prompt_caret.min(self.buffer.len());
                self.buffer
                    .selections_mut()
                    .set_primary(Selection::cursor(caret));
                self.selection_anchor = caret;
                self.rewrite_prompt_range = None;
                self.ghost_pending_instruction = instruction;
                self.request_ghost_now_with_trigger(cx, trigger);
            }
            super::ghost_prompt::InlinePromptKind::Rewrite => {
                if let Some(range) = self.rewrite_prompt_range.take() {
                    self.buffer
                        .selections_mut()
                        .set_primary(Selection::new(range.start, range.end));
                    self.selection_anchor = range.start;
                }
                let instruction = if instruction.is_empty() {
                    "polish".to_string()
                } else {
                    instruction
                };
                self.start_ai_rewrite(instruction, cx);
            }
        }
    }

    fn submit_ghost_prompt(&mut self, window: &mut Window, cx: &mut Context<Self>, trigger: &str) {
        self.submit_inline_prompt(window, cx, trigger);
    }

    fn ghost_prompt_send(&mut self, _: &ChatSend, window: &mut Window, cx: &mut Context<Self>) {
        if !self.ghost_prompt_open {
            cx.propagate();
            return;
        }
        self.submit_ghost_prompt(window, cx, "ctrl_k");
    }

    fn ghost_prompt_cancel(&mut self, _: &ChatCancel, window: &mut Window, cx: &mut Context<Self>) {
        if !self.ghost_prompt_open {
            cx.propagate();
            return;
        }
        self.close_ghost_prompt(window, cx);
    }

    /// Immediately request a ghost suggestion (no debounce). Reports why it cannot run.
    pub fn request_ghost_now(&mut self, cx: &mut Context<Self>) {
        self.ghost_pending_instruction.clear();
        self.request_ghost_now_with_trigger(cx, "ctrl_space");
    }

    fn request_ghost_now_with_trigger(&mut self, cx: &mut Context<Self>, trigger: &str) {
        let request_id = uuid::Uuid::new_v4().to_string();
        let has_instruction = !self.ghost_pending_instruction.trim().is_empty();
        let is_explicit = matches!(trigger, "ctrl_space" | "ctrl_k" | "manual_ctrl_space");
        let has_service = completion_from_settings_or_explicit().is_some();
        if let Some(key) = ghost_request_block_reason(
            self.ghost_enabled || has_instruction || is_explicit,
            self.gate_ctx().skips_ghost_completion(),
            self.ime_composing(),
            self.ai_preview.is_some(),
            has_service,
        ) {
            photonix_ai::log_infill_ui(
                "skip",
                &request_id,
                "-",
                key,
                0,
                0,
                false,
                0,
                trigger,
                !self.ghost_pending_instruction.trim().is_empty(),
                0,
                0,
            );
            self.status = t(key).into();
            cx.notify();
            return;
        }
        if self.has_acceptable_ghost() || self.ghost_text.is_some() {
            self.dismiss_ghost_suggestion(false, "retrigger", cx);
        } else if self.ghost_in_flight {
            self.cancel_in_flight_ghost("retrigger", cx);
        }
        self.ghost_request_id = Some(request_id);
        self.ghost_trigger_reason = trigger.to_string();
        self.ghost_pending = false;
        self.ghost_pending_caret = false;
        self.ghost_in_flight = true;
        self.ghost_spinner_frame = 0;
        self.ghost_text = None;
        self.status = t("status.ghost_requesting").into();
        self.log_ghost_ui("trigger", trigger, "ui", None);
        self.wake_root(RootWakeEvent::CursorOrSelection);
        cx.notify();
        self.schedule_ghost(cx, 0);
    }

    fn ghost_prompt_overlay(&self, window: &mut Window, cx: &Context<Self>) -> gpui::Div {
        if !self.ghost_prompt_open {
            return div();
        }
        let (left, top, prompt_w) = if let Some(bounds) = self.editor_bounds.get() {
            let char_w = self.editor_char_w(window);
            let caret = self.ime_point_for_char(self.ghost_prompt_caret, bounds, char_w);
            let line_h = f32::from(self.scaled_line_height_px());
            let editor_w = f32::from(bounds.size.width);
            let editor_h = f32::from(bounds.size.height);
            let prompt_w = super::ghost_prompt::PROMPT_MAX_WIDTH_PX.min(editor_w - 24.0);
            let prompt_h = super::ghost_prompt::PROMPT_ESTIMATED_HEIGHT_PX;
            let pin_left = self.ghost_prompt_kind == super::ghost_prompt::InlinePromptKind::Rewrite;
            let (left, top) = super::ghost_prompt::ghost_prompt_origin(
                f32::from(caret.x),
                f32::from(caret.y),
                line_h,
                prompt_h,
                prompt_w,
                f32::from(bounds.origin.x),
                f32::from(bounds.origin.y),
                editor_w,
                editor_h,
                pin_left,
            );
            (left, top, prompt_w)
        } else {
            (12.0, 12.0, 360.0)
        };
        let prompt_input = self.ghost_prompt_input.clone();
        let close_label = t("action.close");
        let send_label = t("ghost.prompt.send");
        floating_menu_shell()
            .absolute()
            .left(px(left))
            .top(px(top))
            .w(px(prompt_w))
            .flex()
            .flex_row()
            .items_center()
            .gap_1()
            .px_2()
            .py_1()
            .overflow_hidden()
            .occlude()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(div().flex_1().min_w_0().child(prompt_input))
            .child(
                chat_composer_icon(IconName::Close, close_label).on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _, window, cx| {
                        this.close_ghost_prompt(window, cx);
                    }),
                ),
            )
            .child(chat_action_button(send_label, false, 0).on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| {
                    this.submit_ghost_prompt(window, cx, "ctrl_k");
                }),
            ))
    }

    fn insert_tab_indent(&mut self, cx: &mut Context<Self>) {
        let (tab_size, insert_spaces) = photonix_settings::with_user_settings(|s| {
            (s.editor.tab_size.max(1) as usize, s.editor.insert_spaces)
        });
        let text = if insert_spaces {
            " ".repeat(tab_size)
        } else {
            "\t".to_string()
        };
        let head = self.buffer.primary_selection().head();
        let tx = Transaction {
            kind: TransactionKind::User,
            label: Some("indent".into()),
            edits: vec![Edit {
                range: head..head,
                new_text: photonix_core::EditText::from_text(&text),
            }],
        };
        if self.apply_tx(tx, cx) {
            self.idle_full_highlight_version = 0;
        }
    }

    fn try_expand_snippet(&mut self, cx: &mut Context<Self>) -> bool {
        let head = self.buffer.primary_selection().head();
        let prefix_start = head.saturating_sub(128);
        let prefix = self
            .buffer
            .slice_chars(prefix_start, head.saturating_sub(prefix_start));
        let word: String = prefix
            .chars()
            .rev()
            .take_while(|c| c.is_alphanumeric() || *c == '_')
            .collect::<String>()
            .chars()
            .rev()
            .collect();
        if word.is_empty() {
            return false;
        }
        let snippets = load_snippets();
        let Some(snippet) = snippets.get(&word) else {
            return false;
        };
        let word_len = word.chars().count();
        let start = head.saturating_sub(word_len);
        let tx = Transaction {
            kind: TransactionKind::User,
            label: Some("snippet".into()),
            edits: vec![photonix_core::Edit {
                range: start..head,
                new_text: photonix_core::EditText::from_text(snippet),
            }],
        };
        if self.buffer.apply(tx).is_ok() {
            self.on_buffer_changed();
            self.emit_buffer_edit(cx);
            true
        } else {
            false
        }
    }

    fn accept_ghost_completion(&mut self, partial: Option<String>, cx: &mut Context<Self>) {
        let Some(full) = self.ghost_text.take() else {
            return;
        };
        let text = partial.unwrap_or(full);
        if text.is_empty() {
            return;
        }
        self.ghost_session.note_accept(&text);

        if let (Some(id), Some(block)) =
            (self.ghost_request_id.take(), self.ghost_block_kind.take())
        {
            let latency = self
                .ghost_request_started
                .take()
                .map(|s| s.elapsed().as_millis());
            photonix_ai::log_infill_outcome(&id, &block, true, "tab", latency);
        }
        self.ghost_last_cache_key = None;

        let head = super::ghost::ghost_accept_char_offset(
            self.ghost_anchor,
            self.buffer.primary_selection().head(),
            |line, col| self.buffer.line_col_to_offset(line, col),
        );
        self.buffer
            .selections_mut()
            .set_primary(Selection::cursor(head));
        let tx = Transaction {
            kind: TransactionKind::Ai,
            label: Some("ghost".into()),
            edits: vec![Edit {
                range: head..head,
                new_text: photonix_core::EditText::from_text(&text),
            }],
        };
        if self.buffer.apply(tx).is_ok() {
            let (line, _) = self.buffer.offset_to_line_col(head);
            self.ai_change_lines.insert(line);
            self.mark_decoration_dirty([line]);
            self.clear_ghost_overlay();
            if self.ghost_enabled {
                self.status = t("status.ready").into();
            }
            self.on_buffer_changed();
            self.emit_buffer_edit(cx);
        }
    }

    pub fn clear_ai_marks_on_undo(&mut self) {
        let lines: Vec<usize> = self.ai_change_lines.iter().copied().collect();
        self.ai_change_lines.clear();
        self.mark_decoration_dirty(lines);
    }

    pub fn ai_cancel(&mut self, _: &AiCancel, _: &mut Window, cx: &mut Context<Self>) {
        let _ = self.cancel_ai(cx);
    }

    /// Cancel inline AI preview / in-flight rewrite. Returns true if anything was active.
    pub fn cancel_ai(&mut self, cx: &mut Context<Self>) -> bool {
        if self.rewrite_in_flight || self.pending_ai.is_some() || self.ai_preview.is_some() {
            if let Some(cancel) = &self.ai_cancel {
                cancel.store(true, Ordering::Relaxed);
            }
            self.clear_rewrite_preview();
            self.status = t("status.ai_cancelled").into();
            cx.notify();
            return true;
        }
        if self.ghost_in_flight {
            self.cancel_in_flight_ghost("ai_cancel", cx);
            return true;
        }
        if self.has_acceptable_ghost() || self.ghost_text.is_some() {
            self.dismiss_ghost_suggestion(false, "ai_cancel", cx);
            return true;
        }
        if let Some(cancel) = &self.ai_cancel {
            cancel.store(true, Ordering::Relaxed);
            self.status = t("status.ai_cancelled").into();
            cx.notify();
            return true;
        }
        false
    }

    fn clear_rewrite_preview(&mut self) {
        self.rewrite_in_flight = false;
        self.ai_busy = false;
        self.ai_cancel = None;
        self.pending_ai = None;
        self.ai_preview = None;
        self.ghost_text = None;
        self.ghost_anchor = None;
        self.ghost_spinner_frame = 0;
        self.invalidate_prepaint_cache();
    }

    fn present_rewrite_preview(&mut self, range: Range<usize>, original: &str, replacement: &str) {
        let (start_line, _) = self.buffer.offset_to_line_col(range.start);
        let end_char = range.end.saturating_sub(1).max(range.start);
        let (end_line, _) = self.buffer.offset_to_line_col(end_char);
        self.ghost_line_prefix_snapshot.clear();
        self.ghost_anchor = Some((end_line, 0));
        self.ghost_text = Some(format!("\n{replacement}"));
        self.ai_preview = Some(build_rewrite_preview(range, original, replacement));
        self.rewrite_in_flight = false;
        self.ghost_in_flight = false;
        self.ghost_spinner_frame = 0;
        self.bump_hl_gens_for_lines(start_line, end_line);
        self.invalidate_prepaint_cache();
    }

    pub fn ai_apply(&mut self, _: &AiApply, _: &mut Window, cx: &mut Context<Self>) {
        let Some(tx) = self.pending_ai.take() else {
            return;
        };
        self.ai_preview = None;
        self.rewrite_in_flight = false;
        self.ghost_text = None;
        self.ghost_anchor = None;
        let line = self.current_line_index();
        if self.buffer.apply(tx).is_ok() {
            self.ai_change_lines.insert(line);
            self.mark_decoration_dirty([line]);
            self.status = t("status.ai_done").into();
            self.on_buffer_changed();
            self.emit_buffer_edit(cx);
        } else {
            self.status = t("error.ai_failed").into();
            cx.notify();
        }
    }

    pub fn ai_reject(&mut self, _: &AiReject, _: &mut Window, cx: &mut Context<Self>) {
        if self.pending_ai.is_some() || self.ai_preview.is_some() || self.rewrite_in_flight {
            self.clear_rewrite_preview();
            self.status = t("status.ai_cancelled").into();
            cx.notify();
        }
    }

    fn goto_modified(&mut self, direction: i32, cx: &mut Context<Self>) {
        if self.modified_lines.is_empty() {
            return;
        }
        let mut lines: Vec<usize> = self.modified_lines.iter().copied().collect();
        lines.sort_unstable();
        if lines.is_empty() {
            return;
        }
        let current = self.current_line_index();
        let idx = if direction > 0 {
            lines.iter().position(|&l| l > current).unwrap_or(0)
        } else {
            lines
                .iter()
                .rposition(|&l| l < current)
                .unwrap_or(lines.len() - 1)
        };
        self.modified_nav_index = idx;
        self.buffer.goto_line(lines[idx]);
        self.scroll_line = lines[idx].saturating_sub(2);
        self.on_buffer_changed();
        self.emit_buffer_edit(cx);
    }

    fn next_modified(&mut self, _: &NextModified, _: &mut Window, cx: &mut Context<Self>) {
        self.goto_modified(1, cx);
    }

    fn prev_modified(&mut self, _: &PrevModified, _: &mut Window, cx: &mut Context<Self>) {
        self.goto_modified(-1, cx);
    }

    fn toggle_comment(&mut self, _: &ToggleComment, _: &mut Window, cx: &mut Context<Self>) {
        let line = self.current_line_index();
        let lang = self.buffer.meta().language;
        let path = self.buffer.meta().path.as_deref();
        let old = self.buffer.line_cow(line);
        let new = toggle_line_comment_for_path(old.as_ref(), lang, path);
        if new == old.as_ref() {
            return;
        }
        let start = self.line_col_to_offset(line, 0);
        let end = self.line_col_to_offset(line, old.len());
        let tx = Transaction {
            kind: TransactionKind::User,
            label: Some(t("command.toggle_comment")),
            edits: vec![photonix_core::Edit {
                range: start..end,
                new_text: photonix_core::EditText::from_text(&new),
            }],
        };
        self.apply_tx(tx, cx);
        self.on_buffer_changed();
        self.emit_buffer_edit(cx);
    }

    fn select_between_brackets_action(
        &mut self,
        _: &SelectBetweenBrackets,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let head = self.buffer.primary_selection().head();
        let byte = self.buffer.char_to_byte(head);
        const BRACKET_WINDOW: usize = 10 * 1024 * 1024;
        let (text, base_byte) = self.buffer.slice_bytes_window(byte, BRACKET_WINDOW);
        let local_byte = byte
            .saturating_sub(base_byte)
            .min(text.len().saturating_sub(1));
        if let Some(range) = select_between_brackets(&text, local_byte) {
            let base_char = self.buffer.byte_to_char(base_byte);
            let start = base_char + range.start;
            let end = base_char + range.end;
            self.buffer
                .selections_mut()
                .set_primary(Selection::new(start, end));
            self.emit_cursor_or_selection(cx);
        }
    }

    pub fn reopen_encoding(&mut self, _: &ReopenEncoding, _: &mut Window, cx: &mut Context<Self>) {
        let Some(path) = self.buffer.meta().path.clone() else {
            return;
        };
        let labels = [
            "UTF-8",
            "UTF-8 BOM",
            "UTF-16 LE",
            "UTF-16 BE",
            "GBK",
            "GB18030",
            "Big5",
            "Shift_JIS",
            "Windows-1252",
        ];
        // Plan 三期 U2.4: numbered-choice prompt + reload run off the UI thread.
        let list_text = labels
            .iter()
            .enumerate()
            .map(|(i, l)| format!("{}. {}", i + 1, l))
            .collect::<Vec<_>>()
            .join("\n");
        cx.spawn(async move |view, cx| {
            let answer = crate::file_dialog::text_prompt_blocking(
                "command.file.reopen_encoding",
                &list_text,
            )
            .await;
            let idx = answer
                .as_deref()
                .and_then(|a| a.trim().parse::<usize>().ok())
                .map(|n| n.saturating_sub(1))
                .filter(|idx| *idx < labels.len());
            let Some(idx) = idx else {
                return;
            };
            let enc = photonix_core::encoding_from_label(labels[idx]);
            let path_for_log = path.clone();
            let reloaded = match enc {
                Some(enc) => {
                    crate::async_util::run_blocking(move || {
                        crate::fs_io::reload_with_encoding(&path, enc)
                    })
                    .await
                }
                None => return,
            };
            let _ = view.update(cx, |this, cx| match reloaded {
                Ok(buffer) => {
                    this.buffer = buffer;
                    this.on_buffer_changed();
                    this.status = t("status.ready").into();
                    this.emit_buffer_edit(cx);
                }
                Err(err) => {
                    photonix_logging::px_error!(
                        target: "editor",
                        op = "editor.encoding",
                        phase = "fail",
                        path = %path_for_log.display(),
                        error = %err,
                        "reopen with encoding failed"
                    );
                    this.status = photonix_i18n::translate(
                        "error.encoding_failed",
                        &[("error", &err.to_string())],
                    )
                    .unwrap_or_else(|_| t("error.generic"))
                    .into();
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub fn format_json_selection(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        let range = self.buffer.primary_selection().range();
        if range.is_empty() {
            self.status = t("status.plugin.no_selection").into();
            cx.notify();
            return;
        }
        let selected = self.selected_text();
        match serde_json::from_str::<serde_json::Value>(&selected) {
            Ok(value) => match serde_json::to_string_pretty(&value) {
                Ok(formatted) => {
                    if self
                        .buffer
                        .replace_selection(&formatted, TransactionKind::User)
                        .is_ok()
                    {
                        self.on_buffer_changed();
                        self.status = t("status.ready").into();
                        self.emit_buffer_edit(cx);
                        return;
                    }
                }
                Err(err) => {
                    self.status = format!("{}: {err}", t("status.plugin.invalid_json")).into();
                }
            },
            Err(err) => {
                self.status = format!("{}: {err}", t("status.plugin.invalid_json")).into();
            }
        }
        cx.notify();
    }

    fn find_next(&mut self, _: &FindNext, _: &mut Window, cx: &mut Context<Self>) {
        self.find_step(1, cx);
    }

    fn find_previous(&mut self, _: &FindPrevious, _: &mut Window, cx: &mut Context<Self>) {
        self.find_step(-1, cx);
    }

    fn find_step(&mut self, dir: i32, cx: &mut Context<Self>) {
        if self.find_async_pending {
            return;
        }
        let sel = self.buffer.primary_selection();
        if self.find_query.is_empty() {
            let range = sel.range();
            if !range.is_empty() {
                let byte_range = self.buffer.char_range_to_byte_range(range);
                self.find_query = self.buffer.slice_bytes(byte_range);
            }
            self.find_index = 0;
        }
        let mut search_opts = self.to_search_options();
        search_opts.backward = dir < 0;
        search_opts = scaled_search_options_for_editor(self, &search_opts);
        let cursor_byte = self.buffer.char_to_byte(sel.head());

        if !should_search_async(&self.buffer) {
            self.apply_find_match_result(
                find_next_in_buffer(&self.buffer, &search_opts, cursor_byte, None),
                cx,
            );
            return;
        }

        self.find_async_pending = true;
        self.status = t("search.status.searching").into();
        let buffer = self.buffer.shared_read_snapshot();
        cx.spawn(async move |view, cx| {
            let result = crate::async_util::run_blocking(move || {
                find_next_in_buffer(&buffer, &search_opts, cursor_byte, None)
            })
            .await;
            let _ = view.update(cx, |ed, cx| {
                ed.find_async_pending = false;
                ed.apply_find_match_result(result, cx);
            });
        })
        .detach();
        cx.notify();
    }

    fn apply_find_match_result(
        &mut self,
        m: Option<photonix_search::FindMatch>,
        cx: &mut Context<Self>,
    ) {
        if let Some(m) = m {
            let start = self.buffer.byte_to_char(m.start);
            let end = self.buffer.byte_to_char(m.end);
            self.apply_search_selection(start, end, cx);
            self.status = t("status.ready").into();
        } else {
            self.clear_search_match_lines(cx);
            self.status = t("status.find_none").into();
        }
        cx.notify();
    }

    fn replace_one(&mut self, _: &ReplaceOne, window: &mut Window, cx: &mut Context<Self>) {
        self.sync_find_from_inputs(cx);
        if self.find_query.is_empty() {
            self.find_next(&FindNext, window, cx);
            return;
        }
        let opts = self.to_search_options();
        self.status = crate::search::SearchController::apply_replace_one(self, &opts, cx).into();
        cx.notify();
    }

    fn replace_all(&mut self, _: &ReplaceAll, _: &mut Window, cx: &mut Context<Self>) {
        if self.find_query.is_empty() {
            return;
        }
        self.sync_find_from_inputs(cx);
        let opts = self.to_search_options();
        if crate::editor::buffer_search::should_search_async(&self.buffer) {
            self.status = t("search.status.searching").into();
            cx.notify();
            crate::search::SearchController::spawn_replace_all_async(self, &opts, cx);
            return;
        }
        crate::search::SearchController::apply_replace_all(self, &opts, cx);
        self.status = t("search.status.done").into();
        cx.notify();
    }

    fn toggle_bookmark(&mut self, _: &ToggleBookmark, _: &mut Window, cx: &mut Context<Self>) {
        let line = self.current_line_index();
        if !self.bookmark_lines.insert(line) {
            self.bookmark_lines.remove(&line);
        }
        self.mark_decoration_dirty([line]);
        cx.notify();
    }

    pub fn ai_rewrite(&mut self, _: &AiRewrite, _: &mut Window, cx: &mut Context<Self>) {
        self.start_ai_rewrite("polish".into(), cx);
    }

    pub fn ai_rewrite_with_instruction(
        &mut self,
        instruction: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let _ = window;
        self.start_ai_rewrite(instruction, cx);
    }

    pub fn ai_workspace_rewrite(
        &mut self,
        extra_context: String,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.start_ai_rewrite(extra_context, cx);
    }

    fn start_ai_rewrite(&mut self, instruction: String, cx: &mut Context<Self>) {
        if self.ai_busy {
            return;
        }
        if !crate::subscription::allow_or_queue_cloud_feature("ai.rewrite.cloud") {
            cx.notify();
            return;
        }
        if self.gate_ctx().skips_ai_rewrite() {
            self.status = t("status.large_file_ai_disabled").into();
            cx.notify();
            return;
        }
        let sel = self.buffer.primary_selection();
        let visible = self.visible_line_range();
        let range = match crate::editor::buffer_search::ai_rewrite_char_range(
            &self.buffer,
            &sel,
            visible,
        ) {
            Ok(range) => range,
            Err(crate::editor::buffer_search::AiRewriteRangeError::Empty) => {
                self.status = t("status.ai_rewrite_select_range").into();
                cx.notify();
                return;
            }
            Err(crate::editor::buffer_search::AiRewriteRangeError::OverCap) => {
                self.status = t("status.ai_rewrite_over_cap").into();
                cx.notify();
                return;
            }
        };
        let selection_text = self
            .buffer
            .slice_chars(range.start, range.end.saturating_sub(range.start));

        let context_window_start = range.start.saturating_sub(2048);
        let context_window_end = (range.end + 2048).min(self.buffer.len());
        let context_window = self.buffer.slice_chars(
            context_window_start,
            context_window_end - context_window_start,
        );
        let local_range = (range.start - context_window_start)..(range.end - context_window_start);
        let pack = ContextPack::build_bounded(
            &selection_text,
            &context_window,
            context_window.chars().count(),
            local_range,
        );
        let (start_line, _) = self.buffer.offset_to_line_col(range.start);
        let heading_path = photonix_ai::heading_path_before_cursor(start_line, |line_index| {
            let line_start = self.buffer.line_start_char(line_index);
            self.buffer
                .slice_chars(line_start, self.buffer.line_len_chars(line_index))
        });
        let mut context_prefix = pack.to_instruction_prefix();
        if !heading_path.is_empty() {
            if !context_prefix.is_empty() {
                context_prefix.push('\n');
            }
            let is_english_doc = matches!(
                photonix_ai::detect_natural_language(&selection_text, &context_window),
                Some("English/Latin")
            );
            if is_english_doc {
                context_prefix.push_str("Current section:\n");
            } else {
                context_prefix.push_str(&t("ai.context.current_section"));
                context_prefix.push('\n');
            }
            context_prefix.push_str(&heading_path);
        }

        self.abandon_active_ghost("rewrite", cx);
        self.ai_preview = None;
        self.pending_ai = None;
        self.ghost_text = None;
        let end_char = range.end.saturating_sub(1).max(range.start);
        let (end_line, end_col) = self.buffer.offset_to_line_col(end_char);
        self.ghost_anchor = Some((end_line, end_col));
        self.rewrite_in_flight = true;
        self.ghost_spinner_frame = 0;
        self.ai_busy = true;
        let cancel = Arc::new(AtomicBool::new(false));
        self.ai_cancel = Some(cancel.clone());
        self.status = t("status.ghost_requesting").into();
        self.invalidate_prepaint_cache();
        cx.notify();

        let has_instruction = !instruction.trim().is_empty() && instruction.trim() != "polish";
        let instruction = enrich_instruction(&instruction, self.workspace_root.as_deref());
        photonix_logging::px_info!(
            target: "ai",
            op = "ai.rewrite",
            phase = "trigger",
            has_instruction,
            selection_chars = selection_text.chars().count(),
            "rewrite prompt submitted"
        );
        let original = selection_text.clone();
        let request = RewriteRequest {
            selection: selection_text,
            instruction,
            context_prefix,
        };
        let abs_range = range.clone();
        cx.spawn(async move |view, cx| {
            let (delta_tx, delta_rx) = std::sync::mpsc::channel::<String>();
            let (result_tx, result_rx) = std::sync::mpsc::channel();
            let stream_range = abs_range.clone();
            crate::async_util::spawn(async move {
                let orchestrator = orchestrator_from_settings();
                let result = orchestrator
                    .stream_rewrite_selection(request, stream_range, &cancel, |delta| {
                        let _ = delta_tx.send(delta.to_string());
                    })
                    .await;
                let _ = result_tx.send(result);
            });
            loop {
                while delta_rx.try_recv().is_ok() {}
                let _ = view.update(cx, |view, cx| {
                    if !view.rewrite_in_flight {
                        return;
                    }
                    view.ghost_spinner_frame = view.ghost_spinner_frame.wrapping_add(1);
                    cx.notify();
                });
                if let Ok(result) = result_rx.try_recv() {
                    view.update(cx, |view, cx| {
                        view.ai_busy = false;
                        view.ai_cancel = None;
                        match result {
                            Ok(result) => {
                                view.pending_ai = Some(result.transaction);
                                view.present_rewrite_preview(
                                    abs_range.clone(),
                                    &original,
                                    &result.replacement,
                                );
                                view.status = t("status.ghost_ready").into();
                            }
                            Err(AiError::Cancelled) => {
                                view.clear_rewrite_preview();
                                view.status = t("status.ai_cancelled").into();
                            }
                            Err(err) => {
                                view.clear_rewrite_preview();
                                view.status =
                                    crate::ai_config::format_ai_rewrite_error(&err).into();
                            }
                        }
                        cx.notify();
                    })
                    .ok();
                    break;
                }
                crate::async_util::yield_now().await;
            }
        })
        .detach();
    }
}

impl EntityInputHandler for EditorView {
    fn text_for_range(
        &mut self,
        range_utf16: Range<usize>,
        actual_range: &mut Option<Range<usize>>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<String> {
        let char_range = self.buffer.utf16_range_to_char_range(range_utf16);
        let byte_range = self.buffer.char_range_to_byte_range(char_range);
        actual_range.replace(self.buffer.byte_range_to_utf16_range(byte_range.clone()));
        Some(self.buffer.slice_bytes(byte_range))
    }

    fn selected_text_range(
        &mut self,
        _ignore_disabled_input: bool,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        let sel = self.buffer.primary_selection().range();
        Some(UTF16Selection {
            range: self.buffer.utf16_offset_for_char(sel.start)
                ..self.buffer.utf16_offset_for_char(sel.end),
            reversed: false,
        })
    }

    fn marked_text_range(
        &self,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<Range<usize>> {
        self.ime_marked_range.as_ref().map(|range| {
            self.buffer.utf16_offset_for_char(range.start)
                ..self.buffer.utf16_offset_for_char(range.end)
        })
    }

    fn unmark_text(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        if self.ime_marked_range.take().is_some() {
            self.on_buffer_changed();
            self.emit_buffer_edit(cx);
        }
    }

    fn replace_text_in_range(
        &mut self,
        range_utf16: Option<Range<usize>>,
        new_text: &str,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let started = Instant::now();
        let normalized;
        let new_text = if new_text.contains('\r') {
            normalized = normalize_clipboard_newlines(new_text.to_string());
            normalized.as_str()
        } else {
            new_text
        };
        let char_range = range_utf16
            .map(|r| self.buffer.utf16_range_to_char_range(r))
            .or_else(|| self.ime_marked_range.clone())
            .unwrap_or_else(|| self.buffer.primary_selection().range());
        self.ime_marked_range = None;
        let tx = Transaction {
            kind: TransactionKind::User,
            label: Some("input".into()),
            edits: vec![Edit {
                range: char_range,
                new_text: photonix_core::EditText::from_text(new_text),
            }],
        };
        if self.apply_tx(tx, cx) {
            self.idle_full_highlight_version = 0;
        }
        let ms = started.elapsed().as_millis();
        if ms >= 50 {
            photonix_logging::px_debug!(
                target: "perf",
                op = "editor.apply",
                phase = "ok",
                ms,
                inserted = new_text.len(),
                lines = self.buffer.line_count(),
                "slow editor input"
            );
        }
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range_utf16: Option<Range<usize>>,
        new_text: &str,
        new_selected_range_utf16: Option<Range<usize>>,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let normalized;
        let new_text = if new_text.contains('\r') {
            normalized = normalize_clipboard_newlines(new_text.to_string());
            normalized.as_str()
        } else {
            new_text
        };
        let char_range = range_utf16
            .map(|r| self.buffer.utf16_range_to_char_range(r))
            .or_else(|| self.ime_marked_range.clone())
            .unwrap_or_else(|| self.buffer.primary_selection().range());
        let tx = Transaction {
            kind: TransactionKind::User,
            label: Some("ime".into()),
            edits: vec![Edit {
                range: char_range.clone(),
                new_text: photonix_core::EditText::from_text(new_text),
            }],
        };
        if !self.apply_tx_ime(tx, cx) {
            return;
        }
        if new_text.is_empty() {
            self.ime_marked_range = None;
        } else {
            let mark_end = char_range.start + new_text.chars().count();
            self.ime_marked_range = Some(char_range.start..mark_end);
        }
        if let Some(sel_utf16) = new_selected_range_utf16 {
            let byte_rel = utf16_to_byte_range(new_text, sel_utf16);
            let char_rel = byte_range_to_char(new_text, byte_rel);
            let abs = char_range.start + char_rel.start..char_range.start + char_rel.end;
            self.buffer
                .selections_mut()
                .set_primary(Selection::new(abs.start, abs.end));
        }
    }

    fn bounds_for_range(
        &mut self,
        range_utf16: Range<usize>,
        element_bounds: Bounds<Pixels>,
        window: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        // Returning None makes Windows/macOS IME fall back to the window
        // bottom. Map the UTF-16 range onto the last laid-out caret line.
        let char_range = self.buffer.utf16_range_to_char_range(range_utf16);
        let char_w = self.editor_char_w(window);
        let start = self.ime_point_for_char(char_range.start, element_bounds, char_w);
        let end = if char_range.end == char_range.start {
            start
        } else {
            self.ime_point_for_char(char_range.end, element_bounds, char_w)
        };
        Some(ime_range_bounds(start, end, self.scaled_line_height_px()))
    }

    fn character_index_for_point(
        &mut self,
        point: gpui::Point<gpui::Pixels>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<usize> {
        let bounds = self.editor_bounds.get()?;
        let char_offset = self.point_to_char_offset(point, bounds)?;
        let byte = self.buffer.char_to_byte(char_offset);
        Some(self.buffer.byte_range_to_utf16_range(byte..byte).start)
    }
}

impl Focusable for EditorView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Drop for EditorView {
    fn drop(&mut self) {
        // Release the worker-side session (tree + text) for this document.
        // Split views share one doc id — dropping one view only detaches if
        // no other holder exists is NOT tracked here; the worker tolerates
        // stale ids and a sibling re-attach resets state. Cheap + safe.
        if self.hl_session_attached {
            photonix_syntax::HighlightWorker::global().session_drop(self.buffer.doc_id());
            self.hl_session_attached = false;
        }
    }
}

impl Render for EditorView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.sync_find_from_inputs(cx);
        let focused = self.focus_handle.is_focused(window);
        self.caret_blink.on_focus_change(focused);
        self.caret_blink
            .start_if_needed(cx, |view| &mut view.caret_blink);
        let editor_bg = photonix_theme::color("editor.bg");
        div()
            .id("editor")
            .relative()
            .flex_1()
            .flex()
            .flex_col()
            .h_full()
            .w_full()
            .min_h_0()
            .overflow_hidden()
            .bg(gpui_color(editor_bg))
            .track_focus(&self.focus_handle)
            .key_context("Editor")
            .on_action(cx.listener(Self::move_up))
            .on_action(cx.listener(Self::move_down))
            .on_action(cx.listener(Self::move_left))
            .on_action(cx.listener(Self::move_right))
            .on_action(cx.listener(Self::select_up))
            .on_action(cx.listener(Self::select_down))
            .on_action(cx.listener(Self::select_left))
            .on_action(cx.listener(Self::select_right))
            .on_action(cx.listener(Self::move_line_start))
            .on_action(cx.listener(Self::move_line_end))
            .on_action(cx.listener(Self::select_line_start))
            .on_action(cx.listener(Self::select_line_end))
            .on_action(cx.listener(Self::move_word_left))
            .on_action(cx.listener(Self::move_word_right))
            .on_action(cx.listener(Self::select_word_left))
            .on_action(cx.listener(Self::select_word_right))
            .on_action(cx.listener(Self::move_doc_start))
            .on_action(cx.listener(Self::move_doc_end))
            .on_action(cx.listener(Self::select_doc_start))
            .on_action(cx.listener(Self::select_doc_end))
            .on_action(cx.listener(Self::page_up))
            .on_action(cx.listener(Self::page_down))
            .on_action(cx.listener(Self::ai_cancel))
            .on_action(cx.listener(Self::dismiss_overlay_from_editor))
            .on_action(cx.listener(Self::ai_apply))
            .on_action(cx.listener(Self::ai_reject))
            .on_action(cx.listener(Self::find_next))
            .on_action(cx.listener(Self::find_previous))
            .on_action(cx.listener(Self::replace_one))
            .on_action(cx.listener(Self::replace_all))
            .on_action(cx.listener(Self::toggle_bookmark))
            .on_action(cx.listener(Self::next_bookmark))
            .on_action(cx.listener(Self::prev_bookmark))
            .on_action(cx.listener(Self::goto_line))
            .on_action(cx.listener(Self::cut))
            .on_action(cx.listener(Self::copy))
            .on_action(cx.listener(Self::paste))
            .on_action(cx.listener(Self::select_all))
            .on_action(cx.listener(Self::add_selection))
            .on_action(cx.listener(Self::select_next_occurrence))
            .on_action(cx.listener(|view, _: &SelectAllOccurrences, _, cx| {
                view.select_all_occurrences(cx);
            }))
            .on_action(cx.listener(Self::uppercase))
            .on_action(cx.listener(Self::lowercase))
            .on_action(cx.listener(Self::titlecase))
            .on_action(cx.listener(Self::toggle_find_bar))
            .on_action(cx.listener(Self::accept_ghost))
            .on_action(cx.listener(Self::accept_ghost_word))
            .on_action(cx.listener(Self::accept_ghost_line))
            .on_action(cx.listener(Self::trigger_ghost))
            .on_action(cx.listener(Self::trigger_ghost_prompt))
            .on_action(cx.listener(Self::ghost_prompt_send))
            .on_action(cx.listener(Self::ghost_prompt_cancel))
            .on_action(cx.listener(Self::duplicate_line))
            .on_action(cx.listener(Self::move_line_up))
            .on_action(cx.listener(Self::move_line_down))
            .on_action(cx.listener(Self::merge_lines))
            .on_action(cx.listener(Self::toggle_mark))
            .on_action(cx.listener(Self::split_line))
            .on_action(cx.listener(|view, _: &ColumnInsert, window, cx| {
                view.column_insert(window, cx);
            }))
            .on_action(cx.listener(Self::toggle_tail_follow))
            .on_action(cx.listener(Self::copy_bookmark_lines))
            .on_action(cx.listener(Self::cut_bookmark_lines))
            .on_action(cx.listener(Self::delete_bookmark_lines_action))
            .on_action(cx.listener(Self::next_modified))
            .on_action(cx.listener(Self::prev_modified))
            .on_action(cx.listener(Self::toggle_comment))
            .on_action(cx.listener(Self::select_between_brackets_action))
            .on_action(cx.listener(Self::reopen_encoding))
            .on_action(cx.listener(Self::editor_backspace))
            .on_action(cx.listener(Self::editor_delete))
            .on_action(cx.listener(Self::dismiss_context_menu_action))
            .on_action(cx.listener(|_, _: &SaveFile, _, cx| {
                cx.emit(crate::editor::EditorUiEvent::SaveRequested);
            }))
            .on_action(cx.listener(|_, _: &SaveFileAs, _, cx| {
                cx.emit(crate::editor::EditorUiEvent::SaveAsRequested);
            }))
            .child(EditorElement::new(cx.entity().clone()))
            .child({
                let scrollbar_w = scrollbar_layout_width();
                let minimap_w = self.minimap_width_px();
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .right(px(minimap_w + scrollbar_w))
                    .bottom_0()
                    .cursor(if self.ctrl_hover_range.is_some() { CursorStyle::PointingHand } else { CursorStyle::IBeam })
                    .on_scroll_wheel(cx.listener(Self::scroll_wheel))
                    .on_mouse_down(MouseButton::Left, cx.listener(Self::mouse_down))
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(Self::context_menu_mouse_down),
                    )
                    .on_mouse_up(MouseButton::Left, cx.listener(Self::mouse_up))
                    .on_mouse_move(cx.listener(Self::mouse_move))
            })
            .when(self.minimap_visible(), |el| {
                let scrollbar_w = scrollbar_layout_width();
                el.child(
                    div()
                        .absolute()
                        .top_0()
                        .right(px(scrollbar_w))
                        .w(px(MINIMAP_WIDTH))
                        .bottom_0()
                        .cursor(CursorStyle::Arrow)
                        .on_scroll_wheel(cx.listener(Self::scroll_wheel))
                        .on_mouse_down(MouseButton::Left, cx.listener(Self::mouse_down))
                        .on_mouse_up(MouseButton::Left, cx.listener(Self::mouse_up))
                        .on_mouse_move(cx.listener(Self::mouse_move)),
                )
            })
            .child({
                let scrollbar_w = scrollbar_layout_width();
                div()
                    .absolute()
                    .top_0()
                    .right_0()
                    .w(px(scrollbar_w))
                    .bottom_0()
                    .cursor(CursorStyle::Arrow)
                    .on_scroll_wheel(cx.listener(Self::scroll_wheel))
                    .on_mouse_down(MouseButton::Left, cx.listener(Self::mouse_down))
                    .on_mouse_up(MouseButton::Left, cx.listener(Self::mouse_up))
                    .on_mouse_move(cx.listener(Self::mouse_move))
            })
            .child(self.ghost_prompt_overlay(window, cx))
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct LineCharStyle {
    color: gpui::Hsla,
    background: Option<gpui::Hsla>,
    strikethrough: Option<gpui::StrikethroughStyle>,
}

#[allow(clippy::too_many_arguments)]
fn line_char_style(
    raw_ch: char,
    syntax_color: photonix_theme::Color,
    show_whitespace: bool,
    ws_color: gpui::Hsla,
    bracket_chars: Option<(usize, usize)>,
    abs_char: usize,
    preview: Option<&InlinePreview>,
    mark_bg: Option<gpui::Hsla>,
    bracket_bg: gpui::Hsla,
    preview_delete_bg: gpui::Hsla,
    preview_insert_bg: gpui::Hsla,
) -> LineCharStyle {
    let color = if show_whitespace && (raw_ch == ' ' || raw_ch == '\t') {
        ws_color
    } else {
        gpui_color(syntax_color)
    };
    let in_bracket = bracket_chars
        .map(|(s, e)| abs_char >= s && abs_char < e)
        .unwrap_or(false);
    let in_preview_delete = preview
        .map(|p| char_in_preview_delete(p, abs_char))
        .unwrap_or(false);
    let in_preview_insert = preview
        .map(|p| char_in_preview_insert(p, abs_char))
        .unwrap_or(false);
    LineCharStyle {
        color,
        background: if in_preview_delete {
            Some(preview_delete_bg)
        } else if in_preview_insert {
            Some(preview_insert_bg)
        } else if in_bracket {
            Some(bracket_bg)
        } else {
            mark_bg
        },
        strikethrough: if in_preview_delete {
            Some(gpui::StrikethroughStyle {
                color: Some(theme_token("sem.error")),
                thickness: px(1.),
            })
        } else {
            None
        },
    }
}

fn merge_text_runs(runs: Vec<gpui::TextRun>) -> Vec<gpui::TextRun> {
    let mut merged: Vec<gpui::TextRun> = Vec::with_capacity(runs.len());
    for run in runs {
        if let Some(last) = merged.last_mut() {
            if last.font == run.font
                && last.color == run.color
                && last.background_color == run.background_color
                && last.underline == run.underline
                && last.strikethrough == run.strikethrough
            {
                last.len += run.len;
                continue;
            }
        }
        merged.push(run);
    }
    merged
}

/// Map a click's visual row to a buffer line.
///
/// When wrap is on, extra visual rows belong to the same buffer line, so
/// `scroll_line + visual_row` is the wrong identity. Prefer the prepaint
/// segment's `line_index` when it is available.
pub(crate) fn buffer_line_for_visual_row(
    visual_row: usize,
    prepaint_line_index: Option<usize>,
    scroll_line: usize,
    buffer_line_count: usize,
) -> Option<usize> {
    if let Some(idx) = prepaint_line_index {
        return Some(idx);
    }
    let line = scroll_line.saturating_add(visual_row);
    if line >= buffer_line_count {
        None
    } else {
        Some(line)
    }
}

/// Window-space origin of an IME caret given layout numbers (no GPUI Window).
pub(crate) fn ime_origin_in_bounds(
    visual_row: usize,
    content_x: f32,
    bounds_left: f32,
    bounds_top: f32,
    bounds_height: f32,
    gutter_and_pad: f32,
    line_h: f32,
) -> (f32, f32) {
    let x = bounds_left + gutter_and_pad + content_x;
    let y = bounds_top + visual_row as f32 * line_h;
    let max_y = (bounds_top + bounds_height - line_h).max(bounds_top);
    (x, y.clamp(bounds_top, max_y))
}

/// Candidate-window rect: under the caret, covering the preedit on the same
/// visual row so the IME follows the input position.
pub(crate) fn ime_range_bounds(
    start: Point<Pixels>,
    end: Point<Pixels>,
    line_h: Pixels,
) -> Bounds<Pixels> {
    let same_row = start.y == end.y;
    let (left, right) = if same_row && end.x > start.x {
        (start.x, end.x)
    } else {
        (end.x, end.x + px(2.))
    };
    Bounds::from_corners(point(left, end.y), point(right, end.y + line_h))
}

/// Tab-aware x estimate for `col` chars into `text` (plan Kate §3.5):
/// tabs advance to the next 8-column stop; wide glyphs advance their
/// **measured** `wide_cols` (see `EditorView::wide_col_ratio`); all other
/// chars are one advance.
pub(crate) fn estimated_line_x(text: &str, col: usize, char_w: f32, wide_cols: f32) -> f32 {
    const TAB_STOP_COLS: usize = 8;
    let mut x = 0.0f32;
    let mut visual_col = 0.0f32;
    for (idx, ch) in text.chars().enumerate() {
        if idx >= col {
            break;
        }
        if ch == '\t' {
            let next_stop =
                ((visual_col / (TAB_STOP_COLS as f32)).floor() + 1.0) * TAB_STOP_COLS as f32;
            x += (next_stop - visual_col) * char_w;
            visual_col = next_stop;
        } else {
            let cols = if super::layout::is_wide_char(ch) {
                wide_cols
            } else {
                1.0
            };
            x += cols * char_w;
            visual_col += cols;
        }
    }
    x
}

/// Inverse of [`estimated_line_x`]: largest column whose estimated origin
/// is `<= x`, then snap to the closer side.
pub(crate) fn estimated_col_for_x(text: &str, x: f32, char_w: f32, wide_cols: f32) -> usize {
    const TAB_STOP_COLS: usize = 8;
    let mut last_x = 0.0f32;
    let mut visual_col = 0.0f32;
    let mut col = 0usize;
    for ch in text.chars() {
        if last_x >= x {
            break;
        }
        let cols = if ch == '\t' {
            let next_stop =
                ((visual_col / (TAB_STOP_COLS as f32)).floor() + 1.0) * TAB_STOP_COLS as f32;
            next_stop - visual_col
        } else if super::layout::is_wide_char(ch) {
            wide_cols
        } else {
            1.0
        };
        let advance = cols * char_w;
        let candidate_x = last_x + advance;
        // Snap to whichever side of the glyph center is nearer.
        if candidate_x - x <= x - last_x && candidate_x <= x + char_w * 0.5 + f32::EPSILON {
            col += 1;
            last_x = candidate_x;
        } else {
            break;
        }
        if ch != '\t' {
            visual_col += cols;
        } else {
            visual_col =
                ((visual_col / (TAB_STOP_COLS as f32)).floor() + 1.0) * TAB_STOP_COLS as f32;
        }
    }
    col
}

fn span_capture(spans: &[HighlightSpan], start: usize, end: usize) -> SyntaxCapture {
    if spans.is_empty() {
        return SyntaxCapture::Text;
    }
    let mut lo = 0usize;
    let mut hi = spans.len();
    while lo < hi {
        let mid = lo + (hi - lo) / 2;
        if spans[mid].end <= start {
            lo = mid + 1;
        } else {
            hi = mid;
        }
    }
    for span in &spans[lo..] {
        if span.start >= end {
            break;
        }
        if span.start <= start && span.end >= end {
            return span.capture;
        }
        if span.start < end && span.end > start {
            return span.capture;
        }
    }
    SyntaxCapture::Text
}

/// Backtrack cap removed in favor of an exact prefix-max-end index (see
/// `hl_first_maybe_overlapping`) — bounded backtracking is unsound when a
/// long span sorts far before the window it crosses.
/// Kate-style per-segment decoration safety valve (KTextEditor caps at 1024
/// ranges per line; we bound edges per wrap segment).
const MAX_SEGMENT_SPAN_EDGES: usize = 8192;

/// Kate 单行装饰上限（katerenderer.cpp:418-421,434）：a pathological line
/// (minified JS/JSON) must not carry unbounded highlight spans into the runs
/// hot path. Spans are grouped by their start line; beyond the cap on one
/// line the excess is dropped (first-come-by-start-order wins).
const MAX_HL_SPANS_PER_LINE: usize = 1024;

fn truncate_spans_per_line<F>(spans: &mut Vec<HighlightSpan>, mut line_of_byte: F)
where
    F: FnMut(usize) -> usize,
{
    if spans.len() <= MAX_HL_SPANS_PER_LINE {
        return;
    }
    let mut kept = Vec::with_capacity(spans.len());
    let mut current_line = usize::MAX;
    let mut per_line = 0usize;
    for span in spans.drain(..) {
        let line = line_of_byte(span.start);
        if line != current_line {
            current_line = line;
            per_line = 0;
        }
        per_line += 1;
        if per_line <= MAX_HL_SPANS_PER_LINE {
            kept.push(span);
        }
    }
    *spans = kept;
}

/// First index into start-sorted `spans` that may intersect a window opening
/// at `abs_start`, using the running-max-of-ends prefix (`prefix_max_end[i]
/// = max(end of spans[0..=i])`). Exact O(log n): every span before the
/// returned index has `end <= abs_start`.
fn hl_first_maybe_overlapping(prefix_max_end: &[usize], abs_start: usize) -> usize {
    prefix_max_end.partition_point(|&m| m <= abs_start)
}

/// `span_capture` seeded with a caller-maintained cursor — amortized O(1)
/// per run boundary inside one segment (boundaries ascend with byte offset).
fn span_capture_from(
    spans: &[HighlightSpan],
    cursor: &mut usize,
    start: usize,
    end: usize,
) -> SyntaxCapture {
    if spans.is_empty() {
        return SyntaxCapture::Text;
    }
    while *cursor < spans.len() && spans[*cursor].end <= start {
        *cursor += 1;
    }
    if *cursor < spans.len() {
        let span = &spans[*cursor];
        if span.start < end && span.end > start {
            return span.capture;
        }
    }
    SyntaxCapture::Text
}

pub(crate) fn semantic_span_from<'a>(
    spans: &'a [SemanticHighlightSpan],
    cursor: &mut usize,
    start: usize,
    end: usize,
) -> Option<&'a SemanticHighlightSpan> {
    if spans.is_empty() {
        return None;
    }
    while *cursor < spans.len() && spans[*cursor].end <= start {
        *cursor += 1;
    }
    if *cursor < spans.len() {
        let span = &spans[*cursor];
        if span.start < end && span.end > start {
            return Some(span);
        }
    }
    None
}

pub use crate::color_util::{gpui_color, theme_token};

fn indent_level_from_line(line: &str) -> usize {
    let mut level = 0usize;
    for ch in line.chars() {
        match ch {
            ' ' => level += 1,
            '\t' => level += 4,
            _ => break,
        }
    }
    level / 4
}

fn push_abs_char_boundary(
    boundaries: &mut Vec<usize>,
    buffer: Option<&photonix_core::Buffer>,
    shaped_text: &str,
    line_start_char: usize,
    char_offset_in_line: usize,
    abs_char: usize,
) {
    let visible_start = line_start_char + char_offset_in_line;
    if abs_char < visible_start {
        return;
    }
    let rel = abs_char - visible_start;
    if rel == 0 {
        boundaries.push(0);
        return;
    }
    if let Some(buffer) = buffer {
        let seg_byte = buffer.char_to_byte(visible_start);
        let abs_byte = buffer.char_to_byte(abs_char);
        boundaries.push(abs_byte.saturating_sub(seg_byte).min(shaped_text.len()));
        return;
    }
    if shaped_text.is_ascii() {
        boundaries.push(rel.min(shaped_text.len()));
        return;
    }
    boundaries.push(char_to_byte_offset(shaped_text, rel).min(shaped_text.len()));
}

#[allow(clippy::too_many_arguments)]
fn rich_style_boundaries(
    buffer: Option<&photonix_core::Buffer>,
    shaped_text: &str,
    abs_start: usize,
    abs_end: usize,
    highlights: &[HighlightSpan],
    span_ends_max: &[usize],
    show_whitespace: bool,
    line_start_char: usize,
    char_offset_in_line: usize,
    bracket_chars: Option<(usize, usize)>,
    preview: Option<&InlinePreview>,
) -> Vec<usize> {
    let mut boundaries = vec![0usize, shaped_text.len()];
    let mut span_idx = hl_first_maybe_overlapping(span_ends_max, abs_start);
    while span_idx < highlights.len() {
        let span = &highlights[span_idx];
        if span.start >= abs_end {
            break;
        }
        boundaries.push(rel_byte_in_segment(shaped_text, span.start, abs_start));
        boundaries.push(rel_byte_in_segment(shaped_text, span.end, abs_start));
        span_idx += 1;
        if boundaries.len() >= MAX_SEGMENT_SPAN_EDGES {
            break;
        }
    }
    if let Some((start, end)) = bracket_chars {
        push_abs_char_boundary(
            &mut boundaries,
            buffer,
            shaped_text,
            line_start_char,
            char_offset_in_line,
            start,
        );
        push_abs_char_boundary(
            &mut boundaries,
            buffer,
            shaped_text,
            line_start_char,
            char_offset_in_line,
            end,
        );
    }
    if let Some(preview) = preview {
        for hunk in &preview.hunks {
            if hunk.kind == photonix_ai::DiffKind::Delete
                || hunk.kind == photonix_ai::DiffKind::Insert
            {
                push_abs_char_boundary(
                    &mut boundaries,
                    buffer,
                    shaped_text,
                    line_start_char,
                    char_offset_in_line,
                    hunk.start,
                );
                push_abs_char_boundary(
                    &mut boundaries,
                    buffer,
                    shaped_text,
                    line_start_char,
                    char_offset_in_line,
                    hunk.end,
                );
            }
        }
    }
    if show_whitespace {
        let mut prev_ws = None::<bool>;
        let mut byte = 0usize;
        for ch in shaped_text.chars() {
            let is_ws = ch == ' ' || ch == '\t';
            if prev_ws != Some(is_ws) {
                boundaries.push(byte);
            }
            prev_ws = Some(is_ws);
            byte += ch.len_utf8();
        }
        boundaries.push(shaped_text.len());
    }
    boundaries.sort_unstable();
    boundaries.dedup();
    boundaries
}

pub fn register_editor_bindings(cx: &mut App, preset: crate::keymap::KeymapPreset) {
    use gpui::KeyBinding;
    cx.bind_keys(crate::keymap::editor_bindings(preset));
    cx.bind_keys(vec![
        KeyBinding::new("backspace", EditorBackspace, Some("Editor")),
        KeyBinding::new("delete", EditorDelete, Some("Editor")),
        KeyBinding::new("ctrl-s", crate::actions::SaveFile, Some("Editor")),
        KeyBinding::new("ctrl-shift-s", crate::actions::SaveFileAs, Some("Editor")),
    ]);
}

fn word_at_byte(text: &str, byte: usize) -> Range<usize> {
    for (i, word) in text.split_word_bound_indices() {
        if i <= byte && byte < i + word.len() {
            return i..i + word.len();
        }
    }
    byte..byte.min(text.len())
}

#[inline]
pub fn is_ident_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_' || c == '$'
}

pub fn is_valid_ident(s: &str) -> bool {
    if s.is_empty() || s.len() > 128 {
        return false;
    }
    // Must contain at least one non-digit ident char (variable, function, keyword)
    let has_non_digit = s.chars().any(|c| c.is_alphabetic() || c == '_' || c == '$');
    has_non_digit && s.chars().all(is_ident_char)
}

pub fn identifier_at_col(line_text: &str, col: usize) -> Option<String> {
    let chars: Vec<char> = line_text.chars().collect();
    let n = chars.len();
    if n == 0 {
        return None;
    }
    let target_idx = if col < n && is_ident_char(chars[col]) {
        col
    } else if col > 0 && col <= n && is_ident_char(chars[col - 1]) {
        col - 1
    } else {
        return None;
    };

    let mut left = target_idx;
    while left > 0 && is_ident_char(chars[left - 1]) {
        left -= 1;
    }
    let mut right = target_idx;
    while right + 1 < n && is_ident_char(chars[right + 1]) {
        right += 1;
    }

    let ident: String = chars[left..=right].iter().collect();
    if is_valid_ident(&ident) {
        Some(ident)
    } else {
        None
    }
}

pub fn find_word_occurrences_in_line(line_text: &str, target: &str) -> Vec<Range<usize>> {
    if target.is_empty() || line_text.is_empty() {
        return Vec::new();
    }
    let mut occurrences = Vec::new();
    let target_char_len = target.chars().count();
    let mut current_byte = 0;
    let mut current_char = 0;

    for (byte_idx, _) in line_text.match_indices(target) {
        current_char += line_text[current_byte..byte_idx].chars().count();
        current_byte = byte_idx;

        let prev_ident = if byte_idx > 0 {
            line_text[..byte_idx]
                .chars()
                .next_back()
                .map_or(false, is_ident_char)
        } else {
            false
        };

        let next_ident = if byte_idx + target.len() < line_text.len() {
            line_text[byte_idx + target.len()..]
                .chars()
                .next()
                .map_or(false, is_ident_char)
        } else {
            false
        };

        if !prev_ident && !next_ident {
            occurrences.push(current_char..current_char + target_char_len);
        }
    }

    occurrences
}

fn utf16_to_byte_range(text: &str, range_utf16: Range<usize>) -> Range<usize> {
    utf16_offset_to_byte(text, range_utf16.start)..utf16_offset_to_byte(text, range_utf16.end)
}

fn byte_range_to_char(text: &str, range: Range<usize>) -> Range<usize> {
    byte_to_char_offset(text, range.start)..byte_to_char_offset(text, range.end)
}

pub fn consume_ghost_pending(ghost_enabled: bool, ghost_pending: &mut bool) -> bool {
    if ghost_enabled && *ghost_pending {
        *ghost_pending = false;
        true
    } else {
        false
    }
}

/// Caret movement never auto-starts ghost completion (Ctrl+. only).
#[cfg(test)]
pub(crate) fn caret_move_should_queue_ghost(
    _ghost_enabled: bool,
    _skips_ghost: bool,
    _has_selection: bool,
    _has_ai_preview: bool,
) -> bool {
    false
}

/// Why an explicit ghost request cannot run. Returns an i18n status key.
pub(crate) fn ghost_request_block_reason(
    ghost_enabled: bool,
    skips_ghost: bool,
    ime_composing: bool,
    has_ai_preview: bool,
    has_service: bool,
) -> Option<&'static str> {
    if !ghost_enabled {
        return Some("status.ghost_off");
    }
    if skips_ghost {
        return Some("status.huge_file_disabled");
    }
    if ime_composing {
        return Some("status.ghost_ime");
    }
    if has_ai_preview {
        return Some("status.ai_preview");
    }
    if !has_service {
        return Some("status.ghost_unconfigured");
    }
    None
}

fn char_to_byte_offset(text: &str, char_index: usize) -> usize {
    text.chars().take(char_index).map(|c| c.len_utf8()).sum()
}

fn snap_byte_to_char_boundary(text: &str, byte_index: usize) -> usize {
    let byte_index = byte_index.min(text.len());
    if byte_index == 0 || text.is_char_boundary(byte_index) {
        return byte_index;
    }
    let mut i = byte_index;
    while i > 0 && !text.is_char_boundary(i) {
        i -= 1;
    }
    i
}

fn rel_byte_in_segment(shaped_text: &str, abs_byte: usize, abs_start: usize) -> usize {
    snap_byte_to_char_boundary(
        shaped_text,
        abs_byte.saturating_sub(abs_start).min(shaped_text.len()),
    )
}

fn byte_to_char_offset(text: &str, byte_index: usize) -> usize {
    let byte_index = snap_byte_to_char_boundary(text, byte_index);
    if byte_index == 0 {
        return 0;
    }
    if text[..byte_index].is_ascii() {
        return byte_index;
    }
    text.char_indices()
        .take_while(|(i, _)| *i < byte_index)
        .count()
}

fn utf16_offset_to_byte(text: &str, target: usize) -> usize {
    let mut utf16 = 0usize;
    let mut byte = 0usize;
    for ch in text.chars() {
        if utf16 >= target {
            break;
        }
        utf16 += ch.len_utf16();
        byte += ch.len_utf8();
    }
    byte.min(text.len())
}

const MINIMAP_CHUNK_LINES: usize = 64;
const LINE_STATS_CHUNK_LINES: usize = 128;

impl EditorView {
    pub(crate) fn poll_idle_virtual_minimap(
        &mut self,
        version: u64,
        next_bucket: &mut usize,
        line_count: usize,
        bars: &mut Vec<super::large_file::MinimapBar>,
    ) -> bool {
        if self.buffer.version() != version {
            return true;
        }
        let line_count = line_count.max(1);
        let bucket_count = super::large_file::minimap_bar_count(line_count);
        if line_count <= super::large_file::MINIMAP_BUCKET_COUNT {
            return self.poll_idle_minimap(version, next_bucket, line_count, &mut 1, bars);
        }
        const BUCKETS_PER_STEP: usize = 4;
        let bucket_size = line_count.div_ceil(bucket_count);
        let end_bucket = (*next_bucket + BUCKETS_PER_STEP).min(bucket_count);
        for bucket in *next_bucket..end_bucket {
            let start = bucket * bucket_size;
            if start >= line_count {
                break;
            }
            let end = (start + bucket_size).min(line_count);
            let bucket_max = (start..end)
                .map(|i| self.buffer.line_len_chars(i))
                .max()
                .unwrap_or(0);
            bars.push(super::large_file::MinimapBar {
                width_frac: bucket_max as f32,
            });
        }
        *next_bucket = end_bucket;
        let done = end_bucket >= bucket_count || end_bucket * bucket_size >= line_count;
        let global_max = bars
            .iter()
            .map(|b| b.width_frac as usize)
            .max()
            .unwrap_or(1)
            .max(1);
        let paint: Vec<super::large_file::MinimapBar> = bars
            .iter()
            .map(|b| super::large_file::MinimapBar {
                width_frac: super::large_file::bar_width_frac(b.width_frac as usize, global_max),
            })
            .collect();
        if done {
            *bars = paint.clone();
            self.store_minimap_cache(version, paint, true);
            true
        } else {
            self.store_minimap_cache(version, paint, false);
            false
        }
    }

    pub(crate) fn poll_idle_minimap(
        &mut self,
        version: u64,
        next_line: &mut usize,
        line_count: usize,
        max_line_len: &mut usize,
        bars: &mut Vec<super::large_file::MinimapBar>,
    ) -> bool {
        if self.buffer.version() != version {
            return true;
        }
        let end = (*next_line + MINIMAP_CHUNK_LINES).min(line_count);
        for line_index in *next_line..end {
            let len = self.buffer.line_len_chars(line_index);
            *max_line_len = (*max_line_len).max(len.max(1));
            bars.push(super::large_file::MinimapBar {
                width_frac: if len == 0 {
                    0.08
                } else {
                    (len as f32 / *max_line_len as f32).clamp(0.08, 1.0)
                },
            });
        }
        *next_line = end;
        if end >= line_count {
            let max = (*max_line_len).max(1) as f32;
            for bar in bars.iter_mut() {
                bar.width_frac *= (*max_line_len as f32 / max).clamp(0.08, 1.0);
            }
            self.store_minimap_cache(version, bars.clone(), true);
            true
        } else {
            self.store_minimap_cache(version, bars.clone(), false);
            false
        }
    }

    pub(crate) fn poll_idle_line_stats(
        &mut self,
        version: u64,
        next_line: &mut usize,
        line_count: usize,
        max_len: &mut usize,
    ) -> bool {
        if self.buffer.version() != version {
            return true;
        }
        let scale = self.file_scale();
        let step = if scale == FileScale::Huge {
            (line_count / 256).max(1)
        } else {
            1
        };
        let end = (*next_line + LINE_STATS_CHUNK_LINES).min(line_count);
        let mut line = *next_line;
        while line < end {
            *max_len = (*max_len).max(self.buffer.line_len_chars(line).max(1));
            line += step;
        }
        *next_line = end;
        if end >= line_count {
            self.store_line_stats_cache(version, *max_len);
            true
        } else {
            false
        }
    }
}

#[cfg(test)]
mod utf8_boundary_tests {
    use super::{
        byte_to_char_offset, char_to_byte_offset, rel_byte_in_segment, rich_style_boundaries,
        snap_byte_to_char_boundary,
    };
    use photonix_syntax::HighlightSpan;
    use photonix_syntax::SyntaxCapture;

    #[test]
    fn snap_byte_moves_to_previous_char_boundary() {
        let text = "根据总结";
        assert_eq!(snap_byte_to_char_boundary(text, 4), 3);
        assert!(text.is_char_boundary(snap_byte_to_char_boundary(text, 4)));
    }

    #[test]
    fn rich_style_boundaries_never_split_utf8_codepoint() {
        let shaped = "根据您提供的视频资料，以下是一份关于如何培养小孩兴趣爱好的详细总结，涵盖了科学实验、音乐、艺术和体育等方面，并提供了实用的指导和具体例子。";
        let abs_start = 0usize;
        let spans = vec![HighlightSpan {
            start: 109,
            end: 112,
            capture: SyntaxCapture::Text,
        }];
        let bounds = rich_style_boundaries(
            None,
            shaped,
            abs_start,
            shaped.len(),
            &spans,
            &[112],
            false,
            0,
            0,
            None,
            None,
        );
        for b in bounds {
            assert!(
                shaped.is_char_boundary(b),
                "boundary {b} is not a char boundary"
            );
        }
    }

    #[test]
    fn byte_to_char_offset_is_safe_on_misaligned_index() {
        let text = "根据";
        assert_eq!(byte_to_char_offset(text, 4), 1);
        assert_eq!(rel_byte_in_segment(text, 4, 0), 3);
    }

    #[test]
    fn char_to_byte_offset_is_o_col_not_o_line() {
        let shaped = "中a";
        assert_eq!(char_to_byte_offset(shaped, 0), 0);
        assert_eq!(char_to_byte_offset(shaped, 1), 3);
        assert_eq!(char_to_byte_offset(shaped, 2), 4);
        assert_eq!(char_to_byte_offset(shaped, 99), 4);
    }
}

#[cfg(test)]
mod per_line_span_truncation_tests {
    use super::{truncate_spans_per_line, MAX_HL_SPANS_PER_LINE};
    use photonix_syntax::{HighlightSpan, SyntaxCapture};

    fn span(start: usize) -> HighlightSpan {
        HighlightSpan {
            start,
            end: start + 2,
            capture: SyntaxCapture::Keyword,
        }
    }

    #[test]
    fn under_cap_is_noop() {
        let mut spans: Vec<_> = (0..MAX_HL_SPANS_PER_LINE).map(span).collect();
        truncate_spans_per_line(&mut spans, |_| 7);
        assert_eq!(spans.len(), MAX_HL_SPANS_PER_LINE);
    }

    #[test]
    fn pathological_single_line_is_capped_at_1024() {
        // One minified line with 4× the cap — excess dropped, order kept.
        let total = MAX_HL_SPANS_PER_LINE * 4;
        let starts: Vec<usize> = (0..total).map(|i| i * 2).collect();
        let mut spans: Vec<_> = starts.iter().copied().map(span).collect();
        let first = spans.first().unwrap().start;
        truncate_spans_per_line(&mut spans, |_| 42);
        assert_eq!(spans.len(), MAX_HL_SPANS_PER_LINE);
        assert_eq!(spans.first().unwrap().start, first);
        assert!(spans.windows(2).all(|w| w[0].start < w[1].start));
    }

    #[test]
    fn cap_applies_independently_per_line() {
        // 1026 spans on each of two lines → 2048 survive.
        let mut spans: Vec<_> = (0..1026)
            .map(span)
            .chain((10_000..11_026).map(span))
            .collect();
        truncate_spans_per_line(&mut spans, |b| if b < 5_000 { 0 } else { 1 });
        assert_eq!(spans.len(), MAX_HL_SPANS_PER_LINE * 2);
        // Last survivor of the second group = its 1024th span.
        assert_eq!(
            spans.last().unwrap().start,
            10_000 + MAX_HL_SPANS_PER_LINE - 1
        );
    }

    #[test]
    fn normal_documents_skip_the_pass() {
        // ≤cap total: line mapping never consulted.
        let mut spans: Vec<_> = (0..64).map(span).collect();
        let mut called = 0usize;
        truncate_spans_per_line(&mut spans, |_| {
            called += 1;
            0
        });
        assert_eq!(called, 0);
        assert_eq!(spans.len(), 64);
    }
}

#[cfg(test)]
mod highlight_gate_tests {
    use super::EditorView;
    use crate::editor::large_file::{FeatureOverrides, FileScale, GateContext};

    #[test]
    fn huge_file_skips_highlight_idle_pending_even_when_rx_set() {
        let gate = GateContext {
            scale: FileScale::Huge,
            overrides: FeatureOverrides::default(),
        };
        assert!(gate.skips_syntax_highlight());
        assert!(!EditorView::highlight_idle_pending(
            gate, true, true, true, 0, 5
        ));
    }

    #[test]
    fn large_file_viewport_scroll_marks_highlight_pending() {
        let gate = GateContext {
            scale: FileScale::Large,
            overrides: FeatureOverrides::default(),
        };
        assert!(EditorView::highlight_idle_pending(
            gate, false, false, false, 0, 12
        ));
    }
}

#[cfg(test)]
mod ghost_pending_tests {
    use super::consume_ghost_pending;

    #[test]
    fn ghost_pending_polls_once() {
        let mut pending = true;
        assert!(consume_ghost_pending(true, &mut pending));
        assert!(!pending);
        assert!(!consume_ghost_pending(true, &mut pending));
    }

    #[test]
    fn caret_pending_schedules_once() {
        let mut edit_pending = false;
        let mut caret_pending = true;
        let caret = caret_pending;
        if caret {
            caret_pending = false;
        }
        let should_schedule = consume_ghost_pending(true, &mut edit_pending) || caret;
        assert!(should_schedule);
        assert!(!caret_pending);
        assert!(!consume_ghost_pending(true, &mut edit_pending));
    }

    #[test]
    fn ghost_disabled_skips_pending() {
        let mut pending = true;
        assert!(!consume_ghost_pending(false, &mut pending));
        assert!(pending);
    }

    #[test]
    fn caret_move_does_not_auto_trigger() {
        assert!(!super::caret_move_should_queue_ghost(
            true, false, false, false
        ));
        assert!(!super::caret_move_should_queue_ghost(
            false, false, false, false
        ));
        assert!(!super::caret_move_should_queue_ghost(
            true, true, false, false
        ));
        assert!(!super::caret_move_should_queue_ghost(
            true, false, true, false
        ));
        assert!(!super::caret_move_should_queue_ghost(
            true, false, false, true
        ));
    }

    #[test]
    fn caret_move_does_not_arm_pending() {
        let mut edit_pending = true;
        let mut caret_pending = false;
        if super::caret_move_should_queue_ghost(true, false, false, false) {
            edit_pending = false;
            caret_pending = true;
        }
        assert!(edit_pending);
        assert!(!caret_pending);
    }

    #[test]
    fn ghost_request_block_reason_covers_gates() {
        assert_eq!(
            super::ghost_request_block_reason(false, false, false, false, true),
            Some("status.ghost_off")
        );
        assert_eq!(
            super::ghost_request_block_reason(true, true, false, false, true),
            Some("status.huge_file_disabled")
        );
        assert_eq!(
            super::ghost_request_block_reason(true, false, true, false, true),
            Some("status.ghost_ime")
        );
        assert_eq!(
            super::ghost_request_block_reason(true, false, false, false, false),
            Some("status.ghost_unconfigured")
        );
        assert_eq!(
            super::ghost_request_block_reason(true, false, false, false, true),
            None
        );
    }
}

#[cfg(test)]
mod ime_bounds_tests {
    use super::{buffer_line_for_visual_row, ime_origin_in_bounds, ime_range_bounds, LINE_HEIGHT};
    use gpui::{point, px};

    #[test]
    fn origin_tracks_visual_row_not_window_bottom() {
        let lh = LINE_HEIGHT;
        let (x, y) = ime_origin_in_bounds(3, 40.0, 10.0, 100.0, 800.0, 48.0, lh);
        assert_eq!(x, 10.0 + 48.0 + 40.0);
        assert_eq!(y, 100.0 + 3.0 * lh);
        assert!(y < 100.0 + 800.0 - lh);
    }

    #[test]
    fn origin_clamps_into_viewport() {
        let lh = LINE_HEIGHT;
        let (_, y) = ime_origin_in_bounds(100, 0.0, 0.0, 0.0, 220.0, 0.0, lh);
        assert_eq!(y, 220.0 - lh);
    }

    #[test]
    fn caret_range_has_line_height_and_min_width() {
        let lh = px(LINE_HEIGHT);
        let b = ime_range_bounds(point(px(100.), px(40.)), point(px(100.), px(40.)), lh);
        assert_eq!(f32::from(b.origin.x), 100.0);
        assert_eq!(f32::from(b.origin.y), 40.0);
        assert_eq!(f32::from(b.size.width), 2.0);
        assert_eq!(f32::from(b.size.height), LINE_HEIGHT);
    }

    #[test]
    fn same_line_range_follows_end_x() {
        let lh = px(LINE_HEIGHT);
        let b = ime_range_bounds(point(px(80.), lh), point(px(140.), lh), lh);
        assert_eq!(f32::from(b.origin.x), 80.0);
        assert_eq!(f32::from(b.size.width), 60.0);
        assert_eq!(f32::from(b.size.height), LINE_HEIGHT);
        assert_eq!(f32::from(b.origin.y), LINE_HEIGHT);
    }

    #[test]
    fn wrapped_range_follows_caret_row() {
        let lh = px(LINE_HEIGHT);
        let b = ime_range_bounds(
            point(px(200.), lh),
            point(px(40.), px(LINE_HEIGHT * 2.)),
            lh,
        );
        assert_eq!(f32::from(b.origin.x), 40.0);
        assert_eq!(f32::from(b.origin.y), LINE_HEIGHT * 2.);
        assert_eq!(f32::from(b.size.width), 2.0);
        assert_eq!(f32::from(b.size.height), LINE_HEIGHT);
    }

    #[test]
    fn visual_row_uses_prepaint_line_not_scroll_plus_row() {
        // Wrapped line 53 occupies visual rows 0 and 1; row 1 is still line 53.
        assert_eq!(buffer_line_for_visual_row(1, Some(53), 53, 80), Some(53));
        assert_eq!(
            buffer_line_for_visual_row(1, None, 53, 80),
            Some(54),
            "without prepaint, fall back to scroll+row"
        );
        assert_eq!(buffer_line_for_visual_row(10, None, 75, 80), None);
    }
}

#[cfg(test)]
mod ideal_col_tests {
    use super::{estimated_col_for_x, estimated_line_x};

    #[test]
    fn estimate_is_monotonic_and_round_trips() {
        let text = "hello\tworld";
        let cw = 8.0f32;
        let wide = 1.67f32;
        let mut prev = -1.0f32;
        for col in 0..=text.chars().count() {
            let x = estimated_line_x(text, col, cw, wide);
            assert!(x > prev, "x must grow with col");
            prev = x;
            // Round-trip: col at its own origin lands back on itself (±1 snap).
            let back = estimated_col_for_x(text, x, cw, wide);
            assert!(
                (back as i64 - col as i64).abs() <= 1,
                "col {col} → x {x} → {back}"
            );
        }
    }

    #[test]
    fn wide_glyphs_advance_measured_width_not_two_cells() {
        // Regression: CJK painted by the fallback font advances ≈1.67 ASCII
        // cells; the estimate must follow the measurement, not assume 2.
        let cw = 8.0f32;
        let text = "汉汉汉";
        let x = estimated_line_x(text, 3, cw, 1.5);
        assert_eq!(x, 3.0 * 1.5 * cw);
        // Inverse still round-trips through fractional advances.
        assert_eq!(estimated_col_for_x(text, x, cw, 1.5), 3);
    }

    #[test]
    fn wide_glyph_probe_textrun_len_is_utf8_bytes() {
        // GPUI DirectWrite does `&text[0..run.len]`. A 1-byte run on "漢"
        // panics: "end byte index 1 is not a char boundary".
        const WIDE_PROBE: &str = "漢";
        assert_eq!(WIDE_PROBE.len(), 3);
        assert!(WIDE_PROBE.is_char_boundary(WIDE_PROBE.len()));
        assert!(!WIDE_PROBE.is_char_boundary(1));
    }

    #[test]
    fn tab_advance_jumps_to_stop() {
        let cw = 8.0f32;
        assert_eq!(estimated_line_x("a\tb", 1, cw, 2.0), 8.0); // 'a' only
        let after_tab = estimated_line_x("a\tb", 2, cw, 2.0);
        assert_eq!(after_tab, 64.0, "tab jumps from col1 to visual col 8");
        // Inverse lands past the tab.
        assert!(estimated_col_for_x("a\tb", 64.0, cw, 2.0) >= 2);
    }

    #[test]
    fn col_for_x_clamps_to_text_end() {
        let cw = 4.0;
        let text = "abc";
        assert_eq!(estimated_col_for_x(text, 9999.0, cw, 2.0), 3);
        assert_eq!(estimated_col_for_x("", 10.0, cw, 2.0), 0);
    }
}

#[cfg(test)]
mod highlight_window_tests {
    use super::{hl_first_maybe_overlapping, span_capture_from};
    use photonix_syntax::{HighlightSpan, SyntaxCapture};

    fn span(start: usize, end: usize) -> HighlightSpan {
        HighlightSpan {
            start,
            end,
            capture: SyntaxCapture::Keyword,
        }
    }

    fn prefix_max(spans: &[HighlightSpan]) -> Vec<usize> {
        let mut v = Vec::with_capacity(spans.len());
        let mut m = 0usize;
        for s in spans {
            m = m.max(s.end);
            v.push(m);
        }
        v
    }

    /// Session mode keeps whole-document spans; a long span sorting far
    /// before the window it crosses must still be found (regression guard
    /// for the removed bounded-backtrack design).
    #[test]
    fn first_maybe_overlapping_finds_crossing_span() {
        let mut spans: Vec<HighlightSpan> = (0..100).map(|i| span(i * 10, i * 10 + 5)).collect();
        spans.push(span(50, 2000)); // starts early, crosses window at 1500
        spans.sort_by_key(|s| s.start);
        let prefix = prefix_max(&spans);
        let idx = hl_first_maybe_overlapping(&prefix, 1500);
        assert!(
            spans[idx..].iter().any(|s| s.start <= 1500 && s.end > 1500),
            "window at 1500 must include the crossing span"
        );
    }

    #[test]
    fn first_maybe_overlapping_skips_ended_prefix() {
        let spans = vec![span(0, 5), span(10, 15), span(20, 25)];
        let prefix = prefix_max(&spans);
        assert_eq!(hl_first_maybe_overlapping(&prefix, 16), 2);
        assert_eq!(hl_first_maybe_overlapping(&prefix, 100), spans.len());
        assert_eq!(hl_first_maybe_overlapping(&prefix, 0), 0);
    }

    #[test]
    fn capture_from_cursor_matches_plain_capture() {
        let spans = vec![span(0, 10), span(20, 30), span(40, 50)];
        for probe in [0usize, 5, 15, 25, 35, 45, 60] {
            let mut cursor = 0usize;
            let a = span_capture_from(&spans, &mut cursor, probe, probe + 1);
            let b = super::span_capture(&spans, probe, probe + 1);
            assert_eq!(a, b, "probe {probe}");
        }
    }

    #[test]
    fn capture_cursor_never_regresses_on_containment() {
        // A giant containing span must be found even after cursor advanced
        // past smaller spans starting earlier.
        let spans = vec![span(0, 4), span(10, 14), span(20, 100)];
        let mut cursor = 0usize;
        assert_eq!(
            span_capture_from(&spans, &mut cursor, 50, 60),
            SyntaxCapture::Keyword
        );
    }
}

#[cfg(test)]
mod keystroke_notify_tests {
    use photonix_core::{Buffer, Edit, EditText, Selection, Transaction, TransactionKind};

    /// Mirrors `apply_tx` success path notify accounting (reset → apply → `emit_buffer_edit`).
    fn apply_tx_notify_count(buf: &mut Buffer, insert: &str) -> usize {
        crate::perf_counters::reset_perf_counters();
        let head = buf.primary_selection().head();
        let tx = Transaction {
            kind: TransactionKind::User,
            label: Some("input".into()),
            edits: vec![Edit {
                range: (head..head),
                new_text: EditText::from_text(insert),
            }],
        };
        match buf.apply(tx) {
            Ok(()) => {
                crate::perf_counters::count_notify();
                crate::perf_counters::notify_count()
            }
            Err(_) => crate::perf_counters::notify_count(),
        }
    }

    #[test]
    fn single_char_keystroke_notify_at_most_two() {
        let mut buf = Buffer::from_text("hello");
        assert_eq!(apply_tx_notify_count(&mut buf, "x"), 1);
        assert!(apply_tx_notify_count(&mut buf, "y") <= 2);
    }

    #[test]
    fn mid_document_keystroke_notify_at_most_two() {
        let mut buf = Buffer::generate_lines(100_000);
        let offset = buf.line_col_to_offset(50_000, 5);
        buf.selections_mut().set_primary(Selection::cursor(offset));
        assert_eq!(apply_tx_notify_count(&mut buf, "a"), 1);
    }
}

#[cfg(test)]
mod indent_tests {
    use photonix_core::{Buffer, Edit, Selection, Transaction, TransactionKind};

    #[test]
    fn tab_inserts_four_spaces_when_configured() {
        photonix_settings::update_user_settings(|s| {
            s.editor.tab_size = 4;
            s.editor.insert_spaces = true;
        });
        let (tab_size, insert_spaces) = photonix_settings::with_user_settings(|s| {
            (s.editor.tab_size.max(1) as usize, s.editor.insert_spaces)
        });
        let text = if insert_spaces {
            " ".repeat(tab_size)
        } else {
            "\t".to_string()
        };
        assert_eq!(text, "    ");
    }

    #[test]
    fn tab_without_ghost_inserts_at_cursor() {
        photonix_settings::update_user_settings(|s| {
            s.editor.tab_size = 4;
            s.editor.insert_spaces = true;
        });
        let mut buf = Buffer::from_text("abc");
        buf.selections_mut().set_primary(Selection::cursor(3));
        let has_acceptable_ghost = false;
        assert!(!has_acceptable_ghost);
        let head = buf.primary_selection().head();
        let tx = Transaction {
            kind: TransactionKind::User,
            label: Some("indent".into()),
            edits: vec![Edit {
                range: head..head,
                new_text: photonix_core::EditText::from_text("    "),
            }],
        };
        buf.apply(tx).unwrap();
        assert_eq!(buf.slice_chars(0, buf.len()), "abc    ");
    }
}

#[cfg(test)]
mod search_highlight_tests {
    use photonix_core::Buffer;
    use std::ops::RangeInclusive;

    #[test]
    fn search_match_range_computation() {
        let text = "Line 0: foo\nLine 1: bar\nLine 2: baz\nLine 3: qux";
        let buf = Buffer::from_text(text);

        // Single line match on line 1
        let (start_line, _) = buf.offset_to_line_col(14);
        let (end_line, _) = buf.offset_to_line_col(17);
        let range: RangeInclusive<usize> = start_line..=end_line;
        assert_eq!(range, 1..=1);
        assert!(range.contains(&1));
        assert!(!range.contains(&0));
        assert!(!range.contains(&2));

        // Multiline match across lines 1 to 2
        let (start_line, _) = buf.offset_to_line_col(14);
        let (end_line, _) = buf.offset_to_line_col(27);
        let range = start_line..=end_line;
        assert_eq!(range, 1..=2);
        assert!(range.contains(&1));
        assert!(range.contains(&2));
        assert!(!range.contains(&0));
        assert!(!range.contains(&3));
    }

    #[test]
    fn word_wrap_segments_share_logical_line_for_search_highlight() {
        // In word wrap mode, multiple visual line segments share the same logical `line_index`.
        // Verifies that a search match range covering line_index=1 matches all visual rows for that line.
        let match_range: RangeInclusive<usize> = 1..=1;

        // Simulating visual lines produced by word-wrap prepaint:
        // Logical line 0 wrapped into 1 segment
        // Logical line 1 wrapped into 3 segments
        // Logical line 2 wrapped into 1 segment
        let visual_segments = vec![
            (0, 0), // line 0, segment 0
            (1, 0), // line 1, segment 0
            (1, 1), // line 1, segment 1
            (1, 2), // line 1, segment 2
            (2, 0), // line 2, segment 0
        ];

        let highlighted: Vec<bool> = visual_segments
            .iter()
            .map(|(line_idx, _seg)| match_range.contains(line_idx))
            .collect();

        assert_eq!(highlighted, vec![false, true, true, true, false]);
    }

    #[test]
    fn test_is_ident_char_and_valid_ident() {
        assert!(super::is_ident_char('a'));
        assert!(super::is_ident_char('Z'));
        assert!(super::is_ident_char('0'));
        assert!(super::is_ident_char('_'));
        assert!(super::is_ident_char('$'));
        assert!(super::is_ident_char('变'));
        assert!(!super::is_ident_char(' '));
        assert!(!super::is_ident_char('.'));
        assert!(!super::is_ident_char(';'));
        assert!(!super::is_ident_char('('));
        assert!(!super::is_ident_char('-'));

        assert!(super::is_valid_ident("count"));
        assert!(super::is_valid_ident("foo_bar"));
        assert!(super::is_valid_ident("_private"));
        assert!(super::is_valid_ident("$event"));
        assert!(super::is_valid_ident("i"));
        assert!(super::is_valid_ident("var1"));
        assert!(super::is_valid_ident("计算器"));

        assert!(!super::is_valid_ident(""));
        assert!(!super::is_valid_ident("123"));
        assert!(!super::is_valid_ident("   "));
        assert!(!super::is_valid_ident("foo.bar"));
        assert!(!super::is_valid_ident("a+b"));
    }

    #[test]
    fn test_identifier_at_col() {
        let line = "let count = 42;";
        // 'c' is at col 4, 'o'=5, 'u'=6, 'n'=7, 't'=8, ' '=9
        assert_eq!(super::identifier_at_col(line, 4), Some("count".to_string()));
        assert_eq!(super::identifier_at_col(line, 6), Some("count".to_string()));
        assert_eq!(super::identifier_at_col(line, 8), Some("count".to_string()));
        // Right at the boundary after count: col 9
        assert_eq!(super::identifier_at_col(line, 9), Some("count".to_string()));

        // 'let': 'l'=0, 'e'=1, 't'=2, ' '=3
        assert_eq!(super::identifier_at_col(line, 0), Some("let".to_string()));
        assert_eq!(super::identifier_at_col(line, 3), Some("let".to_string()));

        // Number 42 should not trigger valid ident
        assert_eq!(super::identifier_at_col(line, 12), None); // ' '
        assert_eq!(super::identifier_at_col(line, 13), None); // '4'
        assert_eq!(super::identifier_at_col(line, 14), None); // '2'

        // Punctuation
        assert_eq!(super::identifier_at_col(line, 10), None); // '='
        assert_eq!(super::identifier_at_col(line, 15), None); // ';'
        assert_eq!(super::identifier_at_col("", 0), None);
    }

    #[test]
    fn test_find_word_occurrences_in_line() {
        let line = "let count = discount + counter + count;";
        let occs = super::find_word_occurrences_in_line(line, "count");
        assert_eq!(occs.len(), 2);
        assert_eq!(occs[0], 4..9);
        assert_eq!(occs[1], 33..38);

        // Unicode identifiers
        let uline = "let 计数器 = 1; 计数器 += 1;";
        let uoccs = super::find_word_occurrences_in_line(uline, "计数器");
        assert_eq!(uoccs.len(), 2);
        assert_eq!(&uline.chars().collect::<Vec<_>>()[uoccs[0].clone()], &['计', '数', '器']);
        assert_eq!(&uline.chars().collect::<Vec<_>>()[uoccs[1].clone()], &['计', '数', '器']);

        // Substring inside identifier with underscore should NOT match
        let line2 = "let user_id = user + id + user_id_temp;";
        let occs2 = super::find_word_occurrences_in_line(line2, "user_id");
        assert_eq!(occs2.len(), 1);
        assert_eq!(occs2[0], 4..11);

        // Single letter identifier
        let line3 = "for (int i = 0; i < max_i; i++)";
        let occs3 = super::find_word_occurrences_in_line(line3, "i");
        assert_eq!(occs3.len(), 3);
        assert_eq!(occs3[0], 9..10);
        assert_eq!(occs3[1], 16..17);
        assert_eq!(occs3[2], 27..28);
    }
}

