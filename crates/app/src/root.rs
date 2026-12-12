use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::AtomicBool;
use std::sync::{atomic::Ordering, Arc, Mutex};
use std::time::Instant;

use gpui::{
    div, prelude::*, px, relative, App, Context, CursorStyle, Entity, ExternalPaths,
    FocusHandle, Focusable, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Render,
    ScrollHandle, Styled, Window, WindowControlArea,
};

use crate::actions::{
    AgentCancel, AiApply, AiCancel, AiDocumentSummarize, AiDocumentTranslate, AiReject, AiRewrite,
    AiWorkspaceRewrite, ChatAgentToggle, ChatCancel, ChatSend, CloseTab,
    CommandPalette, Copy, CopyBookmarkLines, Cut, CutBookmarkLines, DedupeLines,
    DeleteBookmarkLines, DeleteEmptyLines, DismissOverlay, EditTask, ExportHtml, ExportLogs,
    ExportPdf, LspFindReferences, LspFormatDocument, LspGotoDeclaration, LspGotoDefinition,
    LspGotoImplementation, LspGotoTypeDefinition, LspHover, MacroPlay,
    MacroRecordToggle, ModalCancel, ModalConfirm, ModalSelectNext, ModalSelectPrev,
    NavigateBack, NavigateForward, NewFile, NextTab, NormalizeEolCrlf,
    NormalizeEolLf, OpenContainingFolder, OpenFile, OpenFindInFiles, OpenFindInProject, OpenFolder,
    OpenMarkDialog, OpenRecentWorkspace, OpenReplaceDialog, OpenSearchDialog, OpenTerminal,
    OpenWorkspaceSymbols, PaletteCancel, PaletteConfirm, Paste, Redo, SaveAll, SaveFile, SaveFileAs,
    SearchCancel, SearchFindNext, SelectAll, SearchFindPrevious, SetWorkModeCraft, SetWorkModeCreate,
    SortLines, SpacesToTabs, TabsToSpaces, ToggleChat, ToggleFocusMode, ToggleGhostCompletion,
    ToggleLanguage, ToggleOpenDocs, TogglePinWindow, TogglePreview, ToggleSettings, ToggleSplit,
    ToggleSyncScroll, ToggleTheme, TriggerGhostCompletion, TriggerGhostPrompt, TrimLines, Undo,
};
use crate::navigation::{
    NavCandidate, NavCandidateSource, NavHistoryEntry, NavQueryKind, NavigationService,
};
use crate::agent_doc_bridge::PendingDocEdit;
use crate::agent_runner::{run_agent_chat, AgentChatContext, AgentUiEvent};
use crate::agent_scope_confirm::AgentScopeConfirmState;
use crate::ai_config::{load_api_key_for_provider, save_api_key_for_provider};
use crate::ai_confirm::AiFileConfirmState;
use crate::bottom_panel::BottomPanel;
use crate::chat_panel::{ChatPanel, ChatSelectionQuote};
use crate::chrome::{
    activity_tab, centered_modal_position, chat_action_button, icon_button, icon_button_disabled,
    menu_dropdown_item, menu_dropdown_item_disabled, modal_backdrop, modal_dialog, modal_panel, modal_positioned_shell,
    panel_close_button, panel_resize_handle, panel_resize_handle_h, primary_button,
    titlebar_app_icon, titlebar_window_controls, tool_button, tool_separator,
};
use crate::chrome_entities::{
    ChatMessagesChrome, FileTreeChrome, FileTreeChromeEvent, SidebarPanelChrome,
    SidebarPanelChromeEvent, StatusBarChrome, StatusBarChromeEvent, TabStripChrome,
    TabStripChromeEvent,
};
use crate::color_util::theme_token;
use crate::command_palette::{
    command_icon, filter_commands, filter_commands_grouped, resolve_command, set_dynamic_commands,
    CommandRef, DynamicCommand,
};
use crate::design::typography;
use crate::documents::{paths_refer_to_same_file, DocumentManager};
use crate::editor::{
    line_height_for_scale, prefix_chars, EditorView, FileScale, PanelRenderState,
    WARN_FILE_BYTE_THRESHOLD,
};
use crate::menu_bar::menu_bar_row_width;
use crate::permission_prompt::{PermissionPromptState, PermissionReply};
use crate::ui::capture::{CaptureLeft, CaptureRect, CapturedRect};
use crate::ui::metrics::{
    context_menu_min_w, island_gap, modal_md_w, modal_sm_w, palette_list_max_h,
    space_md, space_xs, status_h, tab_h, tab_min_w, toolbar_h, work_area_min_h,
};
use crate::ui::refresh::{refresh_window_appearance, AppearanceFanout};
use crate::ui::style::{
    activity_stripe_shell, bottom_panel_shell, chat_composer_footer,
    chat_composer_shell, chat_input_bar, chat_quote_chip_with_icon,
    checkbox_option, elevated_panel_shell, empty_state_action_row, empty_state_content,
    empty_state_heading, empty_state_hero, empty_state_shell, floating_menu_shell,
    inactive_canvas_veil, island_header_shell, island_panel_shell,
    main_canvas_bg, menu_separator, terminal_cwd_shell, tool_window_tab,
    tool_window_tab_bar, toolbar_row_bg,
};
use photonix_ai::{PermissionDecision, PermissionError, PermissionRequest};

/// No document buffer is currently loaded in the editor entity.
const UNLOADED_DOC_IDX: usize = usize::MAX;

struct SettingsForm {
    api_key: Entity<InlineInput>,
    base_url: Entity<InlineInput>,
    model: Entity<InlineInput>,
    tone: Entity<InlineInput>,
    banned: Entity<InlineInput>,
    local_url: Entity<InlineInput>,
    local_model: Entity<InlineInput>,
    completion_url: Entity<InlineInput>,
    completion_model: Entity<InlineInput>,
}

impl SettingsForm {
    fn new(cx: &mut Context<RootView>) -> Self {
        Self {
            api_key: cx.new(|cx| {
                InlineInput::new(cx, "settings.ai.key.prompt")
                    .masked()
                    .with_id("settings-api-key")
            }),
            base_url: cx.new(|cx| {
                InlineInput::new(cx, "settings.ai.base_url.prompt").with_id("settings-base-url")
            }),
            model: cx.new(|cx| {
                InlineInput::new(cx, "settings.ai.model.prompt").with_id("settings-model")
            }),
            tone: cx
                .new(|cx| InlineInput::new(cx, "settings.ai.tone.prompt").with_id("settings-tone")),
            banned: cx.new(|cx| {
                InlineInput::new(cx, "settings.ai.banned.prompt").with_id("settings-banned")
            }),
            local_url: cx.new(|cx| {
                InlineInput::new(cx, "settings.ai.local.url.prompt").with_id("settings-local-url")
            }),
            local_model: cx.new(|cx| {
                InlineInput::new(cx, "settings.ai.local.model.prompt")
                    .with_id("settings-local-model")
            }),
            completion_url: cx.new(|cx| {
                InlineInput::new(cx, "settings.ai.completion_base_url.prompt")
                    .with_id("settings-completion-url")
            }),
            completion_model: cx.new(|cx| {
                InlineInput::new(cx, "settings.ai.completion_model.prompt")
                    .with_id("settings-completion-model")
            }),
        }
    }
}

impl RootView {
    fn clear_loaded_doc(&mut self) {
        self.loaded_doc_idx = UNLOADED_DOC_IDX;
        self.loaded_doc_key = None;
    }

    fn bind_loaded_doc(&mut self, idx: usize) {
        self.loaded_doc_idx = idx;
        self.loaded_doc_key = self.documents.key_at(idx);
    }

    fn loaded_doc_identity_matches(&self, idx: usize) -> bool {
        self.loaded_doc_idx == idx
            && self.loaded_doc_idx != UNLOADED_DOC_IDX
            && self.loaded_doc_key.is_some()
            && self.loaded_doc_key == self.documents.key_at(idx)
    }

    fn sync_log_scope(&mut self, cx: &Context<Self>) {
        self.log_scope_guard = None;
        let workspace_id = self.workspace.as_ref().map(|w| w.id.0.clone());
        let doc_id = if self.documents.is_empty() {
            None
        } else if self.loaded_doc_identity_matches(self.documents.active_index()) {
            Some(self.editor.read(cx).buffer.doc_id().to_string())
        } else {
            self.documents
                .key_at(self.documents.active_index())
                .map(|k| k.to_string())
        };
        self.log_scope_guard = Some(photonix_logging::enter_scope(photonix_logging::LogScope {
            workspace_id,
            doc_id,
        }));
    }
}

/// Definite chrome heights for `.cached()` embedding (plan 三期 U1.1).
fn tab_strip_chrome_height() -> f32 {
    tab_h()
}
fn status_bar_chrome_height() -> f32 {
    status_h()
}

const DEFAULT_SIDEBAR_PANEL_WIDTH: f32 = 240.;
const DEFAULT_CHAT_PANEL_WIDTH: f32 = 280.;
const SIDEBAR_PANEL_MIN_WIDTH: f32 = 160.;
const SIDEBAR_PANEL_MAX_WIDTH: f32 = 480.;
const CHAT_PANEL_MIN_WIDTH: f32 = 200.;
const CHAT_PANEL_MAX_WIDTH: f32 = 520.;
const BOTTOM_PANEL_MIN_HEIGHT: f32 = 120.;
const BOTTOM_PANEL_MAX_HEIGHT: f32 = 480.;
const OUTLINE_VIEWPORT_OVERSCAN: usize = 80;

#[derive(Clone, Debug)]
enum PendingOpenTarget {
    File,
    Folder,
    Path(PathBuf),
}

#[derive(Clone, Copy, Debug)]
struct SearchDialogDrag {
    mouse_start_x: f32,
    mouse_start_y: f32,
    dialog_start_x: f32,
    dialog_start_y: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PanelResizeDrag {
    Sidebar,
    Chat,
    Bottom,
    Split,
}

#[derive(Clone, Debug)]
enum PendingWindowAction {
    NewFile,
    ReopenEncoding,
    /// Save first, then open the encoding picker (plan 三期 U2.4).
    SaveThenReopen,
    CycleEol,
    SelectTab(usize),
    TogglePreview,
    Save,
    SaveAs,
    EditTask,
    /// Reload on-disk bytes for a tab that has a backup/disk conflict.
    ReloadDiskAfterBackupConflict(u64),
    UpdateChipClick,
    CheckForUpdates,
}

/// Debounce window for session writes (plan 三期 U2.1).
const SESSION_SAVE_DEBOUNCE_MS: u64 = 2000;
const BACKUP_SAVE_DEBOUNCE_MS: u64 = 2000;

/// Prebuilt session data handed to a blocking task so the UI thread never
/// touches the disk for persistence.
struct SessionSnapshot {
    app: AppSession,
    workspace_snapshot: Option<(photonix_workspace::Workspace, photonix_workspace::Session)>,
    backup: Option<BackupSnapshot>,
}

impl SessionSnapshot {
    fn write(self) {
        let _ = save_app_session(&self.app);
        if let Some((ws, session)) = self.workspace_snapshot {
            if let Err(err) = ws.save_session(&session) {
                photonix_logging::px_error!(
                    target: "session",
                    op = "session.save",
                    phase = "fail",
                    workspace_id = %ws.id.0,
                    error = %err,
                    "workspace session save failed"
                );
            }
        }
        if let Some(backup) = self.backup {
            if let Err(err) = backup.write() {
                photonix_logging::px_error!(
                    target: "session",
                    op = "session.backup",
                    phase = "fail",
                    error = %err,
                    "backup write failed"
                );
            }
        }
    }
}

fn persist_user_settings(user: &UserSettings) {
    if let Err(err) = save_user_settings(user) {
        photonix_logging::px_error!(
            target: "settings",
            op = "settings.save",
            phase = "fail",
            error = %err,
            "settings save failed"
        );
    }
}

enum IdleSliceOutcome {
    Stop,
    Paused,
    Continue(u64),
}

use crate::backup_store::{
    self, eol_from_label, eol_label as backup_eol_label, language_from_label,
    language_label as backup_language_label, list_manifest_backup_ids, load_backup, remove_backup,
    workspace_key_for, BackupItem, BackupSnapshot,
};
use crate::file_tree::{
    build_tree_entries, build_visible_tree_rows, expanded_paths_to_rel,
    list_workspace_files, relative_display, TreeEntry,
};
use crate::file_watch::{start_file_watch, FileWatchEvent, FileWatchHandle};
use crate::fs_io::{
    load_file, merge_load_preview_transactions, new_empty_buffer, save_file_as, save_file_async,
    FileLoadUiState, LoadChannelEvent, LoadFileOptions,
};
use crate::icons::IconName;
use crate::idle_scheduler::{IdleScheduler, UnifiedIdleTask};
use crate::inline_input::{InlineInput, InlineInputEvent};
use crate::locale_ui::{is_locale_selected, label_for_setting_tag, locale_setting_tags};
use crate::lsp_panel::LspPanel;
use crate::macro_rec::MacroRecorder;
use crate::outline::markdown_outline;
use crate::platform::{open_folder, open_terminal_in, set_window_always_on_top};
use crate::plugin_bridge::PluginBridge;
use crate::prompt::{prompt_confirm, prompt_huge_file_confirm, HugeFileOpenChoice};
use crate::root_invalidation::{invalidate_mask_for_event, StatusBarCache};
use crate::root_wake::{self, RootWakeEvent, RootWakeTx};
use crate::scroll_panel::vertical_scroll_panel;
use crate::search::{
    search_dialog, search_dialog_height, search_dialog_width, search_results_panel, JumpTarget,
    SearchController, SearchTab,
};
use crate::session_store::{
    save_app_session, AppSession, TabState, WindowState,
    APP_SESSION_SCHEMA_VERSION,
};
use crate::settings_panel::{cycle_encoding_value, SettingsCategory, SettingsPanel};
use crate::settings_ui::{
    category_label, settings_close_button, settings_footer, settings_modal_shell,
    settings_nav_item, settings_radio_group, settings_radio_option, settings_save_button,
    settings_section_heading, settings_toggle_option,
};
use crate::sidebar::{sidebar_tab_visible, SidebarTab};
use crate::status_bar::{
    breadcrumb_segments, editor_status_for_bar, eol_label, format_status_center,
    format_status_left, format_status_line_col, format_status_right, language_label, StatusBarInfo,
};
use crate::subtitle_panel::SubtitlePanel;
use crate::templates::{ai_structured_instruction, template_body, template_label};
use crate::text_prompt::TextPromptKind;
use crate::{
    apply_locale_setting, apply_workspace_theme_overlay, locale_label, persist_and_apply_locale,
    set_appearance_mode, theme_label, toggle_theme,
};
use photonix_ai::{filter_paths, ContextPack};
use photonix_i18n::t;
use photonix_settings::{
    load_user_settings, merge_layers, save_user_settings, user_config_dir, UserSettings,
};

#[path = "settings_pages.rs"]
mod settings_pages;

use photonix_syntax::{install_from_catalog, list_catalog_entries, load_custom_languages};
use photonix_workspace::{
    OpenDocumentState, Session, SessionLayout, ViewState, WorkMode, Workspace,
};

pub struct LoadPreviewState {
    /// User edits during background load �?replayed onto the full buffer at attach.
    transactions: Vec<photonix_core::Transaction>,
}

type PaletteFilterCache = (String, Vec<(String, Vec<(CommandRef, String)>)>);

#[derive(Clone, Debug)]
pub struct TabContextMenuState {
    pub tab_index: usize,
    pub position: gpui::Point<gpui::Pixels>,
}

#[derive(Debug, Clone)]
pub struct HoverCardState {
    pub line: usize,
    pub col: usize,
    pub content: String,
    pub generation: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ResolvedChatModel {
    pub id: String,
    pub display_name: String,
    pub label: String,
    pub provider: String,
    pub is_online: bool,
    pub is_disabled: bool,
    pub disabled_reason: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChatContextPickerKind {
    File,
    Folder,
}

pub struct ChatContextPickerState {
    pub kind: ChatContextPickerKind,
    pub input: Entity<InlineInput>,
    pub scroll: ScrollHandle,
    pub selected: usize,
    pub all_items: Vec<PathBuf>,
}

pub struct RootView {
    editor: Entity<EditorView>,
    editor_secondary: Option<Entity<EditorView>>,
    split_view: bool,
    split_ratio: f32,
    sync_scroll: bool,
    documents: DocumentManager,
    workspace: Option<Workspace>,
    work_mode: WorkMode,
    pub focus_mode: bool,
    toolbar_overflow_open: bool,
    toolbar_overflow_anchor: Rc<Cell<f32>>,
    workspace_menu_open: bool,
    workspace_menu_anchor: Rc<Cell<f32>>,
    pub account_menu_open: bool,
    pub tab_context_menu: Option<TabContextMenuState>,
    account_menu_anchor: Rc<Cell<f32>>,
    chat_mode_menu_open: bool,
    #[allow(dead_code)]
    chat_mode_menu_anchor: Rc<Cell<CapturedRect>>,
    pub chat_context_menu_open: bool,
    chat_context_menu_anchor: Rc<Cell<CapturedRect>>,
    pub chat_context_picker: Option<ChatContextPickerState>,
    pub chat_model_menu_open: bool,
    chat_model_menu_anchor: Rc<Cell<CapturedRect>>,
    pub chat_ai_help_open: bool,
    chat_ai_help_anchor: Rc<Cell<CapturedRect>>,
    editor_focused_once: bool,
    pub search: SearchController,
    search_scroll: ScrollHandle,
    macro_rec: MacroRecorder,
    last_primary_version: u64,
    last_secondary_version: u64,
    last_tail_file_len: u64,
    last_tail_file_modified: Option<std::time::SystemTime>,
    sidebar_tab: SidebarTab,
    sidebar_visible: bool,
    chat_visible: bool,
    /// Menu bar + dropdown live in their own entity (plan 三期 U1.2):
    /// open/close only re-renders the menu entity, never the whole tree.
    menu_bar_chrome: Entity<crate::chrome_entities::MenuBarChrome>,
    /// Menu actions need `Window`; consumed at the top of the next frame
    /// (Kate singleShot(0) semantics — kateviewspace.cpp:1136-1167).
    pending_menu_action: Option<&'static str>,
    /// AI rewrite instructions resolved from async prompts (plan 三期 U2.4),
    /// dispatched at next frame start where `Window` is available.
    pending_ai_instruction: Option<String>,
    file_tree_entries: Vec<TreeEntry>,
    file_tree_expanded: std::collections::HashSet<PathBuf>,
    pub settings: SettingsPanel,
    settings_form: SettingsForm,
    file_tree_paths: Vec<PathBuf>,
    command_palette_open: bool,
    pub(crate) large_file_menu_open: bool,
    locale_picker_open: bool,
    palette_query: String,
    /// Cached filter result keyed by query (plan 三期 U4.4): typing re-filters,
    /// unrelated frames reuse the last groups.
    palette_filter_cache: PaletteFilterCache,
    palette_input: Entity<InlineInput>,
    show_welcome: bool,
    show_about: bool,
    pub(crate) update_prompt: Option<crate::update_ui::UpdatePromptState>,
    chat_panel: ChatPanel,
    chat_input: Entity<InlineInput>,
    chat_quotes: Vec<ChatSelectionQuote>,
    chat_cancel: Option<Arc<AtomicBool>>,
    text_prompt: Option<TextPromptKind>,
    text_prompt_input: Entity<InlineInput>,
    /// In-app unsaved-changes prompt when closing a dirty tab (replaces rfd).
    unsaved_close_prompt: bool,
    switch_confirm_prompt: Option<PendingOpenTarget>,
    switch_save_prompt: Option<PendingOpenTarget>,
    settings_scroll: ScrollHandle,
    subtitle_panel: SubtitlePanel,
    plugin_bridge: PluginBridge,
    /// Session payload restored after the first painted frame.
    startup_session: Option<AppSession>,
    lsp_panel: LspPanel,
    nav_service: NavigationService,
    nav_request_generation: u64,
    pending_jump_location: Option<(PathBuf, usize, usize)>,
    nav_picker_focus: FocusHandle,
    pub hover_card: Option<HoverCardState>,
    pub hover_generation: u64,
    nav_picker_open: bool,
    nav_picker_candidates: Vec<NavCandidate>,
    nav_picker_selected: usize,
    nav_picker_scroll: ScrollHandle,
    workspace_symbols_open: bool,
    workspace_symbols_query: String,
    workspace_symbols_input: Entity<InlineInput>,
    workspace_symbols_results: Vec<photonix_syntax::SymbolRecord>,
    workspace_symbols_selected: usize,
    workspace_symbols_scroll: ScrollHandle,
    task_meta: photonix_workspace::TaskMeta,
    always_on_top: bool,
    file_watch: Option<FileWatchHandle>,
    ai_file_confirm: Option<AiFileConfirmState>,
    ai_file_confirm_paths: Vec<PathBuf>,
    agent_ctx: Option<Arc<AgentChatContext>>,
    permission_prompt: Option<PermissionPromptState>,
    agent_scope_acknowledged: bool,
    agent_scope_waiting: bool,
    agent_scope_stream_idx: Option<usize>,
    agent_touched_files: Vec<String>,
    welcome_draft_locale: String,
    welcome_draft_appearance: String,
    welcome_draft_ai: bool,
    outline_cache_version: u64,
    /// Arc-shared with the render chain (plan 三期 U4.2): per-frame access is
    /// an O(1) handle clone, never a Vec deep copy.
    outline_entries_cache: std::sync::Arc<Vec<(usize, String)>>,
    subtitle_cache_version: u64,
    subtitle_cache_language: photonix_core::LanguageHint,
    status_theme_label: String,
    status_locale_label: String,
    welcome_entries_cache: Vec<crate::welcome::WelcomeEntry>,
    perf_render_frames: u64,
    perf_last_report: Option<std::time::Instant>,
    center_preview: Entity<crate::chrome_entities::CenterPreviewChrome>,
    pub pdf_view: Option<Entity<crate::pdf_view::PdfView>>,
    pub image_view: Option<Entity<crate::image_view::ImageView>>,
    preview_parse_cancel: Option<std::sync::Arc<std::sync::atomic::AtomicBool>>,
    preview_parse_task_id: u64,
    sidebar_preview: Entity<crate::chrome_entities::SidebarPreviewChrome>,
    loaded_doc_idx: usize,
    /// Stable `Document::key` for `loaded_doc_idx`. Detects title/buffer mix-ups
    /// after a close shifts later tabs into the old slot.
    loaded_doc_key: Option<u64>,
    pending_initial_load: bool,
    sidebar_preview_cache: (u64, std::sync::Arc<Vec<crate::preview::MarkdownBlock>>),
    tab_scroll: ScrollHandle,
    chat_scroll: ScrollHandle,
    pub(crate) status_bar_chrome: Entity<StatusBarChrome>,
    tab_strip_chrome: Entity<TabStripChrome>,
    file_tree_chrome: Entity<FileTreeChrome>,
    file_tree_filter_input: Entity<InlineInput>,
    sidebar_panel_chrome: Entity<SidebarPanelChrome>,
    terminal_panel_visible: bool,
    diagnostics_panel_visible: bool,
    diagnostics_scroll: ScrollHandle,
    terminal_cwd: Option<PathBuf>,
    bottom_panel_preference: Option<BottomPanel>,
    chat_messages_chrome: Entity<ChatMessagesChrome>,
    pending_window_action: Option<PendingWindowAction>,
    palette_scroll: ScrollHandle,
    sidebar_panel_width: f32,
    chat_panel_width: f32,
    chat_spinner_frame: u8,
    bottom_panel_height: f32,
    panel_resize_drag: Option<PanelResizeDrag>,
    panel_resize_origin_x: f32,
    panel_resize_origin_y: f32,
    panel_resize_origin_width: f32,
    search_dialog_drag: Option<SearchDialogDrag>,
    panel_render_state: PanelRenderState,
    lsp_pending_path: Option<PathBuf>,
    lsp_debounce_tick: u64,
    root_wake_tx: RootWakeTx,
    maintenance_rx: Arc<Mutex<root_wake::MaintenanceRx>>,
    idle_scheduler: IdleScheduler,
    status_cache: StatusBarCache,
    file_tree_epoch: u64,
    status_bar_epoch: u64,
    tab_strip_epoch: u64,
    tail_poll_in_flight: bool,
    reload_prompt_open: bool,
    /// Blocks duplicate native save dialogs (Ctrl+S / Save As spam).
    save_dialog_open: bool,
    file_load: Option<FileLoadUiState>,
    file_load_cancel: Option<Arc<AtomicBool>>,
    session_restore_in_progress: bool,
    session_restore_cancel: Option<Arc<AtomicBool>>,
    load_previews: HashMap<u64, LoadPreviewState>,
    loading_doc_key: Option<u64>,
    idle_typing_pause: crate::idle_typing_pause::IdleTypingPause,
    /// Suppress file-watch reload prompts after our own save (plan §3.2).
    self_write_until: HashMap<PathBuf, Instant>,
    /// Last-seen disk content fingerprints (plan Kate §5.5): touch/mtime-only
    /// watcher events with an unchanged fingerprint are silently ignored.
    disk_fingerprints: HashMap<PathBuf, u64>,
    idle_poller_running: bool,
    /// Session persistence moved off the interaction path (plan 三期 U2.1):
    /// mutations mark dirty; a debounced background task writes to disk.
    session_save_pending: bool,
    session_save_scheduled: bool,
    backup_save_pending: bool,
    backup_save_scheduled: bool,
    next_untitled_id: u32,
    /// Document keys waiting for backup-vs-disk conflict resolution after restore.
    pending_backup_conflicts: Vec<u64>,
    /// Last observed native window geometry (updated each frame).
    window_state: WindowState,
    /// Last native window title (plan 三期 U2.5): skip redundant Win32 calls.
    last_window_title: Option<String>,
    /// Theme/locale/density refresh when `Window` was not available in a callback.
    pending_appearance_refresh: bool,
    /// OS file drops queued at frame start (never open synchronously in on_drop).
    pending_dropped_paths: Vec<PathBuf>,
    /// Paths last seen during an external drag hover (Submit may carry an empty payload).
    file_drop_paths_cache: Rc<RefCell<Vec<PathBuf>>>,
    log_scope_guard: Option<photonix_logging::ScopeGuard>,
    pub(crate) update_controller: Arc<crate::update_service::UpdateController>,
    pub host_ui_state: Option<Box<dyn std::any::Any>>,
    pub host_epoch: u64,
}

impl RootView {
    pub fn new(session: AppSession, cx: &mut Context<Self>) -> Self {
        let (wake_tx, wake_rx) = root_wake::channel();
        let root_wake_tx = wake_tx.clone();
        let (file_watch, file_rx_for_mux) = match start_file_watch() {
            Ok((handle, rx)) => (Some(handle), rx),
            Err(_) => {
                let (_tx, rx) = std::sync::mpsc::channel();
                (None, rx)
            }
        };
        let maintenance_rx = root_wake::spawn_maintenance_mux(wake_rx, file_rx_for_mux);
        let editor = cx.new(|cx| {
            let mut ed = EditorView::with_buffer(cx, crate::fs_io::new_empty_buffer());
            ed.set_root_wake(wake_tx);
            ed
        });
        let palette_input = cx.new(|cx| InlineInput::new(cx, "command.palette.placeholder"));
        let workspace_symbols_input = cx.new(|cx| InlineInput::new(cx, "workspace.symbols.placeholder"));
        let chat_input = cx.new(|cx| {
            InlineInput::new(cx, "chat.input.placeholder")
                .multiline(2)
                .send_on_enter()
                .plain()
        });
        let text_prompt_input = cx.new(|cx| InlineInput::new(cx, "settings.ai.key.prompt"));
        let settings_scroll = ScrollHandle::new();
        let welcome_state = crate::welcome::WelcomeState::from_settings(
            &photonix_settings::with_user_settings(|s| s.clone()),
        );
        let user = photonix_settings::with_user_settings(|s| s.clone());
        let has_restored_session = session.last_workspace.as_ref().map_or(false, |r| r.exists())
            || !session.tabs.is_empty();
        let has_recent_history = !user.recent_workspaces.is_empty() || !user.recent_files.is_empty();
        let has_cli_target = std::env::args_os().skip(1).any(|arg| {
            let s = arg.to_string_lossy();
            let trimmed = s.trim_matches('"').trim_matches('\'').trim();
            !trimmed.is_empty() && !trimmed.starts_with('-') && !trimmed.starts_with("photonix://")
        });
        if (has_restored_session || has_recent_history || has_cli_target) && !user.first_run_complete {
            let mut u = user.clone();
            u.first_run_complete = true;
            persist_user_settings(&u);
        }
        let should_show_welcome = welcome_state.show_welcome
            && !user.first_run_complete
            && !has_restored_session
            && !has_recent_history
            && !has_cli_target;
        let search_history = crate::search::SearchHistory::from_settings(
            user.search.find_history.clone(),
            user.search.replace_history.clone(),
        );
        let settings_form = SettingsForm::new(cx);
        let file_tree_scroll = ScrollHandle::new();
        let tab_scroll = ScrollHandle::new();
        let chat_scroll = ScrollHandle::new();
        let status_bar_chrome = cx.new(|_| StatusBarChrome::new());
        let tab_strip_chrome = cx.new(|_| TabStripChrome::new(tab_scroll.clone()));
        let file_tree_filter_input =
            cx.new(|cx| InlineInput::new(cx, "sidebar.filter.placeholder").compact());
        let file_tree_chrome = cx.new(|_| FileTreeChrome::new(file_tree_scroll.clone()));
        let sidebar_preview =
            cx.new(|_| crate::chrome_entities::SidebarPreviewChrome::new(ScrollHandle::new()));
        let center_preview =
            cx.new(|cx| crate::chrome_entities::CenterPreviewChrome::new(cx, ScrollHandle::new()));
        let sidebar_panel_chrome = cx.new(|_| {
            SidebarPanelChrome::new(
                file_tree_filter_input.clone(),
                file_tree_chrome.clone(),
                file_tree_scroll.clone(),
                sidebar_preview.clone(),
            )
        });
        let chat_messages_chrome = cx.new(|_| ChatMessagesChrome::new(chat_scroll.clone()));
        let nav_service = NavigationService::new();
        let mut view = Self {
            editor,
            editor_secondary: None,
            split_view: false,
            split_ratio: 0.5,
            sync_scroll: false,
            documents: DocumentManager::empty(),
            workspace: None,
            work_mode: WorkMode::Create,
            focus_mode: false,
            toolbar_overflow_open: false,
            toolbar_overflow_anchor: Rc::new(Cell::new(0.)),
            workspace_menu_open: false,
            workspace_menu_anchor: Rc::new(Cell::new(0.)),
            account_menu_open: false,
            account_menu_anchor: Rc::new(Cell::new(0.)),
            chat_mode_menu_open: false,
            chat_mode_menu_anchor: Rc::new(Cell::new(CapturedRect::default())),
            chat_context_menu_open: false,
            chat_context_menu_anchor: Rc::new(Cell::new(CapturedRect::default())),
            chat_context_picker: None,
            chat_model_menu_open: false,
            chat_model_menu_anchor: Rc::new(Cell::new(CapturedRect::default())),
            chat_ai_help_open: false,
            chat_ai_help_anchor: Rc::new(Cell::new(CapturedRect::default())),
            editor_focused_once: false,
            search: SearchController::new(cx, search_history),
            search_scroll: ScrollHandle::new(),
            macro_rec: MacroRecorder::default(),
            last_primary_version: 0,
            last_secondary_version: 0,
            last_tail_file_len: 0,
            last_tail_file_modified: None,
            sidebar_tab: SidebarTab::Files,
            sidebar_visible: true,
            chat_visible: true,
            menu_bar_chrome: cx.new(|_| crate::chrome_entities::MenuBarChrome::new()),
            pending_menu_action: None,
            pending_ai_instruction: None,
            file_tree_entries: Vec::new(),
            file_tree_expanded: std::collections::HashSet::new(),
            settings: SettingsPanel::default(),
            settings_form,
            file_tree_paths: Vec::new(),
            command_palette_open: false,
            large_file_menu_open: false,
            locale_picker_open: false,
            palette_query: String::new(),
            palette_filter_cache: (String::new(), Vec::new()),
            palette_input,
            show_welcome: should_show_welcome,

            show_about: false,
            update_prompt: None,
            chat_panel: ChatPanel::new(),
            chat_input,
            chat_quotes: Vec::new(),
            chat_cancel: None,
            text_prompt: None,
            text_prompt_input,
            unsaved_close_prompt: false,
            switch_confirm_prompt: None,
            switch_save_prompt: None,
            settings_scroll,
            subtitle_panel: SubtitlePanel::default(),
            plugin_bridge: PluginBridge::empty(),
            startup_session: None,
            lsp_panel: {
                let mut p = LspPanel::default();
                p.manager = Some(nav_service.lsp_manager.clone());
                p
            },
            nav_service,
            nav_request_generation: 0,
            pending_jump_location: None,
            nav_picker_focus: cx.focus_handle(),
            hover_card: None,
            hover_generation: 0,
            nav_picker_open: false,
            nav_picker_candidates: Vec::new(),
            nav_picker_selected: 0,
            nav_picker_scroll: ScrollHandle::new(),
            workspace_symbols_open: false,
            workspace_symbols_query: String::new(),
            workspace_symbols_input,
            workspace_symbols_results: Vec::new(),
            workspace_symbols_selected: 0,
            workspace_symbols_scroll: ScrollHandle::new(),
            task_meta: photonix_workspace::TaskMeta::default(),
            always_on_top: false,
            file_watch,
            ai_file_confirm: None,
            ai_file_confirm_paths: Vec::new(),
            agent_ctx: None,
            permission_prompt: None,
            agent_scope_acknowledged: false,
            agent_scope_waiting: false,
            agent_scope_stream_idx: None,
            agent_touched_files: Vec::new(),
            welcome_draft_locale: user.locale.clone(),
            welcome_draft_appearance: user.appearance.clone(),
            welcome_draft_ai: user.ai.enabled,
            outline_cache_version: 0,
            outline_entries_cache: std::sync::Arc::new(Vec::new()),
            subtitle_cache_version: 0,
            subtitle_cache_language: photonix_core::LanguageHint::Plain,
            status_theme_label: theme_label(),
            status_locale_label: locale_label(),
            welcome_entries_cache: Vec::new(),
            perf_render_frames: 0,
            perf_last_report: None,
            center_preview: center_preview.clone(),
            pdf_view: None,
            image_view: None,
            preview_parse_cancel: None,
            preview_parse_task_id: 0,
            sidebar_preview: sidebar_preview.clone(),
            loaded_doc_idx: UNLOADED_DOC_IDX,
            loaded_doc_key: None,
            pending_initial_load: true,
            sidebar_preview_cache: (0, std::sync::Arc::new(Vec::new())),
            tab_scroll,
            chat_scroll,
            status_bar_chrome: status_bar_chrome.clone(),
            tab_strip_chrome: tab_strip_chrome.clone(),
            tab_context_menu: None,
            file_tree_chrome: file_tree_chrome.clone(),
            file_tree_filter_input: file_tree_filter_input.clone(),
            sidebar_panel_chrome: sidebar_panel_chrome.clone(),
            terminal_panel_visible: false,
            diagnostics_panel_visible: false,
            diagnostics_scroll: ScrollHandle::new(),
            terminal_cwd: None,
            bottom_panel_preference: None,
            chat_messages_chrome: chat_messages_chrome.clone(),
            pending_window_action: None,
            palette_scroll: ScrollHandle::new(),
            sidebar_panel_width: DEFAULT_SIDEBAR_PANEL_WIDTH,
            chat_panel_width: DEFAULT_CHAT_PANEL_WIDTH,
            chat_spinner_frame: 0,
            bottom_panel_height: crate::ui::metrics::bottom_panel_h(),
            panel_resize_drag: None,
            panel_resize_origin_x: 0.,
            panel_resize_origin_y: 0.,
            panel_resize_origin_width: 0.,
            search_dialog_drag: None,
            panel_render_state: PanelRenderState::default(),
            lsp_pending_path: None,
            lsp_debounce_tick: 0,
            root_wake_tx,
            maintenance_rx: Arc::new(Mutex::new(maintenance_rx)),
            idle_scheduler: IdleScheduler::new(),
            status_cache: StatusBarCache::default(),
            file_tree_epoch: 0,
            status_bar_epoch: 0,
            tab_strip_epoch: 0,
            tail_poll_in_flight: false,
            reload_prompt_open: false,
            save_dialog_open: false,
            disk_fingerprints: HashMap::new(),
            file_load: None,
            file_load_cancel: None,
            session_restore_in_progress: false,
            session_restore_cancel: None,
            load_previews: HashMap::new(),
            loading_doc_key: None,
            idle_typing_pause: crate::idle_typing_pause::IdleTypingPause::default(),
            self_write_until: HashMap::new(),
            idle_poller_running: false,
            session_save_pending: false,
            session_save_scheduled: false,
            backup_save_pending: false,
            backup_save_scheduled: false,
            next_untitled_id: 1,
            pending_backup_conflicts: Vec::new(),
            window_state: session.window.clone(),
            last_window_title: None,
            pending_appearance_refresh: false,
            pending_dropped_paths: Vec::new(),
            file_drop_paths_cache: Rc::new(RefCell::new(Vec::new())),
            log_scope_guard: None,
            update_controller: Arc::new(crate::update_service::UpdateController::new()),
            host_ui_state: None,
            host_epoch: 0,
        };
        view.search.apply_settings(&user.search, cx);
        view.restore_panel_layout(&session);
        view.sync_log_scope(cx);
        let (word_wrap, font_scale, ghost_enabled) = photonix_settings::with_user_settings(|s| {
            (
                s.editor.word_wrap,
                crate::ui::UiManager::font_scale_from_setting(&s.editor.font_size),
                s.ai.ghost_completion,
            )
        });
        view.editor.update(cx, |ed, cx| {
            ed.set_word_wrap(word_wrap);
            ed.set_font_scale(font_scale);
            ed.set_ghost_enabled(ghost_enabled);
            cx.notify();
        });
        view.sync_editor_aux_panels(cx);
        view.refresh_welcome_entries_cache();
        view.update_ghost_completion(cx);
        view.sync_status_bar_chrome(cx);
        view.sync_tab_strip_chrome(cx);
        view.sync_file_tree_chrome(cx);
        view.sync_sidebar_panel_chrome(cx);
        view.sync_chat_messages_chrome(cx);
        view.sync_minimap_for_chat(cx);
        view.start_event_maintenance(cx);
        // Exit-time session flush (plan 三期 U2.1): debounced writes during the
        // session are finalized here so quitting never loses the last 2s of
        // state (Kate writes on quit too — kateapp.cpp:615-628).
        cx.on_app_quit(|this, cx| {
            crate::single_instance::release_single_instance_socket();
            this.update_controller.on_app_quit();
            this.flush_session_now(cx);
            async {}
        })
        .detach();
        view.ensure_idle_poller(cx);

        let (deeplink_tx, mut deeplink_rx) = tokio::sync::mpsc::unbounded_channel::<String>();
        crate::single_instance::register_deeplink_sender(deeplink_tx);
        cx.spawn(async move |view, cx| {
            while let Some(url) = deeplink_rx.recv().await {
                let _ = view.update(cx, |this, cx| {
                    this.handle_host_deeplink(&url, cx);
                });
            }
        })
        .detach();

        let (ipc_tx, mut ipc_rx) =
            tokio::sync::mpsc::unbounded_channel::<Vec<std::path::PathBuf>>();
        crate::single_instance::register_async_ipc_sender(ipc_tx);
        cx.spawn(async move |view, cx| {
            while let Some(paths) = ipc_rx.recv().await {
                let _ = view.update(cx, |this, cx| {
                    crate::single_instance::bring_app_window_to_front();
                    for path in paths {
                        this.request_open_path(path, cx);
                    }
                    cx.notify();
                });
            }
        })
        .detach();
        cx.subscribe(&view.editor, |root, _editor, event, cx| {
            match event {
                crate::editor::EditorUiEvent::BufferEdit => {
                    root.on_editor_buffer_edit(cx);
                }
                crate::editor::EditorUiEvent::CursorOrSelection => {
                    root.sync_ghost_related_snippets(cx);
                    root.editor.update(cx, |ed, cx| {
                        ed.poll_ghost_pending(cx);
                        ed.poll_bracket_match(cx);
                    });
                    root.sync_status_bar_chrome(cx);
                    root.sync_secondary_scroll(cx);
                    // Plan 三期 U1.5: no root notify here. The editor entity
                    // repaints itself; the status bar is refreshed through its
                    // own chrome entity — a click must not rebuild the tree.
                }
                crate::editor::EditorUiEvent::SaveRequested => {
                    if !root.save_dialog_open {
                        root.pending_window_action = Some(PendingWindowAction::Save);
                        cx.notify();
                    }
                }
                crate::editor::EditorUiEvent::SaveAsRequested => {
                    if !root.save_dialog_open {
                        root.pending_window_action = Some(PendingWindowAction::SaveAs);
                        cx.notify();
                    }
                }
                crate::editor::EditorUiEvent::GotoDefinitionRequested => {
                    root.trigger_navigation(NavQueryKind::Definition, cx);
                }
                crate::editor::EditorUiEvent::CtrlHoverChanged(info) => {
                    root.on_ctrl_hover_changed(info.clone(), cx);
                }
            }
        })
        .detach();
        cx.subscribe(&status_bar_chrome, |root, _, event, cx| match event {
            StatusBarChromeEvent::ReopenEncoding => {
                root.pending_window_action = Some(PendingWindowAction::ReopenEncoding);
                cx.notify();
            }
            StatusBarChromeEvent::CycleEol => {
                root.pending_window_action = Some(PendingWindowAction::CycleEol);
                cx.notify();
            }
            StatusBarChromeEvent::ToggleTheme => {
                toggle_theme();
                root.after_appearance_change(None, cx);
                root.editor.update(cx, |_, cx| cx.notify());
            }
            StatusBarChromeEvent::ToggleLocale => {
                root.locale_picker_open = true;
                cx.notify();
            }
            StatusBarChromeEvent::ToggleLargeFileFeature(kind) => {
                if let Some(kind) = crate::editor::FeatureOverrideKind::from_u8(*kind) {
                    root.toggle_large_file_feature(kind, cx);
                }
            }
            StatusBarChromeEvent::ToggleLargeFileMenu => {
                root.large_file_menu_open = !root.large_file_menu_open;
                cx.notify();
            }
            StatusBarChromeEvent::CancelFileLoad => {
                root.cancel_file_load();
                cx.notify();
            }
            StatusBarChromeEvent::UpdateChipClick => {
                root.pending_window_action = Some(PendingWindowAction::UpdateChipClick);
                cx.notify();
            }
            StatusBarChromeEvent::UpdateChipDismiss => {
                root.update_controller.dismiss();
                root.sync_update_status_bar(cx);
            }
            StatusBarChromeEvent::OpenCredits => {
                if let Some(bridge) = crate::host::app_ui_bridge() {
                    bridge.on_open_credits(root);
                }
            }
        })
        .detach();
        cx.subscribe(&tab_strip_chrome, |root, _, event, cx| {
            match event {
                TabStripChromeEvent::SelectTab(i) => {
                    root.dismiss_tab_context_menu(cx);
                    root.pending_window_action = Some(PendingWindowAction::SelectTab(*i));
                    cx.notify();
                }
                TabStripChromeEvent::CloseTab(i) => {
                    // Plan 三期 U2.2: handle directly here (Kate QueuedConnection
                    // semantics) — never deferred into render, so the closing
                    // frame stays light and the click feels immediate.
                    root.dismiss_tab_context_menu(cx);
                    root.begin_close_tab(*i, cx);
                }
                TabStripChromeEvent::ContextMenu(i, pos) => {
                    root.pending_window_action = Some(PendingWindowAction::SelectTab(*i));
                    root.open_tab_context_menu(*i, *pos, cx);
                }
                TabStripChromeEvent::ScrollLeft => {
                    root.dismiss_tab_context_menu(cx);
                    root.scroll_tabs_left(cx);
                }
                TabStripChromeEvent::ScrollRight => {
                    root.dismiss_tab_context_menu(cx);
                    root.scroll_tabs_right(cx);
                }
                TabStripChromeEvent::TogglePreview => {
                    root.dismiss_tab_context_menu(cx);
                    root.pending_window_action = Some(PendingWindowAction::TogglePreview);
                    cx.notify();
                }
            }
        })
        .detach();
        cx.subscribe(&file_tree_chrome, |root, _, event, cx| match event {
            FileTreeChromeEvent::Activate(index) => {
                let Some(row) = root.file_tree_chrome.read(cx).visible.get(*index).cloned() else {
                    return;
                };
                if row.is_dir {
                    if root.file_tree_expanded.contains(row.path.as_path()) {
                        root.file_tree_expanded.remove(row.path.as_path());
                    } else {
                        root.file_tree_expanded.insert(row.path);
                    }
                    root.sync_file_tree_chrome(cx);
                    root.mark_session_dirty(cx);
                } else {
                    root.open_path_in_editor(row.path, cx);
                }
            }
        })
        .detach();
        cx.subscribe(
            &view.sidebar_panel_chrome,
            |root, _, event, cx| match event {
                SidebarPanelChromeEvent::Hide => {
                    root.sidebar_visible = false;
                    root.mark_session_dirty(cx);
                    cx.notify();
                }
                SidebarPanelChromeEvent::OpenFolder => root.request_open_folder(cx),
                SidebarPanelChromeEvent::NewFile => {
                    root.pending_window_action = Some(PendingWindowAction::NewFile);
                    cx.notify();
                }
                SidebarPanelChromeEvent::CollapseAll => {
                    root.file_tree_expanded.clear();
                    if let Some(ws) = &root.workspace {
                        root.file_tree_expanded.insert(ws.root.clone());
                    }
                    root.sync_file_tree_chrome(cx);
                }
                SidebarPanelChromeEvent::ToggleTask(index) => root.toggle_task_item(*index, cx),
                SidebarPanelChromeEvent::EditTask => {
                    root.pending_window_action = Some(PendingWindowAction::EditTask);
                    cx.notify();
                }
                SidebarPanelChromeEvent::JumpOutlineLine(line) => root.jump_outline_line(*line, cx),
                SidebarPanelChromeEvent::JumpSubtitle(index) => {
                    root.jump_subtitle_entry(*index, cx)
                }
            },
        )
        .detach();
        cx.subscribe(&view.menu_bar_chrome, |root, _, event, cx| {
            let crate::chrome_entities::MenuBarChromeEvent::ActionSelected(id) = event;
            root.pending_menu_action = Some(*id);
            cx.notify();
        })
        .detach();
        cx.subscribe(
            &view.center_preview,
            |root, _, event: &crate::chrome_entities::CenterPreviewChromeEvent, cx| match event {
                crate::chrome_entities::CenterPreviewChromeEvent::ForceEnablePreview => {
                    root.editor.update(cx, |ed, cx| {
                        ed.toggle_feature_override(
                            crate::editor::FeatureOverrideKind::SidebarPreview,
                            cx,
                        );
                    });
                    root.center_preview.update(cx, |p, cx| {
                        p.preview_disabled = false;
                        p.epoch = p.epoch.wrapping_add(1);
                        cx.notify();
                    });
                    root.refresh_center_preview(cx);
                }
                crate::chrome_entities::CenterPreviewChromeEvent::ContextMenuChanged => {
                    cx.notify();
                }
            },
        )
        .detach();

        cx.subscribe(
            &view.chat_messages_chrome,
            |root, _, event: &crate::chrome_entities::ChatMessagesChromeEvent, cx| match event {
                crate::chrome_entities::ChatMessagesChromeEvent::ToggleToolCard {
                    message_idx,
                    card_idx,
                } => {
                    root.chat_panel
                        .toggle_tool_card_collapsed(*message_idx, *card_idx);
                    root.sync_chat_messages_chrome(cx);
                    cx.notify();
                }
                crate::chrome_entities::ChatMessagesChromeEvent::ToggleThinkingCard {
                    message_idx,
                    thinking_idx,
                } => {
                    root.chat_panel
                        .toggle_thinking_collapsed(*message_idx, *thinking_idx);
                    root.sync_chat_messages_chrome(cx);
                    cx.notify();
                }
                crate::chrome_entities::ChatMessagesChromeEvent::ToggleReviewCard {
                    message_idx,
                    review_idx,
                } => {
                    root.chat_panel
                        .toggle_turn_review_collapsed(*message_idx, *review_idx);
                    root.sync_chat_messages_chrome(cx);
                    cx.notify();
                }
                crate::chrome_entities::ChatMessagesChromeEvent::SelectSuggestion(prompt) => {
                    root.chat_input.update(cx, |input, cx| {
                        input.set_value(prompt.clone());
                        cx.notify();
                    });
                    cx.notify();
                }
            },
        )
        .detach();
        cx.subscribe(
            &view.file_tree_filter_input,
            |root, _, _: &InlineInputEvent, cx| {
                root.sync_file_tree_chrome(cx);
            },
        )
        .detach();
        cx.subscribe(
            &view.settings_form.api_key,
            |root, input, _: &InlineInputEvent, cx| {
                let value = input.read(cx).value.clone();
                root.settings.set_pending_api_key(value);
                cx.notify();
            },
        )
        .detach();
        cx.subscribe(
            &view.settings_form.base_url,
            |root, input, _: &InlineInputEvent, cx| {
                root.settings.set_base_url(input.read(cx).value.clone());
                cx.notify();
            },
        )
        .detach();
        cx.subscribe(
            &view.settings_form.model,
            |root, input, _: &InlineInputEvent, cx| {
                root.settings.set_model(input.read(cx).value.clone());
                cx.notify();
            },
        )
        .detach();
        cx.subscribe(
            &view.settings_form.tone,
            |root, input, _: &InlineInputEvent, cx| {
                root.settings.draft.ai.tone = input.read(cx).value.clone();
                cx.notify();
            },
        )
        .detach();
        cx.subscribe(
            &view.settings_form.banned,
            |root, input, _: &InlineInputEvent, cx| {
                root.settings.draft.ai.banned_words = input
                    .read(cx)
                    .value
                    .split([',', '，', ';', '；'])
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty())
                    .collect();
                cx.notify();
            },
        )
        .detach();
        cx.subscribe(
            &view.settings_form.local_url,
            |root, input, _: &InlineInputEvent, cx| {
                root.settings
                    .edit_local_base_url(input.read(cx).value.clone());
                cx.notify();
            },
        )
        .detach();
        cx.subscribe(
            &view.settings_form.local_model,
            |root, input, _: &InlineInputEvent, cx| {
                root.settings.edit_local_model(input.read(cx).value.clone());
                cx.notify();
            },
        )
        .detach();
        cx.subscribe(
            &view.settings_form.completion_url,
            |root, input, _: &InlineInputEvent, cx| {
                root.settings
                    .edit_completion_base_url(input.read(cx).value.clone());
                if let Err(e) = root.settings.persist_draft_now() {
                    root.report_settings_save_error(e, cx);
                } else {
                    root.update_ghost_completion(cx);
                }
                cx.notify();
            },
        )
        .detach();
        cx.subscribe(
            &view.settings_form.completion_model,
            |root, input, _: &InlineInputEvent, cx| {
                root.settings
                    .edit_completion_model(input.read(cx).value.clone());
                if let Err(e) = root.settings.persist_draft_now() {
                    root.report_settings_save_error(e, cx);
                } else {
                    root.update_ghost_completion(cx);
                }
                cx.notify();
            },
        )
        .detach();
        if !has_cli_target {
            view.restore_session(session, cx);
        } else {
            view.restore_window_only(&session, cx);
        }
        view.apply_startup_cli_args(cx);
        view.update_file_watch_with_cx(cx);
        view.schedule_finish_startup_background(cx);
        view
    }

    fn restore_window_only(&mut self, session: &AppSession, cx: &mut Context<Self>) {
        self.show_welcome = false;
        self.window_state = session.window.clone();
        self.restore_panel_layout(session);
        self.sync_minimap_for_chat(cx);
    }

    fn schedule_finish_startup_background(&mut self, cx: &mut Context<Self>) {
        cx.spawn(async move |view, cx| {
            let bridge = crate::async_util::run_blocking(|| {
                PluginBridge::load_from_config()
            }).await;
            let _ = view.update(cx, |this, cx| {
                this.plugin_bridge = bridge;
                this.finish_startup_background(cx);
            });
        })
        .detach();
    }

    fn finish_startup_background(&mut self, cx: &mut Context<Self>) {
        self.refresh_plugin_commands();
        self.init_update_poller(cx);
        self.init_host_ui(cx);
        self.sync_agent_ctx();
        cx.notify();
    }

    fn apply_startup_cli_args(&mut self, cx: &mut Context<Self>) {
        for arg in std::env::args_os().skip(1) {
            let s = arg.to_string_lossy();
            let trimmed = s.trim_matches('"').trim_matches('\'').trim();
            if crate::host::app_host().accept_deeplink_url(trimmed) {
                self.handle_host_deeplink(trimmed, cx);
                continue;
            }
            if trimmed.is_empty() || trimmed.starts_with('-') {
                continue;
            }
            let raw_path = std::path::PathBuf::from(trimmed);
            let path = if raw_path.is_absolute() {
                raw_path
            } else if let Ok(cwd) = std::env::current_dir() {
                cwd.join(raw_path)
            } else {
                raw_path
            };
            if path.is_dir() || path.is_file() {
                self.finish_switch_to_target(path, cx);
            }
        }
    }

    /// Background idle — yields one frame after paint, then slices with EMA budget (plan §3.4).
    fn ensure_idle_poller(&mut self, cx: &mut Context<Self>) {
        if self.idle_poller_running {
            return;
        }
        self.idle_poller_running = true;
        cx.spawn(async move |view, cx| {
            crate::async_util::sleep(std::time::Duration::from_millis(1)).await;
            loop {
                let outcome = view
                    .update(cx, |this, cx| {
                        if this
                            .idle_typing_pause
                            .is_paused_at(std::time::Instant::now())
                        {
                            return IdleSliceOutcome::Paused;
                        }
                        if this.idle_typing_pause.paused_until.is_some() {
                            this.idle_typing_pause.paused_until = None;
                            this.idle_scheduler.resume();
                        }
                        if this.idle_scheduler.is_paused() {
                            return IdleSliceOutcome::Paused;
                        }
                        let needs_idle = !this.idle_scheduler.is_empty()
                            || this.editor.read(cx).has_pending_highlight();
                        if !needs_idle {
                            this.idle_poller_running = false;
                            return IdleSliceOutcome::Stop;
                        }
                        crate::idle_guard::assert_idle_not_during_prepaint();
                        let progressed = this.poll_idle(cx);
                        if progressed {
                            cx.notify();
                        }
                        if !this.idle_scheduler.is_empty()
                            || this.editor.read(cx).has_pending_highlight()
                        {
                            let ms = this.idle_scheduler.budget().as_millis().max(1) as u64;
                            IdleSliceOutcome::Continue(ms)
                        } else {
                            this.idle_poller_running = false;
                            IdleSliceOutcome::Stop
                        }
                    })
                    .unwrap_or(IdleSliceOutcome::Stop);
                match outcome {
                    IdleSliceOutcome::Stop => break,
                    IdleSliceOutcome::Paused => {
                        crate::async_util::sleep(std::time::Duration::from_millis(20)).await;
                    }
                    IdleSliceOutcome::Continue(ms) => {
                        crate::async_util::sleep(std::time::Duration::from_millis(ms)).await;
                    }
                }
            }
        })
        .detach();
    }

    fn wake_idle_poller(&mut self, cx: &mut Context<Self>) {
        self.ensure_idle_poller(cx);
    }

    fn start_event_maintenance(&self, cx: &mut Context<Self>) {
        let maintenance = self.maintenance_rx.clone();
        cx.spawn(async move |view, cx| loop {
            let maintenance = maintenance.clone();
            let reason = crate::async_util::run_blocking(move || {
                root_wake::wait_for_wake(&maintenance, None)
            })
            .await;
            let _ = view.update(cx, |view, cx| match reason {
                root_wake::WakeReason::Shutdown => {}
                root_wake::WakeReason::Editor(event) => {
                    view.handle_editor_wake(event, cx);
                    if view.editor.read(cx).has_pending_highlight() {
                        view.editor.update(cx, |ed, cx| {
                            let scheduled = ed.poll_highlight_schedule(cx);
                            let changed = ed.poll_highlight();
                            if changed || scheduled {
                                cx.notify();
                            }
                        });
                        if view.editor.read(cx).idle_full_highlight_pending()
                            && !view.editor.read(cx).gate_ctx().skips_syntax_highlight()
                        {
                            view.schedule_idle_highlight_patch(cx);
                        }
                    }
                    view.maybe_report_render_perf(cx);
                }
                root_wake::WakeReason::FileWatch(event) => {
                    view.dispatch_file_watch(event, cx);
                    view.maybe_report_render_perf(cx);
                }
                root_wake::WakeReason::Timeout => {}
            });
        })
        .detach();
    }

    fn on_editor_buffer_edit(&mut self, cx: &mut Context<Self>) {
        let signals = self.editor.read(cx).signals();
        let was_dirty = self.documents.has_documents() && self.documents.active().dirty;
        self.idle_scheduler.clear();
        self.idle_scheduler.pause();
        self.schedule_idle_resume_after_edit(cx);
        let version = self.editor.read(cx).buffer.version();
        let line_count = self.editor.read(cx).buffer.line_count().max(1);
        let scale = self.editor.read(cx).file_scale();
        let gate = self.editor.read(cx).gate_ctx();
        if !gate.skips_bracket_match() {
            let head = self.editor.read(cx).cursor_char_index();
            if EditorView::cursor_adjacent_bracket(&self.editor.read(cx).buffer, head) {
                self.idle_scheduler.schedule_bracket_match(version, head);
            }
        }
        self.schedule_minimap_idle_if_needed(cx);
        if !scale.skips_expensive_aux_refresh() {
            self.idle_scheduler.schedule_line_stats(version, line_count);
        }
        if self.editor.read(cx).idle_full_highlight_pending() && !gate.skips_syntax_highlight() {
            self.idle_scheduler.schedule_highlight_patch(version);
        }
        if !gate.skips_word_wrap() {
            let max_chars = self.editor.read(cx).wrap_max_chars().max(80);
            self.idle_scheduler
                .schedule_word_wrap(version, line_count, max_chars);
        }
        self.sync_editor_to_doc_quiet(cx);
        if let Some(doc_key) = self.loading_doc_key {
            if self.documents.key_at(self.documents.active_index()) == Some(doc_key) {
                if let Some(preview) = self.load_previews.get_mut(&doc_key) {
                    let txs = self
                        .editor
                        .update(cx, |ed, _| ed.buffer.take_pending_replay_transactions());
                    preview.transactions.extend(txs);
                }
            }
        }
        if self.editor_secondary.is_some() {
            self.sync_editors_bidirectional(cx);
        }
        let now_dirty = self.documents.has_documents() && self.documents.active().dirty;
        let dirty_flipped = was_dirty != now_dirty;
        let mask = invalidate_mask_for_event(
            RootWakeEvent::BufferEdit,
            &self.panel_render_state,
            signals,
            dirty_flipped,
            self.sidebar_tab,
        );
        if mask.sidebar_aux {
            self.schedule_aux_idle(cx);
        }
        if mask.status_bar {
            self.sync_status_bar_chrome(cx);
        }
        if mask.tabs {
            self.sync_tab_strip_chrome(cx);
        }
        if now_dirty {
            if let Some(backup_id) = self.ensure_doc_backup_id(self.documents.active_index()) {
                let _ = backup_id;
            }
            self.mark_backup_dirty(cx);
        }
        if self.editor.read(cx).ghost_enabled() {
            self.sync_ghost_related_snippets(cx);
            self.editor.update(cx, |ed, cx| ed.poll_ghost_pending(cx));
        }
        self.wake_idle_poller(cx);
    }

    fn sync_ghost_related_snippets(&self, cx: &mut Context<Self>) {
        let ed = self.editor.read(cx);
        let active_path = ed.buffer.meta().path.clone();
        let cursor = ed.cursor_char_index();
        let hint_start = cursor.saturating_sub(40);
        let hint = ed
            .buffer
            .slice_chars(hint_start, cursor.saturating_sub(hint_start));
        let others = self.documents.docs.iter().filter_map(|d| {
            if d.load_state != crate::documents::DocLoadState::Loaded {
                return None;
            }
            if d.buffer.line_count() >= crate::editor::HUGE_FILE_LINE_THRESHOLD {
                return None;
            }
            let len = d.buffer.len().min(4000);
            Some((d.path.clone(), d.buffer.slice_chars(0, len)))
        });
        let snippets = crate::completion_pack::gather_related_snippets(
            active_path.as_deref(),
            self.workspace.as_ref().map(|w| w.root.as_path()),
            others,
            &hint,
            3,
            200,
        );
        self.editor
            .update(cx, |ed, _| ed.set_related_snippets(snippets));
    }

    fn sync_ghost_related_snippets_for(&self, editor: &Entity<EditorView>, cx: &mut Context<Self>) {
        let ed = editor.read(cx);
        let active_path = ed.buffer.meta().path.clone();
        let cursor = ed.cursor_char_index();
        let hint_start = cursor.saturating_sub(40);
        let hint = ed
            .buffer
            .slice_chars(hint_start, cursor.saturating_sub(hint_start));
        let others = self.documents.docs.iter().filter_map(|d| {
            if d.load_state != crate::documents::DocLoadState::Loaded {
                return None;
            }
            if d.buffer.line_count() >= crate::editor::HUGE_FILE_LINE_THRESHOLD {
                return None;
            }
            let len = d.buffer.len().min(4000);
            Some((d.path.clone(), d.buffer.slice_chars(0, len)))
        });
        let snippets = crate::completion_pack::gather_related_snippets(
            active_path.as_deref(),
            self.workspace.as_ref().map(|w| w.root.as_path()),
            others,
            &hint,
            3,
            200,
        );
        editor.update(cx, |ed, _| ed.set_related_snippets(snippets));
    }

    /// Resume idle work after the typing debounce window (plan §3.4 input preemption).
    fn schedule_idle_resume_after_edit(&mut self, cx: &mut Context<Self>) {
        let gen = self.idle_typing_pause.on_edit();
        cx.spawn(async move |view, cx| {
            crate::async_util::sleep(crate::idle_typing_pause::IdleTypingPause::pause_duration())
                .await;
            let _ = view.update(cx, |this, cx| {
                if !this.idle_typing_pause.try_clear_pause(gen) {
                    return;
                }
                this.idle_scheduler.resume();
                if !this.idle_scheduler.is_empty() || this.editor.read(cx).has_pending_highlight() {
                    this.wake_idle_poller(cx);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn handle_editor_wake(&mut self, event: RootWakeEvent, cx: &mut Context<Self>) {
        match event {
            RootWakeEvent::BufferEdit => {
                self.on_editor_buffer_edit(cx);
            }
            RootWakeEvent::CursorOrSelection => {
                let signals = self.editor.read(cx).signals();
                self.sync_ghost_related_snippets(cx);
                self.editor.update(cx, |ed, cx| {
                    ed.poll_ghost_pending(cx);
                    ed.poll_bracket_match(cx);
                });
                let mask = invalidate_mask_for_event(
                    event,
                    &self.panel_render_state,
                    signals,
                    false,
                    self.sidebar_tab,
                );
                if mask.status_bar {
                    self.sync_status_bar_chrome(cx);
                }
            }
        }
    }

    fn sync_secondary_scroll(&mut self, cx: &mut Context<Self>) {
        if !self.sync_scroll {
            return;
        }
        let Some(sec) = &self.editor_secondary else {
            return;
        };
        let scroll = self.editor.read(cx).scroll_line();
        sec.update(cx, |ed, cx| {
            if ed.scroll_line != scroll {
                ed.scroll_line = scroll;
                cx.notify();
            }
        });
    }

    fn sync_primary_scroll_from_secondary(&mut self, cx: &mut Context<Self>) {
        if !self.sync_scroll {
            return;
        }
        let Some(sec) = &self.editor_secondary else {
            return;
        };
        let scroll = sec.read(cx).scroll_line();
        self.editor.update(cx, |ed, cx| {
            if ed.scroll_line != scroll {
                ed.scroll_line = scroll;
                cx.notify();
            }
        });
    }

    fn ensure_secondary_editor(&mut self, cx: &mut Context<Self>) {
        if self.editor_secondary.is_some() {
            return;
        }
        let buffer = self.editor.read(cx).buffer.fork_for_view();
        let wake_tx = self.root_wake_tx.clone();
        let sec = cx.new(|c| {
            let mut ed = EditorView::with_buffer(c, buffer);
            ed.set_root_wake(wake_tx);
            let ghost_on = photonix_settings::with_user_settings(|s| s.ai.ghost_completion);
            ed.set_ghost_enabled(ghost_on);
            ed
        });
        self.last_secondary_version = sec.read(cx).buffer_version();
        let sec_clone = sec.clone();
        self.editor_secondary = Some(sec);
        self.sync_minimap_for_chat(cx);
        cx.subscribe(&sec_clone, |root, _editor, event, cx| match event {
            crate::editor::EditorUiEvent::BufferEdit => {
                root.sync_primary_from_secondary(cx);
                if let Some(sec) = &root.editor_secondary {
                    root.sync_ghost_related_snippets_for(sec, cx);
                    sec.update(cx, |ed, cx| ed.poll_ghost_pending(cx));
                }
            }
            crate::editor::EditorUiEvent::CursorOrSelection => {
                root.sync_primary_scroll_from_secondary(cx);
                if let Some(sec) = &root.editor_secondary {
                    root.sync_ghost_related_snippets_for(sec, cx);
                    sec.update(cx, |ed, cx| ed.poll_ghost_pending(cx));
                }
            }
            crate::editor::EditorUiEvent::SaveRequested => {
                if !root.save_dialog_open {
                    root.pending_window_action = Some(PendingWindowAction::Save);
                    cx.notify();
                }
            }
            crate::editor::EditorUiEvent::SaveAsRequested => {
                if !root.save_dialog_open {
                    root.pending_window_action = Some(PendingWindowAction::SaveAs);
                    cx.notify();
                }
            }
            crate::editor::EditorUiEvent::GotoDefinitionRequested => {
                root.trigger_navigation(NavQueryKind::Definition, cx);
            }
            crate::editor::EditorUiEvent::CtrlHoverChanged(info) => {
                root.on_ctrl_hover_changed(info.clone(), cx);
            }
        })
        .detach();
    }

    fn schedule_idle_highlight_patch(&mut self, cx: &mut Context<Self>) {
        let version = self.editor.read(cx).buffer.version();
        self.idle_scheduler.schedule_highlight_patch(version);
        self.wake_idle_poller(cx);
    }

    fn sync_status_bar_chrome(&mut self, cx: &mut Context<Self>) {
        let editor_ref = self.editor.read(cx);
        let signals = editor_ref.signals();
        let doc_dirty = self.documents.has_documents() && self.documents.active().dirty;
        if !self
            .status_cache
            .needs_refresh(signals, doc_dirty, self.host_epoch)
            && self.file_load.is_none()
        {
            return;
        }
        let (line, col) = editor_ref.cursor_line_col();
        let meta = editor_ref.buffer.meta().clone();
        let file_load_message = self.file_load.as_ref().map(|load| {
            photonix_i18n::translate(
                "status.file_loading",
                &[
                    ("name", &load.display_name()),
                    ("percent", &load.percent().to_string()),
                ],
            )
            .unwrap_or_else(|_| {
                t("status.file_loading")
                    .replace("{name}", &load.display_name())
                    .replace("{percent}", &load.percent().to_string())
            })
        });
        let file_load_center = self.file_load.is_some();
        let is_large_file = editor_ref.file_scale() != crate::editor::FileScale::Normal;
        let large_file_badge = editor_ref.file_scale_status_label().unwrap_or_default();
        let large_file_tooltip = editor_ref.file_scale_tooltip();
        let feature_buttons: Vec<(String, u8, bool)> = editor_ref
            .feature_override_buttons()
            .into_iter()
            .map(|(label, kind, on)| (label, kind.as_u8(), on))
            .collect();

        let doc_len = editor_ref.buffer.len();
        let line_count = editor_ref.buffer.line_count();
        let primary_sel = editor_ref.buffer.primary_selection();
        let curr_pos = primary_sel.head() + 1;
        let (sel_chars, sel_lines) = if primary_sel.is_empty() {
            (0, 0)
        } else {
            let range = primary_sel.range();
            let chars = range.len();
            let start_line = editor_ref.buffer.offset_to_line_col(range.start).0;
            let end_line = editor_ref.buffer.offset_to_line_col(range.end).0;
            let lines = end_line.saturating_sub(start_line) + 1;
            (chars, lines)
        };
        let doc_size = crate::status_bar::format_status_doc_size(doc_len, line_count);
        let cursor_pos = crate::status_bar::format_status_cur_pos(
            line + 1,
            col + 1,
            curr_pos,
            sel_chars,
            sel_lines,
        );
        let eol_str = crate::status_bar::status_bar_eol_label(meta.eol).to_string();
        let lang_str = crate::status_bar::status_bar_language_label(&meta);

        let status_info = StatusBarInfo {
            line: line + 1,
            col: col + 1,
            encoding: meta.encoding.clone(),
            eol: eol_label(meta.eol).to_string(),
            language: language_label(&meta),
            modified: doc_dirty,
            center_message: if let Some(msg) = file_load_message {
                msg
            } else if let Some(doc) = self.documents.docs.get(self.documents.active_index()) {
                if let Some(msg) = &doc.backup_skipped {
                    msg.clone()
                } else if let Some(label) = editor_ref.file_scale_status_label() {
                    label
                } else if self.macro_rec.is_recording() {
                    t("status.macro_recording")
                } else {
                    editor_status_for_bar(
                        editor_ref.status_message(),
                        editor_ref.needs_ai_preview_bar(),
                    )
                }
            } else if let Some(label) = editor_ref.file_scale_status_label() {
                label
            } else if self.macro_rec.is_recording() {
                t("status.macro_recording")
            } else {
                editor_status_for_bar(
                    editor_ref.status_message(),
                    editor_ref.needs_ai_preview_bar(),
                )
            },
            ai_status: if self.chat_panel.busy {
                t("status.ai_agent_busy")
            } else if editor_ref.ghost_in_flight() {
                t("status.ghost_requesting")
            } else if self.agent_ctx.is_some() {
                t("status.ai_agent")
            } else {
                String::new()
            },
            crumbs: {
                let roots: Vec<_> = self
                    .workspace
                    .as_ref()
                    .map(|ws| ws.all_roots().map(|p| p.to_path_buf()).collect())
                    .unwrap_or_default();
                breadcrumb_segments(&roots, meta.path.as_deref())
            },
            doc_len,
            line_count,
            curr_pos,
            sel_chars,
            sel_lines,
            typing_mode: "INS".to_string(),
        };
        let left = format_status_left(&status_info);
        let line_col = format_status_line_col(&status_info);
        let center = format_status_center(&status_info);
        let right = format_status_right(
            &status_info,
            &self.status_theme_label,
            &self.status_locale_label,
        );
        self.status_cache.store(
            left.clone(),
            center.clone(),
            right.clone(),
            signals,
            doc_dirty,
            self.host_epoch,
        );
        self.panel_render_state.mark_status(signals);
        self.status_bar_epoch = self.status_bar_epoch.wrapping_add(1);
        let epoch = self.status_bar_epoch;
        let theme = self.status_theme_label.clone();
        let locale = self.status_locale_label.clone();
        crate::perf_counters::count_notify();
        self.status_bar_chrome.update(cx, |bar, cx| {
            bar.left = left;
            bar.line_col = line_col;
            bar.modified = status_info.modified;
            bar.ai_status = status_info.ai_status.clone();
            bar.center_text = status_info.center_message.clone();
            bar.center = center;
            bar.encoding = meta.encoding.clone();
            bar.eol = eol_str;
            bar.language = lang_str;
            bar.doc_size = doc_size;
            bar.cursor_pos = cursor_pos;
            bar.typing_mode = "INS".to_string();
            bar.theme = theme;
            bar.locale = locale;
            bar.crumbs = status_info.crumbs.clone();
            bar.epoch = epoch;
            bar.center_clickable = false;
            bar.center_cancel_load = file_load_center;
            bar.feature_buttons = feature_buttons;
            bar.is_large_file = is_large_file;
            bar.large_file_badge = large_file_badge;
            bar.large_file_tooltip = large_file_tooltip;
            bar.update_chip = if self.update_controller.chip_visible() {
                crate::update_ui::format_update_chip(&self.update_controller)
            } else {
                None
            };
            bar.update_ready = self.update_controller.is_ready_to_restart();
            bar.plan_badge = None;
            if let Some(chip) = crate::host::app_host().credits_chip() {
                bar.credits_label = Some(chip.label);
                bar.credits_low = chip.is_low;
            } else {
                bar.credits_label = None;
                bar.credits_low = false;
            }
            cx.notify();
        });
    }

    fn sync_tab_strip_chrome(&mut self, cx: &mut Context<Self>) {
        let tabs: Vec<_> = self
            .documents
            .tabs()
            .map(|(i, title)| {
                let dirty = self.documents.docs[i].dirty;
                let path = self.documents.docs[i].path.clone();
                (i, title.to_string(), dirty, path)
            })
            .collect();
        let active = self.documents.active_index();
        let show_arrows = self.tab_strip_needs_arrows(tabs.len());
        let show_preview_toggle = self.documents.has_documents() && self.active_doc_is_markdown(cx);
        let preview_active = self.active_md_center_preview(cx);
        self.tab_strip_epoch = self.tab_strip_epoch.wrapping_add(1);
        let epoch = self.tab_strip_epoch;
        self.tab_strip_chrome.update(cx, |strip, cx| {
            strip.tabs = tabs;
            strip.active = active;
            strip.show_arrows = show_arrows;
            strip.show_preview_toggle = show_preview_toggle;
            strip.preview_active = preview_active;
            strip.epoch = epoch;
            cx.notify();
        });
    }

    fn sync_file_tree_chrome(&mut self, cx: &mut Context<Self>) {
        let active_path = self.editor.read(cx).buffer.meta().path.clone();
        let filter_query = self.file_tree_filter_input.read(cx).value.clone();
        let workspace = self
            .workspace
            .as_ref()
            .filter(|w| !w.root.is_file())
            .map(|w| (w.root.as_path(), w.name.as_str()));
        let visible = std::sync::Arc::new(build_visible_tree_rows(
            &self.file_tree_entries,
            &self.file_tree_expanded,
            &filter_query,
            active_path.as_deref(),
            workspace,
        ));
        self.file_tree_chrome.update(cx, |tree, cx| {
            tree.visible = visible;
            tree.epoch = self.file_tree_epoch;
            cx.notify();
        });
    }

    fn sidebar_panel_is_current(&self, cx: &Context<Self>) -> bool {
        let panel = self.sidebar_panel_chrome.read(cx);
        let shell_changed = panel.tab != self.sidebar_tab
            || panel.has_workspace != self.workspace.is_some()
            || panel.epoch != self.file_tree_epoch;
        let body_changed = match self.sidebar_tab {
            SidebarTab::Files => false,
            SidebarTab::Tasks => {
                panel.task_title != self.task_meta.title
                    || panel.checklist.len() != self.task_meta.checklist.len()
                    || panel
                        .checklist
                        .iter()
                        .zip(self.task_meta.checklist.iter())
                        .any(|(a, b)| a.0 != b.text || a.1 != b.done)
            }
            SidebarTab::Outline => {
                !std::sync::Arc::ptr_eq(&panel.outline, &self.outline_entries_cache)
            }
            SidebarTab::Preview => {
                panel.preview_version != self.sidebar_preview_cache.0
                    || panel.preview_disabled
                        != self.editor.read(cx).gate_ctx().skips_sidebar_preview()
            }
            SidebarTab::Subtitles => panel.subtitle_version != self.subtitle_cache_version,
            SidebarTab::Diagnostics => {
                panel.lsp_message != self.lsp_panel.message
                    || panel.lsp_diagnostics.as_slice() != self.lsp_panel.diagnostics.as_slice()
            }
        };
        !crate::chrome_entities::sidebar_panel_needs_refresh(
            self.sidebar_tab,
            shell_changed,
            body_changed,
        )
    }

    fn sync_sidebar_panel_chrome(&mut self, cx: &mut Context<Self>) {
        if self.sidebar_panel_is_current(cx) {
            return;
        }
        let tab = self.sidebar_tab;
        let has_workspace = self.workspace.is_some();
        let epoch = self.file_tree_epoch;
        let task_title = self.task_meta.title.clone();
        let checklist = self
            .task_meta
            .checklist
            .iter()
            .map(|item| (item.text.clone(), item.done))
            .collect::<Vec<_>>();
        let outline = std::sync::Arc::clone(&self.outline_entries_cache);
        let preview_disabled = self.editor.read(cx).gate_ctx().skips_sidebar_preview();
        let preview_version = self.sidebar_preview_cache.0;
        let preview = std::sync::Arc::clone(&self.sidebar_preview_cache.1);
        self.sidebar_preview.update(cx, |p, cx| {
            p.set_preview(std::sync::Arc::clone(&preview), preview_version, preview_disabled);
            cx.notify();
        });
        let subtitle_version = self.subtitle_cache_version;
        let subtitle_labels = std::sync::Arc::new(
            self.subtitle_panel
                .rows
                .iter()
                .map(|row| {
                    format!(
                        "#{} {}-{}ms",
                        row.entry.index, row.entry.start_ms, row.entry.end_ms
                    )
                })
                .collect::<Vec<_>>(),
        );
        let lsp_message = self.lsp_panel.message.clone();
        let lsp_diagnostics = std::sync::Arc::new(self.lsp_panel.diagnostics.clone());
        self.sidebar_panel_chrome.update(cx, |panel, cx| {
            panel.tab = tab;
            panel.has_workspace = has_workspace;
            panel.epoch = epoch;
            panel.task_title = task_title;
            panel.checklist = checklist;
            panel.outline = outline;
            panel.preview_disabled = preview_disabled;
            panel.preview_version = preview_version;
            panel.preview = preview;
            panel.subtitle_version = subtitle_version;
            panel.subtitle_labels = subtitle_labels;
            panel.lsp_message = lsp_message;
            panel.lsp_diagnostics = lsp_diagnostics;
            cx.notify();
        });
    }

    fn sync_chat_messages_chrome(&mut self, cx: &mut Context<Self>) {
        let content_w = px((self.chat_panel_width - 40.).max(120.));
        let bubble_max_w = px((self.chat_panel_width - 64.).max(100.));
        let streaming_index = if self.chat_panel.busy {
            self.chat_panel
                .messages
                .iter()
                .rposition(|m| m.role == crate::chat_panel::ChatRole::Assistant)
        } else {
            None
        };
        // O(1) Arc hand-off (plan 三期 U3.2): the message history is deep-copied
        // exactly once per content change, never per frame / per mouse-move.
        let messages = std::sync::Arc::new(self.chat_panel.messages.clone());
        crate::perf_counters::count_chat_message_clone(self.chat_panel.messages.len());
        self.chat_messages_chrome.update(cx, |chat, cx| {
            chat.messages = messages;
            chat.content_w = content_w;
            chat.bubble_max_w = bubble_max_w;
            chat.streaming_index = streaming_index;
            chat.epoch = chat.epoch.wrapping_add(1);
            cx.notify();
        });
        if self.chat_panel.busy {
            // Follow the stream to the newest line, but do not yank the user
            // back down if they scrolled up to read earlier output.
            let max = self.chat_scroll.max_offset().height.max(px(0.));
            let offset = (-self.chat_scroll.offset().y).max(px(0.));
            if max - offset <= px(32.) {
                // Applied during the next prepaint with fresh content bounds,
                // so the last streamed line is always fully visible.
                self.chat_scroll.scroll_to_bottom();
            }
        }
    }

    /// Width-only chrome sync for the drag path (plan 三期 U3.2): touches two
    /// scalars, never the message history.
    fn sync_chat_widths_chrome(&mut self, cx: &mut Context<Self>) {
        let content_w = px((self.chat_panel_width - 40.).max(120.));
        let bubble_max_w = px((self.chat_panel_width - 64.).max(100.));
        self.chat_messages_chrome.update(cx, |chat, cx| {
            chat.content_w = content_w;
            chat.bubble_max_w = bubble_max_w;
            cx.notify();
        });
    }

    fn note_self_write(&mut self, path: &Path) {
        self.self_write_until.insert(
            path.to_path_buf(),
            Instant::now() + std::time::Duration::from_secs(3),
        );
    }

    /// Refresh the stored disk fingerprint in the background (plan Kate §5.5).
    fn refresh_disk_fingerprint(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        cx.spawn(async move |view, cx| {
            let probe_path = path.clone();
            let fp = crate::async_util::run_blocking(move || {
                crate::fs_io::file_fingerprint(&probe_path)
            })
            .await;
            if let Some(fp) = fp {
                let _ = view.update(cx, |this, _| {
                    this.disk_fingerprints.insert(path, fp);
                });
            }
        })
        .detach();
    }

    fn should_ignore_file_watch(&mut self, path: &Path) -> bool {
        self.self_write_until
            .retain(|_, until| *until > Instant::now());
        self.self_write_until
            .keys()
            .any(|p| paths_refer_to_same_file(p, path))
    }

    fn dispatch_file_watch(&mut self, event: FileWatchEvent, cx: &mut Context<Self>) {
        match event {
            FileWatchEvent::FileChanged(path) => {
                if self.should_ignore_file_watch(&path) {
                    return;
                }
                if self.editor.read(cx).tail_follow
                    && self
                        .editor
                        .read(cx)
                        .buffer
                        .meta()
                        .path
                        .as_ref()
                        .is_some_and(|p| paths_refer_to_same_file(p, &path))
                {
                    self.poll_tail_follow(cx);
                } else {
                    self.prompt_reload_path(path, cx);
                }
            }
            FileWatchEvent::WorkspaceChanged(path) => {
                if self.should_ignore_file_watch(&path) {
                    return;
                }
                if self
                    .editor
                    .read(cx)
                    .buffer
                    .meta()
                    .path
                    .as_ref()
                    .is_some_and(|p| p.starts_with(&path) || path.starts_with(p))
                {
                    if let Some(file) = self.editor.read(cx).buffer.meta().path.clone() {
                        if self.should_ignore_file_watch(&file) {
                            return;
                        }
                        self.prompt_reload_path(file, cx);
                    }
                } else {
                    self.refresh_file_tree(cx);
                }
            }
        }
    }

    fn persist_minimap_to_doc(&mut self, doc_idx: usize, cx: &mut Context<Self>) {
        if doc_idx == UNLOADED_DOC_IDX {
            return;
        }
        let snap = self.editor.read(cx).minimap_snapshot();
        if let Some(doc) = self.documents.docs.get_mut(doc_idx) {
            doc.minimap = snap;
        }
    }

    /// Rebuild only when the visible snapshot is missing or behind the buffer.
    fn schedule_minimap_idle_if_needed(&mut self, cx: &mut Context<Self>) {
        if self.editor.read(cx).minimap_cache_fresh() {
            self.pdf_view = None;
            self.image_view = None;
            self.idle_scheduler.cancel_minimap_tasks();
            return;
        }
        let version = self.editor.read(cx).buffer.version();
        let line_count = self.editor.read(cx).buffer.line_count().max(1);
        let gate = self.editor.read(cx).gate_ctx();
        if gate.uses_virtual_minimap() {
            self.idle_scheduler
                .schedule_virtual_minimap(version, line_count);
        } else {
            self.idle_scheduler
                .schedule_minimap_bars(version, line_count);
        }
        self.wake_idle_poller(cx);
    }

    fn schedule_aux_idle(&mut self, cx: &mut Context<Self>) {
        if self.session_restore_in_progress || self.pending_initial_load {
            return;
        }
        let (version, language, gate, skips_stats) = {
            let editor_ref = self.editor.read(cx);
            (
                editor_ref.buffer_version(),
                editor_ref.buffer.meta().language,
                editor_ref.gate_ctx(),
                editor_ref.gate_ctx().skips_expensive_aux_refresh(),
            )
        };
        if matches!(language, photonix_core::LanguageHint::Srt)
            && self.sidebar_visible
            && self.sidebar_tab == crate::sidebar::SidebarTab::Subtitles
            && !gate.skips_outline_subtitle()
        {
            self.idle_scheduler.schedule_subtitle(version, language);
        }
        if self.sidebar_visible
            && self.sidebar_tab == crate::sidebar::SidebarTab::Outline
            && !gate.skips_outline_subtitle()
        {
            self.idle_scheduler.schedule_outline(version);
        }
        self.schedule_minimap_idle_if_needed(cx);
        if !skips_stats {
            let line_count = self.editor.read(cx).buffer.line_count().max(1);
            self.idle_scheduler.schedule_line_stats(version, line_count);
        }
        self.wake_idle_poller(cx);
    }

    /// Unified idle poll �?dispatches root-side tasks (subtitle, outline)
    /// and editor-side tasks (minimap bars, line stats) from a single queue
    /// with a single EMA estimator and dual-band budget.
    fn poll_idle(&mut self, cx: &mut Context<Self>) -> bool {
        crate::idle_guard::assert_idle_not_during_prepaint();
        if self
            .idle_typing_pause
            .is_paused_at(std::time::Instant::now())
        {
            self.idle_scheduler.pause();
            return false;
        }
        if self.idle_typing_pause.paused_until.is_some() {
            self.idle_typing_pause.paused_until = None;
            self.idle_scheduler.resume();
        }
        if self.idle_scheduler.is_paused() {
            return false;
        }
        if self.idle_scheduler.is_empty() && !self.editor.read(cx).has_pending_highlight() {
            return false;
        }
        let scrolling = self.editor.read(cx).scroll_in_progress();
        self.idle_scheduler.set_scrolling(scrolling);
        debug_assert_eq!(self.idle_scheduler.scrolling(), scrolling);
        let mut progressed = false;
        let step_budget = self.idle_scheduler.begin_step_budget();
        let chunk_lines = step_budget.lines;
        while !crate::idle_scheduler::IdleScheduler::step_budget_exhausted(&step_budget) {
            let highlight_changed = self.editor.update(cx, |ed, cx| {
                let scheduled = ed.poll_highlight_schedule(cx);
                let changed = ed.poll_highlight();
                if changed {
                    tracing::debug!(
                        target: "perf",
                        version = ed.buffer.version(),
                        "syntax highlight applied"
                    );
                    cx.notify();
                }
                changed || scheduled
            });
            if self.editor.read(cx).idle_full_highlight_pending()
                && !self.editor.read(cx).gate_ctx().skips_syntax_highlight()
            {
                self.schedule_idle_highlight_patch(cx);
            }
            if highlight_changed {
                progressed = true;
            }
            if crate::idle_scheduler::IdleScheduler::step_budget_exhausted(&step_budget) {
                break;
            }
            let Some(mut task) = self.idle_scheduler.pop_front() else {
                break;
            };
            if self.active_md_center_preview(cx) && self.center_preview.read(cx).is_loading_more {
                match &task {
                    UnifiedIdleTask::MinimapBars { .. }
                    | UnifiedIdleTask::VirtualMinimap { .. }
                    | UnifiedIdleTask::LineStats { .. }
                    | UnifiedIdleTask::BracketMatch { .. }
                    | UnifiedIdleTask::HighlightPatch { .. }
                    | UnifiedIdleTask::WordWrap { .. } => {
                        self.idle_scheduler.push_back(task);
                        break;
                    }
                    _ => {}
                }
            }
            let slice_start = std::time::Instant::now();
            let done = self.dispatch_unified_idle_task(&mut task, chunk_lines, cx);
            self.idle_scheduler
                .record_step_work(chunk_lines.max(1), slice_start.elapsed());
            progressed = true;
            if !done {
                self.idle_scheduler.push_front(task);
                break;
            }
        }
        progressed
    }

    fn dispatch_unified_idle_task(
        &mut self,
        task: &mut UnifiedIdleTask,
        chunk_lines: usize,
        cx: &mut Context<Self>,
    ) -> bool {
        match task {
            UnifiedIdleTask::Subtitle {
                version,
                language,
                next_line,
            } => self.poll_idle_subtitle(*version, *language, next_line, chunk_lines, cx),
            UnifiedIdleTask::Outline {
                version,
                line,
                partial,
            } => self.poll_idle_outline(*version, line, partial, chunk_lines, cx),
            UnifiedIdleTask::SidebarPreview { version } => {
                let current = self.editor.read(cx).buffer_version();
                if *version != current {
                    true
                } else {
                    let disabled = self.editor.read(cx).gate_ctx().skips_sidebar_preview();
                    let blocks = if disabled {
                        std::sync::Arc::new(Vec::new())
                    } else {
                        let text = prefix_chars(&self.editor.read(cx).buffer, crate::markdown::PREVIEW_FIRST_SCREEN_SLICE_CHARS);
                        std::sync::Arc::new(crate::preview::parse_markdown_blocks(&text))
                    };
                    self.sidebar_preview_cache = (current, std::sync::Arc::clone(&blocks));
                    self.sidebar_preview.update(cx, |p, cx| {
                        p.set_preview(blocks, current, disabled);
                        cx.notify();
                    });
                    true
                }
            }
            UnifiedIdleTask::CenterPreview { version, path: _ } => {
                let current = self.editor.read(cx).buffer_version();
                if *version != current {
                    return true;
                }
                self.refresh_center_preview(cx);
                true
            }
            UnifiedIdleTask::MinimapBars {
                version,
                next_line,
                line_count,
                max_line_len,
                bars,
            } => self.editor.update(cx, |ed, _| {
                ed.poll_idle_minimap(*version, next_line, *line_count, max_line_len, bars)
            }),
            UnifiedIdleTask::LineStats {
                version,
                next_line,
                line_count,
                max_len,
            } => self.editor.update(cx, |ed, _| {
                ed.poll_idle_line_stats(*version, next_line, *line_count, max_len)
            }),
            UnifiedIdleTask::BracketMatch { version, head } => {
                let mut done = true;
                self.editor.update(cx, |ed, cx| {
                    done = ed.poll_idle_bracket(*version, *head);
                    if done {
                        cx.notify();
                    }
                });
                done
            }
            UnifiedIdleTask::HighlightPatch { version } => {
                let current = self.editor.read(cx).buffer.version();
                if *version != current {
                    true
                } else {
                    self.editor.update(cx, |ed, cx| {
                        ed.poll_idle_highlight_patch(*version, chunk_lines, cx)
                    })
                }
            }
            UnifiedIdleTask::WordWrap {
                version,
                next_line,
                line_count,
                max_chars,
            } => self.editor.update(cx, |ed, _| {
                ed.poll_idle_word_wrap(*version, next_line, *line_count, *max_chars, chunk_lines)
            }),
            UnifiedIdleTask::VirtualMinimap {
                version,
                next_bucket,
                line_count,
                bars,
            } => self.editor.update(cx, |ed, _| {
                ed.poll_idle_virtual_minimap(*version, next_bucket, *line_count, bars)
            }),
        }
    }

    fn maybe_report_render_perf(&mut self, cx: &mut Context<Self>) {
        self.perf_render_frames += 1;
        let report = self
            .perf_last_report
            .map(|t| t.elapsed() >= std::time::Duration::from_secs(5))
            .unwrap_or(true);
        if !report {
            return;
        }
        if crate::ui::UiManager::sync_system_theme_if_needed() {
            self.after_appearance_change(None, cx);
        }
        if self.perf_render_frames > 0 {
            photonix_logging::px_debug!(
                target: "perf",
                op = "editor.paint",
                phase = "ok",
                frames = self.perf_render_frames,
                frame_id = crate::perf_counters::frame_id(),
                prepaint_ms = crate::perf_counters::prepaint_ms(),
                paint_ms = crate::perf_counters::paint_ms(),
                input_to_prepaint_ms = crate::perf_counters::input_to_prepaint_ms(),
                prepaint_to_paint_ms = crate::perf_counters::prepaint_to_paint_ms(),
                notifies = crate::perf_counters::take_notify_count(),
                shape_misses = crate::perf_counters::take_shape_miss_count(),
                materializations = crate::perf_counters::take_materialization_count(),
                "root render perf (5s, proxy SLA)"
            );
        }
        self.perf_render_frames = 0;
        self.perf_last_report = Some(std::time::Instant::now());
    }

    fn poll_idle_subtitle(
        &mut self,
        version: u64,
        language: photonix_core::LanguageHint,
        next_line: &mut usize,
        chunk_lines: usize,
        cx: &Context<Self>,
    ) -> bool {
        if self.subtitle_cache_version == version {
            return true;
        }
        let editor_ref = self.editor.read(cx);
        let line_count = editor_ref.buffer.line_count();
        let viewport_only = line_count >= editor_ref.large_file_viewport_threshold();
        if *next_line == 0 && viewport_only {
            let visible = editor_ref.visible_line_range();
            *next_line = visible.start.saturating_sub(OUTLINE_VIEWPORT_OVERSCAN);
            self.subtitle_panel.reset_buffer();
        }
        let scan_end = if viewport_only {
            let visible = editor_ref.visible_line_range();
            (visible.end + OUTLINE_VIEWPORT_OVERSCAN).min(line_count)
        } else {
            line_count
        };
        if *next_line >= scan_end {
            self.subtitle_cache_version = version;
            self.subtitle_cache_language = language;
            return true;
        }
        let end = (*next_line + chunk_lines).min(scan_end);
        let mut chunk = String::new();
        crate::editor::buffer_search::for_each_line_chunk(
            &editor_ref.buffer,
            *next_line,
            end,
            |part| chunk.push_str(part),
        );
        if *next_line == 0 && !viewport_only {
            self.subtitle_panel.reset_buffer();
        }
        self.subtitle_panel.append_from_buffer(&chunk, language);
        *next_line = end;
        if end >= scan_end {
            self.subtitle_cache_version = version;
            self.subtitle_cache_language = language;
            self.panel_render_state.mark_aux(editor_ref.signals());
            true
        } else {
            false
        }
    }

    fn poll_idle_outline(
        &mut self,
        version: u64,
        line: &mut usize,
        partial: &mut Vec<(usize, String)>,
        chunk_lines: usize,
        cx: &Context<Self>,
    ) -> bool {
        if self.outline_cache_version == version {
            return true;
        }
        let editor_ref = self.editor.read(cx);
        let line_count = editor_ref.buffer.line_count();
        let viewport_only = line_count >= editor_ref.large_file_viewport_threshold();
        if *line == 0 {
            partial.clear();
            if viewport_only {
                let visible = editor_ref.visible_line_range();
                *line = visible.start.saturating_sub(OUTLINE_VIEWPORT_OVERSCAN);
            }
        }
        let scan_end = if viewport_only {
            let visible = editor_ref.visible_line_range();
            (visible.end + OUTLINE_VIEWPORT_OVERSCAN).min(line_count)
        } else {
            line_count
        };
        if *line >= scan_end {
            self.outline_cache_version = version;
            return true;
        }
        let end = (*line + chunk_lines).min(scan_end);
        let language = editor_ref.buffer.meta().language;
        if language == photonix_core::LanguageHint::Markdown {
            let mut chunk = String::new();
            crate::editor::buffer_search::for_each_line_chunk(&editor_ref.buffer, *line, end, |part| {
                chunk.push_str(part)
            });
            for (ln, title) in markdown_outline(&chunk) {
                partial.push((ln + *line, title));
            }
            *line = end;
        } else if *line == 0 {
            let path = editor_ref
                .buffer
                .meta()
                .path
                .clone()
                .unwrap_or_else(|| PathBuf::from("untitled"));
            let full_text = editor_ref.buffer.slice_chars(0, editor_ref.buffer.len());
            let symbols = photonix_syntax::extract_symbols(&path, &full_text, language);
            for sym in symbols {
                let label = if let Some(container) = &sym.container_name {
                    format!("{} {}::{}", sym.kind.badge(), container, sym.name)
                } else {
                    format!("{} {}", sym.kind.badge(), sym.name)
                };
                partial.push((sym.line, label));
            }
            *line = scan_end;
        } else {
            *line = scan_end;
        }
        if end >= scan_end {
            self.outline_entries_cache = std::sync::Arc::new(std::mem::take(partial));
            self.outline_cache_version = version;
            self.panel_render_state
                .mark_aux(self.editor.read(cx).signals());
            true
        } else {
            false
        }
    }

    fn active_doc_is_loaded_in_editor(&self) -> bool {
        self.documents.has_documents()
            && self.loaded_doc_identity_matches(self.documents.active_index())
    }

    /// Language for the active tab. When the tab is loaded in the editor, read from
    /// the editor buffer �?the document slot holds an empty placeholder after swap.
    pub(crate) fn active_doc_path(&self, cx: &App) -> Option<PathBuf> {
        if !self.documents.has_documents() {
            return None;
        }
        let doc = self.documents.active();
        doc.path.clone().or_else(|| {
            if self.active_doc_is_loaded_in_editor() {
                self.editor.read(cx).buffer.meta().path.clone()
            } else {
                doc.buffer.meta().path.clone()
            }
        })
    }

    fn active_doc_language(&self, cx: &App) -> photonix_core::LanguageHint {
        let hint = if self.active_doc_is_loaded_in_editor() {
            self.editor.read(cx).buffer.meta().language
        } else if self.documents.has_documents() {
            self.documents.active().buffer.meta().language
        } else {
            photonix_core::LanguageHint::Plain
        };
        if hint != photonix_core::LanguageHint::Plain {
            return hint;
        }
        if let Some(path) = self.active_doc_path(cx) {
            photonix_syntax::language_for_path(&path)
        } else {
            photonix_core::LanguageHint::Plain
        }
    }

pub(crate) fn is_pdf_extension(path: &Path) -> bool {
    path.extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("pdf"))
}

pub(crate) fn is_image_extension(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| {
            matches!(
                ext.to_ascii_lowercase().as_str(),
                "png" | "jpg" | "jpeg" | "jpe" | "gif" | "webp" | "bmp" | "dib" | "ico"
                    | "tiff" | "tif" | "svg" | "svgz" | "psd" | "jxl" | "cr2" | "cr3"
                    | "nef" | "nrw" | "arw" | "dng" | "raf" | "raw" | "rw2" | "pef"
                    | "orf" | "hdr" | "exr" | "tga" | "qoi" | "pnm" | "ppm" | "pgm" | "pbm"
            )
        })
}

pub(crate) fn is_binary_view_file(path: &Path) -> bool {
    Self::is_pdf_extension(path) || Self::is_image_extension(path)
}

    fn active_doc_is_pdf(&self, cx: &App) -> bool {
        self.active_doc_path(cx).as_deref().is_some_and(Self::is_pdf_extension)
    }

    fn sync_pdf_view(&mut self, cx: &mut Context<Self>) {
        if self.active_doc_is_pdf(cx) {
            let active_idx = self.documents.active_index();
            if let Some(path) = self.documents.docs.get(active_idx).and_then(|d| d.path.clone()) {
                let need_new = self
                    .pdf_view
                    .as_ref()
                    .map(|v| v.read(cx).path() != path)
                    .unwrap_or(true);
                if need_new {
                    let pdf_ent = cx.new(|cx| crate::pdf_view::PdfView::new(path, cx));
                    cx.subscribe(
                        &pdf_ent,
                        |this, _view, event: &crate::pdf_view::PdfViewEvent, cx| match event {
                            crate::pdf_view::PdfViewEvent::ExportMarkdown(md) => {
                                this.open_content_in_new_tab(md.clone(), "exported.md", cx);
                            }
                            crate::pdf_view::PdfViewEvent::OpenExtractedText(txt) => {
                                this.open_content_in_new_tab(txt.clone(), "extracted.txt", cx);
                            }
                            crate::pdf_view::PdfViewEvent::OpenInHex(path) => {
                                this.pdf_view = None;
                                let active_idx = this.documents.active_index();
                                this.start_async_load_for_doc(active_idx, path.clone(), cx);
                                cx.notify();
                            }
                        },
                    )
                    .detach();
                    self.pdf_view = Some(pdf_ent);
                }
            }
        } else {
            self.pdf_view = None;
        }
    }

    fn active_doc_is_image(&self, cx: &App) -> bool {
        self.active_doc_path(cx).as_deref().is_some_and(Self::is_image_extension)
    }

    fn sync_image_view(&mut self, cx: &mut Context<Self>) {
        if self.active_doc_is_image(cx) {
            let active_idx = self.documents.active_index();
            if let Some(path) = self.documents.docs.get(active_idx).and_then(|d| d.path.clone()) {
                let need_new = self
                    .image_view
                    .as_ref()
                    .map(|v| !crate::documents::paths_refer_to_same_file(v.read(cx).path(), &path))
                    .unwrap_or(true);
                if need_new {
                    let img_ent = cx.new(|cx| crate::image_view::ImageView::new(path, cx));
                    cx.subscribe(
                        &img_ent,
                        |this, _view, event: &crate::image_view::ImageViewEvent, cx| match event {
                            crate::image_view::ImageViewEvent::OpenInHex(path) => {
                                this.image_view = None;
                                let active_idx = this.documents.active_index();
                                this.start_async_load_for_doc(active_idx, path.clone(), cx);
                                cx.notify();
                            }
                            crate::image_view::ImageViewEvent::ExportPng(_path) => {}
                        },
                    )
                    .detach();
                    self.image_view = Some(img_ent);
                }
            }
        } else {
            self.image_view = None;
        }
    }

    pub fn open_content_in_new_tab(
        &mut self,
        content: String,
        title_prefix: &str,
        cx: &mut Context<Self>,
    ) {
        self.sync_editor_to_doc(cx);
        let untitled_id = self.next_untitled_id;
        self.next_untitled_id = self.next_untitled_id.saturating_add(1);
        let title = format!("{title_prefix}-{untitled_id}");
        let mut buf = photonix_core::Buffer::from_text(&content);
        if title_prefix.ends_with(".md") {
            buf.meta_mut().language = photonix_core::LanguageHint::Markdown;
        }
        self.documents.push_untitled(buf, title, untitled_id);
        self.load_active_doc_into_editor(cx);
        self.mark_session_dirty(cx);
        cx.notify();
    }

    fn active_md_center_preview(&self, cx: &App) -> bool {
        self.documents.has_documents()
            && self.active_doc_is_markdown(cx)
            && !self.documents.active().markdown_source_mode
    }

    /// True when the active document is Markdown �?by detected language, or by
    /// extension when a custom-language config overrides the language hint.
    fn active_doc_is_markdown(&self, cx: &App) -> bool {
        if self.active_doc_language(cx) == photonix_core::LanguageHint::Markdown {
            return true;
        }
        let path = self.active_doc_path(cx);
        is_markdown_path(path.as_deref())
    }

    fn sync_editor_to_doc_quiet(&mut self, cx: &mut Context<Self>) {
        if self.documents.is_empty() || self.loaded_doc_idx == UNLOADED_DOC_IDX {
            return;
        }
        let idx = self.documents.active_index();
        if !self.loaded_doc_identity_matches(idx) {
            return;
        }
        let ed = self.editor.read(cx);
        let (scroll, cursor, anchor) = ed.view_state();
        let path = ed.buffer.meta().path.clone();
        let minimap = ed.minimap_snapshot();
        let _scale = ed.file_scale();
        let is_binary = self.active_doc_is_pdf(cx) || self.active_doc_is_image(cx);
        if let Some(doc) = self.documents.docs.get_mut(idx) {
            doc.dirty = if is_binary {
                false
            } else {
                doc.dirty_override || ed.buffer.version() != doc.baseline_version
            };
            doc.scroll_line = scroll;
            doc.cursor = cursor;
            doc.selection_anchor = anchor;
            doc.bookmarks = ed.bookmark_lines.iter().copied().collect();
            doc.minimap = minimap;
        }
        if !is_binary {
            if let Some(path) = path {
                if !ed.gate_ctx().skips_lsp() {
                    self.schedule_lsp_sync(path, cx);
                }
            }
        }
    }

    fn refresh_status_labels(&mut self, cx: &mut Context<Self>) {
        self.status_theme_label = theme_label();
        self.status_locale_label = locale_label();
        // Locale switch bakes new labels into the menu model (plan 三期 U4.1).
        self.menu_bar_chrome
            .update(cx, |menu, cx| menu.rebuild_locale(cx));
        self.sync_status_bar_chrome(cx);
        // Fan-out for global appearance changes (theme / locale, plan 三期
        // U1.1): cached chrome views only re-render when their own entity is
        // dirtied, so every appearance switch must notify them all.
        self.tab_strip_epoch = AppearanceFanout::next_epoch(self.tab_strip_epoch);
        let tab_epoch = self.tab_strip_epoch;
        self.tab_strip_chrome.update(cx, |strip, cx| {
            strip.epoch = tab_epoch;
            cx.notify();
        });
        self.file_tree_epoch = AppearanceFanout::next_epoch(self.file_tree_epoch);
        let tree_epoch = self.file_tree_epoch;
        self.file_tree_chrome.update(cx, |tree, cx| {
            tree.epoch = tree_epoch;
            cx.notify();
        });
        self.sync_sidebar_panel_chrome(cx);
        self.chat_messages_chrome.update(cx, |chat, cx| {
            chat.epoch = AppearanceFanout::next_epoch(chat.epoch);
            cx.notify();
        });
        cx.notify();
    }

    /// Fan-out hook: pending vs refresh is decided only by [`UiManager::appearance_fanout`].
    fn after_appearance_change(&mut self, window: Option<&mut Window>, cx: &mut Context<Self>) {
        let fanout = crate::ui::UiManager::appearance_fanout(window.is_some());
        if fanout.notify_cached_chrome {
            self.refresh_status_labels(cx);
        }
        if fanout.notify_editors {
            self.editor.update(cx, |_, cx| cx.notify());
            if let Some(sec) = &self.editor_secondary {
                sec.update(cx, |_, cx| cx.notify());
            }
        }
        if fanout.refresh_window_now {
            if let Some(window) = window {
                refresh_window_appearance(window);
            }
        } else if fanout.pending_window_refresh {
            self.pending_appearance_refresh = true;
            cx.notify();
        }
    }

    /// Detect stale markdown preview caches and hand re-parses to the idle
    /// scheduler (plan 三期 U4.3). Called once per frame before element building.
    fn schedule_stale_preview_refreshes(&mut self, cx: &mut Context<Self>) {
        if self.session_restore_in_progress || self.pending_initial_load {
            return;
        }
        if self.documents.has_documents()
            && self.documents.is_pending(self.documents.active_index())
        {
            return;
        }
        let version = self.editor.read(cx).buffer_version();
        if self.sidebar_tab == SidebarTab::Preview
            && !self.editor.read(cx).gate_ctx().skips_sidebar_preview()
            && self.sidebar_preview_cache.0 != version
        {
            // Keep showing the previous parse until the idle slice lands.
            self.sidebar_preview_cache.0 = version;
            self.idle_scheduler.schedule_sidebar_preview(version);
            self.wake_idle_poller(cx);
        }
        if self.active_md_center_preview(cx) {
            let path = self.active_doc_path(cx);
            let total_len = self.editor.read(cx).buffer.len();
            let stale = {
                let p = self.center_preview.read(cx);
                p.path != path
                    || (p.version != version && !(p.version == u64::MAX && total_len == 0))
                    || (total_len > 0 && p.blocks.is_empty())
            };
            if stale {
                self.refresh_center_preview(cx);
            }
        }
    }

    fn refresh_center_preview(&mut self, cx: &mut Context<Self>) {
        if !self.active_md_center_preview(cx) {
            return;
        }
        let total_len = self.editor.read(cx).buffer.len();
        if total_len == 0 {
            if self.documents.has_documents()
                && self.documents.is_pending(self.documents.active_index())
            {
                // Buffer is still loading asynchronously from disk; keep the instant first screen!
                return;
            }
        }
        let version = self.editor.read(cx).buffer_version();
        let path = self.active_doc_path(cx);
        let total_lines = self.editor.read(cx).buffer.line_count();
        let is_overridden = self
            .editor
            .read(cx)
            .gate_ctx()
            .overrides
            .forced(crate::editor::FeatureOverrideKind::SidebarPreview);
        let disabled = total_len > crate::markdown::PREVIEW_PARSE_MAX_CHARS && !is_overridden;

        if disabled {
            if let Some(cancel) = self.preview_parse_cancel.take() {
                cancel.store(true, std::sync::atomic::Ordering::Relaxed);
            }
            self.center_preview.update(cx, |p, cx| {
                p.set_blocks(std::sync::Arc::new(Vec::new()), version, path.clone(), true);
                cx.notify();
            });
            return;
        }

        let up_to_date = {
            let p = self.center_preview.read(cx);
            p.version == version
                && p.path == path
                && !p.preview_disabled
                && !p.is_loading_more
                && (total_len == 0 || !p.blocks.is_empty())
        };
        if up_to_date {
            return;
        }

        // Cancel previous in-flight preview background parsing immediately!
        if let Some(cancel) = self.preview_parse_cancel.take() {
            cancel.store(true, std::sync::atomic::Ordering::Relaxed);
        }
        let cancel = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        self.preview_parse_cancel = Some(cancel.clone());
        self.preview_parse_task_id = self.preview_parse_task_id.wrapping_add(1);
        let task_id = self.preview_parse_task_id;

        if total_len <= crate::markdown::PREVIEW_INSTANT_FIRST_SCREEN_CHARS {
            let text = prefix_chars(&self.editor.read(cx).buffer, total_len);
            let blocks = std::sync::Arc::new(crate::preview::parse_markdown_blocks(&text));
            self.center_preview.update(cx, |p, cx| {
                p.set_blocks_full(blocks, version, path.clone());
                cx.notify();
            });
        } else {
            // Route A: Instant First Screen Priority (< 0.05ms, only 8KB)
            // 1. Instantly parse first screen slice and display IMMEDIATELY
            let slice_text = prefix_chars(
                &self.editor.read(cx).buffer,
                crate::markdown::PREVIEW_INSTANT_FIRST_SCREEN_CHARS,
            );
            let first_blocks = std::sync::Arc::new(crate::preview::parse_markdown_blocks(&slice_text));
            self.center_preview.update(cx, |p, cx| {
                p.set_blocks_partial(first_blocks, version, path.clone(), total_lines);
                cx.notify();
            });

            // 2. Off-thread progressive background parsing with cancel token
            let rope_snapshot = self.editor.read(cx).buffer.snapshot_rope();
            let target_version = version;
            let target_path = path.clone();
            let scope = crate::async_util::capture_log_scope();
            let cancel_for_worker = cancel.clone();

            let (tx, rx) = std::sync::mpsc::channel();

            crate::async_util::runtime().spawn(async move {
                let _guard = crate::async_util::enter_log_scope(scope);
                let total_chars = rope_snapshot.len_chars();
                let full_text = rope_snapshot.to_string();

                // If document is large (>32KB), parse intermediate 64KB first (~1,500 lines)
                // so user scrolling can immediately follow up within ~1-2ms!
                if total_chars > 32_768 && !cancel_for_worker.load(std::sync::atomic::Ordering::Relaxed) {
                    let intermediate_len = 65_536.min(full_text.len());
                    let slice = &full_text[..intermediate_len];
                    let safe_slice = if let Some(last_nl) = slice.rfind('\n') {
                        &slice[..last_nl]
                    } else {
                        slice
                    };
                    if let Some(blocks) = crate::preview::parse_markdown_blocks_with_cancel(safe_slice, Some(&cancel_for_worker)) {
                        let _ = tx.send((blocks, false)); // false = progressive partial
                    }
                }

                // Full document parse
                if !cancel_for_worker.load(std::sync::atomic::Ordering::Relaxed) {
                    if let Some(blocks) = crate::preview::parse_markdown_blocks_with_cancel(&full_text, Some(&cancel_for_worker)) {
                        let _ = tx.send((blocks, true)); // true = final
                    }
                }
            });

            // UI thread poller + spinner animation
            let cancel_for_ui = cancel.clone();
            cx.spawn(async move |view, cx| {
                let mut last_spinner_tick = std::time::Instant::now();
                loop {
                    if cancel_for_ui.load(std::sync::atomic::Ordering::Relaxed) {
                        break;
                    }

                    let mut got_any = false;
                    let mut latest_blocks = None;
                    let mut is_completed = false;

                    while let Ok((blocks, is_final)) = rx.try_recv() {
                        got_any = true;
                        latest_blocks = Some(blocks);
                        if is_final {
                            is_completed = true;
                            break;
                        }
                    }

                    let tick_spinner = last_spinner_tick.elapsed() >= std::time::Duration::from_millis(80);
                    if tick_spinner {
                        last_spinner_tick = std::time::Instant::now();
                    }

                    if got_any || tick_spinner {
                        let still_active = view.update(cx, |root, cx| {
                            if root.preview_parse_task_id != task_id || !root.active_md_center_preview(cx) {
                                return false;
                            }
                            if root.editor.read(cx).buffer_version() != target_version {
                                return false;
                            }
                            root.center_preview.update(cx, |p, cx| {
                                if let Some(blocks) = latest_blocks {
                                    if is_completed {
                                        p.set_blocks_full(
                                            std::sync::Arc::new(blocks),
                                            target_version,
                                            target_path.clone(),
                                        );
                                    } else {
                                        p.set_blocks_partial(
                                            std::sync::Arc::new(blocks),
                                            target_version,
                                            target_path.clone(),
                                            total_lines,
                                        );
                                    }
                                }
                                if tick_spinner && p.is_loading_more {
                                    p.spinner_frame = p.spinner_frame.wrapping_add(1);
                                }
                                cx.notify();
                            });
                            true
                        }).unwrap_or(false);

                        if !still_active {
                            break;
                        }
                    }

                    if is_completed {
                        break;
                    }

                    cx.background_executor().timer(std::time::Duration::from_millis(16)).await;
                }
            })
            .detach();
        }
    }

    fn refresh_welcome_entries_cache(&mut self) {
        photonix_settings::with_user_settings(|user| {
            self.welcome_entries_cache =
                crate::welcome::welcome_entries(&user.recent_workspaces, &user.recent_files);
        });
    }

    fn sync_editor_aux_panels(&mut self, cx: &mut Context<Self>) -> bool {
        if self.session_restore_in_progress || self.pending_initial_load {
            return false;
        }
        let editor_ref = self.editor.read(cx);
        let signals = editor_ref.signals();
        if !self.panel_render_state.needs_aux_panels(signals) {
            return false;
        }
        self.schedule_aux_idle(cx);
        true
    }

    fn start_lsp_workspace_async(&mut self, cx: &mut Context<Self>) {
        let Some(ws) = &self.workspace else {
            return;
        };
        let rx = self
            .lsp_panel
            .start_workspace_async(&ws.root, Some(ws.id.0.clone()));
        cx.spawn(async move |view, cx| {
            if let Some(result) = crate::async_util::recv_mpsc(rx).await {
                let _ = view.update(cx, |view, cx| {
                    view.lsp_panel.apply_started_client(result);
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn schedule_lsp_sync(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        if !crate::lsp_panel::LspPanel::language_supported(&path) {
            return;
        }
        if self.editor.read(cx).gate_ctx().skips_lsp() {
            return;
        }
        self.lsp_pending_path = Some(path);
        self.lsp_debounce_tick = self.lsp_debounce_tick.wrapping_add(1);
        let tick = self.lsp_debounce_tick;
        cx.spawn(async move |view, cx| {
            crate::async_util::sleep(std::time::Duration::from_millis(100)).await;
            let _ = view.update(cx, |view, cx| {
                if view.lsp_debounce_tick != tick {
                    return;
                }
                if let Some(path) = view.lsp_pending_path.take() {
                    let content_opt = {
                        let ed = view.editor.read(cx);
                        if crate::editor::buffer_search::lsp_sync_supported(&ed.buffer) {
                            Some(ed.buffer.slice_chars(0, ed.buffer.len()))
                        } else {
                            None
                        }
                    };
                    if let Some(content) = content_opt {
                        view.nav_service.update_dirty_buffer(&path, &content);
                    }
                    if view.lsp_panel.is_synced(&path) {
                        view.editor.update(cx, |ed, _| {
                            let lsp_edits = ed.buffer.last_lsp_edits();
                            if !lsp_edits.is_empty() {
                                let changes: Vec<_> = lsp_edits
                                    .iter()
                                    .map(|edit| {
                                        (
                                            edit.start_line,
                                            edit.start_character,
                                            edit.end_line,
                                            edit.end_character,
                                            edit.range_length,
                                            &edit.new_text,
                                        )
                                    })
                                    .collect();
                                view.lsp_panel
                                    .sync_document_incremental_multi(&path, &changes);
                                ed.buffer.clear_last_lsp_edits();
                            }
                        });
                        view.request_semantic_tokens_for_active_editor(&path, cx);
                        view.lsp_panel.poll_diagnostics();
                        cx.notify();
                    } else {
                        let (buffer, lang_id) = {
                            let ed = view.editor.read(cx);
                            if !crate::editor::buffer_search::lsp_sync_supported(&ed.buffer) {
                                view.lsp_panel.message = t("lsp.file_too_large");
                                view.lsp_panel.poll_diagnostics();
                                cx.notify();
                                return;
                            }
                            (
                                ed.buffer.shared_read_snapshot(),
                                ed.buffer.meta().language.id().to_string(),
                            )
                        };
                        let path_clone = path.clone();
                        let path_for_open = path_clone.clone();
                        let mgr_opt = view.lsp_panel.manager.clone();
                        cx.spawn(async move |view, cx| {
                            let (chunks, buffer, open_err) = crate::async_util::run_blocking(move || {
                                let chunks =
                                    crate::editor::buffer_search::lsp_sync_text_chunks(&buffer);
                                let mut open_err = None;
                                if let Some(mgr) = &mgr_opt {
                                    if !mgr.is_document_open(&path_for_open) {
                                        let text = chunks.join("");
                                        if let Err(e) = mgr.open_document(&path_for_open, &text, &lang_id) {
                                            open_err = Some(e.to_string());
                                        }
                                    }
                                }
                                (chunks, buffer, open_err)
                            })
                            .await;
                            let _ = view.update(cx, |view, cx| {
                                if let Some(err) = open_err {
                                    view.lsp_panel.message = format!("{} ({err})", t("lsp.unavailable"));
                                } else {
                                    view.lsp_panel.sync_document_from_buffer(
                                        &path_clone,
                                        &buffer,
                                        chunks,
                                    );
                                    view.request_semantic_tokens_for_active_editor(&path_clone, cx);
                                    view.lsp_panel.poll_diagnostics();
                                }
                                cx.notify();
                            });
                        })
                        .detach();
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn request_semantic_tokens_for_active_editor(&self, path: &Path, cx: &mut Context<Self>) {
        let (version, lang_id) = {
            let ed = self.editor.read(cx);
            (ed.buffer.version(), ed.buffer.meta().language.id())
        };
        let lsp_manager = self.nav_service.lsp_manager.clone();
        let path_buf = path.to_path_buf();

        cx.spawn(async move |view, cx| {
            let rx = lsp_manager.semantic_tokens(&path_buf, lang_id);
            if let Some(Ok(Some(tokens))) = crate::async_util::recv_mpsc(rx).await {
                let _ = view.update(cx, |view, cx| {
                    view.editor.update(cx, |ed, cx| {
                        if ed.buffer.version() == version {
                            let decoded = photonix_lsp::decode_semantic_tokens(&tokens.data);
                            let spans = crate::navigation::convert_semantic_tokens(
                                &decoded,
                                &ed.buffer,
                                tokens.legend.as_ref(),
                            );
                            ed.set_semantic_highlights(version, spans);
                            cx.notify();
                        }
                    });
                });
            }
        })
        .detach();
    }

    fn ghost_completion_user_wants(&self) -> bool {
        if self.settings.open {
            self.settings.draft.ai.ghost_completion
        } else {
            photonix_settings::with_user_settings(|s| s.ai.ghost_completion)
        }
    }

    pub fn apply_ghost_completion_state(&mut self, cx: &mut Context<Self>) {
        let user_wants = self.ghost_completion_user_wants();
        let runtime_enabled = user_wants
            && !self.show_welcome
            && !self.search.dialog.open
            && !self.command_palette_open;
        photonix_logging::px_debug!(
            target: "ui",
            op = "ai.complete",
            phase = "ok",
            user_wants,
            runtime_enabled,
            "ghost completion state"
        );
        self.editor.update(cx, |ed, cx| {
            ed.set_ghost_enabled(runtime_enabled);
            if !ed.ghost_holds_status() {
                ed.status = t("status.ready").into();
            }
            cx.notify();
        });
        if let Some(sec) = &self.editor_secondary {
            sec.update(cx, |ed, cx| {
                ed.set_ghost_enabled(runtime_enabled);
                cx.notify();
            });
        }
    }

    fn update_ghost_completion(&mut self, cx: &mut Context<Self>) {
        self.apply_ghost_completion_state(cx);
    }

    fn set_ghost_completion_persisted(&mut self, enabled: bool, cx: &mut Context<Self>) {
        let mut user = load_user_settings();
        user.ai.ghost_completion = enabled;
        persist_user_settings(&user);
        self.settings.draft.ai.ghost_completion = enabled;
        self.settings.original.ai.ghost_completion = enabled;
        self.apply_ghost_completion_state(cx);
        if enabled && !crate::subscription::gate_cloud_ai_feature("ai.ghost.cloud").is_allowed() {
            let _ = self.host_gate_cloud_ai("ai.ghost.cloud", cx);
        }
        cx.notify();
    }

    fn toggle_ghost_completion(
        &mut self,
        _: &ToggleGhostCompletion,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let enabled = !photonix_settings::with_user_settings(|s| s.ai.ghost_completion);
        self.set_ghost_completion_persisted(enabled, cx);
    }

    fn trigger_ghost_completion(
        &mut self,
        _: &TriggerGhostCompletion,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.editor.update(cx, |ed, cx| {
            ed.trigger_ghost(&TriggerGhostCompletion, window, cx);
        });
        self.sync_status_bar_chrome(cx);
    }

    fn trigger_ghost_prompt(
        &mut self,
        _: &TriggerGhostPrompt,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.editor.update(cx, |ed, cx| {
            ed.trigger_ghost_prompt(&TriggerGhostPrompt, window, cx)
        });
        self.sync_status_bar_chrome(cx);
    }

    fn update_file_watch_with_cx(&mut self, cx: &App) {
        let Some(handle) = self.file_watch.clone() else {
            return;
        };
        let file = self.editor.read(cx).buffer.meta().path.clone();
        let workspace = self.workspace.as_ref().map(|w| w.root.clone());
        let _ = std::thread::Builder::new()
            .name("photonix-file-watch-attach".into())
            .spawn(move || handle.update_watch(file, workspace));
    }

    fn prompt_reload_path(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        let active_path = self.editor.read(cx).buffer.meta().path.clone();
        if active_path.as_ref() != Some(&path) {
            return;
        }
        if self.documents.active().dirty {
            return;
        }
        if self.reload_prompt_open {
            return;
        }
        // Content-fingerprint gate (plan Kate §5.5): if the bytes on disk are
        // identical to what we last saw, the event is touch/mtime noise —
        // refresh the stored fingerprint and stay silent.
        if let Some(stored) = self.disk_fingerprints.get(&path).copied() {
            cx.spawn(async move |view, cx| {
                let probe_path = path.clone();
                let probe = crate::async_util::run_blocking(move || {
                    crate::fs_io::file_fingerprint(&probe_path)
                })
                .await;
                let _ = view.update(cx, |this, cx| {
                    if let Some(fp) = probe {
                        this.disk_fingerprints.insert(path.clone(), fp);
                        if fp == stored {
                            return; // unchanged content — no prompt
                        }
                    }
                    this.show_reload_dialog(path, cx);
                });
            })
            .detach();
            return;
        }
        self.show_reload_dialog(path, cx);
    }

    fn show_reload_dialog(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        if self.reload_prompt_open {
            return;
        }
        self.reload_prompt_open = true;
        // Never call blocking MessageBox while App/RefCell is borrowed (e.g. inside
        // view.update from the wake loop) �?Windows message pump re-enters GPUI tasks.
        cx.spawn(async move |view, cx| {
            crate::async_util::yield_now().await;
            let path_display = path.display().to_string();
            let confirmed = crate::async_util::run_blocking(move || {
                prompt_confirm("dialog.file.changed", &path_display)
            })
            .await;
            if !confirmed {
                let _ = view.update(cx, |this, _| {
                    this.reload_prompt_open = false;
                });
                return;
            }
            let loaded = crate::async_util::run_blocking({
                let path = path.clone();
                move || load_file(&path)
            })
            .await;
            let _ = view.update(cx, |this, cx| {
                this.reload_prompt_open = false;
                if let Ok(buffer) = loaded {
                    let content = buffer.slice_chars(0, buffer.len());
                    this.nav_service.update_saved_file(&path, &content);
                    this.editor.update(cx, |ed, cx| {
                        ed.clear_ime_composition();
                        ed.reset_ghost_for_document_change();
                        ed.buffer = buffer;
                        ed.on_buffer_changed();
                        cx.notify();
                    });
                    this.sync_editor_to_doc(cx);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn begin_save_dialog(&mut self) -> bool {
        if self.save_dialog_open {
            return false;
        }
        self.save_dialog_open = true;
        true
    }

    fn end_save_dialog(&mut self) {
        self.save_dialog_open = false;
    }

    fn toggle_pin_window(
        &mut self,
        _: &TogglePinWindow,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.always_on_top = !self.always_on_top;
        set_window_always_on_top(window, self.always_on_top);
        cx.notify();
    }

    fn lsp_hover(&mut self, _: &LspHover, _: &mut Window, cx: &mut Context<Self>) {
        let ed = self.editor.read(cx);
        let Some(path) = ed.buffer.meta().path.clone() else {
            return;
        };
        if ed.gate_ctx().skips_lsp() {
            return;
        }
        let (line, col) = ed.buffer.cursor_line_col();
        self.hover_generation = self.hover_generation.wrapping_add(1);
        let gen = self.hover_generation;
        cx.spawn(async move |view, cx| {
            let reply_rx =
                view.update(cx, |view, _| view.lsp_panel.hover_request(&path, line, col));
            let Ok(Ok(reply_rx)) = reply_rx else {
                photonix_logging::px_error!(
                    target: "lsp",
                    op = "lsp.request",
                    phase = "fail",
                    method = "hover",
                    path = %path.display(),
                    reason = "no_client",
                    "LSP hover request failed"
                );
                return;
            };
            let hover = crate::async_util::recv_mpsc(reply_rx).await;
            let Some(Ok(hover)) = hover else {
                photonix_logging::px_error!(
                    target: "lsp",
                    op = "lsp.request",
                    phase = "fail",
                    method = "hover",
                    path = %path.display(),
                    "LSP hover failed"
                );
                return;
            };
            let message = view
                .update(cx, |view, _| {
                    view.lsp_panel.poll_diagnostics();
                    if hover.is_empty() {
                        view.lsp_panel.unavailable_message()
                    } else {
                        hover
                    }
                })
                .ok()
                .unwrap_or_default();
            if message.is_empty() {
                return;
            }
            let _ = view.update(cx, |view, cx| {
                if view.hover_generation == gen {
                    view.hover_card = Some(HoverCardState {
                        line,
                        col,
                        content: message.clone(),
                        generation: gen,
                    });
                }
                view.editor.update(cx, |ed, cx| {
                    ed.status = message.into();
                    cx.notify();
                });
                cx.notify();
            });
        })
        .detach();
    }

    fn lsp_goto_definition(
        &mut self,
        _: &LspGotoDefinition,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.trigger_navigation(NavQueryKind::Definition, cx);
    }

    fn lsp_goto_declaration(
        &mut self,
        _: &LspGotoDeclaration,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.trigger_navigation(NavQueryKind::Declaration, cx);
    }

    fn lsp_goto_type_definition(
        &mut self,
        _: &LspGotoTypeDefinition,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.trigger_navigation(NavQueryKind::TypeDefinition, cx);
    }

    fn lsp_goto_implementation(
        &mut self,
        _: &LspGotoImplementation,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.trigger_navigation(NavQueryKind::Implementation, cx);
    }

    fn lsp_find_references(
        &mut self,
        _: &LspFindReferences,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.trigger_navigation(NavQueryKind::References, cx);
    }

    fn navigate_back(
        &mut self,
        _: &NavigateBack,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let current_path = self.editor.read(cx).buffer.meta().path.clone();
        let Some(cp) = current_path else {
            return;
        };
        let (line, col) = self.editor.read(cx).buffer.cursor_line_col();
        let scroll_line = self.editor.read(cx).scroll_line;
        let current = NavHistoryEntry {
            path: cp,
            line: line.saturating_sub(1),
            col: col.saturating_sub(1),
            scroll_line,
        };

        if let Some(target) = self.nav_service.navigate_back(current) {
            let is_current_file = self.editor.read(cx).buffer.meta().path.as_deref() == Some(&target.path);
            if is_current_file {
                self.pending_jump_location = None;
                self.editor.update(cx, |ed, cx| {
                    ed.goto_location(target.line, target.col, cx);
                });
            } else {
                self.pending_jump_location = Some((target.path.clone(), target.line, target.col));
                self.open_path_in_editor(target.path, cx);
            }
            cx.notify();
        }
    }

    fn navigate_forward(
        &mut self,
        _: &NavigateForward,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let current_path = self.editor.read(cx).buffer.meta().path.clone();
        let Some(cp) = current_path else {
            return;
        };
        let (line, col) = self.editor.read(cx).buffer.cursor_line_col();
        let scroll_line = self.editor.read(cx).scroll_line;
        let current = NavHistoryEntry {
            path: cp,
            line: line.saturating_sub(1),
            col: col.saturating_sub(1),
            scroll_line,
        };

        if let Some(target) = self.nav_service.navigate_forward(current) {
            let is_current_file = self.editor.read(cx).buffer.meta().path.as_deref() == Some(&target.path);
            if is_current_file {
                self.pending_jump_location = None;
                self.editor.update(cx, |ed, cx| {
                    ed.goto_location(target.line, target.col, cx);
                });
            } else {
                self.pending_jump_location = Some((target.path.clone(), target.line, target.col));
                self.open_path_in_editor(target.path, cx);
            }
            cx.notify();
        }
    }

    fn trigger_navigation(
        &mut self,
        query_kind: NavQueryKind,
        cx: &mut Context<Self>,
    ) {
        let ed = self.editor.read(cx);
        let Some(path) = ed.buffer.meta().path.clone() else {
            return;
        };
        let (line, col) = ed.buffer.cursor_line_col();
        let line_0 = line.saturating_sub(1);
        let col_0 = col.saturating_sub(1);
        let symbol_word = ed.word_under_cursor();
        let lang = ed.buffer.meta().language;
        let lang_id = lang.id().to_string();
        let text_content = ed.buffer.slice_chars(0, ed.buffer.len());

        self.nav_request_generation = self.nav_request_generation.wrapping_add(1);
        let req_gen = self.nav_request_generation;

        let nav_lsp = self.nav_service.lsp_manager.clone();
        let symbol_index = self.nav_service.symbol_index.clone();

        cx.spawn(async move |view, cx| {
            let sym_word_query = symbol_word.clone();
            let candidates = crate::async_util::run_blocking(move || {
                let srv = NavigationService {
                    lsp_manager: nav_lsp,
                    symbol_index,
                    back_stack: Vec::new(),
                    forward_stack: Vec::new(),
                    max_history: 128,
                };
                srv.resolve_candidates(
                    query_kind,
                    &path,
                    line_0,
                    col_0,
                    &sym_word_query,
                    &lang_id,
                    Some(&text_content),
                )
            })
            .await;

            let _ = view.update(cx, |this, cx| {
                if this.nav_request_generation != req_gen {
                    return;
                }
                if candidates.is_empty() {
                    this.editor.update(cx, |ed, cx| {
                        ed.status = photonix_i18n::translate(
                            "nav.not_found",
                            &[("symbol", &symbol_word)],
                        )
                        .unwrap_or_else(|_| symbol_word.clone())
                        .into();
                        cx.notify();
                    });
                } else if candidates.len() == 1 {
                    let is_ast = candidates[0].source != NavCandidateSource::Lsp;
                    this.jump_to_candidate(&candidates[0], cx);
                    if is_ast {
                        this.editor.update(cx, |ed, cx| {
                            ed.status = photonix_i18n::translate(
                                "nav.ast_located",
                                &[("symbol", &symbol_word)],
                            )
                            .unwrap_or_else(|_| symbol_word.clone())
                            .into();
                            cx.notify();
                        });
                    }
                } else {
                    this.nav_picker_candidates = candidates;
                    this.nav_picker_selected = 0;
                    this.nav_picker_open = true;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn jump_to_candidate(&mut self, candidate: &NavCandidate, cx: &mut Context<Self>) {
        let current_path = self.editor.read(cx).buffer.meta().path.clone();
        if let Some(cp) = current_path {
            let (line, col) = self.editor.read(cx).buffer.cursor_line_col();
            let scroll_line = self.editor.read(cx).scroll_line;
            self.nav_service.push_history(NavHistoryEntry {
                path: cp,
                line: line.saturating_sub(1),
                col: col.saturating_sub(1),
                scroll_line,
            });
        }

        let target_path = candidate.path.clone();
        let target_line = candidate.line;
        let target_col = candidate.col;

        let is_current_file = self.editor.read(cx).buffer.meta().path.as_deref() == Some(&target_path);
        if is_current_file {
            self.pending_jump_location = None;
            self.editor.update(cx, |ed, cx| {
                ed.goto_location(target_line, target_col, cx);
            });
        } else {
            self.pending_jump_location = Some((target_path.clone(), target_line, target_col));
            self.open_path_in_editor(target_path, cx);
        }
        self.nav_picker_open = false;
        cx.notify();
    }

    fn on_ctrl_hover_changed(
        &mut self,
        info: Option<(usize, usize, String)>,
        cx: &mut Context<Self>,
    ) {
        self.hover_generation = self.hover_generation.wrapping_add(1);
        let gen = self.hover_generation;

        let Some((line_0, col_0, word)) = info else {
            if self.hover_card.is_some() {
                self.hover_card = None;
                cx.notify();
            }
            return;
        };

        let ed = self.editor.read(cx);
        let Some(path) = ed.buffer.meta().path.clone() else {
            return;
        };
        let lang = ed.buffer.meta().language;
        let lang_id = lang.id().to_string();
        let text_content = ed.buffer.slice_chars(0, ed.buffer.len());

        let nav_lsp = self.nav_service.lsp_manager.clone();
        let symbol_index = self.nav_service.symbol_index.clone();

        cx.spawn(async move |view, cx| {
            crate::async_util::sleep(std::time::Duration::from_millis(300)).await;

            let is_stale = view.update(cx, |this, _| this.hover_generation != gen).unwrap_or(true);
            if is_stale {
                return;
            }

            let preview_text = crate::async_util::run_blocking(move || {
                let srv = NavigationService {
                    lsp_manager: nav_lsp,
                    symbol_index,
                    back_stack: Vec::new(),
                    forward_stack: Vec::new(),
                    max_history: 128,
                };
                srv.resolve_hover_signature(&path, line_0, col_0, &word, &lang_id, Some(&text_content))
            })
            .await;

            let Some(content) = preview_text else {
                return;
            };

            let _ = view.update(cx, |this, cx| {
                if this.hover_generation != gen {
                    return;
                }
                this.hover_card = Some(HoverCardState {
                    line: line_0,
                    col: col_0,
                    content,
                    generation: gen,
                });
                cx.notify();
            });
        })
        .detach();
    }

    fn modal_select_prev(&mut self, _: &ModalSelectPrev, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(picker) = &mut self.chat_context_picker {
            picker.selected = picker.selected.saturating_sub(1);
            cx.notify();
        } else if self.nav_picker_open {
            self.nav_picker_selected = self.nav_picker_selected.saturating_sub(1);
            cx.notify();
        } else if self.workspace_symbols_open {
            self.workspace_symbols_selected = self.workspace_symbols_selected.saturating_sub(1);
            cx.notify();
        } else {
            cx.propagate();
        }
    }

    fn modal_select_next(&mut self, _: &ModalSelectNext, _: &mut Window, cx: &mut Context<Self>) {
        if self.chat_context_picker.is_some() {
            let max_idx = self.filtered_chat_context_items(cx).len().saturating_sub(1);
            if let Some(picker) = &mut self.chat_context_picker {
                picker.selected = (picker.selected + 1).min(max_idx);
                cx.notify();
            }
        } else if self.nav_picker_open {
            if !self.nav_picker_candidates.is_empty() {
                self.nav_picker_selected =
                    (self.nav_picker_selected + 1).min(self.nav_picker_candidates.len() - 1);
                cx.notify();
            }
        } else if self.workspace_symbols_open {
            if !self.workspace_symbols_results.is_empty() {
                self.workspace_symbols_selected =
                    (self.workspace_symbols_selected + 1).min(self.workspace_symbols_results.len() - 1);
                cx.notify();
            }
        } else {
            cx.propagate();
        }
    }

    fn modal_confirm(&mut self, _: &ModalConfirm, window: &mut Window, cx: &mut Context<Self>) {
        if self.chat_context_picker.is_some() {
            self.confirm_selected_chat_context(window, cx);
        } else if self.nav_picker_open {
            if let Some(cand) = self.nav_picker_candidates.get(self.nav_picker_selected).cloned() {
                self.jump_to_candidate(&cand, cx);
            }
        } else if self.workspace_symbols_open {
            if let Some(sym) = self
                .workspace_symbols_results
                .get(self.workspace_symbols_selected)
                .cloned()
            {
                let cand = NavCandidate {
                    source: NavCandidateSource::SymbolIndex,
                    path: sym.path,
                    line: sym.line,
                    col: sym.col,
                    end_line: sym.end_line,
                    end_col: sym.end_col,
                    symbol_kind: Some(sym.kind),
                    preview_line: sym.detail.unwrap_or_default(),
                    container: sym.container_name,
                };
                self.workspace_symbols_open = false;
                self.jump_to_candidate(&cand, cx);
            }
        } else {
            cx.propagate();
        }
    }

    fn modal_cancel(&mut self, _: &ModalCancel, window: &mut Window, cx: &mut Context<Self>) {
        if self.chat_context_picker.is_some() {
            self.chat_context_picker = None;
            cx.focus_view(&self.chat_input, window);
            cx.notify();
        } else if self.nav_picker_open {
            self.nav_picker_open = false;
            cx.notify();
        } else if self.workspace_symbols_open {
            self.workspace_symbols_open = false;
            cx.notify();
        } else {
            cx.propagate();
        }
    }

    fn open_workspace_symbols(
        &mut self,
        _: &OpenWorkspaceSymbols,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.workspace_symbols_open = true;
        self.workspace_symbols_query.clear();
        self.workspace_symbols_input.update(cx, |input, _cx| {
            input.set_value(String::new());
        });
        self.workspace_symbols_results.clear();
        self.workspace_symbols_selected = 0;
        cx.focus_view(&self.workspace_symbols_input, window);
        cx.notify();
    }

    fn sync_workspace_symbols_query(&mut self, cx: &mut Context<Self>) {
        if !self.workspace_symbols_open {
            return;
        }
        let query = self.workspace_symbols_input.read(cx).value.clone();
        if query != self.workspace_symbols_query {
            self.workspace_symbols_query = query.clone();
            let lock = self.nav_service.symbol_index.lock().unwrap();
            if let Some(index) = lock.as_ref() {
                self.workspace_symbols_results = index.query(&query, 50);
            } else {
                self.workspace_symbols_results.clear();
            }
            self.workspace_symbols_selected = 0;

            let lsp_manager = self.nav_service.lsp_manager.clone();
            let query_str = query.clone();
            cx.spawn(async move |view, cx| {
                let rx = lsp_manager.workspace_symbols(&query_str);
                if let Some(Ok(lsp_symbols)) = crate::async_util::recv_mpsc(rx).await {
                    let _ = view.update(cx, |this, cx| {
                        if this.workspace_symbols_query != query_str {
                            return;
                        }
                        for sym in lsp_symbols {
                            let rec = photonix_syntax::SymbolRecord {
                                name: sym.name,
                                kind: match sym.kind {
                                    1 => photonix_syntax::SymbolKind::File,
                                    2 => photonix_syntax::SymbolKind::Module,
                                    3 => photonix_syntax::SymbolKind::Namespace,
                                    5 => photonix_syntax::SymbolKind::Class,
                                    6 => photonix_syntax::SymbolKind::Method,
                                    11 => photonix_syntax::SymbolKind::Function,
                                    12 => photonix_syntax::SymbolKind::Variable,
                                    13 => photonix_syntax::SymbolKind::Constant,
                                    23 => photonix_syntax::SymbolKind::Struct,
                                    _ => photonix_syntax::SymbolKind::Variable,
                                },
                                path: sym.location.path.clone(),
                                line: sym.location.line,
                                col: sym.location.character,
                                end_line: sym.location.end_line,
                                end_col: sym.location.end_character,
                                container_name: sym.container_name,
                                detail: None,
                            };
                            if !this.workspace_symbols_results.iter().any(|r| {
                                r.name == rec.name && r.path == rec.path && r.line == rec.line
                            }) {
                                this.workspace_symbols_results.push(rec);
                            }
                        }
                        cx.notify();
                    });
                }
            })
            .detach();
        }
    }

    fn lsp_format_document(
        &mut self,
        _: &LspFormatDocument,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.refuse_huge_whole_buffer_transform(cx) {
            return;
        }
        let ed = self.editor.read(cx);
        let Some(path) = ed.buffer.meta().path.clone() else {
            return;
        };
        cx.spawn(async move |view, cx| {
            let reply_rx = view.update(cx, |view, _| view.lsp_panel.format_request(&path));
            let Ok(Ok(reply_rx)) = reply_rx else {
                photonix_logging::px_error!(
                    target: "lsp",
                    op = "lsp.request",
                    phase = "fail",
                    method = "format",
                    path = %path.display(),
                    reason = "no_client",
                    "LSP format request failed"
                );
                return;
            };
            let formatted = crate::async_util::recv_mpsc(reply_rx).await;
            let Some(Ok(edits)) = formatted else {
                photonix_logging::px_error!(
                    target: "lsp",
                    op = "lsp.request",
                    phase = "fail",
                    method = "format",
                    path = %path.display(),
                    "LSP format failed"
                );
                let _ = view.update(cx, |view, cx| {
                    let msg = view.lsp_panel.unavailable_message();
                    if !msg.is_empty() {
                        view.editor.update(cx, |ed, cx| {
                            ed.status = msg.into();
                            cx.notify();
                        });
                    }
                    cx.notify();
                });
                return;
            };
            if edits.is_empty() {
                return;
            }
            let _ = view.update(cx, |view, cx| {
                view.editor.update(cx, |ed, cx| {
                    let tx = crate::lsp_format::transaction_from_format_edits(&ed.buffer, &edits);
                    if !tx.edits.is_empty() && ed.buffer.apply(tx).is_ok() {
                        ed.on_buffer_changed();
                        ed.emit_buffer_edit(cx);
                    } else {
                        cx.notify();
                    }
                });
            });
        })
        .detach();
    }

    fn poll_tail_follow(&mut self, cx: &mut Context<Self>) {
        if self.tail_poll_in_flight {
            return;
        }
        let tail = self.editor.read(cx).tail_follow;
        let path = self.editor.read(cx).buffer.meta().path.clone();
        if !tail {
            return;
        }
        let Some(path) = path else {
            return;
        };
        let last_len = self.last_tail_file_len;
        let last_modified = self.last_tail_file_modified;
        let encoding = crate::tail_follow::encoding_label_from_path_meta(
            self.editor.read(cx).buffer.meta().encoding.as_str(),
        );
        self.tail_poll_in_flight = true;
        cx.spawn(async move |view, cx| {
            let result = crate::async_util::run_blocking(move || {
                crate::tail_follow::poll_tail_file(&path, last_len, last_modified, &encoding)
            })
            .await;
            let _ = view.update(cx, |view, cx| {
                view.tail_poll_in_flight = false;
                match result {
                    Ok(crate::tail_follow::TailPollResult::Unchanged) => {}
                    Ok(crate::tail_follow::TailPollResult::FullReload(buffer)) => {
                        view.last_tail_file_len = buffer.byte_len() as u64;
                        if let Some(path) = buffer.meta().path.as_ref() {
                            view.last_tail_file_modified =
                                std::fs::metadata(path).and_then(|m| m.modified()).ok();
                        }
                        view.editor.update(cx, |ed, cx| {
                            ed.buffer.sync_rope_from(&buffer);
                            ed.scroll_to_tail();
                            ed.on_buffer_changed();
                            cx.notify();
                        });
                        view.sync_secondary_from_primary(cx);
                    }
                    Ok(crate::tail_follow::TailPollResult::Append {
                        text,
                        new_len,
                        modified,
                    }) => {
                        view.last_tail_file_len = new_len;
                        view.last_tail_file_modified = modified;
                        view.editor.update(cx, |ed, cx| {
                            ed.buffer.append_str(&text);
                            ed.scroll_to_tail();
                            ed.on_buffer_changed();
                            cx.notify();
                        });
                        view.sync_secondary_from_primary(cx);
                    }
                    Err(err) => {
                        tracing::debug!(target: "perf", ?err, "tail poll failed");
                    }
                }
            });
        })
        .detach();
    }

    fn sync_secondary_from_primary(&mut self, cx: &mut Context<Self>) {
        let Some(sec_entity) = self.editor_secondary.clone() else {
            return;
        };
        let sync_scroll = self.sync_scroll;
        self.editor.update(cx, |primary, cx| {
            let scroll = primary.scroll_line;
            let cursor = primary.buffer.primary_selection().head();
            sec_entity.update(cx, |secondary, _cx| {
                secondary.buffer.sync_rope_from(&primary.buffer);
                if sync_scroll {
                    secondary.scroll_line = scroll;
                } else {
                    secondary.restore_view_state(secondary.scroll_line, cursor, cursor);
                }
                secondary.on_buffer_changed();
            });
        });
    }

    fn sync_primary_from_secondary(&mut self, cx: &mut Context<Self>) {
        let Some(sec_entity) = self.editor_secondary.clone() else {
            return;
        };
        let sync_scroll = self.sync_scroll;
        let cursor = sec_entity.read(cx).buffer.primary_selection().head();
        self.editor.update(cx, |primary, cx| {
            let sec = sec_entity.read(cx);
            primary.buffer.sync_rope_from(&sec.buffer);
            if sync_scroll {
                primary.scroll_line = sec.scroll_line;
            }
            primary.restore_view_state(primary.scroll_line, cursor, cursor);
            primary.on_buffer_changed();
        });
        self.sync_editor_to_doc(cx);
    }

    fn sync_editors_bidirectional(&mut self, cx: &mut Context<Self>) {
        let p_ver = self.editor.read(cx).buffer_version();
        if self.editor_secondary.is_none() {
            if p_ver != self.last_primary_version {
                self.last_primary_version = p_ver;
                self.sync_editor_to_doc(cx);
            }
            return;
        }
        let sec_entity = self.editor_secondary.clone().unwrap();
        let s_ver = sec_entity.read(cx).buffer_version();
        let p_changed = p_ver != self.last_primary_version;
        let s_changed = s_ver != self.last_secondary_version;

        if p_changed && !s_changed {
            self.last_primary_version = p_ver;
            self.sync_editor_to_doc(cx);
            self.sync_secondary_from_primary(cx);
            self.last_secondary_version = sec_entity.read(cx).buffer_version();
        } else if s_changed && !p_changed {
            self.sync_primary_from_secondary(cx);
            self.last_primary_version = self.editor.read(cx).buffer_version();
            self.last_secondary_version = s_ver;
        } else if p_changed && s_changed {
            self.last_primary_version = p_ver;
            self.sync_editor_to_doc(cx);
            self.sync_secondary_from_primary(cx);
            self.last_secondary_version = sec_entity.read(cx).buffer_version();
        }
    }

    fn update_editor_workspace_root(&mut self, cx: &mut Context<Self>) {
        let root = self.workspace.as_ref().map(|w| w.root.clone());
        if let Some(r) = &root {
            self.nav_service.set_workspace_root(r);
        }
        self.editor.update(cx, |ed, cx| {
            ed.set_workspace_root(root.clone());
            cx.notify();
        });
        if let Some(sec) = &self.editor_secondary {
            sec.update(cx, |ed, cx| {
                ed.set_workspace_root(root);
                cx.notify();
            });
        }
    }

    fn restore_panel_layout(&mut self, session: &AppSession) {
        self.sidebar_panel_width = session
            .sidebar_panel_width
            .clamp(SIDEBAR_PANEL_MIN_WIDTH, SIDEBAR_PANEL_MAX_WIDTH);
        self.chat_panel_width = session
            .chat_panel_width
            .clamp(CHAT_PANEL_MIN_WIDTH, CHAT_PANEL_MAX_WIDTH);
        self.bottom_panel_height = session
            .bottom_panel_height
            .unwrap_or_else(crate::ui::metrics::bottom_panel_h)
            .clamp(BOTTOM_PANEL_MIN_HEIGHT, BOTTOM_PANEL_MAX_HEIGHT);
        self.sidebar_visible = session.sidebar_visible;
        self.chat_visible = session.chat_visible;
        self.sidebar_tab = crate::sidebar::SidebarTab::from_session_str(&session.sidebar_tab);
        self.bottom_panel_preference = match BottomPanel::from_session_str(&session.bottom_panel) {
            BottomPanel::None => None,
            p => Some(p),
        };
        self.split_view = session.split_view;
        self.split_ratio = session.split_ratio.clamp(0.2, 0.8);
        self.sync_scroll = session.sync_scroll;
        self.work_mode = session.work_mode;
    }

    fn capture_window_state(&self, window: &Window) -> WindowState {
        let b = window.bounds();
        let width = f32::from(b.size.width);
        let height = f32::from(b.size.height);
        let x = f32::from(b.origin.x);
        let y = f32::from(b.origin.y);
        let prev = &self.window_state;
        let maximized = if prev.maximized {
            width >= prev.width * 0.9 && height >= prev.height * 0.9
        } else {
            x <= 2. && y <= 2. && width >= 1400. && height >= 850. && width > prev.width * 1.15
        };
        WindowState {
            maximized,
            x,
            y,
            width,
            height,
        }
    }

    fn workspace_key(&self) -> String {
        workspace_key_for(
            self.workspace.as_ref().map(|w| w.root.as_path()),
            self.workspace.as_ref().map(|w| w.id.0.as_str()),
        )
    }

    fn new_backup_id() -> String {
        photonix_workspace::WorkspaceId::new().0
    }

    fn ensure_doc_backup_id(&mut self, doc_idx: usize) -> Option<String> {
        let doc = self.documents.docs.get_mut(doc_idx)?;
        if doc.backup_id.is_none() {
            doc.backup_id = Some(Self::new_backup_id());
        }
        doc.backup_id.clone()
    }

    fn mark_backup_dirty(&mut self, cx: &mut Context<Self>) {
        if self.session_restore_in_progress {
            return;
        }
        self.backup_save_pending = true;
        if self.backup_save_scheduled {
            return;
        }
        self.backup_save_scheduled = true;
        cx.spawn(async move |view, cx| {
            crate::async_util::sleep(std::time::Duration::from_millis(BACKUP_SAVE_DEBOUNCE_MS))
                .await;
            let _ = view.update(cx, |this, cx| {
                this.backup_save_scheduled = false;
                if !this.backup_save_pending || this.session_restore_in_progress {
                    return;
                }
                this.flush_backups_debounced(cx);
            });
        })
        .detach();
    }

    fn flush_backups_debounced(&mut self, cx: &mut Context<Self>) {
        self.backup_save_pending = false;
        let Some(snapshot) = self.build_backup_snapshot(cx) else {
            return;
        };
        cx.spawn(async move |_, _| {
            let _ = crate::async_util::run_blocking(move || snapshot.write()).await;
        })
        .detach();
    }

    fn remove_doc_backup(&mut self, doc_idx: usize) {
        if let Some(backup_id) = self
            .documents
            .docs
            .get(doc_idx)
            .and_then(|d| d.backup_id.clone())
        {
            let key = self.workspace_key();
            let _ = remove_backup(&key, &backup_id);
            if let Some(doc) = self.documents.docs.get_mut(doc_idx) {
                doc.backup_id = None;
            }
        }
    }

    fn build_backup_snapshot(&mut self, cx: &mut Context<Self>) -> Option<BackupSnapshot> {
        let workspace_key = self.workspace_key();
        if self.documents.is_empty() {
            let remove_ids = list_manifest_backup_ids(&workspace_key);
            if remove_ids.is_empty() {
                return None;
            }
            return Some(BackupSnapshot {
                workspace_key,
                items: Vec::new(),
                remove_ids,
            });
        }
        let live_key = self.loaded_doc_key;
        if live_key.is_some() {
            self.sync_editor_to_doc_quiet(cx);
        }
        let mut items = Vec::new();
        let mut active_backup_ids = std::collections::HashSet::new();
        for doc in self.documents.docs.iter_mut() {
            if !doc.dirty {
                doc.backup_skipped = None;
                continue;
            }
            let buffer = if live_key == Some(doc.key) {
                self.editor.read(cx).buffer.shared_read_snapshot()
            } else {
                doc.buffer.shared_read_snapshot()
            };
            let scale = photonix_settings::with_user_settings(|s| {
                FileScale::from_buffer_with_thresholds(
                    buffer.line_count(),
                    buffer.byte_len(),
                    s.editor.large_file_line_threshold,
                    s.editor.large_file_mb_threshold as usize * 1024 * 1024,
                    s.editor.huge_file_line_threshold,
                )
            });
            if scale.skips_auto_backup() {
                doc.backup_skipped = Some(t("status.large_file_disabled"));
                continue;
            }
            let text = crate::editor::buffer_search::materialize_if_small(&buffer)
                .unwrap_or_else(|| buffer.materialize_text());
            if text.len() > backup_store::BACKUP_MAX_BYTES {
                doc.backup_skipped = Some(t("status.backup_skipped_oversized"));
                continue;
            }
            doc.backup_skipped = None;
            let backup_id = doc.backup_id.clone().or_else(|| {
                let id = Self::new_backup_id();
                doc.backup_id = Some(id.clone());
                Some(id)
            })?;
            active_backup_ids.insert(backup_id.clone());
            let meta = buffer.meta();
            items.push(BackupItem {
                backup_id,
                path: doc.path.clone().or_else(|| meta.path.clone()),
                untitled_id: doc.untitled_id,
                title: doc.title.clone(),
                encoding: meta.encoding.clone(),
                eol: meta.eol,
                language: meta.language,
                disk_fingerprint: doc.disk_fingerprint,
                text,
            });
        }
        let remove_ids: Vec<String> = list_manifest_backup_ids(&workspace_key)
            .into_iter()
            .filter(|id| !active_backup_ids.contains(id))
            .collect();
        Some(BackupSnapshot {
            workspace_key,
            items,
            remove_ids,
        })
    }

    fn tab_state_from_doc(
        &self,
        _i: usize,
        d: &crate::documents::Document,
        _loaded: usize,
        cx: &Context<Self>,
    ) -> TabState {
        let (path, encoding, eol, language, bookmarks, selection_anchor, cursor, scroll_line) =
            if self.loaded_doc_key == Some(d.key) {
                let ed = self.editor.read(cx);
                let meta = ed.buffer.meta();
                let (scroll, cursor, anchor) = ed.view_state();
                (
                    meta.path.clone(),
                    Some(meta.encoding.clone()),
                    Some(eol_label(meta.eol).into()),
                    Some(backup_language_label(meta.language)),
                    ed.bookmark_lines.iter().copied().collect(),
                    Some(anchor).filter(|a| *a != cursor),
                    cursor,
                    scroll,
                )
            } else {
                (
                    d.path.clone().or_else(|| d.buffer.meta().path.clone()),
                    Some(d.buffer.meta().encoding.clone()),
                    Some(backup_eol_label(d.buffer.meta().eol).into()),
                    Some(backup_language_label(d.buffer.meta().language)),
                    d.bookmarks.clone(),
                    Some(d.selection_anchor).filter(|a| *a != d.cursor),
                    d.cursor,
                    d.scroll_line,
                )
            };
        TabState {
            path,
            cursor,
            scroll_line,
            markdown_source_mode: d.markdown_source_mode,
            untitled_id: d.untitled_id,
            backup_id: d.backup_id.clone(),
            dirty: d.dirty,
            title: if d.untitled_id.is_some() {
                Some(d.title.clone())
            } else {
                None
            },
            encoding,
            eol,
            language,
            bookmarks,
            disk_fingerprint: d.disk_fingerprint,
            selection_anchor,
            backup_skipped: d.backup_skipped.clone(),
        }
    }

    /// Debounced session persistence (plan 三期 U2.1; Kate `m_sessionSaveTimer`
    /// semantics — katesessionmanager.cpp:75-90). Interaction paths only mark
    /// dirty; a 2s-later background task snapshots state and writes both
    /// session files off the UI thread.
    fn mark_session_dirty(&mut self, cx: &mut Context<Self>) {
        self.session_save_pending = true;
        if self.session_save_scheduled || self.session_restore_in_progress {
            return;
        }
        self.session_save_scheduled = true;
        cx.spawn(async move |view, cx| {
            crate::async_util::sleep(std::time::Duration::from_millis(SESSION_SAVE_DEBOUNCE_MS))
                .await;
            let _ = view.update(cx, |this, cx| {
                this.session_save_scheduled = false;
                if !this.session_save_pending || this.session_restore_in_progress {
                    return;
                }
                this.flush_session_debounced(cx);
            });
        })
        .detach();
    }

    /// Snapshot session state (cheap memory reads only) and hand it to a
    /// blocking task for the actual disk writes. Never touches the UI thread.
    fn flush_session_debounced(&mut self, cx: &mut Context<Self>) {
        self.session_save_pending = false;
        let Some(snapshot) = self.build_session_snapshot(cx) else {
            return;
        };
        cx.spawn(async move |_, _| {
            let _ = crate::async_util::run_blocking(move || snapshot.write()).await;
        })
        .detach();
    }

    /// Synchronous flush for process exit and rare explicit checkpoints
    /// (Kate writes on quit too — kateapp.cpp:615-628).
    pub(crate) fn has_unsaved_documents(&self) -> bool {
        self.documents.any_dirty()
    }

    pub(crate) fn flush_session_now(&mut self, cx: &mut Context<Self>) {
        self.session_save_pending = false;
        if let Some(snapshot) = self.build_session_snapshot(cx) {
            snapshot.write();
        }
    }

    fn build_session_snapshot(&mut self, cx: &mut Context<Self>) -> Option<SessionSnapshot> {
        self.editor
            .update(cx, |ed, _| ed.clamp_font_scale_for_persist());
        let (scroll, cursor, anchor) = self.editor.read(cx).view_state();
        let idx = self.documents.active_index();
        if let Some(doc) = self.documents.docs.get_mut(idx) {
            doc.scroll_line = scroll;
            doc.cursor = cursor;
            doc.selection_anchor = anchor;
        }
        let loaded = self.loaded_doc_idx;
        let session = AppSession {
            tabs: self
                .documents
                .docs
                .iter()
                .enumerate()
                .map(|(i, d)| self.tab_state_from_doc(i, d, loaded, cx))
                .collect(),
            active: self.documents.active_index(),
            last_workspace: self.workspace.as_ref().map(|w| w.root.clone()),
            sidebar_panel_width: self.sidebar_panel_width,
            chat_panel_width: self.chat_panel_width,
            file_tree_expanded: self
                .workspace
                .as_ref()
                .map(|w| expanded_paths_to_rel(&w.root, &self.file_tree_expanded))
                .unwrap_or_else(|| {
                    let mut rels: Vec<String> = self
                        .file_tree_expanded
                        .iter()
                        .map(|p| p.to_string_lossy().replace('\\', "/"))
                        .collect();
                    rels.sort();
                    rels
                }),
            file_tree_collapsed: Vec::new(),
            bottom_panel_height: Some(self.bottom_panel_height),
            sidebar_visible: self.sidebar_visible,
            chat_visible: self.chat_visible,
            sidebar_tab: self.sidebar_tab.to_session_str().into(),
            bottom_panel: self
                .bottom_panel_preference
                .unwrap_or(BottomPanel::None)
                .to_session_str()
                .into(),
            split_view: self.split_view,
            split_ratio: self.split_ratio,
            sync_scroll: self.sync_scroll,
            work_mode: self.work_mode,
            window: self.window_state.clone(),
            schema_version: APP_SESSION_SCHEMA_VERSION,
        };
        let mut workspace_snapshot = None;
        if let Some(ws) = &self.workspace {
            let mut docs = Vec::new();
            for doc in self.documents.docs.iter() {
                let path = if self.loaded_doc_key == Some(doc.key) {
                    self.editor.read(cx).buffer.meta().path.clone()
                } else {
                    doc.path.clone().or_else(|| doc.buffer.meta().path.clone())
                };
                if let Some(path) = path {
                    if ws.contains(&path) {
                        docs.push(OpenDocumentState {
                            path: path.clone(),
                            view: ViewState {
                                scroll_line: doc.scroll_line,
                                cursor: doc.cursor,
                            },
                        });
                    }
                }
            }
            let session = Session {
                workspace_id: Some(ws.id.clone()),
                documents: docs,
                work_mode: self.work_mode,
                layout: photonix_workspace::SessionLayout {
                    split: self.split_view,
                    split_ratio: self.split_ratio,
                    sync_scroll: self.sync_scroll,
                },
                extra_roots: ws.extra_roots.clone(),
            };
            workspace_snapshot = Some((ws.clone(), session));
        }
        let backup = self.build_backup_snapshot(cx);
        Some(SessionSnapshot {
            app: session,
            workspace_snapshot,
            backup,
        })
    }

    fn refresh_file_tree(&mut self, cx: &mut Context<Self>) {
        let Some(ws) = self.workspace.clone() else {
            self.file_tree_paths.clear();
            self.file_tree_entries.clear();
            return;
        };
        let root = ws.root.clone();
        cx.spawn(async move |view, cx| {
            let (paths, entries) = crate::async_util::run_blocking(move || {
                let paths = list_workspace_files(&ws);
                let entries = build_tree_entries(&root, &paths);
                (paths, entries)
            })
            .await;
            let _ = view.update(cx, |view, cx| {
                view.file_tree_paths = paths;
                view.file_tree_entries = entries;
                view.file_tree_epoch = view.file_tree_epoch.wrapping_add(1);
                view.sync_file_tree_chrome(cx);
                view.sync_sidebar_panel_chrome(cx);
            });
        })
        .detach();
    }

    fn render_editor_empty_state(&self, cx: &mut Context<Self>) -> gpui::Div {
        let entries = self.welcome_entries_cache.clone();
        let mut column = empty_state_content()
            .child(empty_state_hero(t("app.title"), t("welcome.subtitle")))
            .child(
                empty_state_action_row(IconName::FilePlus, t("command.file.new")).on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _, window, cx| {
                        this.new_file(&NewFile, window, cx);
                    }),
                ),
            )
            .child(
                empty_state_action_row(IconName::FileText, t("command.file.open")).on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _, _, cx| {
                        this.request_open_file(cx);
                    }),
                ),
            )
            .child(
                empty_state_action_row(IconName::FolderOpen, t("command.file.open_folder")).on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _, _, cx| {
                        this.request_open_folder(cx);
                    }),
                ),
            );
        for entry in entries {
            match entry {
                crate::welcome::WelcomeEntry::Heading(text) => {
                    if text == t("welcome.title") || text == t("welcome.subtitle") {
                        continue;
                    }
                    column = column.child(empty_state_heading(text));
                }
                crate::welcome::WelcomeEntry::Path {
                    path,
                    label,
                    is_workspace,
                } => {
                    let icon = if is_workspace {
                        IconName::Folder
                    } else {
                        IconName::FileText
                    };
                    column = column.child(empty_state_action_row(icon, label).on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _, _, cx| {
                            this.open_welcome_path(path.clone(), is_workspace, cx);
                        }),
                    ));
                }
            }
        }
        column = column.child(
            div()
                .text_xs()
                .text_color(crate::ui::style::muted_fg())
                .mt_2()
                .child(photonix_i18n::format_shortcuts_hint()),
        );
        empty_state_shell().child(column)
    }

    fn select_sidebar_tab(&mut self, tab: SidebarTab, cx: &mut Context<Self>) {
        if self.sidebar_tab == tab && self.sidebar_visible {
            self.sidebar_visible = false;
        } else {
            self.sidebar_tab = tab;
            self.sidebar_visible = true;
            if tab == SidebarTab::Diagnostics {
                self.diagnostics_panel_visible = true;
                self.bottom_panel_preference = Some(BottomPanel::Diagnostics);
            }
        }
        self.mark_session_dirty(cx);
        cx.notify();
    }

    fn resolve_bottom_panel(&self, cx: &Context<Self>) -> BottomPanel {
        let tabs = self.available_bottom_panels(cx);
        if tabs.is_empty() {
            return BottomPanel::None;
        }
        if let Some(pref) = self.bottom_panel_preference {
            if tabs.contains(&pref) {
                return pref;
            }
        }
        tabs[0]
    }

    fn available_bottom_panels(&self, _cx: &Context<Self>) -> Vec<BottomPanel> {
        let mut tabs = Vec::new();
        if self.search.has_results() {
            tabs.push(BottomPanel::SearchResults);
        }
        if self.terminal_panel_visible {
            tabs.push(BottomPanel::Terminal);
        }
        if self.diagnostics_panel_visible {
            tabs.push(BottomPanel::Diagnostics);
        }
        tabs
    }

    fn close_bottom_tab(&mut self, tab: BottomPanel, window: &mut Window, cx: &mut Context<Self>) {
        match tab {
            BottomPanel::AiPreview => self.ai_cancel(&AiCancel, window, cx),
            BottomPanel::SearchResults => {
                self.search.clear_results();
                if self.bottom_panel_preference == Some(BottomPanel::SearchResults) {
                    self.bottom_panel_preference = None;
                }
            }
            BottomPanel::Terminal => {
                self.terminal_panel_visible = false;
                if self.bottom_panel_preference == Some(BottomPanel::Terminal) {
                    self.bottom_panel_preference = None;
                }
            }
            BottomPanel::Diagnostics => {
                self.diagnostics_panel_visible = false;
                if self.bottom_panel_preference == Some(BottomPanel::Diagnostics) {
                    self.bottom_panel_preference = None;
                }
            }
            BottomPanel::None => {}
        }
        cx.notify();
    }

    fn new_chat(&mut self, cx: &mut Context<Self>) {
        if self.chat_panel.busy {
            self.cancel_chat(cx);
        }
        self.chat_panel.clear();
        self.chat_quotes.clear();
        self.chat_ai_help_open = false;
        if let Some(ctx) = &self.agent_ctx {
            ctx.clear_session();
        } else if let Some(ws) = &self.workspace {
            crate::agent_session_store::clear_session(ws);
        }
        self.chat_input.update(cx, |input, cx| {
            input.clear();
            cx.notify();
        });
        self.sync_chat_messages_chrome(cx);
        cx.notify();
    }

    #[allow(dead_code)]
    fn set_chat_agent_mode(&mut self, agent: bool, cx: &mut Context<Self>) {
        self.chat_panel.agent_mode = agent;
        self.sync_agent_ctx();
        self.chat_mode_menu_open = false;
        cx.notify();
    }

    fn quote_selection_to_chat(
        &mut self,
        selection: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if selection.trim().is_empty() {
            return;
        }
        let editor = self.editor.read(cx);
        let range = editor.selected_range_char();
        let (start_line, end_line) = if range.start < range.end {
            let (start_l, _) = editor.buffer.offset_to_line_col(range.start);
            let end_l = editor
                .buffer
                .offset_to_line_col(range.end.saturating_sub(1))
                .0;
            (start_l, end_l)
        } else {
            let opts = photonix_search::SearchOptions {
                query: selection.to_string(),
                mode: photonix_search::SearchMode::Normal,
                ..photonix_search::SearchOptions::default()
            };
            if let Some(m) = crate::editor::buffer_search::find_next_in_buffer(&editor.buffer, &opts, 0, None) {
                let start_ch = editor.buffer.byte_to_char(m.start);
                let end_ch = editor.buffer.byte_to_char(m.end);
                let (start_l, _) = editor.buffer.offset_to_line_col(start_ch);
                let end_l = editor.buffer.offset_to_line_col(end_ch.saturating_sub(1)).0;
                (start_l, end_l)
            } else if let Some(preview_sel) = self.center_preview.read(cx).selection.as_ref() {
                let cache = self.center_preview.read(cx).cache.clone();
                let blocks = self.center_preview.read(cx).blocks.clone();
                let offsets = &cache.borrow().block_text_offsets;
                let sel_start = preview_sel.start.min(preview_sel.end);
                let block_idx = offsets.partition_point(|&off| off <= sel_start).saturating_sub(1);
                if let Some(b) = blocks.get(block_idx) {
                    let b_range = b.range();
                    let start_ch = editor.buffer.byte_to_char(b_range.start);
                    let end_ch = editor.buffer.byte_to_char(b_range.end);
                    let (start_l, _) = editor.buffer.offset_to_line_col(start_ch);
                    let end_l = editor.buffer.offset_to_line_col(end_ch.saturating_sub(1)).0;
                    (start_l, end_l)
                } else {
                    (0, 0)
                }
            } else {
                (0, 0)
            }
        };
        let file_path = editor
            .buffer
            .meta()
            .path
            .as_ref()
            .map(|p| p.to_string_lossy().replace('\\', "/"));
        let file_label = editor
            .buffer
            .meta()
            .path
            .as_ref()
            .and_then(|p| p.file_name())
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| t("editor.untitled"));
        let Some(mut quote) =
            ChatSelectionQuote::from_selection(file_label, selection, start_line, end_line)
        else {
            return;
        };
        quote.file_path = file_path;
        self.chat_quotes.retain(|existing| {
            if existing.file_label == quote.file_label
                && existing.start_line == quote.start_line
                && existing.end_line == quote.end_line
            {
                if quote.start_line == 0 && quote.end_line == 0 {
                    existing.text != quote.text
                } else {
                    false
                }
            } else {
                true
            }
        });
        self.chat_quotes.push(quote);
        self.chat_visible = true;
        self.focus_mode = false;
        self.sync_minimap_for_chat(cx);
        self.sync_chat_messages_chrome(cx);
        cx.focus_view(&self.chat_input, window);
        cx.notify();
    }

    #[allow(dead_code)]
    fn quote_active_document_to_chat(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.documents.has_documents() {
            let doc = self.documents.active();
            let editor = self.editor.read(cx);
            let file_label = doc
                .path
                .as_ref()
                .and_then(|p| p.file_name())
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_else(|| doc.title.clone());
            let full_text = editor.buffer.slice_chars(0, editor.buffer.len());
            let total_lines = editor.buffer.line_count();
            let end_line = if total_lines > 0 {
                total_lines - 1
            } else {
                0
            };
            if let Some(mut quote) =
                ChatSelectionQuote::from_selection(file_label, &full_text, 0, end_line)
            {
                quote.file_path = doc
                    .path
                    .as_ref()
                    .map(|p| p.to_string_lossy().replace('\\', "/"));
                if doc.path.is_some() {
                    quote.kind = crate::chat_panel::ChatContextKind::File;
                }
                self.chat_quotes.retain(|q| q.file_label != quote.file_label);
                self.chat_quotes.push(quote);
                self.chat_visible = true;
                self.focus_mode = false;
                self.sync_minimap_for_chat(cx);
                self.sync_chat_messages_chrome(cx);
                cx.focus_view(&self.chat_input, window);
                cx.notify();
            }
        }
    }

    #[allow(dead_code)]
    fn browse_and_add_file_to_chat(&mut self, cx: &mut Context<Self>) {
        let ws_root = self.workspace.as_ref().map(|w| w.root.clone());
        cx.spawn(async move |view, cx| {
            let picked = crate::file_dialog::pick_file().await;
            if let Some(path) = picked {
                let _ = view.update(cx, |this, cx| {
                    match ChatSelectionQuote::from_file(&path, ws_root.as_deref()) {
                        Ok(quote) => {
                            this.chat_quotes.retain(|q| q.file_path != quote.file_path);
                            this.chat_quotes.push(quote);
                            this.chat_visible = true;
                            this.sync_chat_messages_chrome(cx);
                            cx.notify();
                        }
                        Err(err) => {
                            photonix_logging::px_error!(
                                target: "chat",
                                op = "add_file_context",
                                error = %err,
                                "failed to read file for chat context"
                            );
                        }
                    }
                });
            }
        })
        .detach();
    }

    pub fn open_chat_context_picker(
        &mut self,
        kind: ChatContextPickerKind,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.chat_context_menu_open = false;
        let all_items = match kind {
            ChatContextPickerKind::File => {
                if let Some(ws) = &self.workspace {
                    crate::file_tree::list_workspace_files(ws)
                } else {
                    self.documents.docs.iter().filter_map(|d| d.path.clone()).collect()
                }
            }
            ChatContextPickerKind::Folder => {
                if let Some(ws) = &self.workspace {
                    let files = crate::file_tree::list_workspace_files(ws);
                    let mut folders_set = std::collections::BTreeSet::new();
                    folders_set.insert(ws.root.clone());
                    for f in &files {
                        let mut curr = f.parent();
                        while let Some(p) = curr {
                            if p.starts_with(&ws.root) {
                                folders_set.insert(p.to_path_buf());
                                if p == ws.root {
                                    break;
                                }
                                curr = p.parent();
                            } else {
                                break;
                            }
                        }
                    }
                    folders_set.into_iter().collect()
                } else {
                    let mut folders = Vec::new();
                    for d in self.documents.docs.iter() {
                        if let Some(p) = &d.path {
                            if let Some(parent) = p.parent() {
                                if !folders.contains(&parent.to_path_buf()) {
                                    folders.push(parent.to_path_buf());
                                }
                            }
                        }
                    }
                    folders
                }
            }
        };

        let placeholder_key = match kind {
            ChatContextPickerKind::File => "chat.context.filter_files",
            ChatContextPickerKind::Folder => "chat.context.filter_folders",
        };
        let input = cx.new(|cx| InlineInput::new(cx, placeholder_key));

        cx.focus_view(&input, window);
        self.chat_context_picker = Some(ChatContextPickerState {
            kind,
            input,
            scroll: ScrollHandle::new(),
            selected: 0,
            all_items,
        });
        cx.notify();
    }

    fn filtered_chat_context_items(&self, cx: &Context<Self>) -> Vec<PathBuf> {
        let Some(picker) = &self.chat_context_picker else {
            return Vec::new();
        };
        let query = picker.input.read(cx).value.trim().to_lowercase();
        let ws_root = self.workspace.as_ref().map(|w| &w.root);

        if query.is_empty() {
            return picker.all_items.clone();
        }

        let mut matched: Vec<(usize, PathBuf)> = picker
            .all_items
            .iter()
            .filter_map(|path| {
                let name = path
                    .file_name()
                    .map(|n| n.to_string_lossy().to_lowercase())
                    .unwrap_or_default();
                let rel = ws_root
                    .and_then(|root| path.strip_prefix(root).ok())
                    .unwrap_or(path)
                    .to_string_lossy()
                    .to_lowercase();

                let score = if name == query {
                    0
                } else if name.starts_with(&query) {
                    1
                } else if name.contains(&query) {
                    2
                } else if rel.starts_with(&query) {
                    3
                } else if rel.contains(&query) {
                    4
                } else {
                    return None;
                };

                Some((score, path.clone()))
            })
            .collect();

        matched.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
        matched.into_iter().map(|(_, p)| p).collect()
    }

    fn confirm_selected_chat_context(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let filtered = self.filtered_chat_context_items(cx);
        let selected_idx = self
            .chat_context_picker
            .as_ref()
            .map(|p| p.selected)
            .unwrap_or(0);
        if let Some(path) = filtered.get(selected_idx).cloned() {
            self.confirm_chat_context_picker(&path, window, cx);
        } else {
            self.chat_context_picker = None;
            cx.focus_view(&self.chat_input, window);
            cx.notify();
        }
    }

    fn confirm_chat_context_picker(
        &mut self,
        path: &Path,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let ws_root = self.workspace.as_ref().map(|w| w.root.clone());
        let kind = self.chat_context_picker.as_ref().map(|p| p.kind);
        self.chat_context_picker = None;

        match kind {
            Some(ChatContextPickerKind::File) => {
                match ChatSelectionQuote::from_file(path, ws_root.as_deref()) {
                    Ok(quote) => {
                        self.chat_quotes.retain(|q| q.file_path != quote.file_path);
                        self.chat_quotes.push(quote);
                        self.chat_visible = true;
                        self.sync_chat_messages_chrome(cx);
                    }
                    Err(err) => {
                        photonix_logging::px_error!(
                            target: "chat",
                            op = "add_file_context",
                            error = %err,
                            "failed to read file for chat context"
                        );
                    }
                }
            }
            Some(ChatContextPickerKind::Folder) => {
                match ChatSelectionQuote::from_folder(path, ws_root.as_deref()) {
                    Ok(quote) => {
                        self.chat_quotes.retain(|q| q.file_path != quote.file_path);
                        self.chat_quotes.push(quote);
                        self.chat_visible = true;
                        self.sync_chat_messages_chrome(cx);
                    }
                    Err(err) => {
                        photonix_logging::px_error!(
                            target: "chat",
                            op = "add_folder_context",
                            error = %err,
                            "failed to read folder for chat context"
                        );
                    }
                }
            }
            None => {}
        }

        cx.focus_view(&self.chat_input, window);
        cx.notify();
    }

    pub fn bump_host_epoch(&mut self, cx: &mut Context<Self>) {
        self.host_epoch = self.host_epoch.wrapping_add(1);
        self.sync_status_bar_chrome(cx);
        cx.notify();
    }

    fn init_host_ui(&mut self, cx: &mut Context<Self>) {
        if let Some(bridge) = crate::host::app_ui_bridge() {
            bridge.on_root_init(self, cx);
        }
    }

    fn handle_host_deeplink(&mut self, url: &str, cx: &mut Context<Self>) {
        if let Some(bridge) = crate::host::app_ui_bridge() {
            bridge.on_deeplink(self, url, cx);
        }
    }

    fn drain_pending_license_ui(&mut self, cx: &mut Context<Self>) {
        let Some(pending) = crate::subscription::take_pending_license_ui() else {
            return;
        };
        let Some(bridge) = crate::host::app_ui_bridge() else {
            return;
        };
        match pending {
            crate::subscription::PendingLicenseUi::Purchase { feature } => {
                bridge.on_open_purchase(self, &feature, cx);
            }
            crate::subscription::PendingLicenseUi::Auth { reason: _ } => {
                bridge.on_login(self, cx);
            }
            crate::subscription::PendingLicenseUi::StatusPending => {
                bridge.on_license_pending(self, cx);
            }
        }
    }

    fn apply_quota_verdict(
        &mut self,
        feature_id: &str,
        verdict: crate::subscription::QuotaVerdict,
        cx: &mut Context<Self>,
    ) -> bool {
        match verdict {
            crate::subscription::QuotaVerdict::Allowed => true,
            crate::subscription::QuotaVerdict::PurchaseRequired { .. } => {
                if let Some(bridge) = crate::host::app_ui_bridge() {
                    bridge.on_open_purchase(self, feature_id, cx);
                }
                false
            }
            crate::subscription::QuotaVerdict::Denied { reason: _ } => {
                if let Some(bridge) = crate::host::app_ui_bridge() {
                    bridge.on_login(self, cx);
                }
                false
            }
            crate::subscription::QuotaVerdict::LicensePending => {
                if let Some(bridge) = crate::host::app_ui_bridge() {
                    bridge.on_license_pending(self, cx);
                }
                false
            }
        }
    }

    fn host_gate_feature(&mut self, feature_id: &str, cx: &mut Context<Self>) -> bool {
        let verdict = crate::subscription::can_use_feature_gate(feature_id);
        self.apply_quota_verdict(feature_id, verdict, cx)
    }

    fn host_gate_cloud_ai(&mut self, feature_id: &str, cx: &mut Context<Self>) -> bool {
        let verdict = crate::subscription::gate_cloud_ai_feature(feature_id);
        self.apply_quota_verdict(feature_id, verdict, cx)
    }

    pub fn is_platform_quota_exhausted(&self) -> bool {
        crate::host::app_host().is_cloud_quota_exhausted()
    }

    pub fn resolve_available_chat_models(&self) -> Vec<ResolvedChatModel> {
        crate::host::app_host()
            .host_chat_models()
            .into_iter()
            .map(|m| ResolvedChatModel {
                id: m.id,
                display_name: m.display_name,
                label: m.label,
                provider: m.provider,
                is_online: m.is_online,
                is_disabled: m.is_disabled,
                disabled_reason: m.disabled_reason,
            })
            .collect()
    }

    pub fn current_chat_model_display(&self) -> (String, bool, bool) {
        let models = self.resolve_available_chat_models();
        let current_provider = &self.settings.draft.ai.provider;
        let current_model = &self.settings.draft.ai.model;

        // 1. Exact match on provider and model id
        if let Some(m) = models.iter().find(|m| {
            m.provider == *current_provider && m.id == *current_model
        }) {
            return (m.display_name.clone(), m.is_online, m.is_disabled);
        }

        // 2. Match by model id
        if let Some(m) = models.iter().find(|m| m.id == *current_model) {
            return (m.display_name.clone(), m.is_online, m.is_disabled);
        }

        // 3. Match by provider
        if let Some(m) = models.iter().find(|m| m.provider == *current_provider) {
            return (m.display_name.clone(), m.is_online, m.is_disabled);
        }

        // 4. Prioritize online host model if available
        if let Some(online_m) = models.iter().find(|m| m.is_online) {
            return (online_m.display_name.clone(), true, online_m.is_disabled);
        }

        // 5. Fallback to first available host model
        if let Some(first_m) = models.first() {
            return (first_m.display_name.clone(), first_m.is_online, first_m.is_disabled);
        }

        // 6. Pure OSS / local BYOK fallback
        let label = match current_provider.as_str() {
            "ollama" | "local" => {
                if !self.settings.draft.ai.local_model.is_empty() {
                    self.settings.draft.ai.local_model.clone()
                } else {
                    "Ollama".to_string()
                }
            }
            "mock" | "off" => "Mock".to_string(),
            _ if !current_model.is_empty() => current_model.clone(),
            _ => t("settings.category.ai"),
        };
        (label, false, false)
    }

    pub fn select_chat_model(
        &mut self,
        model: &str,
        provider: Option<&str>,
        cx: &mut Context<Self>,
    ) {
        if let Some(p) = provider {
            if p == "platform" {
                self.settings.draft.ai.provider = "platform".into();
                self.settings.draft.ai.local_enabled = false;
            } else if p == "ollama" {
                self.settings.set_provider("ollama");
                self.settings.draft.ai.local_enabled = true;
                self.settings.draft.ai.local_model = model.to_string();
            } else {
                self.settings.set_provider(p);
            }
        }
        self.settings.set_model(model.to_string());
        if let Err(e) = self.settings.persist_draft_now() {
            self.report_settings_save_error(e, cx);
        }
        self.chat_model_menu_open = false;
        cx.notify();
    }

    fn open_ai_settings(&mut self, cx: &mut Context<Self>) {
        self.settings.open_panel();
        self.settings.category = crate::settings_panel::SettingsCategory::Ai;
        self.sync_settings_form_inputs(cx);
        self.update_ghost_completion(cx);
        cx.notify();
    }

    #[allow(dead_code)]
    fn browse_and_add_folder_to_chat(&mut self, cx: &mut Context<Self>) {
        let ws_root = self.workspace.as_ref().map(|w| w.root.clone());
        cx.spawn(async move |view, cx| {
            let picked = crate::file_dialog::pick_folder().await;
            if let Some(path) = picked {
                let _ = view.update(cx, |this, cx| {
                    match ChatSelectionQuote::from_folder(&path, ws_root.as_deref()) {
                        Ok(quote) => {
                            this.chat_quotes.retain(|q| q.file_path != quote.file_path);
                            this.chat_quotes.push(quote);
                            this.chat_visible = true;
                            this.sync_chat_messages_chrome(cx);
                            cx.notify();
                        }
                        Err(err) => {
                            photonix_logging::px_error!(
                                target: "chat",
                                op = "add_folder_context",
                                error = %err,
                                "failed to read folder for chat context"
                            );
                        }
                    }
                });
            }
        })
        .detach();
    }

    pub(crate) fn open_search_dialog(
        &mut self,
        tab: SearchTab,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let seed = self.editor.read(cx).selected_text();
        let seed = if seed.is_empty() { None } else { Some(seed) };
        self.search.open_dialog(tab, seed, cx);
        let sel = self.editor.read(cx).selected_range_char();
        if sel.start >= sel.end && self.search.dialog.options.in_selection {
            self.search.dialog.options.in_selection = false;
        }
        if let Some(ws) = &self.workspace {
            if self.search.directory_input.read(cx).value.is_empty() {
                self.search.seed_directory(ws.root.clone(), cx);
            }
        }
        if self.search.include_input.read(cx).value.is_empty() {
            self.search.include_input.update(cx, |input, cx| {
                input.set_value("*".into());
                cx.notify();
            });
        }
        self.set_editor_pointer_blocked(true, cx);
        cx.focus_view(&self.search.find_input, window);
        photonix_logging::px_debug!(
            target: "search",
            op = "search.find",
            phase = "start",
            tab = ?tab,
            "search dialog opened"
        );
        cx.notify();
    }

    fn set_editor_pointer_blocked(&mut self, blocked: bool, cx: &mut Context<Self>) {
        self.editor.update(cx, |ed, cx| {
            ed.set_pointer_blocked(blocked, cx);
        });
    }

    pub(crate) fn search_close_dialog(&mut self, cx: &mut Context<Self>) {
        let t0 = Instant::now();
        let match_count: usize = self
            .search
            .sessions
            .iter()
            .map(|s| s.summary.match_count)
            .sum();
        self.search_dialog_drag = None;
        self.editor.update(cx, |ed, cx| {
            ed.clear_search_match_lines(cx);
        });
        self.search.close_dialog(cx);
        let after_close = t0.elapsed().as_millis() as u64;
        self.persist_search_settings(cx);
        let after_persist = t0.elapsed().as_millis() as u64;
        self.set_editor_pointer_blocked(false, cx);
        photonix_logging::px_debug!(
            target: "search",
            op = "search.find",
            phase = "ok",
            match_count,
            close_ms = after_close,
            persist_ms = after_persist.saturating_sub(after_close),
            "search dialog closed"
        );
        cx.notify();
    }

    fn search_dialog_position(&self, window: &Window) -> gpui::Point<gpui::Pixels> {
        self.search.dialog.position.unwrap_or_else(|| {
            centered_modal_position(window, search_dialog_width(), search_dialog_height())
        })
    }

    pub(crate) fn search_dialog_drag_start(
        &mut self,
        event: &MouseDownEvent,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        if event.button != MouseButton::Left {
            return;
        }
        if self.search_dialog_drag.is_some() {
            photonix_logging::px_trace!(target: "ui", op = "search.find", phase = "skip", "search dialog drag restart");
            self.search_dialog_drag = None;
        }
        self.editor.update(cx, |ed, cx| {
            ed.cancel_pointer_interaction();
            cx.notify();
        });
        let current = self.search_dialog_position(window);
        if self.search.dialog.position.is_none() {
            self.search.dialog.position = Some(current);
        }
        self.search_dialog_drag = Some(SearchDialogDrag {
            mouse_start_x: f32::from(event.position.x),
            mouse_start_y: f32::from(event.position.y),
            dialog_start_x: f32::from(current.x),
            dialog_start_y: f32::from(current.y),
        });
        photonix_logging::px_trace!(
            target: "ui",
            op = "search.find",
            phase = "start",
            mouse_x = f32::from(event.position.x),
            mouse_y = f32::from(event.position.y),
            dialog_x = f32::from(current.x),
            dialog_y = f32::from(current.y),
            "search dialog drag"
        );
        cx.notify();
    }

    fn search_dialog_drag_move(&mut self, event: &MouseMoveEvent, cx: &mut Context<Self>) {
        let Some(drag) = self.search_dialog_drag else {
            return;
        };
        let delta_x = f32::from(event.position.x) - drag.mouse_start_x;
        let delta_y = f32::from(event.position.y) - drag.mouse_start_y;
        let new_x = drag.dialog_start_x + delta_x;
        let new_y = drag.dialog_start_y + delta_y;
        if let Some(prev) = self.search.dialog.position {
            let px = f32::from(prev.x);
            let py = f32::from(prev.y);
            if (px - new_x).abs() < 0.5 && (py - new_y).abs() < 0.5 {
                return;
            }
        }
        self.search.dialog.position = Some(gpui::point(gpui::px(new_x), gpui::px(new_y)));
        tracing::trace!(
            target: "ui",
            phase = "move",
            new_x,
            new_y,
            mouse_x = f32::from(event.position.x),
            mouse_y = f32::from(event.position.y),
            "search dialog drag"
        );
        cx.notify();
    }

    pub(crate) fn search_dialog_drag_end(&mut self, event: &MouseUpEvent, cx: &mut Context<Self>) {
        let Some(drag) = self.search_dialog_drag.take() else {
            return;
        };
        let pos = self.search.dialog.position;
        photonix_logging::px_trace!(
            target: "ui",
            op = "search.find",
            phase = "ok",
            button = ?event.button,
            mouse_x = f32::from(event.position.x),
            mouse_y = f32::from(event.position.y),
            dialog_x = pos.map(|p| f32::from(p.x)),
            dialog_y = pos.map(|p| f32::from(p.y)),
            delta_x = f32::from(event.position.x) - drag.mouse_start_x,
            delta_y = f32::from(event.position.y) - drag.mouse_start_y,
            "search dialog drag"
        );
        cx.notify();
    }

    pub(crate) fn search_find_next(
        &mut self,
        _: &SearchFindNext,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.search.sync_from_inputs(cx);
        if !self.search.validate_query() {
            cx.notify();
            let _ = window;
            return;
        }
        let opts = self.search.dialog.options.clone();
        self.search_find_next_async(opts, cx);
        let _ = window;
    }

    fn search_find_next_async(
        &mut self,
        opts: photonix_search::SearchOptions,
        cx: &mut Context<Self>,
    ) {
        if self.search.dialog.searching {
            photonix_logging::px_debug!(target: "search", op = "search.find", phase = "skip", reason = "busy", op_name = "find_next", "search already in progress");
            return;
        }
        let editor = self.editor.read(cx);
        let scaled = crate::editor::buffer_search::scaled_search_options_for_editor(editor, &opts);
        let cursor_byte = editor.buffer.char_to_byte(editor.cursor_char_index());
        let byte_range = SearchController::editor_selection_byte_range(editor, scaled.in_selection);

        if !crate::editor::buffer_search::should_search_async(&editor.buffer) {
            let status = self.editor.update(cx, |ed, cx| {
                SearchController::apply_find_next(ed, &opts, cx)
            });
            self.search.dialog.status_message = status;
            cx.notify();
            return;
        }

        self.search.dialog.searching = true;
        self.search.dialog.status_message = t("search.status.searching");
        let buffer = editor.buffer.shared_read_snapshot();
        cx.notify();
        cx.spawn(async move |view, cx| {
            let result = crate::async_util::run_blocking(move || {
                crate::editor::buffer_search::find_next_in_buffer(
                    &buffer,
                    &scaled,
                    cursor_byte,
                    byte_range,
                )
            })
            .await;
            let _ = view.update(cx, |this, cx| {
                this.search.dialog.searching = false;
                if let Some(m) = result {
                    this.editor.update(cx, |ed, cx| {
                        SearchController::apply_find_match(ed, m, cx);
                    });
                    this.search.dialog.status_message = t("status.ready");
                } else {
                    this.editor.update(cx, |ed, cx| {
                        ed.clear_search_match_lines(cx);
                    });
                    this.search.dialog.status_message = t("status.find_none");
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn search_find_previous(
        &mut self,
        _: &SearchFindPrevious,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.search.sync_from_inputs(cx);
        if !self.search.validate_query() {
            cx.notify();
            let _ = window;
            return;
        }
        let mut opts = self.search.dialog.options.clone();
        opts.backward = true;
        self.search_find_next_async(opts, cx);
        let _ = window;
    }

    pub(crate) fn search_count(&mut self, cx: &mut Context<Self>) {
        self.search.sync_from_inputs(cx);
        if !self.search.validate_query() {
            cx.notify();
            return;
        }
        if self.search.dialog.searching {
            photonix_logging::px_debug!(target: "search", op = "search.find", phase = "skip", reason = "busy", op_name = "count", "search already in progress");
            return;
        }
        let editor = self.editor.read(cx);
        let opts = crate::editor::buffer_search::scaled_search_options_for_editor(
            editor,
            &self.search.dialog.options,
        );
        if crate::editor::buffer_search::should_search_async(&editor.buffer) {
            self.search.dialog.searching = true;
            self.search.dialog.status_message = t("search.status.searching");
            let buffer = editor.buffer.shared_read_snapshot();
            let range = SearchController::editor_selection_byte_range(editor, opts.in_selection);
            let max = crate::editor::buffer_search::max_matches_for_scale(
                editor.file_scale() == crate::editor::FileScale::Huge,
                photonix_search::DEFAULT_MAX_MATCHES,
            );
            cx.notify();
            cx.spawn(async move |view, cx| {
                let (n, truncated) = crate::async_util::run_blocking(move || {
                    crate::editor::buffer_search::count_matches_in_buffer(
                        &buffer, &opts, range, max,
                    )
                })
                .await;
                let _ = view.update(cx, |this, cx| {
                    this.search.dialog.searching = false;
                    this.search.dialog.last_count = Some(n);
                    this.search.dialog.status_message = if truncated {
                        format!(
                            "{}+",
                            photonix_i18n::t_plural("search.status.count", n as u32)
                        )
                    } else {
                        photonix_i18n::t_plural("search.status.count", n as u32)
                    };
                    cx.notify();
                });
            })
            .detach();
            return;
        }
        self.search.begin_async_op();
        self.search.count_current(self.editor.read(cx));
        self.search.finish_async_op();
        cx.notify();
    }

    pub(crate) fn persist_search_settings(&mut self, cx: &Context<Self>) {
        let mut user = load_user_settings();
        user.search = self.search.to_settings(cx);
        persist_user_settings(&user);
    }

    fn run_workspace_search_async(&mut self, project_only: bool, cx: &mut Context<Self>) {
        let Some(ws) = self.workspace.clone() else {
            self.search.dialog.status_message = t("workspace.none_open");
            cx.notify();
            return;
        };
        self.search.sync_from_inputs(cx);
        if !self.search.validate_query() {
            cx.notify();
            return;
        }
        self.search
            .history
            .push_find(&self.search.dialog.options.query);
        self.bottom_panel_preference = Some(BottomPanel::SearchResults);

        let mut scope = self.search.dialog.file_scope.clone();
        if project_only {
            scope.directory = None;
        } else if scope.directory.is_none() {
            scope.directory = Some(ws.root.clone());
        }

        let opts = self.search.dialog.options.clone();
        let session_id = self.search.next_session_id;
        self.search.next_session_id += 1;
        let cancel = Arc::new(AtomicBool::new(false));
        self.search.cancel = Some(cancel.clone());
        self.search.dialog.searching = true;
        self.search.dialog.progress = photonix_search::SearchProgress::default();
        let dirty_buffers = self.search.open_dirty_buffers_for_search(
            &self.documents,
            self.loaded_doc_key,
            self.editor.read(cx),
        );

        cx.spawn(async move |view, cx| {
            let ws_files = ws.clone();
            let files = crate::async_util::run(async move {
                let ignore = ws_files.load_ignore();
                photonix_search::collect_workspace_files(&ws_files, &scope, &ignore)
            })
            .await;

            let mut session =
                photonix_search::SearchSession::new(session_id, opts.query.clone(), opts.mode);
            let max_matches = photonix_search::DEFAULT_MAX_MATCHES;

            for (i, path) in files.iter().enumerate() {
                if cancel.load(Ordering::Relaxed) {
                    break;
                }
                session.summary.files_searched += 1;
                let progress = photonix_search::SearchProgress {
                    files_searched: session.summary.files_searched,
                    matches_found: session.summary.match_count,
                    current_file: Some(path.clone()),
                };
                let _ = view.update(cx, |this, cx| {
                    this.search.dialog.progress = progress;
                    cx.notify();
                });

                let path_ref = path.clone();
                let group = if let Some((_, buf)) = dirty_buffers.iter().find(|(p, _)| p == path) {
                    let (matches, _) =
                        crate::editor::buffer_search::find_all_line_matches_in_buffer(
                            buf,
                            &opts,
                            max_matches,
                        );
                    if matches.is_empty() {
                        None
                    } else {
                        Some(photonix_search::FileMatchGroup {
                            source: photonix_search::MatchSource::Disk(path_ref),
                            display_name: photonix_search::workspace_relative_path(&ws, path),
                            matches,
                        })
                    }
                } else {
                    photonix_search::search_single_workspace_file(
                        &ws,
                        path,
                        &opts,
                        &std::collections::HashMap::new(),
                    )
                };

                if let Some(group) = group {
                    session.groups.push(group);
                    session.summary.match_count =
                        session.groups.iter().map(|g| g.matches.len()).sum();
                    if session.summary.match_count >= max_matches {
                        session.summary.truncated = true;
                        break;
                    }
                }

                if i % 8 == 7 {
                    crate::async_util::yield_now().await;
                }
            }
            session.recompute_summary();

            let _ = view.update(cx, |this, cx| {
                this.search.finish_async_search(session);
                this.persist_search_settings(cx);
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn search_find_in_files(&mut self, cx: &mut Context<Self>) {
        self.run_workspace_search_async(false, cx);
    }

    pub(crate) fn search_find_in_project(&mut self, cx: &mut Context<Self>) {
        self.run_workspace_search_async(true, cx);
    }

    pub(crate) fn search_find_all_current(&mut self, cx: &mut Context<Self>) {
        self.search.sync_from_inputs(cx);
        if !self.search.validate_query() {
            cx.notify();
            return;
        }
        if self.search.dialog.searching {
            photonix_logging::px_debug!(target: "search", op = "search.find", phase = "skip", reason = "busy", op_name = "find_all_current", "search already in progress");
            return;
        }
        self.search.begin_async_op();
        let active = self.documents.active_index();
        self.search.find_all_current(self.editor.read(cx), active);
        self.search.finish_async_op();
        self.persist_search_settings(cx);
        self.bottom_panel_preference = Some(BottomPanel::SearchResults);
        cx.notify();
    }

    pub(crate) fn search_find_all_open(&mut self, cx: &mut Context<Self>) {
        self.search.sync_from_inputs(cx);
        if !self.search.validate_query() {
            cx.notify();
            return;
        }
        let opts = self.search.dialog.options.clone();
        let session_id = self.search.next_session_id;
        self.search.next_session_id += 1;
        self.search.history.push_find(&opts.query);
        self.bottom_panel_preference = Some(BottomPanel::SearchResults);
        self.search.dialog.searching = true;
        self.search.dialog.status_message = photonix_i18n::format_search_progress(0, 0, "");
        cx.spawn(async move |view, cx| {
            let session = view.update(cx, |this, cx| {
                let docs: Vec<crate::editor::buffer_search::OpenBufferDoc<'_>> = this
                    .documents
                    .docs
                    .iter()
                    .enumerate()
                    .map(|(i, d)| {
                        let live = this.loaded_doc_key == Some(d.key);
                        crate::editor::buffer_search::OpenBufferDoc {
                            tab_index: i,
                            title: d.title.clone(),
                            path: if live {
                                this.editor.read(cx).buffer.meta().path.clone()
                            } else {
                                d.path.clone().or_else(|| d.buffer.meta().path.clone())
                            },
                            buffer: if live {
                                &this.editor.read(cx).buffer
                            } else {
                                &d.buffer
                            },
                            dirty: d.dirty,
                        }
                    })
                    .collect();
                let cancel = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
                crate::editor::buffer_search::search_open_buffers(
                    &docs,
                    &opts,
                    session_id,
                    &cancel,
                    photonix_search::DEFAULT_MAX_MATCHES,
                    photonix_search::DEFAULT_MAX_MATCHES * 4,
                )
            });
            let Ok(session) = session else {
                return;
            };
            let _ = view.update(cx, |this, cx| {
                this.search.finish_async_search(session);
                this.persist_search_settings(cx);
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub(crate) fn search_cancel(&mut self, cx: &mut Context<Self>) {
        if self.search.dialog.searching {
            self.search.cancel_search();
        } else if self.search.dialog.open {
            self.search_dialog_drag = None;
            self.search.close_dialog(cx);
            self.persist_search_settings(cx);
            self.set_editor_pointer_blocked(false, cx);
        }
        cx.notify();
    }

    fn dismiss_overlay(&mut self, _: &DismissOverlay, _: &mut Window, cx: &mut Context<Self>) {
        if self.dismiss_topmost_overlay(cx) {
            cx.notify();
        }
    }

    /// Close the topmost modal / overlay. Returns true if something was dismissed.
    fn dismiss_topmost_overlay(&mut self, cx: &mut Context<Self>) -> bool {
        if self.chat_ai_help_open {
            self.chat_ai_help_open = false;
            return true;
        }
        if self.hover_card.is_some() {
            self.hover_card = None;
            self.hover_generation = self.hover_generation.wrapping_add(1);
            return true;
        }
        if self.nav_picker_open {
            self.nav_picker_open = false;
            return true;
        }
        if self.workspace_symbols_open {
            self.workspace_symbols_open = false;
            return true;
        }
        if self.large_file_menu_open {
            self.large_file_menu_open = false;
            return true;
        }
        if self.file_load.is_some() {
            self.cancel_file_load();
            return true;
        }
        if self.editor.read(cx).context_menu_state().is_some() {
            self.editor.update(cx, |ed, cx| {
                ed.dismiss_context_menu();
                cx.notify();
            });
            return true;
        }
        if self.center_preview.read(cx).context_menu.is_some() {
            self.center_preview.update(cx, |p, cx| {
                p.dismiss_context_menu(cx);
            });
            return true;
        }
        if self.tab_context_menu.is_some() {
            self.dismiss_tab_context_menu(cx);
            return true;
        }
        if self.menu_bar_chrome.read(cx).open_menu.is_some() {
            self.menu_bar_chrome.update(cx, |menu, cx| {
                menu.dismiss_open_menu();
                cx.notify();
            });
            return true;
        }
        if self.toolbar_overflow_open {
            self.toolbar_overflow_open = false;
            return true;
        }
        if self.workspace_menu_open {
            self.workspace_menu_open = false;
            return true;
        }
        if self.account_menu_open {
            self.account_menu_open = false;
            return true;
        }
        if self.chat_mode_menu_open {
            self.chat_mode_menu_open = false;
            return true;
        }
        if self.chat_context_menu_open {
            self.chat_context_menu_open = false;
            return true;
        }
        if self.chat_model_menu_open {
            self.chat_model_menu_open = false;
            return true;
        }
        if self.chat_context_picker.is_some() {
            self.chat_context_picker = None;
            return true;
        }
        if self.command_palette_open {
            self.close_command_palette(cx);
            return true;
        }
        if self.search.dialog.open || self.search.dialog.searching {
            self.search_cancel(cx);
            return true;
        }
        if self.unsaved_close_prompt {
            self.cancel_unsaved_close_prompt(cx);
            return true;
        }
        if self.text_prompt.is_some() {
            self.close_text_prompt(cx);
            return true;
        }
        if self.ai_file_confirm.is_some() {
            self.ai_file_confirm = None;
            return true;
        }
        if self.permission_prompt.is_some() {
            self.dismiss_permission_prompt(PermissionReply::Reject, cx);
            return true;
        }
        if self.settings.open {
            self.cancel_settings(None, cx);
            return true;
        }
        if self.update_prompt.is_some() {
            self.update_prompt = None;
            cx.notify();
            return true;
        }
        if self.show_about {
            self.show_about = false;
            cx.notify();
            return true;
        }
        if self.show_welcome {
            self.show_welcome = false;
            self.update_ghost_completion(cx);
            return true;
        }
        if self.focus_mode {
            self.focus_mode = false;
            return true;
        }
        if self.editor.update(cx, |ed, cx| ed.cancel_ai(cx)) {
            return true;
        }
        if self.editor.read(cx).show_find_bar {
            self.editor.update(cx, |ed, cx| {
                ed.show_find_bar = false;
                cx.notify();
            });
            return true;
        }
        false
    }

    pub(crate) fn search_replace_one(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        self.search.sync_from_inputs(cx);
        self.search
            .history
            .push_find(&self.search.dialog.options.query);
        let opts = self.search.dialog.options.clone();
        if let Some(rep) = &opts.replacement {
            self.search.history.push_replace(rep);
        }
        let msg = self.editor.update(cx, |ed, cx| {
            SearchController::apply_replace_one(ed, &opts, cx)
        });
        self.search.dialog.status_message = msg;
        cx.notify();
    }

    pub(crate) fn search_replace_all(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        self.search.sync_from_inputs(cx);
        self.search
            .history
            .push_find(&self.search.dialog.options.query);
        let opts = self.search.dialog.options.clone();
        if let Some(rep) = &opts.replacement {
            self.search.history.push_replace(rep);
        }
        let editor = self.editor.read(cx);
        if crate::editor::buffer_search::should_search_async(&editor.buffer) {
            if self.search.dialog.searching {
                photonix_logging::px_debug!(
                    target: "search",
                    op = "search.replace",
                    phase = "skip",
                    reason = "busy",
                    "search already in progress"
                );
                return;
            }
            let scaled =
                crate::editor::buffer_search::scaled_search_options_for_editor(editor, &opts);
            let byte_range =
                SearchController::editor_selection_byte_range(editor, scaled.in_selection)
                    .unwrap_or(0..editor.buffer.byte_len());
            let huge = editor.file_scale() == crate::editor::FileScale::Huge;
            let max = crate::editor::buffer_search::max_matches_for_scale(
                huge,
                photonix_search::DEFAULT_MAX_MATCHES,
            );
            let label = photonix_i18n::t("command.find.replace_all");
            self.search.dialog.searching = true;
            self.search.dialog.status_message = t("search.status.searching");
            let buffer = editor.buffer.shared_read_snapshot();
            let snapshot_version = editor.buffer.version();
            cx.notify();
            cx.spawn(async move |view, cx| {
                let work = crate::async_util::run_blocking(move || {
                    crate::editor::buffer_search::prepare_replace_all(
                        &buffer, &scaled, byte_range, max, &label,
                    )
                })
                .await;
                let _ = view.update(cx, |this, cx| {
                    this.search.dialog.searching = false;
                    if let Some(work) = work {
                        let applied = this.editor.update(cx, |ed, cx| {
                            if ed.buffer.version() != snapshot_version {
                                return false;
                            }
                            if ed
                                .buffer
                                .apply_with_prepared(work.tx, work.prepared)
                                .is_ok()
                            {
                                ed.on_buffer_changed();
                                ed.emit_buffer_edit(cx);
                                true
                            } else {
                                false
                            }
                        });
                        if applied {
                            this.search.dialog.status_message = t("search.status.done");
                        } else if this.editor.read(cx).buffer.version() != snapshot_version {
                            this.search.dialog.status_message = t("search.status.stale");
                        } else {
                            this.search.dialog.status_message = t("status.find_none");
                        }
                    } else {
                        this.search.dialog.status_message = t("status.find_none");
                    }
                    cx.notify();
                });
            })
            .detach();
            return;
        }
        self.editor.update(cx, |ed, cx| {
            SearchController::apply_replace_all(ed, &opts, cx);
        });
        self.search.dialog.status_message = t("search.status.done");
        cx.notify();
    }

    pub(crate) fn search_mark_all(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        self.search.sync_from_inputs(cx);
        if !self.search.validate_query() {
            cx.notify();
            return;
        }
        if self.search.dialog.searching {
            photonix_logging::px_debug!(target: "search", op = "search.find", phase = "skip", reason = "busy", op_name = "mark_all", "search already in progress");
            return;
        }
        let opts = self.search.dialog.options.clone();
        let color = self.search.dialog.mark_color;
        self.search.dialog.searching = true;
        self.editor.update(cx, |ed, cx| {
            SearchController::apply_mark_all(ed, &opts, color, cx);
        });
        self.search.dialog.searching = false;
        self.search.dialog.status_message = t("search.status.marked");
        cx.notify();
    }

    pub(crate) fn search_clear_marks(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        self.editor.update(cx, |ed, cx| {
            ed.clear_marks();
            cx.notify();
        });
        self.search.dialog.status_message = t("search.status.cleared");
        cx.notify();
    }

    pub(crate) fn search_copy_marks(&mut self, cx: &mut Context<Self>) {
        if let Some(text) = self.search.copy_marked_text(self.editor.read(cx)) {
            if !text.is_empty() {
                cx.write_to_clipboard(gpui::ClipboardItem::new_string(text));
            }
            self.search.dialog.status_message = t("search.status.copied");
        }
        cx.notify();
    }

    pub(crate) fn jump_search_match(
        &mut self,
        session_id: u64,
        group_index: usize,
        match_index: usize,
        cx: &mut Context<Self>,
    ) {
        let Some(target) = self
            .search
            .jump_target(session_id, group_index, match_index)
        else {
            return;
        };
        match target {
            JumpTarget::OpenTab {
                tab_index,
                line,
                column,
            } => {
                self.documents.set_active(tab_index);
                self.load_active_doc_into_editor(cx);
                self.editor.update(cx, |ed, cx| {
                    ed.buffer.goto_line(line + 1);
                    ed.restore_view_state(line, column, column);
                    ed.set_search_match_lines(line..=line, cx);
                    cx.notify();
                });
            }
            JumpTarget::Disk { path, line, column } => {
                self.open_path_in_editor(path, cx);
                self.editor.update(cx, |ed, cx| {
                    ed.buffer.goto_line(line + 1);
                    ed.restore_view_state(line, column, column);
                    ed.set_search_match_lines(line..=line, cx);
                    cx.notify();
                });
            }
        }
        cx.notify();
    }

    fn jump_outline_line(&mut self, line: usize, cx: &mut Context<Self>) {
        self.editor.update(cx, |ed, cx| {
            ed.buffer.goto_line(line + 1);
            ed.restore_view_state(line, 0, 0);
            cx.notify();
        });
        if self.active_md_center_preview(cx) {
            let byte_offset = self.editor.read(cx).buffer.line_col_to_offset(line, 0);
            self.center_preview.update(cx, |p, _| {
                let block_idx = p.blocks.iter().position(|b| b.range().end >= byte_offset).unwrap_or(0);
                let cache = p.cache.borrow();
                let block_top = if block_idx == 0 {
                    0.0
                } else {
                    cache.prefix_sums.get(block_idx - 1).copied().unwrap_or(0.0)
                };
                let offset = if block_top > 0.0 {
                    px(-block_top)
                } else {
                    px(-(line as f32 * line_height_for_scale(1.0)))
                };
                p.set_scroll_offset(gpui::point(px(0.), offset));
            });
        }
        cx.notify();
    }

    fn dispatch_menu_action(
        &mut self,
        action_id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match action_id {
            "edit.undo" => self.undo(&Undo, window, cx),
            "edit.cut" | "edit.copy" | "edit.paste" => {
                self.dispatch_editor_clipboard(action_id, window, cx)
            }
            "edit.select_all" => self.select_all(&SelectAll, window, cx),
            "view.sidebar.files" => self.select_sidebar_tab(SidebarTab::Files, cx),
            "view.sidebar.tasks" => self.select_sidebar_tab(SidebarTab::Tasks, cx),
            "view.sidebar.outline" => self.select_sidebar_tab(SidebarTab::Outline, cx),
            "view.sidebar.preview" => self.select_sidebar_tab(SidebarTab::Preview, cx),
            "view.sidebar.chat" => self.toggle_chat(&ToggleChat, window, cx),
            "command.palette" => self.toggle_command_palette(&CommandPalette, window, cx),
            "about" => self.open_about_dialog(cx),
            "check.updates" => {
                self.pending_window_action = Some(PendingWindowAction::CheckForUpdates);
                cx.notify();
            }
            "account.open" => {
                if let Some(bridge) = crate::host::app_ui_bridge() {
                    bridge.on_open_account_settings(self, cx);
                }
            }
            "account.login" => {
                if let Some(bridge) = crate::host::app_ui_bridge() {
                    bridge.on_login(self, cx);
                }
            }
            "account.logout" => {
                if let Some(bridge) = crate::host::app_ui_bridge() {
                    bridge.on_logout(self, cx);
                }
            }
            "ai.workspace" => self.ai_workspace_rewrite(&AiWorkspaceRewrite, window, cx),
            "file.close_tab" => self.close_tab(&CloseTab, window, cx),
            id => self.dispatch_command(id, window, cx),
        }
    }

    pub(crate) fn open_about_dialog(&mut self, cx: &mut Context<Self>) {
        self.show_about = true;
        cx.notify();
    }

    fn apply_workspace_settings(&mut self, cx: &mut Context<Self>) {
        let user = load_user_settings();
        let overlay = self.workspace.as_ref().map(|w| &w.settings_overlay);
        let merged = merge_layers(&user, overlay);
        self.editor.update(cx, |ed, cx| {
            ed.set_word_wrap(merged.editor.word_wrap);
            ed.show_whitespace = merged.editor.show_whitespace;
            cx.notify();
        });
    }

    fn restore_layout_from_session(&mut self, layout: &SessionLayout, cx: &mut Context<Self>) {
        self.sync_scroll = layout.sync_scroll;
        self.split_view = layout.split;
        self.split_ratio = layout.split_ratio.clamp(0.2, 0.8);
        if layout.split {
            self.ensure_secondary_editor(cx);
        }
    }

    fn buffer_from_backup(restored: &backup_store::RestoredBackup) -> photonix_core::Buffer {
        let mut buf = photonix_core::Buffer::from_text(&restored.text);
        let meta = buf.meta_mut();
        meta.path = restored.meta.path.clone();
        meta.encoding = restored.meta.encoding.clone();
        meta.eol = eol_from_label(&restored.meta.eol);
        meta.language = language_from_label(&restored.meta.language);
        buf
    }

    fn queue_disk_fingerprint_check(
        &mut self,
        doc_idx: usize,
        path: PathBuf,
        stored_fp: u64,
        cx: &mut Context<Self>,
    ) {
        let Some(key) = self.documents.key_at(doc_idx) else {
            return;
        };
        cx.spawn(async move |view, cx| {
            let disk_fp =
                crate::async_util::run_blocking(move || crate::fs_io::file_fingerprint(&path))
                    .await;
            let _ = view.update(cx, |this, cx| {
                if let Some(fp) = disk_fp {
                    if fp != stored_fp {
                        this.pending_backup_conflicts.push(key);
                        if !this.session_restore_in_progress {
                            this.prompt_backup_conflict(key, cx);
                        }
                    }
                }
            });
        })
        .detach();
    }

    fn restore_tab_from_state(
        &mut self,
        tab: TabState,
        workspace_key: &str,
        cx: &mut Context<Self>,
    ) -> Option<usize> {
        let selection_anchor = tab.selection_anchor.unwrap_or(tab.cursor);
        if let Some(backup_id) = tab.backup_id.as_deref() {
            if tab.dirty {
                if let Some(restored) = load_backup(workspace_key, backup_id) {
                    let mut buf = Self::buffer_from_backup(&restored);
                    if let Some(path) = tab.path.clone() {
                        buf.meta_mut().path = Some(path.clone());
                        if path.exists() {
                            if let Some(stored_fp) = tab.disk_fingerprint {
                                let doc_idx = self.documents.push_from_backup(
                                    buf,
                                    path.file_name()
                                        .and_then(|n| n.to_str())
                                        .map(|s| s.to_string())
                                        .unwrap_or_else(|| t("editor.default_filename")),
                                    Some(path.clone()),
                                    tab.untitled_id,
                                    tab.backup_id.clone(),
                                    tab.disk_fingerprint,
                                    tab.bookmarks.clone(),
                                    tab.scroll_line,
                                    tab.cursor,
                                    selection_anchor,
                                    tab.markdown_source_mode,
                                );
                                self.queue_disk_fingerprint_check(doc_idx.0, path, stored_fp, cx);
                                return Some(doc_idx.0);
                            }
                        }
                    }
                    let title = tab
                        .title
                        .clone()
                        .or_else(|| {
                            tab.path
                                .as_ref()
                                .and_then(|p| p.file_name())
                                .and_then(|n| n.to_str())
                                .map(|s| s.to_string())
                        })
                        .unwrap_or_else(|| t("editor.untitled"));
                    let id = self.documents.push_from_backup(
                        buf,
                        title,
                        tab.path.clone(),
                        tab.untitled_id,
                        tab.backup_id.clone(),
                        tab.disk_fingerprint,
                        tab.bookmarks,
                        tab.scroll_line,
                        tab.cursor,
                        selection_anchor,
                        tab.markdown_source_mode,
                    );
                    return Some(id.0);
                }
            }
        }
        if tab.untitled_id.is_some() && tab.path.is_none() {
            let untitled_id = tab.untitled_id?;
            let title = Self::ensure_untitled_title(
                tab.title.unwrap_or_else(|| t("editor.untitled")),
                untitled_id,
            );
            let id = self
                .documents
                .push_untitled(new_empty_buffer(), title, untitled_id);
            if let Some(doc) = self.documents.docs.get_mut(id.0) {
                doc.cursor = tab.cursor;
                doc.scroll_line = tab.scroll_line;
                doc.selection_anchor = selection_anchor;
                doc.markdown_source_mode = tab.markdown_source_mode;
                doc.bookmarks = tab.bookmarks;
                doc.backup_skipped = tab.backup_skipped;
            }
            return Some(id.0);
        }
        let path = tab.path.filter(|p| p.exists())?;
        let title = path
            .file_name()
            .and_then(|n| n.to_str())
            .map(|s| s.to_string())
            .unwrap_or_else(|| t("editor.default_filename"));
        let id = if tab.backup_id.is_some() {
            self.documents.push_pending_with_meta(
                path,
                title,
                tab.backup_id,
                tab.disk_fingerprint,
                tab.bookmarks,
            )
        } else {
            self.documents.push_pending(path, title)
        };
        if let Some(doc) = self.documents.docs.get_mut(id.0) {
            doc.cursor = tab.cursor;
            doc.scroll_line = tab.scroll_line;
            doc.selection_anchor = selection_anchor;
            doc.markdown_source_mode = tab.markdown_source_mode;
            doc.backup_skipped = tab.backup_skipped;
        }
        Some(id.0)
    }

    fn setup_workspace_common(
        &mut self,
        ws: Workspace,
        ws_session: &Session,
        cx: &mut Context<Self>,
    ) {
        let mut user = load_user_settings();
        let root = ws.root.to_string_lossy().into_owned();
        if user.recent_workspaces.first() != Some(&root) {
            user.recent_workspaces.retain(|p| p != &root);
            user.recent_workspaces.insert(0, root);
            persist_user_settings(&user);
        }
        let mut ws = ws;
        ws.settings_overlay = ws.load_settings_overlay();
        if user.use_workspace_theme {
            if let Some(theme_overlay) = ws.load_theme_overlay() {
                apply_workspace_theme_overlay(&theme_overlay);
                self.after_appearance_change(None, cx);
            }
        }
        self.work_mode = ws_session.work_mode;
        ws.extra_roots = ws_session
            .extra_roots
            .iter()
            .filter(|p| p.is_dir())
            .cloned()
            .collect();
        self.workspace = Some(ws.clone());
        // Deferred to background / lazy chat to avoid blocking main thread with synchronous anonymous login HTTP & registry queries
        self.start_lsp_workspace_async(cx);
        if matches!(self.work_mode, WorkMode::Craft) {
            self.lsp_panel.open = true;
        }
        self.task_meta = photonix_workspace::load_task(&ws.root);
        self.refresh_file_tree(cx);
        self.apply_workspace_settings(cx);
        self.update_editor_workspace_root(cx);
        self.show_welcome = false;
        self.update_file_watch_with_cx(cx);
        self.sync_log_scope(cx);
    }

    fn restore_tabs_from_states(
        &mut self,
        tabs: Vec<TabState>,
        active_index: usize,
        workspace_key: &str,
        cx: &mut Context<Self>,
    ) {
        if tabs.is_empty() {
            self.sync_tab_strip_chrome(cx);
            return;
        }
        self.documents = DocumentManager::empty();
        let mut max_untitled = self.next_untitled_id;
        for tab in &tabs {
            if let Some(id) = tab.untitled_id {
                max_untitled = max_untitled.max(id + 1);
            }
        }
        self.next_untitled_id = max_untitled;
        let mut restored_indices = Vec::new();
        for tab in tabs {
            if let Some(idx) = self.restore_tab_from_state(tab, workspace_key, cx) {
                restored_indices.push(idx);
            }
        }
        if restored_indices.is_empty() {
            self.sync_tab_strip_chrome(cx);
            return;
        }
        self.show_welcome = false;
        let mapped_active = restored_indices
            .get(active_index.min(restored_indices.len().saturating_sub(1)))
            .copied()
            .unwrap_or(restored_indices[0]);
        self.session_restore_in_progress = true;
        self.pending_initial_load = true;
        self.documents.set_active(mapped_active);
        if self.split_view {
            self.ensure_secondary_editor(cx);
        }
        self.sync_tab_strip_chrome(cx);
        self.load_active_doc_into_editor(cx);
        if !self.documents.is_pending(self.documents.active_index()) {
            self.session_restore_in_progress = false;
            self.pending_initial_load = false;
            self.schedule_aux_idle(cx);
            if let Some(idx) = self.pending_backup_conflicts.first().copied() {
                self.prompt_backup_conflict(idx, cx);
            }
        }
        cx.notify();
    }

    fn restore_session(&mut self, session: AppSession, cx: &mut Context<Self>) {
        if !session.tabs.is_empty() || session.last_workspace.is_some() {
            self.show_welcome = false;
        }
        self.window_state = session.window.clone();
        self.restore_panel_layout(&session);
        self.sync_minimap_for_chat(cx);
        let workspace_key =
            if let Some(root) = session.last_workspace.as_ref().filter(|r| r.exists()) {
                let (mut ws, ws_session) = Workspace::open_with_session(root.clone());
                ws.extra_roots = ws_session
                    .extra_roots
                    .iter()
                    .filter(|p| p.is_dir())
                    .cloned()
                    .collect();
                self.file_tree_expanded = if ws.root.is_dir() {
                    let mut set = std::collections::HashSet::new();
                    set.insert(ws.root.clone());
                    set
                } else {
                    std::collections::HashSet::new()
                };
                self.setup_workspace_common(ws, &ws_session, cx);
                if session.schema_version < APP_SESSION_SCHEMA_VERSION {
                    self.restore_layout_from_session(&ws_session.layout, cx);
                }
                workspace_key_for(
                    Some(root.as_path()),
                    self.workspace.as_ref().map(|w| w.id.0.as_str()),
                )
            } else {
                workspace_key_for(None, None)
            };
        if session.tabs.is_empty() {
            return;
        }
        self.restore_tabs_from_states(session.tabs, session.active, &workspace_key, cx);
    }

    fn prompt_backup_conflict(&mut self, doc_key: u64, cx: &mut Context<Self>) {
        cx.spawn(async move |view, cx| {
            let choice = crate::file_dialog::backup_conflict_dialog().await;
            let _ = view.update(cx, |this, cx| match choice {
                crate::file_dialog::BackupConflictChoice::LoadFromDisk => {
                    photonix_logging::px_debug!(
                        target: "session",
                        op = "session.restore",
                        phase = "ok",
                        doc_key = doc_key,
                        choice = "load_disk",
                        "backup conflict: load from disk"
                    );
                    this.pending_window_action =
                        Some(PendingWindowAction::ReloadDiskAfterBackupConflict(doc_key));
                    cx.notify();
                }
                crate::file_dialog::BackupConflictChoice::KeepBackup => {
                    photonix_logging::px_debug!(
                        target: "session",
                        op = "session.restore",
                        phase = "ok",
                        doc_key = doc_key,
                        choice = "keep_backup",
                        "backup conflict: keep backup"
                    );
                    this.pending_backup_conflicts.retain(|&k| k != doc_key);
                    if let Some(next) = this.pending_backup_conflicts.first().copied() {
                        this.prompt_backup_conflict(next, cx);
                    }
                }
            });
        })
        .detach();
    }

    fn reload_disk_after_backup_conflict(&mut self, doc_key: u64, cx: &mut Context<Self>) {
        self.pending_backup_conflicts.retain(|&k| k != doc_key);
        let Some(doc_idx) = self.documents.index_for_key(doc_key) else {
            return;
        };
        let Some(path) = self
            .documents
            .docs
            .get(doc_idx)
            .and_then(|d| d.path.clone())
        else {
            return;
        };
        if let Some(backup_id) = self
            .documents
            .docs
            .get(doc_idx)
            .and_then(|d| d.backup_id.clone())
        {
            let _ = remove_backup(&self.workspace_key(), &backup_id);
            if let Some(doc) = self.documents.docs.get_mut(doc_idx) {
                doc.backup_id = None;
                doc.dirty = false;
                doc.dirty_override = false;
            }
        }
        if doc_idx == self.documents.active_index() {
            self.documents.docs[doc_idx].load_state = crate::documents::DocLoadState::Pending;
            self.clear_loaded_doc();
            self.start_async_load_for_doc(doc_idx, path, cx);
        }
        if let Some(next) = self.pending_backup_conflicts.first().copied() {
            self.prompt_backup_conflict(next, cx);
        }
    }

    #[allow(dead_code)]
    fn document_text(&self, doc_idx: usize, cx: &Context<Self>) -> String {
        const PREVIEW_CHARS: usize = 32_768;
        if self.loaded_doc_identity_matches(doc_idx) {
            let buf = &self.editor.read(cx).buffer;
            crate::editor::buffer_search::materialize_if_small(buf)
                .unwrap_or_else(|| prefix_chars(buf, PREVIEW_CHARS))
        } else {
            let buf = &self.documents.docs[doc_idx].buffer;
            crate::editor::buffer_search::materialize_if_small(buf)
                .unwrap_or_else(|| prefix_chars(buf, PREVIEW_CHARS))
        }
    }

    fn mark_active_doc_saved(&mut self, cx: &mut Context<Self>) {
        let version = self.editor.read(cx).buffer.version();
        let editor_path = self.editor.read(cx).buffer.meta().path.clone();
        let idx = self.documents.active_index();
        if let Some(doc) = self.documents.docs.get_mut(idx) {
            doc.baseline_version = version;
            doc.dirty = false;
            doc.dirty_override = false;
            doc.backup_skipped = None;
            if let Some(path) = editor_path.or_else(|| doc.path.clone()) {
                doc.set_disk_path(path.clone());
                doc.disk_fingerprint = crate::fs_io::file_fingerprint(&path);
                let text = self.editor.read(cx).buffer.slice_chars(0, self.editor.read(cx).buffer.len());
                self.nav_service.update_saved_file(&path, &text);
            }
        }
        self.remove_doc_backup(idx);
        self.sync_tab_strip_chrome(cx);
        self.sync_status_bar_chrome(cx);
        self.mark_session_dirty(cx);
    }

    fn try_hydrate_pending_from_backup(&mut self, doc_idx: usize) -> bool {
        let Some(doc) = self.documents.docs.get(doc_idx) else {
            return false;
        };
        if !matches!(doc.load_state, crate::documents::DocLoadState::Pending) || !doc.dirty {
            return false;
        }
        let Some(backup_id) = doc.backup_id.clone() else {
            return false;
        };
        let stored_fp = doc.disk_fingerprint;
        let path = doc.path.clone();
        let Some(restored) = load_backup(&self.workspace_key(), &backup_id) else {
            return false;
        };
        let mut buf = Self::buffer_from_backup(&restored);
        if let Some(path) = path {
            buf.meta_mut().path = Some(path.clone());
            if let (Some(stored_fp), Some(disk_fp)) =
                (stored_fp, crate::fs_io::file_fingerprint(&path))
            {
                if stored_fp != disk_fp {
                    if let Some(key) = self.documents.key_at(doc_idx) {
                        self.pending_backup_conflicts.push(key);
                    }
                }
            }
        }
        self.documents.mark_loaded(doc_idx, buf);
        if let Some(doc) = self.documents.docs.get_mut(doc_idx) {
            doc.dirty = true;
            doc.dirty_override = true;
        }
        true
    }

    fn sync_editor_to_doc(&mut self, cx: &mut Context<Self>) {
        self.sync_editor_to_doc_quiet(cx);
        if self.sync_editor_aux_panels(cx) {
            cx.notify();
        }
    }

    fn load_active_doc_into_editor(&mut self, cx: &mut Context<Self>) {
        if self.documents.is_empty() {
            self.editor.update(cx, |ed, cx| {
                ed.clear_ime_composition();
                ed.reset_ghost_for_document_change();
                ed.buffer = new_empty_buffer();
                ed.on_buffer_changed();
                ed.restore_minimap_snapshot(None);
                cx.notify();
            });
            self.pdf_view = None;
            self.image_view = None;
            self.idle_scheduler.cancel_minimap_tasks();
            self.clear_loaded_doc();
            self.sync_tab_strip_chrome(cx);
            self.sync_status_bar_chrome(cx);
            self.sync_file_tree_chrome(cx);
            return;
        }
        let new_idx = self.documents.active_index();
        if self.loaded_doc_identity_matches(new_idx) && !self.documents.is_pending(new_idx) {
            // Live editor is the source of truth. Restoring Document.cursor /
            // selection_anchor here would re-apply a stale 0-anchor and
            // select the prefix 0..cursor.
            self.ensure_tab_visible_in_strip(new_idx);
            if let Some((target_path, line, col)) = self.pending_jump_location.as_ref() {
                if self.documents.docs.get(new_idx).and_then(|d| d.path.as_ref()) == Some(target_path) {
                    let (l, c) = (*line, *col);
                    self.pending_jump_location = None;
                    self.editor.update(cx, |ed, cx| {
                        ed.goto_location(l, c, cx);
                    });
                }
            }
            self.sync_pdf_view(cx);
            self.sync_image_view(cx);
            return;
        }

        let old_idx = self.loaded_doc_idx;
        let archive_ok = old_idx != UNLOADED_DOC_IDX
            && self.loaded_doc_key.is_some()
            && self.loaded_doc_key == self.documents.key_at(old_idx);
        if archive_ok {
            self.persist_minimap_to_doc(old_idx, cx);
        }
        // Capture head+anchor before swapping the live buffer out. The
        // replacement empty buffer is always a collapsed caret at 0 — reading
        // selection from the editor after the swap would persist that 0-anchor
        // and restore 0..cursor as a selection on the next tab switch.
        let (editor_buffer, scroll, cursor, anchor) = self.editor.update(cx, |ed, _| {
            let scroll = ed.scroll_line;
            let sel = ed.buffer.primary_selection();
            let cursor = sel.head();
            let anchor = sel.anchor();
            let buf = std::mem::replace(&mut ed.buffer, crate::fs_io::new_empty_buffer());
            (buf, scroll, cursor, anchor)
        });
        if archive_ok {
            if let Some(old_doc) = self.documents.docs.get_mut(old_idx) {
                let _archived = std::mem::replace(&mut old_doc.buffer, editor_buffer);
                old_doc.scroll_line = scroll;
                old_doc.cursor = cursor;
                old_doc.selection_anchor = anchor;
            }
        }

        if self.documents.is_pending(new_idx) {
            if let Some(path) = self.documents.docs.get(new_idx).and_then(|d| d.path.clone()) {
                if let Some(prefetched) = crate::startup_prefetch::take_prefetched_doc(&path) {
                    self.documents.mark_loaded(new_idx, prefetched);
                    crate::startup_timing::mark_doc_hydrated();
                } else if let Ok(meta) = std::fs::metadata(&path) {
                    if meta.len() <= 2 * 1024 * 1024 {
                        if let Ok(buf) = crate::fs_io::load_file(&path) {
                            self.documents.mark_loaded(new_idx, buf);
                            crate::startup_timing::mark_doc_hydrated();
                        }
                    }
                }
            }
        }

        let (new_scroll, new_cursor, new_buffer, new_anchor, new_minimap) =
            if let Some(new_doc) = self.documents.docs.get_mut(new_idx) {
                let new_scroll = new_doc.scroll_line;
                let new_cursor = new_doc.cursor;
                let new_anchor = new_doc.selection_anchor;
                let new_minimap = new_doc.minimap.clone();
                let buf = std::mem::replace(&mut new_doc.buffer, crate::fs_io::new_empty_buffer());
                (new_scroll, new_cursor, buf, new_anchor, new_minimap)
            } else {
                return;
            };

        self.editor.update(cx, |ed, cx| {
            ed.clear_ime_composition();
            ed.reset_ghost_for_document_change();
            ed.buffer = new_buffer;
            ed.buffer.set_replay_recording(false);
            ed.restore_view_state(new_scroll, new_cursor, new_anchor);
            if let Some(doc) = self.documents.docs.get(new_idx) {
                ed.bookmark_lines = doc.bookmarks.iter().copied().collect();
            }
            ed.on_buffer_changed();
            ed.restore_minimap_snapshot(new_minimap);
            cx.notify();
        });
        self.bind_loaded_doc(new_idx);
        self.last_primary_version = self.editor.read(cx).buffer_version();
        if let Some(sec) = &self.editor_secondary {
            self.last_secondary_version = sec.read(cx).buffer_version();
            self.sync_secondary_from_primary(cx);
        }

        if !self.active_doc_is_image(cx) && !self.active_doc_is_pdf(cx) {
            self.schedule_minimap_idle_if_needed(cx);
            self.last_tail_file_len = 0;
            self.last_tail_file_modified = None;
            if let Some(path) = self.editor.read(cx).buffer.meta().path.clone() {
                if crate::lsp_panel::LspPanel::language_supported(&path)
                    && !self.editor.read(cx).gate_ctx().skips_lsp()
                {
                    self.schedule_lsp_sync(path, cx);
                }
            }
        }
        self.update_file_watch_with_cx(cx);
        self.ensure_tab_visible_in_strip(new_idx);
        self.sync_tab_strip_chrome(cx);
        self.sync_status_bar_chrome(cx);
        self.sync_file_tree_chrome(cx);
        self.sync_pdf_view(cx);
        self.sync_image_view(cx);
        if self.documents.is_pending(new_idx) {
            if self.try_hydrate_pending_from_backup(new_idx) {
                // Same pattern as async file load: skip saving the empty
                // pending editor buffer over the hydrated document.
                self.clear_loaded_doc();
                return self.load_active_doc_into_editor(cx);
            }
            if let Some(path) = self.documents.docs[new_idx].path.clone() {
                if is_markdown_path(Some(&path)) {
                    if let Some(blocks) = crate::startup_prefetch::take_prefetched_md_blocks(&path) {
                        let file_meta = std::fs::metadata(&path).ok();
                        let file_len = file_meta.map(|m| m.len() as usize).unwrap_or(0);
                        let is_all = file_len <= crate::markdown::PREVIEW_INSTANT_FIRST_SCREEN_CHARS;
                        let est_lines = (file_len / 40).max(100);
                        self.center_preview.update(cx, |p, cx| {
                            if is_all {
                                p.set_blocks_full(blocks, u64::MAX, Some(path.clone()));
                            } else {
                                p.set_blocks_partial(blocks, u64::MAX, Some(path.clone()), est_lines);
                            }
                            cx.notify();
                        });
                    } else if let Ok(mut f) = std::fs::File::open(&path) {
                        use std::io::Read;
                        let mut buf = vec![0u8; crate::markdown::PREVIEW_INSTANT_FIRST_SCREEN_CHARS];
                        if let Ok(n) = f.read(&mut buf) {
                            buf.truncate(n);
                            let text = String::from_utf8_lossy(&buf);
                            let blocks = std::sync::Arc::new(crate::preview::parse_markdown_blocks(&text));
                            let file_meta = std::fs::metadata(&path).ok();
                            let file_len = file_meta.map(|m| m.len() as usize).unwrap_or(buf.len());
                            let est_lines = (file_len / 40).max(100);
                            let is_all = n < crate::markdown::PREVIEW_INSTANT_FIRST_SCREEN_CHARS || file_len <= n;
                            self.center_preview.update(cx, |p, cx| {
                                if is_all {
                                    p.set_blocks_full(blocks, u64::MAX, Some(path.clone()));
                                } else {
                                    p.set_blocks_partial(blocks, u64::MAX, Some(path.clone()), est_lines);
                                }
                                cx.notify();
                            });
                        }
                    }
                }
                if path.extension().is_some_and(|e| e.eq_ignore_ascii_case("pdf"))
                    || self.active_doc_is_image(cx)
                {
                    self.documents.docs[new_idx].load_state = crate::documents::DocLoadState::Loaded;
                } else {
                    self.start_async_load_for_doc(new_idx, path, cx);
                }
            }
        }
        self.sync_log_scope(cx);
        if !self.documents.is_pending(new_idx) {
            self.refresh_center_preview(cx);
            if let Some((target_path, line, col)) = self.pending_jump_location.as_ref() {
                if self.documents.docs.get(new_idx).and_then(|d| d.path.as_ref()) == Some(target_path) {
                    let (l, c) = (*line, *col);
                    self.pending_jump_location = None;
                    self.editor.update(cx, |ed, cx| {
                        ed.goto_location(l, c, cx);
                    });
                }
            }
        }
    }

    fn start_async_load_for_doc(&mut self, doc_idx: usize, path: PathBuf, cx: &mut Context<Self>) {
        if self
            .file_load
            .as_ref()
            .is_some_and(|load| paths_refer_to_same_file(&load.path, &path))
        {
            return;
        }
        self.sync_editor_to_doc(cx);
        self.cancel_file_load();
        let bytes_total = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
        if crate::fs_io::refuse_huge_file_on_32bit(bytes_total) {
            photonix_logging::px_warn!(
                target: "fs",
                op = "file.open",
                phase = "skip",
                bytes = bytes_total,
                path = %path.display(),
                reason = "unsupported_32bit",
                "refusing >= 2GB file on 32-bit build"
            );
            self.editor.update(cx, |editor, cx| {
                editor.status = t("dialog.huge_file.unsupported_32bit").into();
                cx.notify();
            });
            return;
        }
        let suppress_warning =
            photonix_settings::with_user_settings(|s| s.editor.suppress_huge_file_warning);
        if bytes_total >= WARN_FILE_BYTE_THRESHOLD && !suppress_warning {
            let Some(doc_key) = self.documents.key_at(doc_idx) else {
                return;
            };
            cx.spawn(async move |view, cx| {
                let choice = crate::async_util::run_blocking(prompt_huge_file_confirm).await;
                let (open, suppress) = match choice {
                    HugeFileOpenChoice::Open => (true, false),
                    HugeFileOpenChoice::OpenSuppress => (true, true),
                    HugeFileOpenChoice::Cancel => (false, false),
                };
                if suppress {
                    let mut settings = photonix_settings::load_user_settings();
                    settings.editor.suppress_huge_file_warning = true;
                    persist_user_settings(&settings);
                }
                if !open {
                    return;
                }
                let _ = view.update(cx, |this, cx| {
                    let Some(idx) = this.documents.index_for_key(doc_key) else {
                        return;
                    };
                    let still_same = this
                        .documents
                        .docs
                        .get(idx)
                        .and_then(|d| d.path.as_ref())
                        .is_some_and(|p| paths_refer_to_same_file(p, &path));
                    if still_same {
                        this.begin_async_load_for_doc(idx, path, bytes_total, cx);
                    }
                });
            })
            .detach();
            return;
        }
        self.begin_async_load_for_doc(doc_idx, path, bytes_total, cx);
    }

    fn begin_async_load_for_doc(
        &mut self,
        doc_idx: usize,
        path: PathBuf,
        bytes_total: u64,
        cx: &mut Context<Self>,
    ) {
        let Some(doc_key) = self.documents.key_at(doc_idx) else {
            return;
        };
        let path_for_log = path.clone();
        let cancel = Arc::new(AtomicBool::new(false));
        self.file_load_cancel = Some(cancel.clone());
        self.session_restore_cancel = Some(cancel.clone());
        self.file_load = Some(FileLoadUiState {
            path: path.clone(),
            bytes_read: 0,
            bytes_total,
        });
        self.sync_status_bar_chrome(cx);
        cx.notify();
        self.loading_doc_key = Some(doc_key);
        let log_scope = crate::async_util::capture_log_scope();
        let (event_tx, event_rx) = std::sync::mpsc::channel::<LoadChannelEvent>();
        let event_rx = Arc::new(Mutex::new(event_rx));
        let path_load = path.clone();
        let cancel_load = cancel.clone();
        let event_tx_load = event_tx.clone();
        let thread_scope = log_scope.clone();
        let _ = std::thread::Builder::new()
            .name("photonix-file-load".into())
            .spawn(move || {
                let _thread_guard = crate::async_util::enter_log_scope(thread_scope);
                let result = crate::fs_io::load_file_with_options(
                    &path_load,
                    LoadFileOptions {
                        cancel: Some(&cancel_load),
                        progress_tx: None,
                        first_screen_tx: None,
                        event_tx: Some(&event_tx_load),
                        allow_huge: true,
                        peak_tracker: None,
                    },
                );
                let _ = event_tx_load.send(LoadChannelEvent::Done(result.map_err(|e| e.to_string())));
            });

        cx.spawn(async move |view, cx| {
            let _log_guard = crate::async_util::enter_log_scope(log_scope);
            let mut loaded = None;
            while loaded.is_none() {
                match crate::async_util::wait_load_event(&event_rx).await {
                    Some(LoadChannelEvent::FirstScreen(scratch)) => {
                        let _ = view.update(cx, |this, cx| {
                            if this.documents.key_at(this.documents.active_index()) == Some(doc_key)
                            {
                                if let Some(idx) = this.documents.index_for_key(doc_key) {
                                    this.apply_load_scratch_preview(idx, scratch, cx);
                                }
                            } else {
                                this.load_previews.insert(
                                    doc_key,
                                    LoadPreviewState {
                                        transactions: Vec::new(),
                                    },
                                );
                            }
                        });
                    }
                    Some(LoadChannelEvent::Progress(progress)) => {
                        let _ = view.update(cx, |this, cx| {
                            if let Some(state) = &mut this.file_load {
                                state.bytes_read = progress.bytes_read;
                                state.bytes_total = progress.bytes_total;
                            }
                            this.sync_status_bar_chrome(cx);
                            cx.notify();
                        });
                    }
                    Some(LoadChannelEvent::Done(result)) => {
                        loaded = Some(result);
                    }
                    None => break,
                }
            }
            let loaded = match loaded {
                Some(result) => result,
                None => {
                    let _ = view.update(cx, |this, _| {
                        this.file_load = None;
                        this.file_load_cancel = None;
                        this.session_restore_cancel = None;
                        this.loading_doc_key = None;
                        this.load_previews.remove(&doc_key);
                        this.session_restore_in_progress = false;
                        this.pending_initial_load = false;
                    });
                    return;
                }
            };
            let _ = view.update(cx, |this, cx| {
                this.file_load = None;
                this.file_load_cancel = None;
                this.session_restore_cancel = None;
                this.loading_doc_key = None;
                match loaded {
                    Ok(mut buffer) => {
                        let Some(doc_idx) = this.documents.index_for_key(doc_key) else {
                            this.load_previews.remove(&doc_key);
                            this.session_restore_in_progress = false;
                            this.pending_initial_load = false;
                            this.sync_tab_strip_chrome(cx);
                            this.sync_status_bar_chrome(cx);
                            cx.notify();
                            return;
                        };
                        let still_same = this
                            .documents
                            .docs
                            .get(doc_idx)
                            .and_then(|d| d.path.as_ref())
                            .is_some_and(|p| paths_refer_to_same_file(p, &path_for_log));
                        if !still_same {
                            this.load_previews.remove(&doc_key);
                            this.session_restore_in_progress = false;
                            this.pending_initial_load = false;
                            this.sync_tab_strip_chrome(cx);
                            this.sync_status_bar_chrome(cx);
                            cx.notify();
                            return;
                        }
                        if let Some(preview) = this.load_previews.remove(&doc_key) {
                            buffer = merge_load_preview_transactions(buffer, &preview.transactions);
                        }
                        if let Some(doc) = this.documents.docs.get_mut(doc_idx) {
                            doc.cursor = doc.cursor.min(buffer.len());
                            doc.selection_anchor = doc.selection_anchor.min(buffer.len());
                            doc.scroll_line =
                                doc.scroll_line.min(buffer.line_count().saturating_sub(1));
                        }
                        this.documents.mark_loaded(doc_idx, buffer);
                        if let Some(doc) = this.documents.docs.get_mut(doc_idx) {
                            if let Some(p) = doc.path.clone() {
                                doc.disk_fingerprint = crate::fs_io::file_fingerprint(&p);
                            }
                        }
                        if this.documents.active_index() == doc_idx {
                            // Pending open sets loaded_doc_idx before bytes arrive; force swap-in.
                            this.clear_loaded_doc();
                            this.load_active_doc_into_editor(cx);
                        }
                        if let Some(p) = this
                            .documents
                            .docs
                            .get(doc_idx)
                            .and_then(|d| d.path.clone())
                        {
                            this.refresh_disk_fingerprint(p, cx);
                        }
                        let mut user = load_user_settings();
                        let key = path_for_log.to_string_lossy().into_owned();
                        user.recent_files.retain(|p| p != &key);
                        user.recent_files.insert(0, key);
                        user.recent_files.truncate(20);
                        persist_user_settings(&user);
                        this.session_restore_in_progress = false;
                        this.pending_initial_load = false;
                        this.schedule_aux_idle(cx);
                    }
                    Err(err) => {
                        if err.contains("cancelled") {
                            photonix_logging::px_debug!(
                                target: "fs",
                                op = "file.load",
                                phase = "skip",
                                path = %path_for_log.display(),
                                reason = "cancelled",
                                "async file load cancelled"
                            );
                        } else {
                            photonix_logging::px_error!(
                                target: "fs",
                                op = "file.load",
                                phase = "fail",
                                path = %path_for_log.display(),
                                error = %err,
                                "async document load failed"
                            );
                        }
                        this.session_restore_in_progress = false;
                        this.pending_initial_load = false;
                    }
                }
                this.sync_tab_strip_chrome(cx);
                this.sync_status_bar_chrome(cx);
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn toggle_large_file_feature(
        &mut self,
        kind: crate::editor::FeatureOverrideKind,
        cx: &mut Context<Self>,
    ) {
        self.editor.update(cx, |ed, cx| {
            ed.toggle_feature_override(kind, cx);
        });
        if matches!(kind, crate::editor::FeatureOverrideKind::Lsp) {
            let ed = self.editor.read(cx);
            if !ed.gate_ctx().skips_lsp() {
                if let Some(path) = ed.buffer.meta().path.clone() {
                    self.schedule_lsp_sync(path, cx);
                }
            }
        }
        self.status_cache.invalidate();
        self.sync_status_bar_chrome(cx);
    }

    fn cancel_file_load(&mut self) {
        if let Some(cancel) = &self.file_load_cancel {
            cancel.store(true, Ordering::Relaxed);
        }
        if let Some(cancel) = &self.session_restore_cancel {
            cancel.store(true, Ordering::Relaxed);
        }
        self.file_load = None;
        self.file_load_cancel = None;
        self.session_restore_cancel = None;
        if let Some(key) = self.loading_doc_key.take() {
            self.load_previews.remove(&key);
        }
        self.session_restore_in_progress = false;
        self.pending_initial_load = false;
    }

    fn apply_load_scratch_preview(
        &mut self,
        doc_idx: usize,
        scratch: photonix_core::Buffer,
        cx: &mut Context<Self>,
    ) {
        if let Some(key) = self.documents.key_at(doc_idx) {
            self.load_previews.insert(
                key,
                LoadPreviewState {
                    transactions: Vec::new(),
                },
            );
        }
        if self.active_md_center_preview(cx) {
            let text = prefix_chars(&scratch, crate::markdown::PREVIEW_INSTANT_FIRST_SCREEN_CHARS);
            let blocks = std::sync::Arc::new(crate::preview::parse_markdown_blocks(&text));
            let path = scratch.meta().path.clone();
            let lines = scratch.line_count();
            self.center_preview.update(cx, |p, cx| {
                p.set_blocks_partial(blocks, u64::MAX, path, lines);
                cx.notify();
            });
        }
        self.editor.update(cx, |ed, cx| {
            ed.buffer.set_replay_recording(true);
            ed.buffer.sync_rope_from(&scratch);
            ed.on_buffer_changed();
            ed.emit_buffer_edit(cx);
        });
    }

    fn open_path_in_editor(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        self.show_welcome = false;
        if self
            .file_load
            .as_ref()
            .is_some_and(|load| paths_refer_to_same_file(&load.path, &path))
        {
            return;
        }

        let (loaded_editor_path, loaded_idx) = if self.loaded_doc_idx != UNLOADED_DOC_IDX {
            (
                self.editor.read(cx).buffer.meta().path.as_deref(),
                Some(self.loaded_doc_idx),
            )
        } else {
            (None, None)
        };

        if let Some(idx) = self
            .documents
            .index_for_path(&path, loaded_editor_path, loaded_idx)
        {
            if self.loaded_doc_idx != UNLOADED_DOC_IDX {
                self.sync_editor_to_doc(cx);
            }
            self.documents.set_active(idx);
            self.load_active_doc_into_editor(cx);
            cx.notify();
            return;
        }
        self.sync_editor_to_doc(cx);
        self.cancel_file_load();
        let title = path
            .file_name()
            .and_then(|n| n.to_str())
            .map(|s| s.to_string())
            .unwrap_or_else(|| t("editor.default_filename"));
        let doc_idx = self.documents.push_pending(path.clone(), title).0;
        if let Some(key) = self.documents.key_at(doc_idx) {
            self.load_previews.remove(&key);
        }
        self.documents.set_active(doc_idx);
        self.load_active_doc_into_editor(cx);
    }

    fn undo(&mut self, _: &Undo, _: &mut Window, cx: &mut Context<Self>) {
        if !self.editor.read(cx).can_undo() {
            photonix_logging::px_debug!(
                target: "editor",
                op = "editor.undo",
                phase = "skip",
                reason = "empty_stack",
                "undo skipped"
            );
            return;
        }
        self.editor.update(cx, |editor, cx| {
            editor.buffer.undo();
            editor.clear_ai_marks_on_undo();
            editor.on_buffer_changed();
            editor.emit_buffer_edit(cx);
        });
    }

    fn redo(&mut self, _: &Redo, _: &mut Window, cx: &mut Context<Self>) {
        if !self.editor.read(cx).can_redo() {
            photonix_logging::px_debug!(
                target: "editor",
                op = "editor.redo",
                phase = "skip",
                reason = "empty_stack",
                "redo skipped"
            );
            return;
        }
        self.editor.update(cx, |editor, cx| {
            editor.buffer.redo();
            editor.on_buffer_changed();
            editor.emit_buffer_edit(cx);
        });
    }

    fn toggle_theme(&mut self, _: &ToggleTheme, window: &mut Window, cx: &mut Context<Self>) {
        let _ = crate::ui::UiManager::quick_cycle_appearance();
        self.after_appearance_change(Some(window), cx);
        cx.notify();
    }

    fn toggle_language(&mut self, _: &ToggleLanguage, _: &mut Window, cx: &mut Context<Self>) {
        self.locale_picker_open = true;
        cx.notify();
    }

    fn preview_locale(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        apply_locale_setting(&self.settings.draft.locale);
        self.after_appearance_change(Some(window), cx);
        cx.notify();
    }

    fn pick_locale(&mut self, tag: String, window: &mut Window, cx: &mut Context<Self>) {
        persist_and_apply_locale(&tag);
        if self.settings.open {
            self.settings.set_locale(&tag);
            self.settings.original.locale = tag.clone();
        }
        if self.show_welcome {
            self.welcome_draft_locale = tag;
        }
        self.locale_picker_open = false;
        self.after_appearance_change(Some(window), cx);
        cx.notify();
    }

    fn close_locale_picker(&mut self, cx: &mut Context<Self>) {
        self.locale_picker_open = false;
        cx.notify();
    }

    fn ai_rewrite(&mut self, action: &AiRewrite, window: &mut Window, cx: &mut Context<Self>) {
        if !self.host_gate_cloud_ai("ai.rewrite.cloud", cx) {
            return;
        }
        self.editor
            .update(cx, |editor, cx| editor.ai_rewrite(action, window, cx));
        cx.notify();
    }

    fn ai_cancel(&mut self, action: &AiCancel, window: &mut Window, cx: &mut Context<Self>) {
        if self.chat_panel.busy {
            self.cancel_chat(cx);
            return;
        }
        self.editor
            .update(cx, |editor, cx| editor.ai_cancel(action, window, cx));
        cx.notify();
    }

    fn chat_cancel_action(&mut self, _: &ChatCancel, _: &mut Window, cx: &mut Context<Self>) {
        if self.agent_scope_waiting {
            self.cancel_agent_scope(cx);
            return;
        }
        self.cancel_chat(cx);
    }

    fn agent_cancel_action(&mut self, _: &AgentCancel, _: &mut Window, cx: &mut Context<Self>) {
        self.cancel_chat(cx);
    }

    fn cancel_chat(&mut self, cx: &mut Context<Self>) {
        self.chat_spinner_frame = 0;
        if let Some(cancel) = &self.chat_cancel {
            cancel.store(true, Ordering::Relaxed);
        } else if !self.chat_panel.busy {
            self.chat_input.update(cx, |input, cx| {
                input.clear();
                cx.notify();
            });
        }
        cx.notify();
    }

    fn untitled_document_title(untitled_id: u32) -> String {
        format!("{} {}.txt", t("editor.untitled"), untitled_id)
    }

    fn ensure_untitled_title(title: String, untitled_id: u32) -> String {
        let trimmed = title.trim();
        if trimmed.is_empty() {
            return Self::untitled_document_title(untitled_id);
        }
        if std::path::Path::new(trimmed)
            .extension()
            .is_some_and(|ext| !ext.is_empty())
        {
            return trimmed.to_string();
        }
        format!("{trimmed}.txt")
    }

    fn suggested_save_filename(&self) -> String {
        let Some(doc) = self.documents.docs.get(self.documents.active_index()) else {
            return format!("{}.txt", t("editor.default_filename"));
        };
        if doc.untitled_id.is_some() {
            return Self::ensure_untitled_title(doc.title.clone(), doc.untitled_id.unwrap_or(1));
        }
        doc.path
            .as_ref()
            .or_else(|| doc.buffer.meta().path.as_ref())
            .and_then(|path| path.file_name())
            .and_then(|name| name.to_str())
            .map(str::to_string)
            .unwrap_or_else(|| format!("{}.txt", t("editor.default_filename")))
    }

    fn new_file(&mut self, _: &NewFile, _: &mut Window, cx: &mut Context<Self>) {
        self.show_welcome = false;
        self.sync_editor_to_doc(cx);
        let untitled_id = self.next_untitled_id;
        self.next_untitled_id = self.next_untitled_id.saturating_add(1);
        let title = Self::untitled_document_title(untitled_id);
        self.documents
            .push_untitled(new_empty_buffer(), title, untitled_id);
        self.load_active_doc_into_editor(cx);
        self.mark_session_dirty(cx);
        self.macro_rec.record("file.new");
        cx.notify();
    }

    fn open_file(&mut self, _: &OpenFile, _: &mut Window, cx: &mut Context<Self>) {
        self.request_open_file(cx);
    }

    fn open_folder(&mut self, _: &OpenFolder, _: &mut Window, cx: &mut Context<Self>) {
        self.request_open_folder(cx);
    }

    fn save_file_as(&mut self, _: &SaveFileAs, _: &mut Window, cx: &mut Context<Self>) {
        if self.active_doc_is_pdf(cx) || self.active_doc_is_image(cx) {
            return;
        }
        if !self.begin_save_dialog() {
            return;
        }
        self.sync_editor_to_doc(cx);
        let default_name = self.suggested_save_filename();
        cx.spawn(async move |view, cx| {
            let path = crate::file_dialog::save_file_named(&default_name).await;
            let _ = view.update(cx, |this, cx| {
                this.end_save_dialog();
                if let Some(path) = path {
                    this.note_self_write(&path);
                            let fp_path = path.clone();
                            this.refresh_disk_fingerprint(fp_path, cx);
                    match save_file_as(&this.editor.read(cx).buffer, &path) {
                        Ok(()) => {
                            this.editor.update(cx, |ed, cx| {
                                ed.buffer.meta_mut().path = Some(path);
                                ed.clear_modified_lines();
                                ed.status = t("status.ready").into();
                                cx.notify();
                            });
                            this.mark_active_doc_saved(cx);
                        }
                        Err(err) => {
                            photonix_logging::px_error!(target: "fs", op = "file.save_as", phase = "fail", error = %err, "save as failed");
                            this.editor.update(cx, |ed, cx| {
                                ed.status = photonix_i18n::translate(
                                    "error.save_failed_detail",
                                    &[("error", &err.to_string())],
                                )
                                .unwrap_or_else(|_| t("error.save_failed"))
                                .into();
                                cx.notify();
                            });
                        }
                    }
                }
                this.mark_session_dirty(cx);
                cx.notify();
            });
        })
        .detach();
    }

    fn save_file(&mut self, _: &SaveFile, _: &mut Window, cx: &mut Context<Self>) {
        if self.active_doc_is_pdf(cx) || self.active_doc_is_image(cx) {
            return;
        }
        self.sync_editor_to_doc(cx);
        if self.editor.read(cx).buffer.meta().path.is_none() {
            if !self.begin_save_dialog() {
                return;
            }
            let default_name = self.suggested_save_filename();
            cx.spawn(async move |view, cx| {
                let path = crate::file_dialog::save_file_named(&default_name).await;
                let _ = view.update(cx, |this, _| {
                    this.end_save_dialog();
                });
                let Some(path) = path else {
                    let _ = view.update(cx, |this, cx| {
                        this.mark_session_dirty(cx);
                        cx.notify();
                    });
                    return;
                };
                let buffer = view
                    .update(cx, |this, cx| this.editor.read(cx).buffer.shared_read_snapshot())
                    .ok();
                let Some(buffer) = buffer else {
                    return;
                };
                let save_result = save_file_async(buffer, path.clone()).await;
                let _ = view.update(cx, |this, cx| {
                    this.note_self_write(&path);
                    let fp_path = path.clone();
                    this.refresh_disk_fingerprint(fp_path, cx);
                    match save_result {
                        Ok(()) => {
                            this.editor.update(cx, |ed, cx| {
                                ed.buffer.meta_mut().path = Some(path);
                                ed.clear_modified_lines();
                                ed.status = t("status.ready").into();
                                cx.notify();
                            });
                            this.mark_active_doc_saved(cx);
                            this.mark_session_dirty(cx);
                        }
                        Err(err) => {
                            photonix_logging::px_error!(target: "fs", op = "file.save", phase = "fail", error = %err, "save failed");
                            this.editor.update(cx, |ed, cx| {
                                ed.status = photonix_i18n::translate(
                                    "error.save_failed_detail",
                                    &[("error", &err.to_string())],
                                )
                                .unwrap_or_else(|_| t("error.save_failed"))
                                .into();
                                cx.notify();
                            });
                        }
                    }
                    cx.notify();
                });
            })
            .detach();
            return;
        }
        let path = self.editor.read(cx).buffer.meta().path.clone().unwrap();
        let buffer = self.editor.read(cx).buffer.shared_read_snapshot();
        let path_for_watch = path.clone();
        cx.spawn(async move |view, cx| {
            let save_result = save_file_async(buffer, path).await;
            let _ = view.update(cx, |this, cx| {
                this.note_self_write(&path_for_watch);
                            let fp_path = path_for_watch.clone();
                            this.refresh_disk_fingerprint(fp_path, cx);
                match save_result {
                    Ok(()) => {
                        this.mark_active_doc_saved(cx);
                        this.editor.update(cx, |ed, cx| {
                            ed.clear_modified_lines();
                            ed.status = t("status.ready").into();
                            cx.notify();
                        });
                        this.mark_session_dirty(cx);
                    }
                    Err(err) => {
                        photonix_logging::px_error!(target: "fs", op = "file.save", phase = "fail", error = %err, "save failed");
                        this.editor.update(cx, |ed, cx| {
                            ed.status = photonix_i18n::translate(
                                "error.save_failed_detail",
                                &[("error", &err.to_string())],
                            )
                            .unwrap_or_else(|_| t("error.save_failed"))
                            .into();
                            cx.notify();
                        });
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn save_all(&mut self, _: &SaveAll, _: &mut Window, cx: &mut Context<Self>) {
        self.sync_editor_to_doc(cx);
        let active = self.documents.active_index();
        let mut jobs: Vec<(photonix_core::Buffer, PathBuf)> = Vec::new();
        if !self.active_doc_is_pdf(cx) && !self.active_doc_is_image(cx) {
            if let Some(path) = self.editor.read(cx).buffer.meta().path.clone() {
                jobs.push((self.editor.read(cx).buffer.shared_read_snapshot(), path));
            }
        }
        for i in 0..self.documents.len() {
            if self.loaded_doc_identity_matches(i) {
                continue;
            }
            if let Some(doc) = self.documents.docs.get(i) {
                if let Some(path) = doc.path.clone().or_else(|| doc.buffer.meta().path.clone()) {
                    if Self::is_binary_view_file(&path) {
                        continue;
                    }
                    jobs.push((doc.buffer.shared_read_snapshot(), path));
                }
            }
        }
        cx.spawn(async move |view, cx| {
            let results: Vec<(PathBuf, bool)> = crate::async_util::run_blocking(move || {
                jobs.into_iter()
                    .map(|(buffer, path)| {
                        let ok = save_file_as(&buffer, &path).is_ok();
                        (path, ok)
                    })
                    .collect()
            })
            .await;
            let _ = view.update(cx, |this, cx| {
                if this.editor.read(cx).buffer.meta().path.is_some()
                    && results.iter().any(|(p, ok)| {
                        *ok && this.editor.read(cx).buffer.meta().path.as_ref() == Some(p)
                    })
                {
                    this.mark_active_doc_saved(cx);
                }
                for i in 0..this.documents.len() {
                    if this.loaded_doc_identity_matches(i) {
                        continue;
                    }
                    if let Some(doc) = this.documents.docs.get_mut(i) {
                        if let Some(path) =
                            doc.path.clone().or_else(|| doc.buffer.meta().path.clone())
                        {
                            if results.iter().any(|(p, ok)| *ok && p == &path) {
                                let version = doc.buffer.version();
                                doc.baseline_version = version;
                                doc.dirty = false;
                                doc.dirty_override = false;
                                doc.backup_skipped = None;
                                this.remove_doc_backup(i);
                            }
                        }
                    }
                }
                for (path, ok) in &results {
                    if *ok {
                        if let Ok(content) = std::fs::read_to_string(path) {
                            this.nav_service.update_saved_file(path, &content);
                        }
                    }
                }
                this.documents.set_active(active);
                this.sync_tab_strip_chrome(cx);
                this.sync_status_bar_chrome(cx);
                this.mark_session_dirty(cx);
                cx.notify();
            });
        })
        .detach();
    }

    fn tab_strip_needs_arrows(&mut self, _tab_count: usize) -> bool {
        self.tab_scroll.max_offset().width > px(1.)
    }

    fn scroll_tabs_left(&mut self, cx: &mut Context<Self>) {
        let offset_x = (-self.tab_scroll.offset().x).max(px(0.));
        let step = crate::ui::metrics::tab_scroll_step();
        let next = (offset_x - step).max(px(0.));
        let ix = (f32::from(next) / f32::from(tab_min_w())).floor() as usize;

        self.tab_scroll.scroll_to_top_of_item(ix);
        photonix_logging::px_trace!(
            target: "ui",
            op = "app.dispatch",
            phase = "ok",
            direction = "left",
            tab_index = ix,
            "tab strip scroll"
        );
        // Cached view (plan 三期 U1.1): internal scroll offsets changed, so the
        // strip entity itself must repaint.
        self.tab_strip_chrome.update(cx, |_, cx| cx.notify());
    }

    fn scroll_tabs_right(&mut self, cx: &mut Context<Self>) {
        let offset_x = (-self.tab_scroll.offset().x).max(px(0.));
        let step = crate::ui::metrics::tab_scroll_step();
        let next = offset_x + step;
        let ix = (f32::from(next) / f32::from(tab_min_w())).floor() as usize;

        self.tab_scroll.scroll_to_item(ix.saturating_add(1));
        photonix_logging::px_trace!(
            target: "ui",
            op = "app.dispatch",
            phase = "ok",
            direction = "right",
            tab_index = ix.saturating_add(1),
            "tab strip scroll"
        );
        self.tab_strip_chrome.update(cx, |_, cx| cx.notify());
    }

    fn ensure_tab_visible_in_strip(&mut self, index: usize) {
        if self.tab_scroll.max_offset().width > px(1.) {
            self.tab_scroll.scroll_to_item(index);
        } else {
            self.tab_scroll.scroll_to_top_of_item(0);
        }
    }

    fn finish_close_tab(&mut self, cx: &mut Context<Self>) {
        if self.documents.is_empty() {
            return;
        }
        self.close_document_at(self.documents.active_index(), cx);
    }

    /// Close a tab by slot index. Invalidates the live editor binding when that
    /// slot was loaded so a later file cannot inherit the closed buffer.
    fn close_document_at(&mut self, idx: usize, cx: &mut Context<Self>) {
        if idx >= self.documents.len() {
            return;
        }
        let closed_key = self.documents.key_at(idx);
        if self.unsaved_close_prompt && self.documents.active_index() == idx {
            self.unsaved_close_prompt = false;
        }
        self.remove_doc_backup(idx);
        if self.loading_doc_key == closed_key {
            self.cancel_file_load();
        } else if let Some(key) = closed_key {
            self.load_previews.remove(&key);
        }
        if let Some(key) = closed_key {
            self.pending_backup_conflicts.retain(|&k| k != key);
        }
        if self.loaded_doc_key == closed_key || self.loaded_doc_idx == idx {
            self.clear_loaded_doc();
        } else if self.loaded_doc_idx != UNLOADED_DOC_IDX && self.loaded_doc_idx > idx {
            self.loaded_doc_idx -= 1;
        }
        if !self.documents.close_tab(idx) {
            return;
        }
        if self.documents.is_empty() {
            self.clear_loaded_doc();
            if self.workspace.as_ref().map_or(false, |ws| ws.root.is_file()) {
                self.workspace = None;
                self.file_tree_paths.clear();
                self.refresh_file_tree(cx);
            }
        }
        self.load_active_doc_into_editor(cx);
        self.mark_session_dirty(cx);
        cx.notify();
    }

    /// Close request entry (plan 三期 U2.2): re-select the target tab when
    /// needed, then run the close flow. Never blocks on disk IO — dirty
    /// documents save asynchronously via `save_file_async`.
    fn begin_close_tab(&mut self, index: usize, cx: &mut Context<Self>) {
        crate::perf_counters::count_ui_interaction();
        if index >= self.documents.len() {
            return;
        }
        if index != self.documents.active_index() {
            self.sync_editor_to_doc(cx);
            if !self.documents.docs[index].dirty {
                self.close_document_at(index, cx);
                return;
            }
            // Dirty background tab: switch so the unsaved prompt matches the file.
            self.documents.set_active(index);
            self.load_active_doc_into_editor(cx);
        }
        self.close_active_tab(cx);
    }

    fn close_tab(&mut self, _: &CloseTab, _window: &mut Window, cx: &mut Context<Self>) {
        crate::perf_counters::count_ui_interaction();
        self.close_active_tab(cx);
    }

    pub fn open_tab_context_menu(
        &mut self,
        tab_index: usize,
        position: gpui::Point<gpui::Pixels>,
        cx: &mut Context<Self>,
    ) {
        self.editor.update(cx, |ed, cx| {
            ed.dismiss_context_menu();
            cx.notify();
        });
        self.center_preview.update(cx, |p, cx| {
            p.dismiss_context_menu(cx);
        });
        self.menu_bar_chrome.update(cx, |menu, cx| {
            menu.dismiss_open_menu();
            cx.notify();
        });
        self.workspace_menu_open = false;
        self.account_menu_open = false;
        self.toolbar_overflow_open = false;
        self.tab_context_menu = Some(TabContextMenuState {
            tab_index,
            position,
        });
        cx.notify();
    }

    pub fn dismiss_tab_context_menu(&mut self, cx: &mut Context<Self>) {
        if self.tab_context_menu.is_some() {
            self.tab_context_menu = None;
            cx.notify();
        }
    }

    fn copy_tab_absolute_path(&mut self, tab_index: usize, cx: &mut Context<Self>) {
        self.dismiss_tab_context_menu(cx);
        let path_opt = self.documents.docs.get(tab_index).and_then(|doc| {
            doc.path.clone().or_else(|| {
                if self.loaded_doc_identity_matches(tab_index) {
                    self.editor.read(cx).buffer.meta().path.clone()
                } else {
                    None
                }
            })
        });
        if let Some(path) = path_opt {
            let abs_path = if path.is_absolute() {
                path
            } else if let Some(ws) = self.workspace.as_ref() {
                ws.root.join(&path)
            } else if let Ok(cwd) = std::env::current_dir() {
                cwd.join(&path)
            } else {
                path
            };
            let abs_str = abs_path.to_string_lossy().to_string();
            let clean_str = abs_str.strip_prefix(r"\\?\").unwrap_or(&abs_str).to_string();
            cx.write_to_clipboard(gpui::ClipboardItem::new_string(clean_str));
        }
    }

    fn close_tab_from_context_menu(&mut self, tab_index: usize, cx: &mut Context<Self>) {
        self.dismiss_tab_context_menu(cx);
        self.begin_close_tab(tab_index, cx);
    }

    fn close_tabs_matching<F>(&mut self, target_idx: usize, predicate: F, cx: &mut Context<Self>)
    where
        F: Fn(usize) -> bool,
    {
        self.dismiss_tab_context_menu(cx);
        if target_idx >= self.documents.len() {
            return;
        }
        self.sync_editor_to_doc(cx);
        let target_key = self.documents.key_at(target_idx);

        let keys_to_close: Vec<u64> = self
            .documents
            .docs
            .iter()
            .enumerate()
            .filter(|(i, _)| predicate(*i))
            .map(|(_, d)| d.key)
            .collect();

        for &key in &keys_to_close {
            if let Some(idx) = self.documents.index_for_key(key) {
                if !self.documents.docs[idx].dirty {
                    self.close_document_at(idx, cx);
                }
            }
        }

        if let Some(dirty_key) = keys_to_close.iter().find(|&&k| {
            self.documents
                .index_for_key(k)
                .map_or(false, |i| self.documents.docs[i].dirty)
        }) {
            if let Some(idx) = self.documents.index_for_key(*dirty_key) {
                self.documents.set_active(idx);
                self.load_active_doc_into_editor(cx);
                self.close_active_tab(cx);
            }
        } else if let Some(key) = target_key {
            if let Some(new_idx) = self.documents.index_for_key(key) {
                self.documents.set_active(new_idx);
                self.load_active_doc_into_editor(cx);
            }
        }

        self.sync_tab_strip_chrome(cx);
        self.sync_status_bar_chrome(cx);
        self.sync_file_tree_chrome(cx);
        self.mark_session_dirty(cx);
        cx.notify();
    }

    pub fn close_other_tabs(&mut self, keep_index: usize, cx: &mut Context<Self>) {
        self.close_tabs_matching(keep_index, |i| i != keep_index, cx);
    }

    pub fn close_tabs_to_left(&mut self, target_index: usize, cx: &mut Context<Self>) {
        self.close_tabs_matching(target_index, |i| i < target_index, cx);
    }

    pub fn close_tabs_to_right(&mut self, target_index: usize, cx: &mut Context<Self>) {
        self.close_tabs_matching(target_index, |i| i > target_index, cx);
    }

    /// Two-phase close of the active tab: phase 1 shows the in-app unsaved
    /// prompt, phase 2 saves asynchronously (shared_read_snapshot → blocking
    /// encode) and only then removes the tab. The UI thread never waits on IO.
    fn close_active_tab(&mut self, cx: &mut Context<Self>) {
        if self.documents.is_empty() {
            return;
        }
        self.sync_editor_to_doc(cx);
        if !self.documents.active().dirty {
            self.finish_close_tab(cx);
            return;
        }
        if self.unsaved_close_prompt {
            return;
        }
        self.unsaved_close_prompt = true;
        cx.notify();
    }

    fn cancel_unsaved_close_prompt(&mut self, cx: &mut Context<Self>) {
        if !self.unsaved_close_prompt {
            return;
        }
        self.unsaved_close_prompt = false;
        cx.notify();
    }

    fn discard_unsaved_close(&mut self, cx: &mut Context<Self>) {
        if !self.unsaved_close_prompt {
            return;
        }
        self.unsaved_close_prompt = false;
        self.finish_close_tab(cx);
    }

    fn confirm_unsaved_close_save(&mut self, cx: &mut Context<Self>) {
        if !self.unsaved_close_prompt {
            return;
        }
        self.unsaved_close_prompt = false;
        cx.notify();
        self.spawn_save_and_close_active_tab(cx);
    }

    fn spawn_save_and_close_active_tab(&mut self, cx: &mut Context<Self>) {
        let Some(close_key) = self.documents.key_at(self.documents.active_index()) else {
            return;
        };
        cx.spawn(async move |view, cx| {
            let target = view.update(cx, |this, cx| {
                this.sync_editor_to_doc(cx);
                this.snapshot_for_doc_key(close_key, cx)
            });
            let Ok(Some((snapshot, existing_path))) = target else {
                return;
            };
            let Some(path) = existing_path else {
                let allowed = view
                    .update(cx, |this, _| this.begin_save_dialog())
                    .unwrap_or(false);
                if !allowed {
                    return;
                }
                let default_name = view
                    .update(cx, |this, _| this.suggested_save_filename())
                    .ok()
                    .unwrap_or_else(|| {
                        format!("{}.txt", photonix_i18n::t("editor.default_filename"))
                    });
                let new_path = crate::file_dialog::save_file_named(&default_name).await;
                let _ = view.update(cx, |this, _| {
                    this.end_save_dialog();
                });
                let Some(new_path) = new_path else {
                    return;
                };
                let saved = save_file_async(snapshot, new_path.clone()).await;
                let _ = view.update(cx, |this, cx| {
                    if saved.is_ok() {
                        this.note_self_write(&new_path);
                        let fp = new_path.clone();
                        this.refresh_disk_fingerprint(fp, cx);
                        if let Some(idx) = this.documents.index_for_key(close_key) {
                            this.apply_saved_path_to_doc(idx, new_path, cx);
                            this.close_document_at(idx, cx);
                        }
                    } else {
                        photonix_logging::px_error!(target: "fs", op = "file.save_as", phase = "fail", reason = "close_tab", "close-tab save-as failed");
                        this.editor.update(cx, |ed, cx| {
                            ed.status = t("error.save_failed").into();
                            cx.notify();
                        });
                    }
                });
                return;
            };
            if Self::is_binary_view_file(&path) {
                let _ = view.update(cx, |this, cx| {
                    if let Some(idx) = this.documents.index_for_key(close_key) {
                        this.close_document_at(idx, cx);
                    }
                });
                return;
            }
            let saved = save_file_async(snapshot, path.clone()).await;
            let _ = view.update(cx, |this, cx| {
                if saved.is_ok() {
                    this.note_self_write(&path);
                    let fp = path.clone();
                    this.refresh_disk_fingerprint(fp, cx);
                    if let Some(idx) = this.documents.index_for_key(close_key) {
                        this.mark_doc_saved_at(idx, cx);
                        this.close_document_at(idx, cx);
                    }
                } else {
                    photonix_logging::px_error!(target: "fs", op = "file.save", phase = "fail", error = ?saved, reason = "close_tab", "close-tab save failed");
                    this.editor.update(cx, |ed, cx| {
                        ed.status = t("error.save_failed").into();
                        cx.notify();
                    });
                }
            });
        })
        .detach();
    }

    fn snapshot_for_doc_key(
        &self,
        key: u64,
        cx: &Context<Self>,
    ) -> Option<(photonix_core::Buffer, Option<PathBuf>)> {
        let idx = self.documents.index_for_key(key)?;
        if self.loaded_doc_identity_matches(idx) {
            let ed = self.editor.read(cx);
            let path = ed
                .buffer
                .meta()
                .path
                .clone()
                .or_else(|| self.documents.docs.get(idx).and_then(|d| d.path.clone()));
            Some((ed.buffer.shared_read_snapshot(), path))
        } else {
            let doc = self.documents.docs.get(idx)?;
            Some((
                doc.buffer.shared_read_snapshot(),
                doc.path.clone().or_else(|| doc.buffer.meta().path.clone()),
            ))
        }
    }

    fn mark_doc_saved_at(&mut self, idx: usize, cx: &mut Context<Self>) {
        let version = if self.loaded_doc_identity_matches(idx) {
            self.editor.read(cx).buffer.version()
        } else {
            self.documents
                .docs
                .get(idx)
                .map(|d| d.buffer.version())
                .unwrap_or(0)
        };
        if let Some(doc) = self.documents.docs.get_mut(idx) {
            doc.baseline_version = version;
            doc.dirty = false;
            doc.dirty_override = false;
            doc.backup_skipped = None;
        }
        self.remove_doc_backup(idx);
    }

    fn apply_saved_path_to_doc(&mut self, idx: usize, path: PathBuf, cx: &mut Context<Self>) {
        let loaded = self.loaded_doc_identity_matches(idx);
        let version = if loaded {
            self.editor.read(cx).buffer.version()
        } else {
            self.documents
                .docs
                .get(idx)
                .map(|d| d.buffer.version())
                .unwrap_or(0)
        };
        if loaded {
            self.editor.update(cx, |ed, _| {
                ed.buffer.meta_mut().path = Some(path.clone());
            });
        }
        if let Some(doc) = self.documents.docs.get_mut(idx) {
            doc.set_disk_path(path);
            doc.dirty = false;
            doc.dirty_override = false;
            doc.baseline_version = version;
        }
        self.remove_doc_backup(idx);
    }

    fn request_open_file(&mut self, cx: &mut Context<Self>) {
        self.show_welcome = false;
        self.workspace_menu_open = false;
        self.request_open_target(PendingOpenTarget::File, cx);
    }

    fn request_open_folder(&mut self, cx: &mut Context<Self>) {
        self.show_welcome = false;
        self.workspace_menu_open = false;
        self.request_open_target(PendingOpenTarget::Folder, cx);
    }

    fn request_open_path(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        self.show_welcome = false;
        self.workspace_menu_open = false;
        if self.workspace.as_ref().is_some_and(|ws| ws.root == path) {
            return;
        }
        self.request_open_target(PendingOpenTarget::Path(path), cx);
    }

    fn has_active_workspace_or_tabs(&self) -> bool {
        self.workspace.is_some() || self.documents.has_documents()
    }

    fn request_open_target(&mut self, target: PendingOpenTarget, cx: &mut Context<Self>) {
        if !self.has_active_workspace_or_tabs() {
            self.perform_open_target(target, cx);
            return;
        }
        self.switch_confirm_prompt = Some(target);
        cx.notify();
    }

    fn confirm_switch_target(&mut self, cx: &mut Context<Self>) {
        let Some(target) = self.switch_confirm_prompt.take() else {
            return;
        };
        self.sync_editor_to_doc(cx);
        if self.documents.any_dirty() {
            self.switch_save_prompt = Some(target);
        } else {
            self.perform_open_target(target, cx);
        }
        cx.notify();
    }

    fn cancel_switch_target(&mut self, cx: &mut Context<Self>) {
        self.switch_confirm_prompt = None;
        cx.notify();
    }

    fn confirm_switch_save(&mut self, cx: &mut Context<Self>) {
        let Some(target) = self.switch_save_prompt.take() else {
            return;
        };
        self.sync_editor_to_doc(cx);
        let mut jobs: Vec<(photonix_core::Buffer, PathBuf)> = Vec::new();
        if let Some(path) = self.editor.read(cx).buffer.meta().path.clone() {
            jobs.push((self.editor.read(cx).buffer.shared_read_snapshot(), path));
        }
        for i in 0..self.documents.len() {
            if self.loaded_doc_identity_matches(i) {
                continue;
            }
            if let Some(doc) = self.documents.docs.get(i) {
                if let Some(path) = doc.path.clone().or_else(|| doc.buffer.meta().path.clone()) {
                    jobs.push((doc.buffer.shared_read_snapshot(), path));
                }
            }
        }
        cx.spawn(async move |view, cx| {
            if !jobs.is_empty() {
                let _ = crate::async_util::run_blocking(move || {
                    for (buffer, path) in jobs {
                        let _ = save_file_as(&buffer, &path);
                    }
                })
                .await;
            }
            let _ = view.update(cx, |this, cx| {
                this.perform_open_target(target, cx);
            });
        })
        .detach();
    }

    fn discard_switch_save(&mut self, cx: &mut Context<Self>) {
        let Some(target) = self.switch_save_prompt.take() else {
            return;
        };
        self.perform_open_target(target, cx);
    }

    fn cancel_switch_save(&mut self, cx: &mut Context<Self>) {
        self.switch_save_prompt = None;
        cx.notify();
    }

    fn perform_open_target(&mut self, target: PendingOpenTarget, cx: &mut Context<Self>) {
        match target {
            PendingOpenTarget::File => {
                cx.spawn(async move |view, cx| {
                    let file = crate::file_dialog::pick_file().await;
                    let _ = view.update(cx, |this, cx| {
                        if let Some(path) = file {
                            this.finish_switch_to_target(path, cx);
                            this.macro_rec.record("file.open");
                        }
                    });
                })
                .detach();
            }
            PendingOpenTarget::Folder => {
                cx.spawn(async move |view, cx| {
                    let dir = crate::file_dialog::pick_folder().await;
                    let _ = view.update(cx, |this, cx| {
                        if let Some(path) = dir {
                            this.finish_switch_to_target(path, cx);
                            this.macro_rec.record("file.open_folder");
                        }
                    });
                })
                .detach();
            }
            PendingOpenTarget::Path(path) => {
                self.finish_switch_to_target(path, cx);
            }
        }
    }

    fn finish_switch_to_target(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        self.show_welcome = false;
        self.flush_session_now(cx);
        self.documents = DocumentManager::empty();
        self.clear_loaded_doc();
        self.editor.update(cx, |ed, cx| {
            ed.clear_ime_composition();
            ed.reset_ghost_for_document_change();
            ed.buffer = new_empty_buffer();
            ed.on_buffer_changed();
            cx.notify();
        });
        self.editor_secondary = None;
        self.split_view = false;
        self.pending_backup_conflicts.clear();
        self.workspace = None;
        self.agent_ctx = None;
        self.chat_panel.agent_mode = true;
        self.lsp_panel.clear();
        self.file_tree_paths.clear();
        self.search.sessions.clear();

        let is_dir = path.is_dir();
        self.file_tree_expanded.clear();
        if is_dir {
            self.file_tree_expanded.insert(path.clone());
        }
        let (ws, session) = Workspace::open_with_session(path.clone());
        self.setup_workspace_common(ws, &session, cx);
        self.sidebar_tab = SidebarTab::Files;
        self.sidebar_visible = true;
        self.restore_layout_from_session(&session.layout, cx);

        self.sync_tab_strip_chrome(cx);
        self.sync_status_bar_chrome(cx);
        self.sync_file_tree_chrome(cx);

        if !is_dir {
            self.open_path_in_editor(path, cx);
        }
        cx.notify();
    }

    fn workspace_menu_label(path: &str) -> String {
        Path::new(path)
            .file_name()
            .and_then(|name| name.to_str())
            .map(str::to_string)
            .unwrap_or_else(|| path.to_string())
    }

    fn open_terminal(&mut self, _: &OpenTerminal, _: &mut Window, cx: &mut Context<Self>) {
        let cwd = if let Some(path) = self.editor.read(cx).buffer.meta().path.clone() {
            path.parent().map(Path::to_path_buf)
        } else {
            self.workspace.as_ref().map(|ws| ws.root.clone())
        };
        if let Some(dir) = &cwd {
            open_terminal_in(dir);
        }
        self.terminal_cwd = cwd;
        self.terminal_panel_visible = true;
        self.bottom_panel_preference = Some(BottomPanel::Terminal);
        cx.notify();
    }

    fn toggle_editor_whitespace(&mut self, cx: &mut Context<Self>) {
        self.editor.update(cx, |ed, cx| {
            ed.toggle_whitespace();
            let show = ed.show_whitespace;
            photonix_settings::update_user_settings(|s| {
                s.editor.show_whitespace = show;
            });
            if self.settings.open {
                self.settings.set_show_whitespace(show);
            }
            cx.notify();
        });
        cx.notify();
    }

    fn preview_editor_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let scale =
            crate::ui::UiManager::font_scale_from_setting(&self.settings.draft.editor.font_size);
        let word_wrap = self.settings.draft.editor.word_wrap;
        let show_whitespace = self.settings.draft.editor.show_whitespace;
        self.editor.update(cx, |ed, cx| {
            ed.set_font_scale(scale);
            ed.set_word_wrap(word_wrap);
            ed.show_whitespace = show_whitespace;
            cx.notify();
        });
        let _ = window;
    }

    fn preview_settings_theme(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let _ = crate::ui::UiManager::apply_from_settings_fanout(&self.settings.draft, true);
        self.preview_editor_settings(window, cx);
        self.after_appearance_change(Some(window), cx);
    }

    fn apply_saved_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        set_appearance_mode(&self.settings.draft.appearance);
        photonix_i18n::init_from_setting(&self.settings.draft.locale);
        let user = load_user_settings();
        let _ = crate::ui::UiManager::apply_from_settings_fanout(&user, true);
        if self.settings.draft.use_workspace_theme {
            if let Some(ws) = &self.workspace {
                if let Some(overlay) = ws.load_theme_overlay() {
                    apply_workspace_theme_overlay(&overlay);
                }
            }
        }
        if let Ok(level) = self.settings.draft.logging_level.parse::<tracing::Level>() {
            photonix_logging::set_max_level(level);
        }
        let preset = crate::keymap::KeymapPreset::parse(&self.settings.draft.keymap);
        crate::keymap::reload_keymap(cx, preset);
        photonix_logging::px_debug!(
            target: "app",
            op = "app.dispatch",
            phase = "ok",
            preset = ?preset,
            "keymap reloaded"
        );
        let scale =
            crate::ui::UiManager::font_scale_from_setting(&self.settings.draft.editor.font_size);
        self.editor.update(cx, |ed, cx| {
            ed.clamp_font_scale_for_persist();
            ed.set_word_wrap(self.settings.draft.editor.word_wrap);
            ed.show_whitespace = self.settings.draft.editor.show_whitespace;
            ed.set_font_scale(scale);
            cx.notify();
        });
        self.apply_ghost_completion_state(cx);
        self.sync_agent_ctx();
        self.after_appearance_change(Some(window), cx);
    }

    fn report_settings_save_error(
        &mut self,
        detail: impl std::fmt::Display,
        cx: &mut Context<Self>,
    ) {
        let msg = format!("{}: {detail}", t("settings.save.failed"));
        self.settings.save_error = Some(msg.clone());
        self.settings.open = true;
        self.editor.update(cx, |ed, cx| {
            ed.status = msg.into();
            cx.notify();
        });
        cx.notify();
    }

    fn save_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let pending_key = self.settings.pending_api_key.clone();
        match self.settings.save() {
            Ok(()) => {
                if let Some(key) = pending_key {
                    let provider = self.settings.draft.ai.provider.clone();
                    if let Err(e) = save_api_key_for_provider(&provider, &key) {
                        self.settings.pending_api_key = Some(key);
                        self.report_settings_save_error(e, cx);
                        return;
                    }
                    self.settings.pending_api_key = None;
                }
                self.apply_saved_settings(window, cx);
                self.update_ghost_completion(cx);
                cx.notify();
            }
            Err(e) => {
                self.report_settings_save_error(e, cx);
            }
        }
    }

    fn cancel_settings(&mut self, window: Option<&mut Window>, cx: &mut Context<Self>) {
        if self.settings.is_dirty() {
            let pending_key = self.settings.pending_api_key.clone();
            if let Ok(()) = self.settings.save() {
                if let Some(key) = pending_key {
                    let provider = self.settings.draft.ai.provider.clone();
                    let _ = save_api_key_for_provider(&provider, &key);
                    self.settings.pending_api_key = None;
                }
            }
        }
        self.settings.close();
        if let Some(window) = window {
            self.apply_saved_settings(window, cx);
        } else {
            let current = self.settings.original.clone();
            apply_locale_setting(&current.locale);
            let _ = crate::ui::UiManager::apply_from_settings_fanout(&current, false);
            let scale = crate::ui::UiManager::font_scale_from_setting(&current.editor.font_size);
            self.editor.update(cx, |ed, cx| {
                ed.set_word_wrap(current.editor.word_wrap);
                ed.show_whitespace = current.editor.show_whitespace;
                ed.set_font_scale(scale);
                cx.notify();
            });
            self.after_appearance_change(None, cx);
        }
        self.update_ghost_completion(cx);
        cx.notify();
    }

    fn toggle_settings(
        &mut self,
        _: &ToggleSettings,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.settings.open {
            return;
        }
        self.settings.open_panel();
        self.sync_settings_form_inputs(cx);
        self.update_ghost_completion(cx);
        cx.notify();
    }

    fn sync_settings_form_inputs(&mut self, cx: &mut Context<Self>) {
        let provider = self.settings.draft.ai.provider.clone();
        let key = self
            .settings
            .pending_api_key
            .clone()
            .or_else(|| load_api_key_for_provider(&provider))
            .unwrap_or_default();
        let base_url = self.settings.draft.ai.base_url.clone();
        let model = self.settings.draft.ai.model.clone();
        let tone = self.settings.draft.ai.tone.clone();
        let banned = self.settings.draft.ai.banned_words.join(", ");
        let local_url = self.settings.draft.ai.local_base_url.clone();
        let local_model = self.settings.draft.ai.local_model.clone();
        let completion_url = if self.settings.draft.ai.completion_base_url.is_empty() {
            if self.settings.draft.ai.uses_local() {
                self.settings.draft.ai.local_base_url.clone()
            } else {
                self.settings.draft.ai.base_url.clone()
            }
        } else {
            self.settings.draft.ai.completion_base_url.clone()
        };
        let completion_model = if self.settings.draft.ai.completion_model.is_empty() {
            if self.settings.draft.ai.uses_local() {
                self.settings.draft.ai.local_model.clone()
            } else {
                self.settings.draft.ai.model.clone()
            }
        } else {
            self.settings.draft.ai.completion_model.clone()
        };
        self.settings_form.api_key.update(cx, |input, cx| {
            input.set_value(key);
            cx.notify();
        });
        self.settings_form.base_url.update(cx, |input, cx| {
            input.set_value(base_url);
            cx.notify();
        });
        self.settings_form.model.update(cx, |input, cx| {
            input.set_value(model);
            cx.notify();
        });
        self.settings_form.tone.update(cx, |input, cx| {
            input.set_value(tone);
            cx.notify();
        });
        self.settings_form.banned.update(cx, |input, cx| {
            input.set_value(banned);
            cx.notify();
        });
        self.settings_form.local_url.update(cx, |input, cx| {
            input.set_value(local_url);
            cx.notify();
        });
        self.settings_form.local_model.update(cx, |input, cx| {
            input.set_value(local_model);
            cx.notify();
        });
        self.settings_form.completion_url.update(cx, |input, cx| {
            input.set_value(completion_url);
            cx.notify();
        });
        self.settings_form.completion_model.update(cx, |input, cx| {
            input.set_value(completion_model);
            cx.notify();
        });
    }

    fn set_settings_provider(&mut self, provider: &str, cx: &mut Context<Self>) {
        self.settings.set_provider(provider);
        self.settings.open_select = None;
        self.sync_settings_form_inputs(cx);
        cx.notify();
    }

    fn ai_workspace_rewrite(
        &mut self,
        action: &AiWorkspaceRewrite,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let _ = action;
        if !self.host_gate_cloud_ai("ai.rewrite.cloud", cx) {
            return;
        }
        let Some(ws) = &self.workspace else {
            self.ai_rewrite(&AiRewrite, window, cx);
            return;
        };
        let files = list_workspace_files(ws);
        let paths: Vec<_> = filter_paths(Some(ws), files.iter().map(|p| p.as_path()));
        if paths.is_empty() {
            self.ai_rewrite(&AiRewrite, window, cx);
            return;
        }
        let labels: Vec<String> = paths
            .iter()
            .take(16)
            .map(|p| relative_display(&ws.root, p))
            .collect();
        self.ai_file_confirm_paths = paths
            .into_iter()
            .take(16)
            .map(|p| p.to_path_buf())
            .collect();
        self.ai_file_confirm = Some(AiFileConfirmState::new(labels, 8));
        cx.notify();
    }

    fn cancel_ai_file_confirm(&mut self, cx: &mut Context<Self>) {
        self.ai_file_confirm = None;
        self.ai_file_confirm_paths.clear();
        cx.notify();
    }

    fn confirm_ai_file_confirm(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.host_gate_cloud_ai("ai.rewrite.cloud", cx) {
            return;
        }
        let Some(state) = self.ai_file_confirm.take() else {
            return;
        };
        let picked = state.selected_indices();
        if picked.is_empty() {
            self.ai_file_confirm_paths.clear();
            cx.notify();
            return;
        }
        let Some(ws) = &self.workspace else {
            self.ai_file_confirm_paths.clear();
            return;
        };
        let selected: Vec<PathBuf> = picked
            .iter()
            .filter_map(|idx| self.ai_file_confirm_paths.get(*idx).cloned())
            .take(8)
            .collect();
        self.ai_file_confirm_paths.clear();
        let file_count = selected.len();
        let mut file_snippets: Vec<(&std::path::Path, String)> = Vec::new();
        for path in &selected {
            if let Ok(buf) = load_file(path) {
                let snippet = prefix_chars(&buf, 800);
                file_snippets.push((path.as_path(), snippet));
            }
        }
        let editor = self.editor.read(cx);
        let sel = editor.buffer.primary_selection();
        let range = sel.range();
        let selection_text = if range.is_empty() {
            editor.buffer.slice_chars(0, 2048.min(editor.buffer.len()))
        } else {
            editor
                .buffer
                .slice_chars(range.start, range.end.saturating_sub(range.start))
        };
        let char_len = editor.buffer.len();
        let sel_range = if sel.is_empty() {
            0..char_len.min(8192)
        } else {
            sel.range()
        };
        let editor_text = editor.buffer.slice_chars(0, 8192.min(char_len));
        let pack = ContextPack::build_bounded(&selection_text, &editor_text, char_len, sel_range)
            .with_workspace_files(&ws.root, &file_snippets);
        let context = pack.to_instruction_prefix();
        photonix_logging::px_debug!(
            target: "ai",
            op = "ai.rewrite",
            phase = "ok",
            workspace_id = %ws.id.0,
            file_count = file_count,
            "workspace AI context confirmed"
        );
        self.editor.update(cx, |ed, cx| {
            ed.ai_workspace_rewrite(context, window, cx);
        });
        cx.notify();
    }

    fn toggle_ai_file_confirm(&mut self, index: usize, cx: &mut Context<Self>) {
        if let Some(state) = &mut self.ai_file_confirm {
            state.toggle(index);
            cx.notify();
        }
    }

    fn select_all_ai_files(&mut self, cx: &mut Context<Self>) {
        if let Some(state) = &mut self.ai_file_confirm {
            state.select_all();
            cx.notify();
        }
    }

    fn toggle_open_docs(&mut self, _: &ToggleOpenDocs, _: &mut Window, cx: &mut Context<Self>) {
        self.select_sidebar_tab(SidebarTab::Files, cx);
    }

    /// Whole-buffer transforms (sort / EOL / dedupe) are disabled on Huge files (plan §3.5).
    fn refuse_huge_whole_buffer_transform(&mut self, cx: &mut Context<Self>) -> bool {
        if self.editor.read(cx).file_scale() != FileScale::Huge {
            return false;
        }
        self.editor.update(cx, |ed, cx| {
            ed.status = t("status.huge_file_transform_disabled").into();
            cx.notify();
        });
        cx.notify();
        true
    }

    fn normalize_eol_lf(&mut self, _: &NormalizeEolLf, _: &mut Window, cx: &mut Context<Self>) {
        if self.refuse_huge_whole_buffer_transform(cx) {
            return;
        }
        self.editor.update(cx, |ed, cx| {
            let tx = photonix_core::normalize_eol_from_buffer(&ed.buffer, false);
            let _ = ed.buffer.apply(tx);
            ed.on_buffer_changed();
            cx.notify();
        });
        cx.notify();
    }

    fn normalize_eol_crlf(&mut self, _: &NormalizeEolCrlf, _: &mut Window, cx: &mut Context<Self>) {
        if self.refuse_huge_whole_buffer_transform(cx) {
            return;
        }
        self.editor.update(cx, |ed, cx| {
            let tx = photonix_core::normalize_eol_from_buffer(&ed.buffer, true);
            let _ = ed.buffer.apply(tx);
            ed.on_buffer_changed();
            cx.notify();
        });
        cx.notify();
    }

    fn tabs_to_spaces_cmd(&mut self, _: &TabsToSpaces, _: &mut Window, cx: &mut Context<Self>) {
        if self.refuse_huge_whole_buffer_transform(cx) {
            return;
        }
        let tab_size = photonix_settings::with_user_settings(|s| s.editor.tab_size.max(1) as usize);
        self.editor.update(cx, |ed, cx| {
            let tx = photonix_core::tabs_to_spaces_from_buffer(&ed.buffer, tab_size);
            let _ = ed.buffer.apply(tx);
            ed.on_buffer_changed();
            cx.notify();
        });
        cx.notify();
    }

    fn spaces_to_tabs_cmd(&mut self, _: &SpacesToTabs, _: &mut Window, cx: &mut Context<Self>) {
        if self.refuse_huge_whole_buffer_transform(cx) {
            return;
        }
        let tab_size = photonix_settings::with_user_settings(|s| s.editor.tab_size.max(1) as usize);
        self.editor.update(cx, |ed, cx| {
            let tx = photonix_core::spaces_to_tabs_from_buffer(&ed.buffer, tab_size);
            let _ = ed.buffer.apply(tx);
            ed.on_buffer_changed();
            cx.notify();
        });
        cx.notify();
    }

    fn open_containing_folder(
        &mut self,
        _: &OpenContainingFolder,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(path) = self.editor.read(cx).buffer.meta().path.clone() {
            if let Some(dir) = path.parent() {
                open_folder(dir);
            }
        }
        cx.notify();
    }

    fn export_logs(&mut self, _: &ExportLogs, _: &mut Window, cx: &mut Context<Self>) {
        // Plan 三期 U2.4: dialogs + zip bundling moved off the UI thread.
        let title = t("dialog.logs.export_confirm");
        let body = t("dialog.logs.export_body");
        cx.spawn(async move |view, cx| {
            let confirm = crate::async_util::run_blocking(move || {
                rfd::MessageDialog::new()
                    .set_title(&title)
                    .set_description(&body)
                    .set_buttons(rfd::MessageButtons::OkCancel)
                    .show()
            })
            .await;
            if confirm != rfd::MessageDialogResult::Ok {
                return;
            }
            let path = crate::file_dialog::save_file_named("photonix-logs.zip").await;
            let Some(path) = path else {
                return;
            };
            let _ = crate::async_util::run_blocking(move || {
                photonix_logging::export_log_bundle_zip(&path)
            })
            .await;
            let _ = view.update(cx, |_, cx| cx.notify());
        })
        .detach();
    }

    fn toggle_command_palette(
        &mut self,
        _: &CommandPalette,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.command_palette_open {
            self.command_palette_open = true;
            self.palette_input.update(cx, |input, cx| {
                input.set_value(self.palette_query.clone());
                cx.notify();
            });
            cx.focus_view(&self.palette_input, window);
        } else {
            self.close_command_palette(cx);
        }
        self.update_ghost_completion(cx);
        cx.notify();
    }

    fn close_command_palette(&mut self, cx: &mut Context<Self>) {
        self.palette_query = self.palette_input.read(cx).value.clone();
        self.command_palette_open = false;
        self.palette_input.update(cx, |input, cx| {
            input.clear();
            cx.notify();
        });
        self.update_ghost_completion(cx);
    }

    fn sync_palette_query(&mut self, cx: &mut Context<Self>) {
        if self.command_palette_open {
            self.palette_query = self.palette_input.read(cx).value.clone();
        }
    }

    fn refresh_plugin_commands(&self) {
        let dynamic = self
            .plugin_bridge
            .commands()
            .map(|cmd| DynamicCommand {
                id: cmd.spec.id.clone(),
                title: crate::plugin_bridge::localize_plugin_title(&cmd.spec.title),
            })
            .collect();
        set_dynamic_commands(dynamic);
    }

    fn palette_confirm(&mut self, _: &PaletteConfirm, window: &mut Window, cx: &mut Context<Self>) {
        if !self.command_palette_open {
            return;
        }
        self.sync_palette_query(cx);
        let items = filter_commands(&self.palette_query);
        if let Some((reference, _)) = items.first() {
            self.run_palette_command(reference.clone(), window, cx);
        }
        self.close_command_palette(cx);
        cx.notify();
    }

    fn palette_cancel(&mut self, _: &PaletteCancel, _: &mut Window, cx: &mut Context<Self>) {
        if self.command_palette_open {
            self.close_command_palette(cx);
            cx.notify();
        }
    }

    fn edit_task(&mut self, _: &EditTask, window: &mut Window, cx: &mut Context<Self>) {
        if self.workspace.is_none() {
            return;
        }
        let title = self.task_meta.title.clone();
        self.open_text_prompt(TextPromptKind::TaskTitle, &title, window, cx);
    }

    fn task_checklist_text(task: &photonix_workspace::TaskMeta) -> String {
        task.checklist
            .iter()
            .map(|item| {
                if item.done {
                    format!("[x] {}", item.text)
                } else {
                    format!("[ ] {}", item.text)
                }
            })
            .collect::<Vec<_>>()
            .join("\n")
    }

    fn parse_task_checklist(text: &str) -> Vec<photonix_workspace::CheckItem> {
        text.lines()
            .filter(|l| !l.trim().is_empty())
            .map(|line| {
                let done =
                    line.trim_start().starts_with("[x]") || line.trim_start().starts_with("[X]");
                let text = line
                    .trim_start()
                    .trim_start_matches("[x]")
                    .trim_start_matches("[X]")
                    .trim_start_matches("[ ]")
                    .trim()
                    .to_string();
                photonix_workspace::CheckItem { text, done }
            })
            .collect()
    }

    fn persist_task_meta(&mut self, cx: &mut Context<Self>) {
        if let Some(ws) = &self.workspace {
            let root = ws.root.clone();
            let task = self.task_meta.clone();
            let _ = photonix_workspace::save_task(&root, &task);
            cx.notify();
        }
    }

    fn toggle_task_item(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(ws) = &self.workspace else {
            return;
        };
        if let Some(item) = self.task_meta.checklist.get_mut(index) {
            item.done = !item.done;
            let root = ws.root.clone();
            let task = self.task_meta.clone();
            let _ = photonix_workspace::save_task(&root, &task);
            cx.notify();
        }
    }

    fn open_recent_workspace(
        &mut self,
        _: &OpenRecentWorkspace,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let user = load_user_settings();
        if let Some(root) = user.recent_workspaces.first() {
            let path = PathBuf::from(root);
            if path.exists() {
                self.request_open_path(path, cx);
            }
        }
        cx.notify();
    }

    fn open_recent_file(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        let user = load_user_settings();
        if let Some(path) = user.recent_files.first() {
            let p = PathBuf::from(path);
            if p.exists() {
                self.request_open_path(p, cx);
            }
        }
        cx.notify();
    }

    fn open_text_prompt(
        &mut self,
        kind: TextPromptKind,
        initial: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.text_prompt = Some(kind);
        self.text_prompt_input.update(cx, |input, cx| {
            input.placeholder = t(kind.title_key()).into();
            input.layout = if kind.multiline() {
                crate::inline_input::InlineInputLayout::Multiline { visible_lines: 8 }
            } else {
                crate::inline_input::InlineInputLayout::SingleLine
            };
            input.set_value(initial.to_string());
            cx.notify();
        });
        cx.focus_view(&self.text_prompt_input, window);
        cx.notify();
    }

    fn apply_prompt_value(
        &mut self,
        kind: TextPromptKind,
        value: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        match kind {
            TextPromptKind::ApiKey => {
                self.settings.set_pending_api_key(value);
            }
            TextPromptKind::AiModel => self.settings.set_model(value),
            TextPromptKind::AiBaseUrl => self.settings.set_base_url(value),
            TextPromptKind::AiTone => {
                self.settings.draft.ai.tone = value;
            }
            TextPromptKind::AiBanned => {
                self.settings.draft.ai.banned_words = value
                    .split([',', '，', ';', '；'])
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty())
                    .collect();
            }
            TextPromptKind::LocalAiUrl => {
                self.settings.edit_local_base_url(value);
            }
            TextPromptKind::LocalAiModel => {
                self.settings.edit_local_model(value);
            }
            TextPromptKind::CompletionModel => {
                self.settings.edit_completion_model(value);
                if self.settings.open {
                    self.settings.original.ai.completion_model =
                        self.settings.draft.ai.completion_model.clone();
                    if let Err(e) = self.settings.persist_draft_now() {
                        self.report_settings_save_error(e, cx);
                    } else {
                        self.update_ghost_completion(cx);
                    }
                }
            }
            TextPromptKind::CompletionBaseUrl => {
                self.settings.edit_completion_base_url(value);
                if self.settings.open {
                    self.settings.original.ai.completion_base_url =
                        self.settings.draft.ai.completion_base_url.clone();
                    if let Err(e) = self.settings.persist_draft_now() {
                        self.report_settings_save_error(e, cx);
                    } else {
                        self.update_ghost_completion(cx);
                    }
                }
            }
            TextPromptKind::Glossary => {
                if let Some(ws) = &self.workspace {
                    let terms = value
                        .lines()
                        .filter_map(|line| {
                            let (term, def) = line.split_once('=')?;
                            Some(photonix_workspace::GlossaryTerm {
                                term: term.trim().to_string(),
                                definition: def.trim().to_string(),
                            })
                        })
                        .collect();
                    let _ = photonix_workspace::save_glossary(
                        &ws.root,
                        &photonix_workspace::Glossary { terms },
                    );
                }
            }
            TextPromptKind::TaskTitle => {
                self.task_meta.title = value.trim().to_string();
                let checklist = Self::task_checklist_text(&self.task_meta);
                self.open_text_prompt(TextPromptKind::TaskChecklist, &checklist, window, cx);
                return true;
            }
            TextPromptKind::TaskChecklist => {
                self.task_meta.checklist = Self::parse_task_checklist(&value);
                self.persist_task_meta(cx);
            }
        }
        false
    }

    fn close_text_prompt(&mut self, cx: &mut Context<Self>) {
        self.text_prompt = None;
        self.text_prompt_input.update(cx, |input, cx| {
            input.clear();
            input.layout = crate::inline_input::InlineInputLayout::SingleLine;
            cx.notify();
        });
        cx.notify();
    }

    fn apply_text_prompt(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(kind) = self.text_prompt.take() else {
            return;
        };
        let value = self.text_prompt_input.read(cx).value.clone();
        let chained = self.apply_prompt_value(kind, value, window, cx);
        if chained {
            return;
        }
        self.text_prompt_input.update(cx, |input, cx| {
            input.clear();
            input.layout = crate::inline_input::InlineInputLayout::SingleLine;
            cx.notify();
        });
        cx.notify();
    }

    fn text_prompt_confirm(
        &mut self,
        _: &crate::actions::InlineInputConfirm,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.chat_context_picker.is_some() {
            self.confirm_selected_chat_context(window, cx);
        } else if self.text_prompt.is_some() {
            self.apply_text_prompt(window, cx);
        }
    }

    fn text_prompt_cancel(
        &mut self,
        _: &crate::actions::InlineInputCancel,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.chat_context_picker.is_some() {
            self.chat_context_picker = None;
            cx.focus_view(&self.chat_input, window);
            cx.notify();
        } else if self.text_prompt.is_some() {
            self.close_text_prompt(cx);
        }
    }

    fn cycle_eol_from_status(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let eol = self.editor.read(cx).buffer.meta().eol;
        if eol == photonix_core::Eol::Lf {
            self.normalize_eol_crlf(&NormalizeEolCrlf, window, cx);
        } else {
            self.normalize_eol_lf(&NormalizeEolLf, window, cx);
        }
    }

    fn edit_ai_tone(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let current = self.settings.draft.ai.tone.clone();
        self.open_text_prompt(TextPromptKind::AiTone, &current, window, cx);
    }

    fn edit_ai_banned(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let current = self.settings.draft.ai.banned_words.join(", ");
        self.open_text_prompt(TextPromptKind::AiBanned, &current, window, cx);
    }

    fn edit_local_ai_url(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let current = self.settings.draft.ai.local_base_url.clone();
        self.open_text_prompt(TextPromptKind::LocalAiUrl, &current, window, cx);
    }

    #[allow(dead_code)]
    fn edit_ai_model(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let current = self.settings.draft.ai.model.clone();
        self.open_text_prompt(TextPromptKind::AiModel, &current, window, cx);
    }

    fn edit_local_ai_model(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let current = self.settings.draft.ai.local_model.clone();
        self.open_text_prompt(TextPromptKind::LocalAiModel, &current, window, cx);
    }

    fn edit_default_encoding(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        if self.settings.open {
            self.settings.cycle_default_encoding();
        } else {
            let mut settings = load_user_settings();
            settings.editor.default_encoding =
                cycle_encoding_value(&settings.editor.default_encoding);
            if let Err(e) = save_user_settings(&settings) {
                self.report_settings_save_error(e, cx);
                return;
            }
        }
        cx.notify();
    }

    fn edit_glossary(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(ws) = &self.workspace else {
            return;
        };
        let glossary = photonix_workspace::load_glossary(&ws.root);
        let current = glossary
            .terms
            .iter()
            .map(|t| format!("{}={}", t.term, t.definition))
            .collect::<Vec<_>>()
            .join("\n");
        self.open_text_prompt(TextPromptKind::Glossary, &current, window, cx);
    }

    fn open_welcome_path(&mut self, path: PathBuf, is_workspace: bool, cx: &mut Context<Self>) {
        let _ = is_workspace;
        self.show_welcome = false;
        self.request_open_path(path, cx);
    }

    fn attach_external_file_drop(
        &mut self,
        element: gpui::Div,
        file_drop_tint: gpui::Hsla,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let cache = self.file_drop_paths_cache.clone();
        let cache_drag = cache.clone();
        let cache_drop = cache.clone();
        element
            .drag_over::<ExternalPaths>(move |style, paths, _, _| {
                *cache_drag.borrow_mut() = paths.paths().to_vec();
                style.bg(file_drop_tint)
            })
            .on_drop(
                cx.listener(move |this, paths: &ExternalPaths, _window, cx| {
                    let mut collected = paths.paths().to_vec();
                    if collected.is_empty() {
                        collected = cache_drop.borrow().clone();
                    }
                    cache_drop.borrow_mut().clear();
                    this.queue_dropped_paths(collected, cx);
                }),
            )
    }

    fn queue_dropped_paths(&mut self, paths: Vec<PathBuf>, cx: &mut Context<Self>) {
        if paths.is_empty() {
            return;
        }
        self.pending_dropped_paths.extend(paths);
        cx.notify();
    }

    fn process_pending_dropped_paths(&mut self, cx: &mut Context<Self>) {
        let paths = std::mem::take(&mut self.pending_dropped_paths);
        if paths.is_empty() {
            return;
        }

        let mut files = Vec::new();
        let mut workspace_dir = None;
        for path in paths {
            let path = std::fs::canonicalize(&path).unwrap_or(path);
            if !path.exists() {
                continue;
            }
            if path.is_dir() {
                if workspace_dir.is_none() {
                    workspace_dir = Some(path);
                }
            } else if path.is_file() {
                files.push(path);
            }
        }

        if let Some(dir) = workspace_dir {
            self.request_open_path(dir, cx);
            self.macro_rec.record("file.drop");
        } else if let Some(first_file) = files.into_iter().next() {
            self.request_open_path(first_file, cx);
            self.macro_rec.record("file.drop");
        }
    }

    fn toggle_sync_scroll(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        self.sync_scroll = !self.sync_scroll;
        self.mark_session_dirty(cx);
        cx.notify();
    }

    fn ai_document_summarize(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.host_gate_cloud_ai("ai.rewrite.cloud", cx) {
            return;
        }
        self.editor.update(cx, |ed, cx| {
            ed.ai_rewrite_with_instruction(photonix_i18n::t("ai.prompt.summarize"), window, cx);
        });
        cx.notify();
    }

    fn ai_document_translate(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        if !self.host_gate_cloud_ai("ai.rewrite.cloud", cx) {
            return;
        }
        let default_target = match photonix_i18n::current_locale() {
            photonix_i18n::Locale::ZhCn => "中文",
            photonix_i18n::Locale::ZhTw => "繁體中文",
            photonix_i18n::Locale::Ja => "日本語",
            photonix_i18n::Locale::Ko => "한국어",
            photonix_i18n::Locale::Fr => "Français",
            photonix_i18n::Locale::De => "Deutsch",
            photonix_i18n::Locale::Es => "Español",
            photonix_i18n::Locale::PtBr => "Português",
            photonix_i18n::Locale::Ru => "Русский",
            photonix_i18n::Locale::En => "English",
        };
        // Plan 三期 U2.4: input prompt off the UI thread (was a synchronous
        // process spawn that froze the frame loop). The rewrite itself needs
        // `Window`, so it is dispatched at next frame start.
        cx.spawn(async move |view, cx| {
            let target =
                crate::file_dialog::text_prompt_blocking("prompt.translate_target", default_target)
                    .await
                    .unwrap_or_else(|| default_target.into());
            let instruction =
                photonix_i18n::translate("ai.prompt.translate", &[("target", &target)])
                    .unwrap_or_else(|_| t("ai.prompt.translate").replace("{target}", &target));
            let _ = view.update(cx, |this, cx| {
                this.pending_ai_instruction = Some(instruction);
                cx.notify();
            });
        })
        .detach();
    }

    fn run_ai_structured(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(instruction) = ai_structured_instruction(id) {
            if !self.host_gate_cloud_ai("ai.rewrite.cloud", cx) {
                return;
            }
            self.editor.update(cx, |ed, cx| {
                ed.ai_rewrite_with_instruction(instruction, window, cx);
            });
        }
        cx.notify();
    }

    fn install_grammar_pack(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        let Ok(entries) = list_catalog_entries() else {
            return;
        };
        // Plan 三期 U2.4: numbered-choice prompt off the UI thread.
        let names: Vec<String> = entries.iter().map(|e| e.name.clone()).collect();
        let list_text = names
            .iter()
            .enumerate()
            .map(|(i, n)| format!("{}. {}", i + 1, n))
            .collect::<Vec<_>>()
            .join("\n");
        cx.spawn(async move |view, cx| {
            let answer =
                crate::file_dialog::text_prompt_blocking("command.grammar.install", &list_text)
                    .await;
            let _ = view.update(cx, |_this, cx| {
                if let Some(idx) = answer
                    .as_deref()
                    .and_then(|a| a.trim().parse::<usize>().ok())
                    .map(|n| n.saturating_sub(1))
                    .filter(|idx| *idx < entries.len())
                {
                    if let Some(dir) = user_config_dir() {
                        let id = entries[idx].id.clone();
                        let _ = install_from_catalog(&dir, &id);
                        load_custom_languages();
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn invoke_plugin_command(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        if id == "hello.format_json" {
            self.editor.update(cx, |ed, cx| {
                ed.format_json_selection(window, cx);
            });
            cx.notify();
            return;
        }
        let bridge = self.plugin_bridge.clone();
        let command_id = id.to_string();
        let show_hello = command_id == "hello.say";
        let log_id = command_id.clone();
        cx.spawn(async move |view, cx| {
            let result = bridge.invoke_async(&command_id).await;
            let _ = view.update(cx, |_view, cx| {
                match result {
                    Ok(()) if show_hello => {
                        rfd::MessageDialog::new()
                            .set_title(t("plugin.hello.title"))
                            .set_description(t("plugin.hello.body"))
                            .show();
                    }
                    Err(err) => {
                        photonix_logging::px_error!(
                            target: "plugin",
                            op = "plugin.invoke",
                            phase = "fail",
                            command_id = %log_id,
                            error = %err,
                            "plugin command failed"
                        );
                    }
                    _ => {}
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn reopen_encoding_from_status(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.documents.active().dirty {
            self.editor.update(cx, |ed, cx| {
                ed.reopen_encoding(&crate::actions::ReopenEncoding, window, cx);
            });
            cx.notify();
            return;
        }
        // Plan 三期 U2.4: dialog off the UI thread; actual save/reopen runs at
        // next frame start where `Window` is available.
        let title = t("dialog.unsaved.title");
        let body = t("dialog.reopen.unsaved_body");
        cx.spawn(async move |view, cx| {
            let choice = crate::file_dialog::yes_no_cancel_dialog(title, body).await;
            let _ = view.update(cx, |this, cx| match choice {
                rfd::MessageDialogResult::Yes => {
                    this.pending_window_action = Some(PendingWindowAction::SaveThenReopen);
                    cx.notify();
                }
                rfd::MessageDialogResult::No => {
                    this.pending_window_action = Some(PendingWindowAction::ReopenEncoding);
                    cx.notify();
                }
                _ => {}
            });
        })
        .detach();
    }

    fn jump_subtitle_entry(&mut self, index: usize, cx: &mut Context<Self>) {
        if let Some(line) = self.subtitle_panel.select_index(index) {
            self.editor.update(cx, |ed, cx| {
                ed.buffer.goto_line(line + 1);
                ed.on_buffer_changed();
                cx.notify();
            });
        }
        cx.notify();
    }

    fn insert_template(&mut self, id: &str, _: &mut Window, cx: &mut Context<Self>) {
        let template_id = id.strip_prefix("template.").unwrap_or(id);
        if let Some(body) = template_body(template_id) {
            self.sync_editor_to_doc(cx);
            self.documents.push(
                photonix_core::Buffer::from_text(body),
                template_label(template_id),
            );
            self.load_active_doc_into_editor(cx);
            self.macro_rec.record(id);
        }
        cx.notify();
    }

    fn overlay_owns_clipboard(&self, window: &Window, cx: &App) -> bool {
        if self.command_palette_open
            || self.search.dialog.open
            || self.unsaved_close_prompt
            || self.text_prompt.is_some()
            || self.settings.open
        {
            return true;
        }
        let focused = |entity: &Entity<crate::inline_input::InlineInput>| {
            entity.read(cx).focus_handle(cx).is_focused(window)
        };
        focused(&self.chat_input)
            || focused(&self.palette_input)
            || focused(&self.text_prompt_input)
            || focused(&self.file_tree_filter_input)
            || focused(&self.search.find_input)
            || focused(&self.search.replace_input)
    }

    fn dispatch_editor_clipboard(
        &mut self,
        action_id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.overlay_owns_clipboard(window, cx) {
            return;
        }
        if self.active_md_center_preview(cx) {
            if action_id == "edit.copy" {
                self.center_preview.update(cx, |p, cx| {
                    p.copy_selection_to_clipboard(cx);
                });
                return;
            }
            if action_id == "edit.cut" || action_id == "edit.paste" {
                return;
            }
        }
        cx.focus_view(&self.editor, window);
        self.editor.update(cx, |ed, cx| match action_id {
            "edit.cut" => ed.cut(&Cut, window, cx),
            "edit.copy" => ed.copy(&Copy, window, cx),
            "edit.paste" => ed.paste(&Paste, window, cx),
            _ => {}
        });
    }

    fn cut(&mut self, _: &Cut, window: &mut Window, cx: &mut Context<Self>) {
        self.dispatch_editor_clipboard("edit.cut", window, cx);
    }

    fn copy(&mut self, _: &Copy, window: &mut Window, cx: &mut Context<Self>) {
        self.dispatch_editor_clipboard("edit.copy", window, cx);
    }

    fn paste(&mut self, _: &Paste, window: &mut Window, cx: &mut Context<Self>) {
        self.dispatch_editor_clipboard("edit.paste", window, cx);
    }

    fn select_all(&mut self, _: &SelectAll, window: &mut Window, cx: &mut Context<Self>) {
        if self.overlay_owns_clipboard(window, cx) {
            return;
        }
        if self.active_md_center_preview(cx) {
            self.center_preview.update(cx, |p, cx| {
                p.select_all_text(cx);
            });
            return;
        }
        cx.focus_view(&self.editor, window);
        self.editor.update(cx, |ed, cx| {
            ed.select_all(&SelectAll, window, cx);
        });
    }

    fn dispatch_command(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        photonix_logging::px_debug!(target: "app", op = "app.dispatch", phase = "ok", command = id, "command dispatch");
        match id {
            "file.new" => self.new_file(&NewFile, window, cx),
            "file.open" => self.request_open_file(cx),
            "file.open_folder" => self.request_open_folder(cx),
            "file.save" => self.save_file(&SaveFile, window, cx),
            "file.save_all" => self.save_all(&SaveAll, window, cx),
            "workspace.add_root" => self.add_workspace_root(window, cx),
            "workspace.recent" => self.open_recent_workspace(&OpenRecentWorkspace, window, cx),
            "find.project" => self.open_search_dialog(SearchTab::FindInProject, window, cx),
            "find.mark" => self.open_search_dialog(SearchTab::Mark, window, cx),
            "find.replace" => self.open_search_dialog(SearchTab::Replace, window, cx),
            "find.toggle" => self.open_search_dialog(SearchTab::Find, window, cx),
            "theme.toggle" => self.toggle_theme(&ToggleTheme, window, cx),
            "locale.toggle" => self.toggle_language(&ToggleLanguage, window, cx),
            "ai.rewrite" => self.ai_rewrite(&AiRewrite, window, cx),
            "ai.document.summarize" => self.ai_document_summarize(window, cx),
            "ai.document.translate" => self.ai_document_translate(window, cx),
            "logs.export" => self.export_logs(&ExportLogs, window, cx),
            "settings.open" => self.toggle_settings(&ToggleSettings, window, cx),
            "focus.toggle" => self.toggle_focus(&ToggleFocusMode, window, cx),
            "toggle.preview" => self.toggle_preview(&TogglePreview, window, cx),
            "recent.files" => self.open_recent_file(window, cx),
            "split.toggle" => self.toggle_split(&ToggleSplit, window, cx),
            "sync_scroll.toggle" => self.toggle_sync_scroll(window, cx),
            "work_mode.create" => self.set_work_mode_create(&SetWorkModeCreate, window, cx),
            "work_mode.craft" => self.set_work_mode_craft(&SetWorkModeCraft, window, cx),
            "macro.record" => self.macro_record_toggle(&MacroRecordToggle, window, cx),
            "macro.play" => self.macro_play(&MacroPlay, window, cx),
            id if id.starts_with("template.") => self.insert_template(id, window, cx),
            id if matches!(
                id,
                "find.toggle"
                    | "goto.line"
                    | "line.duplicate"
                    | "line.move_up"
                    | "line.move_down"
                    | "line.merge"
                    | "line.split"
                    | "mark.toggle"
                    | "view.indent"
                    | "column.insert"
                    | "tail.toggle"
                    | "modified.next"
                    | "modified.prev"
                    | "toggle.comment"
                    | "select.between_brackets"
                    | "file.reopen_encoding"
                    | "ghost.accept"
                    | "ghost.accept_word"
                    | "ghost.accept_line"
                    | "ghost.trigger"
                    | "ghost.prompt"
            ) =>
            {
                self.editor
                    .update(cx, |ed, cx| ed.run_palette_action(id, window, cx));
            }
            "view.whitespace" => self.toggle_editor_whitespace(cx),
            "settings.ai.tone" => self.edit_ai_tone(window, cx),
            "settings.ai.banned" => self.edit_ai_banned(window, cx),
            "settings.ai.local.url" => self.edit_local_ai_url(window, cx),
            "settings.ai.local.model" => self.edit_local_ai_model(window, cx),
            "settings.editor.encoding" => self.edit_default_encoding(window, cx),
            "settings.glossary" => self.edit_glossary(window, cx),
            "task.edit" => self.edit_task(&EditTask, window, cx),
            "chat.toggle" => self.toggle_chat(&ToggleChat, window, cx),
            "settings.ai.ghost.toggle" => {
                self.toggle_ghost_completion(&ToggleGhostCompletion, window, cx)
            }
            "ghost.trigger" => self.trigger_ghost_completion(&TriggerGhostCompletion, window, cx),
            "ghost.prompt" => self.trigger_ghost_prompt(&TriggerGhostPrompt, window, cx),
            "chat.agent.toggle" => self.chat_agent_toggle_action(&ChatAgentToggle, window, cx),
            "agent.cancel" => self.agent_cancel_action(&AgentCancel, window, cx),
            "export.pdf" => self.export_pdf(&ExportPdf, window, cx),
            "pdf.export_markdown" => self.trigger_pdf_export_markdown(cx),
            "pdf.extract_text" => self.trigger_pdf_extract_text(cx),
            "export.html" => self.export_html(&ExportHtml, window, cx),
            "grammar.install" => self.install_grammar_pack(window, cx),
            "window.pin" => self.toggle_pin_window(&TogglePinWindow, window, cx),
            "lsp.hover" => self.lsp_hover(&LspHover, window, cx),
            "lsp.goto_definition" => self.lsp_goto_definition(&LspGotoDefinition, window, cx),
            "lsp.goto_declaration" => self.lsp_goto_declaration(&LspGotoDeclaration, window, cx),
            "lsp.goto_type_definition" => self.lsp_goto_type_definition(&LspGotoTypeDefinition, window, cx),
            "lsp.goto_implementation" => self.lsp_goto_implementation(&LspGotoImplementation, window, cx),
            "lsp.find_references" => self.lsp_find_references(&LspFindReferences, window, cx),
            "workspace.symbols" => self.open_workspace_symbols(&OpenWorkspaceSymbols, window, cx),
            "nav.back" => self.navigate_back(&NavigateBack, window, cx),
            "nav.forward" => self.navigate_forward(&NavigateForward, window, cx),
            "lsp.format" => self.lsp_format_document(&LspFormatDocument, window, cx),
            id if self.plugin_bridge.has_command(id) => self.invoke_plugin_command(id, window, cx),
            "subtitle.merge" => self.merge_subtitle_entry(window, cx),
            "subtitle.split" => self.split_subtitle_entry(window, cx),
            "subtitle.shift_time" => self.shift_subtitle_time(window, cx),
            id if id.starts_with("ai.") && ai_structured_instruction(id).is_some() => {
                self.run_ai_structured(id, window, cx);
            }
            "edit.cut" => self.dispatch_editor_clipboard("edit.cut", window, cx),
            "edit.copy" => self.dispatch_editor_clipboard("edit.copy", window, cx),
            "edit.paste" => self.dispatch_editor_clipboard("edit.paste", window, cx),
            "edit.select_all" => self.select_all(&SelectAll, window, cx),
            "bookmark.copy" => {
                self.editor.update(cx, |ed, cx| {
                    ed.copy_bookmark_lines(&CopyBookmarkLines, window, cx);
                });
            }
            "bookmark.cut" => {
                self.editor.update(cx, |ed, cx| {
                    ed.cut_bookmark_lines(&CutBookmarkLines, window, cx);
                });
            }
            "bookmark.delete" => {
                self.editor.update(cx, |ed, cx| {
                    ed.delete_bookmark_lines_action(&DeleteBookmarkLines, window, cx);
                });
            }
            "about" => self.open_about_dialog(cx),
            "check.updates" => {
                self.pending_window_action = Some(PendingWindowAction::CheckForUpdates);
                cx.notify();
            }
            _ => {}
        }
        self.macro_rec.record(id);
    }

    fn toggle_split(&mut self, _: &ToggleSplit, window: &mut Window, cx: &mut Context<Self>) {
        self.split_view = !self.split_view;
        if !self.split_view {
            self.editor_secondary = None;
            self.last_secondary_version = 0;
        } else if self.documents.has_documents() {
            self.ensure_secondary_editor(cx);
        }
        cx.notify();
        cx.focus_view(&self.editor, window);
    }

    fn set_work_mode_create(
        &mut self,
        _: &SetWorkModeCreate,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.work_mode = WorkMode::Create;
        cx.notify();
    }

    fn set_work_mode_craft(
        &mut self,
        _: &SetWorkModeCraft,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.work_mode = WorkMode::Craft;
        self.lsp_panel.open = true;
        if self.workspace.is_some() {
            self.start_lsp_workspace_async(cx);
        }
        self.select_sidebar_tab(SidebarTab::Diagnostics, cx);
    }

    fn complete_first_run(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let mut user = load_user_settings();
        user.first_run_complete = true;
        user.locale = self.welcome_draft_locale.clone();
        user.appearance = self.welcome_draft_appearance.clone();
        user.ai.enabled = self.welcome_draft_ai;
        user.theme = match user.appearance.as_str() {
            "light" => "photonix-light".into(),
            "dark" => "photonix-dark".into(),
            "high-contrast" => "photonix-high-contrast".into(),
            _ => user.theme.clone(),
        };
        persist_user_settings(&user);
        photonix_i18n::init_from_setting(&user.locale);
        set_appearance_mode(&user.appearance);
        let _ = crate::ui::UiManager::apply_from_settings_fanout(&user, true);
        self.show_welcome = false;
        self.after_appearance_change(Some(window), cx);
        self.update_ghost_completion(cx);
        cx.notify();
    }

    fn toggle_focus(&mut self, _: &ToggleFocusMode, _: &mut Window, cx: &mut Context<Self>) {
        self.focus_mode = !self.focus_mode;
        self.sync_minimap_for_chat(cx);
        cx.notify();
    }

    fn select_tab(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        if index == self.documents.active_index() {
            if self.active_md_center_preview(cx) {
                cx.focus_view(&self.center_preview, window);
            } else {
                cx.focus_view(&self.editor, window);
            }
            return;
        }
        self.sync_editor_to_doc(cx);
        self.documents.set_active(index);
        self.ensure_tab_visible_in_strip(index);
        self.load_active_doc_into_editor(cx);
        self.mark_session_dirty(cx);
        if !self.active_md_center_preview(cx) {
            cx.focus_view(&self.editor, window);
        } else {
            cx.focus_view(&self.center_preview, window);
        }
        self.sync_tab_strip_chrome(cx);
        self.sync_file_tree_chrome(cx);
        self.sync_status_bar_chrome(cx);
        cx.notify();
    }

    fn next_tab(&mut self, _: &NextTab, window: &mut Window, cx: &mut Context<Self>) {
        let n = self.documents.len().max(1);
        let next = (self.documents.active_index() + 1) % n;
        self.select_tab(next, window, cx);
    }

    fn export_html(&mut self, _: &ExportHtml, _: &mut Window, cx: &mut Context<Self>) {
        let buffer = self.editor.read(cx).buffer.shared_read_snapshot();
        let md = match crate::editor::materialize_for_export(&buffer) {
            Ok(md) => md,
            Err(err) => {
                photonix_logging::px_warn!(
                    target: "app",
                    op = "export.html",
                    phase = "skip",
                    bytes = err.bytes,
                    cap = err.cap,
                    reason = "too_large",
                    "html export skipped: document too large"
                );
                self.editor.update(cx, |editor, cx| {
                    editor.status = t("export.too_large").into();
                    cx.notify();
                });
                return;
            }
        };
        cx.spawn(async move |view, cx| {
            let html: Result<String, String> =
                crate::async_util::run_blocking(move || Ok(crate::export::markdown_to_html(&md)))
                    .await;
            if let Ok(html) = html {
                if let Some(path) = crate::async_util::run_blocking(|| {
                    rfd::FileDialog::new()
                        .set_file_name("export.html")
                        .save_file()
                })
                .await
                {
                    match std::fs::write(&path, html) {
                        Ok(()) => {
                            photonix_logging::px_info!(
                                target: "app",
                                op = "export.html",
                                phase = "ok",
                                path = %path.display(),
                                "html exported"
                            );
                        }
                        Err(err) => {
                            photonix_logging::px_error!(
                                target: "app",
                                op = "export.html",
                                phase = "fail",
                                path = %path.display(),
                                error = %err,
                                "html save failed"
                            );
                        }
                    }
                }
            }
            let _ = view.update(cx, |_, cx| cx.notify());
        })
        .detach();
        cx.notify();
    }

    fn export_pdf(&mut self, _: &ExportPdf, _: &mut Window, cx: &mut Context<Self>) {
        if !self.host_gate_feature("export.advanced", cx) {
            return;
        }
        // Plan 三期 U2.4: confirm dialog off the UI thread.
        let title = t("dialog.export.pdf_confirm");
        let body = t("dialog.export.pdf_body");
        cx.spawn(async move |view, cx| {
            if !crate::file_dialog::confirm_dialog(title, body).await {
                return;
            }
            let prepared = view.update(cx, |this, cx| {
                let buffer = this.editor.read(cx).buffer.shared_read_snapshot();
                crate::editor::materialize_for_export(&buffer)
            });
            let Ok(md) = prepared else {
                return;
            };
            let md = match md {
                Ok(md) => md,
                Err(err) => {
                    photonix_logging::px_warn!(
                        target: "app",
                        op = "export.pdf",
                        phase = "skip",
                        bytes = err.bytes,
                        cap = err.cap,
                        reason = "too_large",
                        "pdf export skipped: document too large"
                    );
                    let _ = view.update(cx, |this, cx| {
                        this.editor.update(cx, |editor, cx| {
                            editor.status = t("export.too_large").into();
                            cx.notify();
                        });
                    });
                    return;
                }
            };
            let export_result =
                crate::async_util::run_blocking(move || {
                    crate::pdf_export::export_markdown_to_pdf(&md)
                })
                .await;
            match export_result {
                Ok(temp_path) => {
                    if let Some(dest) = crate::file_dialog::save_file_named("export.pdf").await {
                        match std::fs::copy(&temp_path, &dest) {
                            Ok(_) => {
                                photonix_logging::px_info!(
                                    target: "app",
                                    op = "export.pdf",
                                    phase = "ok",
                                    path = %dest.display(),
                                    "pdf exported"
                                );
                            }
                            Err(err) => photonix_logging::px_error!(target: "app", op = "export.pdf", phase = "fail", error = %err, "pdf save failed"),
                        }
                    }
                }
                Err(err) => photonix_logging::px_error!(target: "app", op = "export.pdf", phase = "fail", error = %err, "pdf export failed"),
            }
            let _ = view.update(cx, |_, cx| cx.notify());
        })
        .detach();
    }

    fn trigger_pdf_export_markdown(&mut self, cx: &mut Context<Self>) {
        if let Some(pdf) = &self.pdf_view {
            pdf.update(cx, |v, cx| v.trigger_export_markdown(cx));
        }
    }

    fn trigger_pdf_extract_text(&mut self, cx: &mut Context<Self>) {
        if let Some(pdf) = &self.pdf_view {
            pdf.update(cx, |v, cx| v.trigger_extract_text(cx));
        }
    }

    fn add_workspace_root(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        if self.workspace.is_none()
            || self
                .workspace
                .as_ref()
                .is_some_and(|ws| ws.extra_roots.len() >= 2)
        {
            return;
        }
        // Plan 三期 U2.4: folder picker off the UI thread (was a synchronous
        // rfd call that froze the frame loop).
        cx.spawn(async move |view, cx| {
            let dir = crate::file_dialog::pick_folder().await;
            let _ = view.update(cx, |this, cx| {
                let Some(dir) = dir else {
                    return;
                };
                let Some(ws) = this.workspace.as_mut() else {
                    return;
                };
                if ws.contains(&dir) {
                    return;
                }
                ws.extra_roots.push(dir);
                this.refresh_file_tree(cx);
                this.mark_session_dirty(cx);
                cx.notify();
            });
        })
        .detach();
    }

    fn merge_subtitle_entry(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        if self.editor.read(cx).gate_ctx().skips_outline_subtitle() {
            return;
        }
        self.refresh_subtitle_panel_from_editor(cx);
        let tx = {
            let ed = self.editor.read(cx);
            crate::subtitle_panel::SubtitlePanel::merge_selected_transaction(
                &ed.buffer,
                &self.subtitle_panel,
            )
        };
        if let Some(tx) = tx {
            self.apply_subtitle_transaction(tx, cx);
        }
        cx.notify();
    }

    fn split_subtitle_entry(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        if self.editor.read(cx).gate_ctx().skips_outline_subtitle() {
            return;
        }
        self.refresh_subtitle_panel_from_editor(cx);
        let tx = {
            let ed = self.editor.read(cx);
            crate::subtitle_panel::SubtitlePanel::split_selected_transaction(
                &ed.buffer,
                &self.subtitle_panel,
            )
        };
        if let Some(tx) = tx {
            self.apply_subtitle_transaction(tx, cx);
        }
        cx.notify();
    }

    fn shift_subtitle_time(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        if self.editor.read(cx).gate_ctx().skips_outline_subtitle() {
            return;
        }
        self.refresh_subtitle_panel_from_editor(cx);
        // Plan 三期 U2.4: input prompt off the UI thread.
        cx.spawn(async move |view, cx| {
            let delta = crate::file_dialog::text_prompt_blocking("subtitle.shift.prompt", "500")
                .await
                .and_then(|s| s.trim().parse::<i64>().ok())
                .unwrap_or(500);
            let _ = view.update(cx, |this, cx| {
                this.refresh_subtitle_panel_from_editor(cx);
                let tx = {
                    let ed = this.editor.read(cx);
                    crate::subtitle_panel::SubtitlePanel::shift_selected_time_transaction(
                        &ed.buffer,
                        &this.subtitle_panel,
                        delta,
                    )
                };
                if let Some(tx) = tx {
                    this.apply_subtitle_transaction(tx, cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn refresh_subtitle_panel_from_editor(&mut self, cx: &Context<Self>) {
        let editor_ref = self.editor.read(cx);
        let buffer = &editor_ref.buffer;
        let language = buffer.meta().language;
        let line_count = buffer.line_count();
        let gate = editor_ref.gate_ctx();
        if gate.skips_outline_subtitle() {
            return;
        }
        let viewport_only = line_count >= editor_ref.large_file_viewport_threshold();
        self.subtitle_panel.reset_buffer();
        let (start, end) = if viewport_only {
            let visible = editor_ref.visible_line_range();
            (
                visible.start.saturating_sub(OUTLINE_VIEWPORT_OVERSCAN),
                (visible.end + OUTLINE_VIEWPORT_OVERSCAN).min(line_count),
            )
        } else {
            (0, line_count)
        };
        let mut chunk = String::new();
        crate::editor::buffer_search::for_each_line_chunk(buffer, start, end, |part| {
            chunk.push_str(part);
        });
        if !chunk.is_empty() || start == 0 {
            self.subtitle_panel.append_from_buffer(&chunk, language);
        }
        self.subtitle_cache_version = buffer.version();
        self.subtitle_cache_language = language;
    }

    fn apply_subtitle_transaction(
        &mut self,
        tx: photonix_core::Transaction,
        cx: &mut Context<Self>,
    ) {
        self.editor.update(cx, |ed, cx| {
            if ed.buffer.apply(tx).is_ok() {
                ed.on_buffer_changed();
                ed.emit_buffer_edit(cx);
            }
        });
        self.refresh_subtitle_panel_from_editor(cx);
    }

    fn toggle_chat(&mut self, _: &ToggleChat, window: &mut Window, cx: &mut Context<Self>) {
        self.chat_visible = !self.chat_visible;
        if self.chat_visible {
            cx.focus_view(&self.chat_input, window);
        } else {
            self.chat_mode_menu_open = false;
        }
        self.sync_minimap_for_chat(cx);
        self.mark_session_dirty(cx);
        cx.notify();
    }

    fn ai_panel_is_open(&self) -> bool {
        self.chat_visible && !self.focus_mode
    }

    fn sync_minimap_for_chat(&mut self, cx: &mut Context<Self>) {
        let show = !self.ai_panel_is_open();
        self.editor.update(cx, |ed, cx| {
            ed.set_minimap_visible(show);
            cx.notify();
        });
        if let Some(sec) = &self.editor_secondary {
            sec.update(cx, |ed, cx| {
                ed.set_minimap_visible(show);
                cx.notify();
            });
        }
    }

    fn panel_resize_start(
        &mut self,
        edge: PanelResizeDrag,
        event: &MouseDownEvent,
        cx: &mut Context<Self>,
    ) {
        if event.button != MouseButton::Left {
            return;
        }
        self.panel_resize_drag = Some(edge);
        self.panel_resize_origin_x = f32::from(event.position.x);
        self.panel_resize_origin_y = f32::from(event.position.y);
        self.panel_resize_origin_width = match edge {
            PanelResizeDrag::Sidebar => self.sidebar_panel_width,
            PanelResizeDrag::Chat => self.chat_panel_width,
            PanelResizeDrag::Bottom => self.bottom_panel_height,
            PanelResizeDrag::Split => self.split_ratio * 1000.,
        };
        cx.notify();
    }

    fn panel_resize_move(&mut self, event: &MouseMoveEvent, cx: &mut Context<Self>) {
        let Some(edge) = self.panel_resize_drag else {
            return;
        };
        let delta = f32::from(event.position.x) - self.panel_resize_origin_x;
        match edge {
            PanelResizeDrag::Sidebar => {
                self.sidebar_panel_width = (self.panel_resize_origin_width + delta)
                    .clamp(SIDEBAR_PANEL_MIN_WIDTH, SIDEBAR_PANEL_MAX_WIDTH);
            }
            PanelResizeDrag::Chat => {
                // Chat panel is on the right — dragging the left edge right narrows it.
                // Width-only chrome sync keeps each mouse-move frame O(1)
                // (plan 三期 U3.1/U3.2: no message-history deep copies here).
                self.chat_panel_width = (self.panel_resize_origin_width - delta)
                    .clamp(CHAT_PANEL_MIN_WIDTH, CHAT_PANEL_MAX_WIDTH);
                self.sync_chat_widths_chrome(cx);
            }
            PanelResizeDrag::Bottom => {
                let dy = self.panel_resize_origin_y - f32::from(event.position.y);
                self.bottom_panel_height = (self.panel_resize_origin_width + dy)
                    .clamp(BOTTOM_PANEL_MIN_HEIGHT, BOTTOM_PANEL_MAX_HEIGHT);
            }
            PanelResizeDrag::Split => {
                let delta = f32::from(event.position.x) - self.panel_resize_origin_x;
                let win_w = self.window_state.width.max(400.);
                let origin_ratio = self.panel_resize_origin_width / 1000.;
                self.split_ratio = (origin_ratio + delta / win_w).clamp(0.2, 0.8);
            }
        }
        crate::perf_counters::count_ui_interaction();
        cx.notify();
    }

    fn panel_resize_end(&mut self, _: &MouseUpEvent, cx: &mut Context<Self>) {
        if self.panel_resize_drag.take().is_some() {
            self.sync_chat_messages_chrome(cx);
            self.mark_session_dirty(cx);
            cx.notify();
        }
    }

    fn send_chat_message_action(
        &mut self,
        _: &ChatSend,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.send_chat_message(window, cx);
    }

    fn send_chat_message(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.chat_panel.busy {
            return;
        }
        if self.chat_input.read(cx).ime_composing() {
            return;
        }
        let quotes = std::mem::take(&mut self.chat_quotes);
        let text = self.chat_input.read(cx).value.trim().to_string();
        if text.is_empty() && quotes.is_empty() {
            return;
        }
        let send = if quotes.is_empty() {
            text.clone()
        } else {
            ChatPanel::format_quotes_for_model(&quotes, &text)
        };
        let chips: Vec<crate::chat_panel::ChatQuoteChip> =
            quotes.iter().map(|q| q.to_chip()).collect();
        self.sync_agent_ctx();
        if self.agent_ctx.is_none() {
            let user = load_user_settings();
            let ws = self.workspace.clone().unwrap_or_else(|| {
                photonix_workspace::Workspace::open(
                    std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")),
                )
            });
            if self.workspace.is_none() {
                self.workspace = Some(ws.clone());
            }
            self.agent_ctx = Some(Arc::new(AgentChatContext::new(ws, user)));
        }
        let feature = "ai.chat.cloud";
        if !self.host_gate_cloud_ai(feature, cx) {
            self.chat_quotes = quotes;
            return;
        }
        self.chat_panel.push_user_message(
            text.clone(),
            if quotes.is_empty() {
                None
            } else {
                Some(send.clone())
            },
            chips,
        );
        self.chat_input.update(cx, |input, cx| {
            input.clear();
            cx.notify();
        });
        let stream_idx = self.chat_panel.begin_assistant_message();
        self.chat_panel.busy = true;
        self.sync_chat_messages_chrome(cx);
        // A newly sent message always brings the user back to the live edge,
        // even if they were reading older output before sending.
        self.chat_scroll.scroll_to_bottom();
        let cancel = Arc::new(AtomicBool::new(false));
        self.chat_cancel = Some(cancel.clone());
        cx.notify();

        self.spawn_agent_chat_turn(send, stream_idx, cancel, window, cx);
    }

    fn spawn_agent_chat_turn(
        &mut self,
        text: String,
        stream_idx: usize,
        cancel: Arc<AtomicBool>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.agent_touched_files.clear();
        let active = self.active_editor_snapshot_for_agent(cx);
        let open_files = self.collect_open_file_paths(cx);
        self.sync_agent_ctx();
        let workspace = if let Some(ws) = &self.workspace {
            ws.clone()
        } else if let Some(ctx) = &self.agent_ctx {
            ctx.workspace.clone()
        } else {
            let ws = photonix_workspace::Workspace::open(
                std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")),
            );
            self.workspace = Some(ws.clone());
            ws
        };
        if self.agent_ctx.is_none() {
            let user = load_user_settings();
            let ctx = AgentChatContext::new(workspace.clone(), user);
            self.agent_ctx = Some(Arc::new(ctx));
        }
        if let Some(ctx) = self.agent_ctx.as_mut().and_then(Arc::get_mut) {
            ctx.workspace = workspace.clone();
            ctx.open_files = open_files.clone();
            ctx.refresh_provider();
            ctx.reload_skills();
        }
        if let Some(ctx) = self.agent_ctx.as_ref() {
            if let Ok(mut bridge) = ctx.doc_bridge.lock() {
                bridge.clear();
                let loaded_idx = if self.loaded_doc_idx != UNLOADED_DOC_IDX {
                    Some(self.loaded_doc_idx)
                } else {
                    None
                };
                if let Ok(mut live) = ctx.live_docs.lock() {
                    live.refresh(&self.documents, loaded_idx, &self.editor.read(cx).buffer);
                }
                bridge.snapshot_open_docs(
                    &self.documents,
                    loaded_idx,
                    active.as_ref().map(|(p, t)| (p.as_path(), t.as_str())),
                );
            }
        }
        let agent_ctx = self.agent_ctx.as_ref().unwrap().clone();
        let workspace_for_turn = workspace.clone();
        let open_files_for_turn = open_files;
        let active_doc_for_turn = active
            .as_ref()
            .map(|(p, _)| p.display().to_string().replace('\\', "/"));
        let (perm_req_tx, perm_req_rx) = std::sync::mpsc::sync_channel::<(
            PermissionRequest,
            std::sync::mpsc::SyncSender<PermissionReply>,
        )>(0);
        cx.spawn(async move |view, cx| {
            let (result_tx, result_rx) = std::sync::mpsc::sync_channel(1);
            let (ui_tx, ui_rx) = std::sync::mpsc::channel::<AgentUiEvent>();
            let perm_tx = perm_req_tx.clone();
            let cancel_agent = cancel.clone();
            crate::async_util::spawn(async move {
                let ask =
                    move |req: PermissionRequest| -> Result<PermissionDecision, PermissionError> {
                        let (reply_tx, reply_rx) = std::sync::mpsc::sync_channel(1);
                        perm_tx
                            .send((req, reply_tx))
                            .map_err(|_| PermissionError::Rejected)?;
                        match reply_rx.recv_timeout(std::time::Duration::from_secs(600)) {
                            Ok(PermissionReply::Once) => Ok(PermissionDecision::Once),
                            Ok(PermissionReply::Always) => Ok(PermissionDecision::Always),
                            Ok(PermissionReply::Reject) => Err(PermissionError::Rejected),
                            Err(_) => Err(PermissionError::Rejected),
                        }
                    };
                let result = run_agent_chat(
                    &agent_ctx,
                    &workspace_for_turn,
                    &open_files_for_turn,
                    active_doc_for_turn,
                    text,
                    &cancel_agent,
                    |ev| {
                        let _ = ui_tx.send(ev);
                    },
                    &ask,
                )
                .await;
                let _ = result_tx.send(result);
            });

            let cancel_watch = cancel.clone();
            let mut last_spinner_tick = std::time::Instant::now();
            loop {
                while let Ok(ev) = ui_rx.try_recv() {
                    let _ = view.update(cx, |root, cx| {
                        match ev {
                            AgentUiEvent::TextDelta { text } => {
                                // Agent providers stream deltas; grow the bubble
                                // instead of replacing it with the latest chunk.
                                root.chat_panel.append_assistant(stream_idx, &text);
                            }
                            AgentUiEvent::ThinkingDelta { text } => {
                                root.chat_panel.append_thinking(stream_idx, &text);
                            }
                            AgentUiEvent::ThinkingComplete => {
                                root.chat_panel.finish_thinking(stream_idx);
                            }
                            AgentUiEvent::ToolStart { id, name, args } => {
                                root.chat_panel
                                    .tool_card_start(stream_idx, &id, &name, &args);
                            }
                            AgentUiEvent::ToolEnd {
                                id,
                                title,
                                output,
                                ok,
                            } => {
                                root.chat_panel
                                    .tool_card_end(stream_idx, &id, &title, &output, ok);
                                root.apply_agent_pending_edits(cx);
                            }
                            AgentUiEvent::FileTouched { path } => {
                                if !root.agent_touched_files.contains(&path) {
                                    root.agent_touched_files.push(path);
                                }
                            }
                            AgentUiEvent::Done { text, file_diffs } => {
                                root.chat_panel.finish_thinking(stream_idx);
                                if !text.is_empty() {
                                    root.chat_panel.ensure_assistant_final_text(stream_idx, &text);
                                }
                                root.chat_panel.set_turn_file_reviews(stream_idx, file_diffs);
                            }
                            AgentUiEvent::Error { message } => {
                                if root
                                    .chat_panel
                                    .messages
                                    .get(stream_idx)
                                    .is_some_and(|m| m.content.is_empty())
                                {
                                    root.chat_panel.set_assistant_error(stream_idx, &message);
                                } else {
                                    root.chat_panel.append_assistant_note(stream_idx, &message);
                                }
                            }
                        }
                        root.sync_chat_messages_chrome(cx);
                        root.sync_status_bar_chrome(cx);
                    });
                }
                while let Ok((req, reply_tx)) = perm_req_rx.try_recv() {
                    let diff = req
                        .metadata
                        .get("diff")
                        .and_then(|v| v.as_str())
                        .map(String::from);
                    let _ = view.update(cx, |root, cx| {
                        root.permission_prompt = Some(PermissionPromptState {
                            request: req,
                            diff_preview: diff,
                            reply_tx,
                        });
                        cx.notify();
                    });
                }
                if last_spinner_tick.elapsed() >= std::time::Duration::from_millis(80) {
                    last_spinner_tick = std::time::Instant::now();
                    let _ = view.update(cx, |root, cx| {
                        if root.chat_panel.busy {
                            root.chat_spinner_frame = root.chat_spinner_frame.wrapping_add(1);
                            cx.notify();
                        }
                    });
                }
                match result_rx.try_recv() {
                    Ok(result) => {
                        let _ = view.update(cx, |root, cx| {
                            root.apply_agent_post_turn(cx);
                            if let Some(ctx) = root.agent_ctx.as_ref() {
                                ctx.persist_permissions();
                                ctx.persist_session();
                            }
                            root.chat_panel.busy = false;
                            root.chat_spinner_frame = 0;
                            root.chat_cancel = None;
                            match result {
                                Ok(reply) => {
                                    root.chat_panel.ensure_assistant_final_text(stream_idx, &reply);
                                }
                                Err(photonix_ai::AiError::Cancelled) => {
                                    let note = t("status.ai_cancelled");
                                    root.chat_panel.note_or_set_assistant(stream_idx, &note);
                                }
                                Err(err) => {
                                    // Keep streamed prose and tool cards; the agent
                                    // loop already emitted an Error note for them.
                                    if root
                                        .chat_panel
                                        .messages
                                        .get(stream_idx)
                                        .is_some_and(|m| m.content.is_empty())
                                    {
                                        root.chat_panel.set_assistant_error(
                                            stream_idx,
                                            &crate::ai_config::format_ai_error(&err),
                                        );
                                    }
                                }
                            }
                            root.sync_chat_messages_chrome(cx);
                            root.sync_status_bar_chrome(cx);
                            cx.notify();
                        });
                        break;
                    }
                    Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                        let _ = view.update(cx, |root, cx| {
                            root.apply_agent_post_turn(cx);
                            if let Some(ctx) = root.agent_ctx.as_ref() {
                                ctx.persist_permissions();
                                ctx.persist_session();
                            }
                            root.chat_panel.busy = false;
                            root.chat_spinner_frame = 0;
                            root.chat_cancel = None;
                            if root
                                .chat_panel
                                .messages
                                .get(stream_idx)
                                .is_some_and(|m| m.content.is_empty())
                            {
                                root.chat_panel.set_assistant_error(
                                    stream_idx,
                                    "Request terminated unexpectedly.",
                                );
                            }
                            root.sync_chat_messages_chrome(cx);
                            root.sync_status_bar_chrome(cx);
                            cx.notify();
                        });
                        break;
                    }
                    Err(std::sync::mpsc::TryRecvError::Empty) => {}
                }
                if cancel_watch.load(Ordering::Relaxed) {
                    let _ = view.update(cx, |root, cx| {
                        if root.chat_panel.busy {
                            root.chat_panel.busy = false;
                            root.chat_spinner_frame = 0;
                            root.chat_cancel = None;
                            let note = t("status.ai_cancelled");
                            root.chat_panel.note_or_set_assistant(stream_idx, &note);
                            root.sync_chat_messages_chrome(cx);
                            root.sync_status_bar_chrome(cx);
                            cx.notify();
                        }
                    });
                    break;
                }
                crate::async_util::yield_now().await;
            }
        })
        .detach();
        cx.focus_view(&self.chat_input, window);
    }

    fn confirm_agent_scope(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.host_gate_cloud_ai("ai.chat.cloud", cx) {
            self.agent_scope_waiting = false;
            self.agent_scope_stream_idx = None;
            self.chat_panel.busy = false;
            self.chat_cancel = None;
            cx.notify();
            return;
        }
        self.agent_scope_acknowledged = true;
        self.agent_scope_waiting = false;
        let Some(stream_idx) = self.agent_scope_stream_idx.take() else {
            return;
        };
        let text = self
            .chat_panel
            .messages
            .iter()
            .rev()
            .find(|m| m.role == crate::chat_panel::ChatRole::User)
            .map(|m| m.send_content.clone().unwrap_or_else(|| m.content.clone()))
            .unwrap_or_default();
        let cancel = self
            .chat_cancel
            .clone()
            .unwrap_or_else(|| Arc::new(AtomicBool::new(false)));
        self.spawn_agent_chat_turn(text, stream_idx, cancel, window, cx);
        cx.notify();
    }

    fn clear_agent_permissions(&mut self, cx: &mut Context<Self>) {
        if let Some(ws) = &self.workspace {
            crate::agent_permissions::clear_for_workspace(&ws.id.0);
            self.sync_agent_ctx();
        }
        cx.notify();
    }

    fn cancel_agent_scope(&mut self, cx: &mut Context<Self>) {
        self.agent_scope_waiting = false;
        self.agent_scope_stream_idx = None;
        self.chat_panel.busy = false;
        self.chat_cancel = None;
        if let Some(idx) = self.chat_panel.messages.len().checked_sub(1) {
            self.chat_panel.messages.pop();
            if idx > 0 {
                self.chat_panel.messages.pop();
            }
        }
        self.sync_chat_messages_chrome(cx);
        cx.notify();
    }

    fn collect_open_file_paths(&self, cx: &Context<Self>) -> Vec<String> {
        let ws_root = self.workspace.as_ref().map(|w| w.root.as_path());
        let mut paths = Vec::new();
        for doc in &self.documents.docs {
            if let Some(p) = doc.path.as_ref().or(doc.buffer.meta().path.as_ref()) {
                let display = ws_root
                    .and_then(|r| p.strip_prefix(r).ok())
                    .unwrap_or(p.as_path())
                    .display()
                    .to_string()
                    .replace('\\', "/");
                paths.push(display);
            } else {
                paths.push(doc.title.clone());
            }
        }
        if let Some((editor_path, _)) = self.active_editor_snapshot_for_agent(cx) {
            let display = ws_root
                .and_then(|r| editor_path.strip_prefix(r).ok())
                .unwrap_or(editor_path.as_path())
                .display()
                .to_string()
                .replace('\\', "/");
            if !paths.iter().any(|p| p == &display) {
                paths.push(display);
            }
        }
        paths
    }

    pub fn sync_agent_ctx(&mut self) {
        let user = load_user_settings();
        let ws_opt = self.workspace.clone().or_else(|| {
            self.documents
                .docs
                .get(self.documents.active_index())
                .and_then(|d| d.path.as_deref())
                .and_then(|p| p.parent())
                .map(|p| photonix_workspace::Workspace::open(p.to_path_buf()))
                .or_else(|| std::env::current_dir().ok().map(photonix_workspace::Workspace::open))
        });
        if let Some(ws) = ws_opt {
            if self.workspace.is_none() {
                self.workspace = Some(ws.clone());
            }
            let prev_id = self.agent_ctx.as_ref().map(|c| c.workspace.id.0.clone());
            if prev_id.as_deref() != Some(ws.id.0.as_str()) {
                self.agent_scope_acknowledged = false;
            }
            let session = self
                .agent_ctx
                .as_ref()
                .filter(|c| c.workspace.id == ws.id)
                .map(|c| c.session.clone());
            let ctx = if let Some(session) = session {
                AgentChatContext::new_with_session(ws, user, session)
            } else {
                AgentChatContext::new(ws, user)
            };
            self.agent_ctx = Some(Arc::new(ctx));
            return;
        }
        self.agent_ctx = None;
        self.agent_scope_acknowledged = false;
    }

    fn active_editor_snapshot_for_agent(&self, cx: &Context<Self>) -> Option<(PathBuf, String)> {
        if self.loaded_doc_idx == UNLOADED_DOC_IDX || self.documents.is_empty() {
            return None;
        }
        let editor = self.editor.read(cx);
        let path = editor.buffer.meta().path.clone()?;
        Some((path, prefix_chars(&editor.buffer, 8192)))
    }

    fn apply_agent_post_turn(&mut self, cx: &mut Context<Self>) {
        self.apply_agent_pending_edits(cx);
        self.apply_agent_pending_trash(cx);
    }

    fn apply_agent_pending_edits(&mut self, cx: &mut Context<Self>) {
        let Some(ctx) = self.agent_ctx.as_ref() else {
            return;
        };
        let pending = ctx
            .doc_bridge
            .lock()
            .ok()
            .map(|mut b| b.take_pending())
            .unwrap_or_default();
        photonix_logging::px_info!(
            target: "agent.apply",
            op = "agent.apply_pending",
            count = pending.len(),
            "apply_agent_pending_edits triggered"
        );
        if pending.is_empty() {
            return;
        }
        for edit in pending {
            self.apply_single_agent_doc_edit(edit, cx);
        }
        self.refresh_agent_live_docs(cx);
        self.sync_tab_strip_chrome(cx);
        self.sync_status_bar_chrome(cx);
    }

    fn refresh_agent_live_docs(&mut self, cx: &mut Context<Self>) {
        let Some(ctx) = self.agent_ctx.as_ref() else {
            return;
        };
        let loaded_idx = if self.loaded_doc_idx != UNLOADED_DOC_IDX {
            Some(self.loaded_doc_idx)
        } else {
            None
        };
        if let Ok(mut live) = ctx.live_docs.lock() {
            live.refresh(&self.documents, loaded_idx, &self.editor.read(cx).buffer);
        }
    }

    fn apply_single_agent_doc_edit(&mut self, edit: PendingDocEdit, cx: &mut Context<Self>) {
        let (loaded_editor_path, loaded_idx) = if self.loaded_doc_idx != UNLOADED_DOC_IDX {
            (
                self.editor.read(cx).buffer.meta().path.as_deref(),
                Some(self.loaded_doc_idx),
            )
        } else {
            (None, None)
        };
        let path = match &edit {
            PendingDocEdit::FullReplace { path, .. }
            | PendingDocEdit::SearchReplace { path, .. } => path.clone(),
        };
        let doc_idx = self
            .documents
            .index_for_path(&path, loaded_editor_path, loaded_idx);

        let apply_tx = |buffer: &mut photonix_core::Buffer,
                        tx: photonix_core::Transaction|
         -> bool { !tx.edits.is_empty() && buffer.apply(tx).is_ok() };

        let fallback_label = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("document")
            .to_string();

        let resolve_edit_tx = |buffer: &photonix_core::Buffer, edit: &PendingDocEdit| -> Option<photonix_core::Transaction> {
            match edit {
                PendingDocEdit::FullReplace { new_content, label, .. } => {
                    Some(photonix_core::diff_buffer_to_transaction(buffer, new_content, label))
                }
                PendingDocEdit::SearchReplace { old_string, new_string, replace_all, label, .. } => {
                    let eff_label = if label.is_empty() { &fallback_label } else { label.as_str() };
                    if let Some((tx, _)) = crate::editor::buffer_search::search_replace_transaction(
                        buffer,
                        old_string,
                        new_string,
                        *replace_all,
                        eff_label,
                    ) {
                        return Some(tx);
                    }
                    let buf_text = buffer.materialize_text();
                    if let Some((norm_old, norm_new, _)) = photonix_ai::patch::normalize_edit_strings(&buf_text, old_string, new_string) {
                        if let Some((tx, _)) = crate::editor::buffer_search::search_replace_transaction(
                            buffer,
                            &norm_old,
                            &norm_new,
                            *replace_all,
                            eff_label,
                        ) {
                            return Some(tx);
                        }
                        let replaced_text = if *replace_all {
                            buf_text.replace(&norm_old, &norm_new)
                        } else {
                            buf_text.replacen(&norm_old, &norm_new, 1)
                        };
                        if replaced_text != buf_text {
                            return Some(photonix_core::diff_buffer_to_transaction(buffer, &replaced_text, eff_label));
                        }
                    }
                    None
                }
            }
        };

        let is_active_editor = doc_idx == Some(self.documents.active_index())
            || doc_idx.is_some_and(|idx| self.loaded_doc_identity_matches(idx))
            || self.editor.read(cx).buffer.meta().path.as_deref().is_some_and(|p| crate::documents::paths_refer_to_same_file(p, &path));

        photonix_logging::px_info!(
            target: "agent.apply",
            op = "agent.doc_edit",
            path = %path.display(),
            doc_idx = ?doc_idx,
            is_active_editor,
            active_idx = self.documents.active_index(),
            loaded_doc_idx = self.loaded_doc_idx,
            "applying single agent doc edit"
        );

        if is_active_editor {
            let mut applied = false;
            let mut resolved_tx = false;
            self.editor.update(cx, |ed, cx| {
                if let Some(tx) = resolve_edit_tx(&ed.buffer, &edit) {
                    resolved_tx = true;
                    if apply_tx(&mut ed.buffer, tx) {
                        ed.on_buffer_changed();
                        ed.emit_buffer_edit(cx);
                        applied = true;
                    }
                }
                cx.notify();
            });
            photonix_logging::px_info!(
                target: "agent.apply",
                branch = "active_editor",
                path = %path.display(),
                resolved_tx,
                applied,
                "agent edit applied to active editor"
            );
            if applied {
                self.sync_editor_to_doc_quiet(cx);
                let save_path = self.editor.read(cx).buffer.meta().path.clone()
                    .or_else(|| doc_idx.and_then(|i| self.documents.docs.get(i)).and_then(|d| d.path.clone()))
                    .unwrap_or_else(|| path.clone());
                self.note_self_write(&save_path);
                let snapshot = self.editor.read(cx).buffer.shared_read_snapshot();
                if let Err(err) = crate::fs_io::save_file(&snapshot) {
                    tracing::error!("failed to persist agent edit to {}: {}", save_path.display(), err);
                    photonix_logging::px_error!(
                        target: "agent.apply",
                        path = %save_path.display(),
                        error = %err,
                        "failed to persist active editor edit to disk"
                    );
                } else {
                    self.refresh_disk_fingerprint(save_path.clone(), cx);
                    self.mark_active_doc_saved(cx);
                    photonix_logging::px_info!(
                        target: "agent.apply",
                        path = %save_path.display(),
                        bytes = snapshot.byte_len(),
                        "persisted active editor edit to disk"
                    );
                }
            } else if !resolved_tx {
                photonix_logging::px_warn!(
                    target: "agent.apply",
                    path = %path.display(),
                    "could not resolve edit transaction against active editor buffer"
                );
            }
        } else if let Some(idx) = doc_idx {
            let mut save_info = None;
            let mut resolved_tx = false;
            let mut applied = false;
            if let Some(doc) = self.documents.docs.get_mut(idx) {
                if let Some(tx) = resolve_edit_tx(&doc.buffer, &edit) {
                    resolved_tx = true;
                    if apply_tx(&mut doc.buffer, tx) {
                        applied = true;
                        if let Some(save_path) = doc.path.clone().or_else(|| doc.buffer.meta().path.clone()).or_else(|| Some(path.clone())) {
                            save_info = Some((save_path, doc.buffer.shared_read_snapshot()));
                        }
                    }
                }
            }
            photonix_logging::px_info!(
                target: "agent.apply",
                branch = "background_doc",
                idx,
                path = %path.display(),
                resolved_tx,
                applied,
                "agent edit applied to background doc"
            );
            if let Some((save_path, snapshot)) = save_info {
                self.note_self_write(&save_path);
                if let Err(err) = crate::fs_io::save_file(&snapshot) {
                    tracing::error!("failed to persist agent edit to {}: {}", save_path.display(), err);
                    photonix_logging::px_error!(
                        target: "agent.apply",
                        path = %save_path.display(),
                        error = %err,
                        "failed to persist background doc edit to disk"
                    );
                } else {
                    self.refresh_disk_fingerprint(save_path.clone(), cx);
                    if let Some(doc) = self.documents.docs.get_mut(idx) {
                        doc.baseline_version = doc.buffer.version();
                        doc.dirty = false;
                    }
                    photonix_logging::px_info!(
                        target: "agent.apply",
                        path = %save_path.display(),
                        bytes = snapshot.byte_len(),
                        "persisted background doc edit to disk"
                    );
                }
            }
        } else if path.is_file() {
            if let Ok(mut buf) = crate::fs_io::load_file(&path) {
                if let Some(tx) = resolve_edit_tx(&buf, &edit) {
                    if apply_tx(&mut buf, tx) {
                        self.note_self_write(&path);
                        if let Err(err) = crate::fs_io::save_file(&buf) {
                            tracing::error!("failed to persist agent edit to {}: {}", path.display(), err);
                            photonix_logging::px_error!(
                                target: "agent.apply",
                                path = %path.display(),
                                error = %err,
                                "failed to persist disk file fallback edit to disk"
                            );
                        } else {
                            self.refresh_disk_fingerprint(path.clone(), cx);
                            photonix_logging::px_info!(
                                target: "agent.apply",
                                branch = "disk_file",
                                path = %path.display(),
                                bytes = buf.byte_len(),
                                "agent edit applied to disk file fallback"
                            );
                            let matches_editor = self.editor.read(cx).buffer.meta().path.as_deref().is_some_and(|p| crate::documents::paths_refer_to_same_file(p, &path));
                            if matches_editor {
                                self.editor.update(cx, |ed, cx| {
                                    ed.buffer = buf.shared_read_snapshot();
                                    ed.on_buffer_changed();
                                    ed.emit_buffer_edit(cx);
                                    cx.notify();
                                });
                                self.sync_editor_to_doc_quiet(cx);
                                self.mark_active_doc_saved(cx);
                            }
                            for doc in &mut self.documents.docs {
                                if doc.path.as_deref().is_some_and(|p| crate::documents::paths_refer_to_same_file(p, &path)) {
                                    doc.buffer = buf.shared_read_snapshot();
                                    doc.baseline_version = doc.buffer.version();
                                    doc.dirty = false;
                                }
                            }
                        }
                    }
                }
            }
        } else {
            photonix_logging::px_warn!(
                target: "agent.apply",
                path = %path.display(),
                "agent edit target path is neither an open document nor an existing disk file"
            );
        }
    }

    fn apply_agent_pending_trash(&mut self, cx: &mut Context<Self>) {
        let trashed = self
            .agent_ctx
            .as_ref()
            .and_then(|ctx| ctx.doc_bridge.lock().ok())
            .map(|mut b| b.take_pending_trash())
            .unwrap_or_default();
        for path in trashed {
            self.close_document_by_path(&path, cx);
        }
    }

    fn close_document_by_path(&mut self, path: &std::path::Path, cx: &mut Context<Self>) {
        let (loaded_editor_path, loaded_idx) = if self.loaded_doc_idx != UNLOADED_DOC_IDX {
            (
                self.editor.read(cx).buffer.meta().path.as_deref(),
                Some(self.loaded_doc_idx),
            )
        } else {
            (None, None)
        };
        let Some(idx) = self
            .documents
            .index_for_path(path, loaded_editor_path, loaded_idx)
        else {
            return;
        };
        if let Some(doc) = self.documents.docs.get_mut(idx) {
            doc.dirty = false;
        }
        self.close_document_at(idx, cx);
    }

    fn chat_agent_toggle_action(
        &mut self,
        _: &ChatAgentToggle,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.chat_panel.agent_mode = !self.chat_panel.agent_mode;
        self.sync_agent_ctx();
        self.chat_mode_menu_open = false;
        cx.notify();
    }

    fn dismiss_permission_prompt(&mut self, reply: PermissionReply, cx: &mut Context<Self>) {
        if let Some(state) = self.permission_prompt.take() {
            state.reply(reply);
        }
        cx.notify();
    }

    fn reply_permission_once(&mut self, cx: &mut Context<Self>) {
        self.dismiss_permission_prompt(PermissionReply::Once, cx);
    }

    fn reply_permission_always(&mut self, cx: &mut Context<Self>) {
        self.dismiss_permission_prompt(PermissionReply::Always, cx);
    }

    fn reply_permission_reject(&mut self, cx: &mut Context<Self>) {
        self.dismiss_permission_prompt(PermissionReply::Reject, cx);
    }

    #[allow(dead_code)]
    fn build_chat_document_context(&self, cx: &Context<Self>) -> Option<String> {
        let editor = self.editor.read(cx);
        let editor_text = prefix_chars(&editor.buffer, 8192);
        if editor_text.trim().is_empty() {
            return None;
        }
        let file_label = editor
            .buffer
            .meta()
            .path
            .as_ref()
            .map(|path| path.display().to_string())
            .unwrap_or_else(|| self.documents.active().title.clone());
        let sel = editor.buffer.primary_selection();
        let char_len = editor.buffer.len();
        let range = if sel.is_empty() {
            0..char_len
        } else {
            sel.range()
        };
        ChatPanel::build_document_context(&file_label, &editor_text, range)
    }

    fn sort_lines(&mut self, _: &SortLines, _: &mut Window, cx: &mut Context<Self>) {
        if self.refuse_huge_whole_buffer_transform(cx) {
            return;
        }
        self.editor.update(cx, |ed, cx| {
            let tx = photonix_core::sort_lines_from_buffer(&ed.buffer, false);
            let _ = ed.buffer.apply(tx);
            ed.on_buffer_changed();
            cx.notify();
        });
        cx.notify();
    }

    fn dedupe_lines_cmd(&mut self, _: &DedupeLines, _: &mut Window, cx: &mut Context<Self>) {
        if self.refuse_huge_whole_buffer_transform(cx) {
            return;
        }
        self.editor.update(cx, |ed, cx| {
            let tx = photonix_core::dedupe_lines_from_buffer(&ed.buffer);
            let _ = ed.buffer.apply(tx);
            ed.on_buffer_changed();
            cx.notify();
        });
        cx.notify();
    }

    fn trim_lines_cmd(&mut self, _: &TrimLines, _: &mut Window, cx: &mut Context<Self>) {
        if self.refuse_huge_whole_buffer_transform(cx) {
            return;
        }
        self.editor.update(cx, |ed, cx| {
            let tx = photonix_core::trim_lines_from_buffer(&ed.buffer);
            let _ = ed.buffer.apply(tx);
            ed.on_buffer_changed();
            cx.notify();
        });
        cx.notify();
    }

    fn delete_empty_lines_cmd(
        &mut self,
        _: &DeleteEmptyLines,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.refuse_huge_whole_buffer_transform(cx) {
            return;
        }
        self.editor.update(cx, |ed, cx| {
            let tx = photonix_core::delete_empty_lines_on_buffer(&ed.buffer);
            let _ = ed.buffer.apply(tx);
            ed.on_buffer_changed();
            cx.notify();
        });
        cx.notify();
    }

    fn macro_record_toggle(
        &mut self,
        _: &MacroRecordToggle,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.macro_rec.is_recording() {
            self.macro_rec.stop();
        } else {
            self.macro_rec.start();
        }
        cx.notify();
    }

    fn macro_play(&mut self, _: &MacroPlay, window: &mut Window, cx: &mut Context<Self>) {
        let steps: Vec<String> = self.macro_rec.steps().to_vec();
        for step in steps {
            self.dispatch_command(&step, window, cx);
        }
        cx.notify();
    }

    fn run_palette_command(
        &mut self,
        reference: CommandRef,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.close_command_palette(cx);
        let Some(id) = resolve_command(reference) else {
            return;
        };
        self.macro_rec.record(&id);
        self.dispatch_command(&id, window, cx);
        cx.notify();
    }

    fn toggle_preview(&mut self, _: &TogglePreview, window: &mut Window, cx: &mut Context<Self>) {
        if self.active_doc_is_markdown(cx) {
            let entering_preview = self.documents.active().markdown_source_mode;
            let doc = self.documents.active_mut();
            doc.markdown_source_mode = !doc.markdown_source_mode;
            if doc.markdown_source_mode {
                cx.focus_view(&self.editor, window);
            } else if entering_preview {
                // Approximate editor scroll position in the preview pane.
                let scroll_line = self.editor.read(cx).scroll_line();
                let offset = px(-(scroll_line as f32 * line_height_for_scale(1.0)));
                self.center_preview.update(cx, |p, _| {
                    p.set_scroll_offset(gpui::point(px(0.), offset));
                });
                self.refresh_center_preview(cx);
                cx.focus_view(&self.center_preview, window);
            }
            self.sync_tab_strip_chrome(cx);
            self.mark_session_dirty(cx);
        } else {
            self.select_sidebar_tab(SidebarTab::Preview, cx);
            return;
        }
        cx.notify();
    }


}

impl Render for RootView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        crate::startup_timing::mark_first_frame_drawn();
        self.window_state = self.capture_window_state(window);
        if self.startup_session.is_none()
            && self.pending_initial_load
            && !self.session_restore_in_progress
        {
            self.pending_initial_load = false;
            if self.documents.has_documents() {
                self.load_active_doc_into_editor(cx);
            }
        }
        if !self.editor_focused_once {
            self.editor_focused_once = true;
            if !self.active_md_center_preview(cx) {
                cx.focus_view(&self.editor, window);
            } else {
                cx.focus_view(&self.center_preview, window);
            }
        }
        // Plan 三期 U2.5: native SetWindowTextW only when the title changed —
        // this used to be a per-frame syscall.
        {
            let title = format!("{} — {}", t("app.title"), t("app.subtitle"));
            if self.last_window_title.as_deref() != Some(title.as_str()) {
                window.set_window_title(&title);
                self.last_window_title = Some(title);
            }
        }
        // Menu action dispatch happens at frame start, before element
        // building — never inside the render tree itself (plan 三期 U2.2).
        if let Some(action_id) = self.pending_menu_action.take() {
            self.dispatch_menu_action(action_id, window, cx);
        }
        if !self.pending_dropped_paths.is_empty() {
            self.process_pending_dropped_paths(cx);
        }
        self.drain_pending_license_ui(cx);
        if let Some(instruction) = self.pending_ai_instruction.take() {
            if self.host_gate_cloud_ai("ai.rewrite.cloud", cx) {
                self.editor.update(cx, |ed, cx| {
                    ed.ai_rewrite_with_instruction(instruction, window, cx);
                });
                cx.notify();
            }
        }
        if let Some(action) = self.pending_window_action.take() {
            match action {
                PendingWindowAction::ReopenEncoding => {
                    self.reopen_encoding_from_status(window, cx);
                }
                PendingWindowAction::SaveThenReopen => {
                    self.save_file(&SaveFile, window, cx);
                    self.editor.update(cx, |ed, cx| {
                        ed.reopen_encoding(&crate::actions::ReopenEncoding, window, cx);
                    });
                }
                PendingWindowAction::CycleEol => {
                    self.cycle_eol_from_status(window, cx);
                }
                PendingWindowAction::SelectTab(i) => {
                    self.select_tab(i, window, cx);
                }
                PendingWindowAction::TogglePreview => {
                    self.toggle_preview(&TogglePreview, window, cx);
                }
                PendingWindowAction::Save => {
                    self.save_file(&SaveFile, window, cx);
                }
                PendingWindowAction::SaveAs => {
                    self.save_file_as(&SaveFileAs, window, cx);
                }
                PendingWindowAction::EditTask => {
                    self.edit_task(&EditTask, window, cx);
                }
                PendingWindowAction::ReloadDiskAfterBackupConflict(idx) => {
                    self.reload_disk_after_backup_conflict(idx, cx);
                }
                PendingWindowAction::UpdateChipClick => {
                    self.on_update_chip_click(cx);
                }
                PendingWindowAction::CheckForUpdates => {
                    self.check_for_updates(cx);
                }
                PendingWindowAction::NewFile => {
                    self.new_file(&NewFile, window, cx);
                }
            }
        }
        // Plan 三期 U4.3: markdown preview refreshes are detected and scheduled
        // here (idle scheduler), so the element tree below stays side-effect free.
        self.schedule_stale_preview_refreshes(cx);
        if self.command_palette_open {
            self.sync_palette_query(cx);
        }
        if self.pending_appearance_refresh {
            self.pending_appearance_refresh = false;
            refresh_window_appearance(window);
        }
        self.sync_sidebar_panel_chrome(cx);
        let chrome_bg = main_canvas_bg();
        let fg = theme_token("fg.primary");
        let file_drop_tint = theme_token("editor.selection").opacity(0.08);

        let editor_ref = self.editor.read(cx);
        let doc_dirty = self.documents.has_documents() && self.documents.active().dirty;
        let can_undo = editor_ref.can_undo();
        let can_redo = editor_ref.can_redo();
        // Plan 三期 U4.2: only the fields the render chain needs — no full
        // BufferMeta clone per frame.
        let meta_language = editor_ref.buffer.meta().language;
        let bottom_panel = self.resolve_bottom_panel(cx);
        let bottom_tabs = self.available_bottom_panels(cx);
        let bottom_body_h =
            (self.bottom_panel_height - crate::ui::metrics::metrics().island_header_h).max(40.);
        let terminal_cwd_label = self
            .terminal_cwd
            .as_ref()
            .map(|p| p.display().to_string())
            .unwrap_or_else(|| t("workspace.none"));

        let (workspace_name, workspace_icon) = if let Some(ws) = &self.workspace {
            let icon = if ws.root.is_file() {
                IconName::FileText
            } else {
                IconName::Folder
            };
            (ws.name.clone(), icon)
        } else {
            (t("workspace.none"), IconName::Folder)
        };
        let (recent_workspaces, current_workspace_root) = if self.workspace_menu_open {
            (
                load_user_settings().recent_workspaces,
                self.workspace
                    .as_ref()
                    .map(|ws| ws.root.to_string_lossy().into_owned()),
            )
        } else {
            (Vec::new(), None)
        };
        let show_center_md_preview = self.active_md_center_preview(cx);
        let chat_input = self.chat_input.clone();
        let chat_input_focused = self.chat_input.read(cx).focus_handle(cx).is_focused(window);
        let (active_context_menu, is_preview_context_menu) = if show_center_md_preview {
            if let Some(menu) = &self.center_preview.read(cx).context_menu {
                (Some((menu.position, menu.selected_text.clone())), true)
            } else {
                (
                    self.editor
                        .read(cx)
                        .context_menu_state()
                        .map(|m| (m.position, m.selected_text)),
                    false,
                )
            }
        } else {
            (
                self.editor
                    .read(cx)
                    .context_menu_state()
                    .map(|m| (m.position, m.selected_text)),
                false,
            )
        };

        self.attach_external_file_drop(
            div()
                .relative()
                .size_full()
                .flex()
                .flex_col()
                .font_family(typography::ui_font_family())
                .text_size(px(crate::ui::metrics::ui_font_size()))
                .bg(chrome_bg)
                .text_color(fg),
            file_drop_tint,
            cx,
        )
            .on_action(cx.listener(Self::undo))
            .on_action(cx.listener(Self::redo))
            .on_action(cx.listener(Self::cut))
            .on_action(cx.listener(Self::copy))
            .on_action(cx.listener(Self::paste))
            .on_action(cx.listener(Self::select_all))
            .on_action(cx.listener(Self::toggle_theme))
            .on_action(cx.listener(Self::toggle_language))
            .on_action(cx.listener(|this, _: &AiDocumentSummarize, window, cx| {
                this.ai_document_summarize(window, cx);
            }))
            .on_action(cx.listener(|this, _: &AiDocumentTranslate, window, cx| {
                this.ai_document_translate(window, cx);
            }))
            .on_action(cx.listener(|this, _: &ToggleSyncScroll, window, cx| {
                this.toggle_sync_scroll(window, cx);
            }))
            .on_action(cx.listener(Self::ai_rewrite))
            .on_action(cx.listener(Self::ai_cancel))
            .on_action(cx.listener(Self::new_file))
            .on_action(cx.listener(Self::open_file))
            .on_action(cx.listener(Self::open_folder))
            .on_action(cx.listener(Self::save_file))
            .on_action(cx.listener(Self::save_file_as))
            .on_action(cx.listener(Self::save_all))
            .on_action(cx.listener(Self::close_tab))
            .on_action(cx.listener(Self::open_terminal))
            .on_action(cx.listener(Self::toggle_settings))
            .on_action(cx.listener(Self::toggle_ghost_completion))
            .on_action(cx.listener(Self::trigger_ghost_completion))
            .on_action(cx.listener(Self::trigger_ghost_prompt))
            .on_action(cx.listener(Self::ai_workspace_rewrite))
            .on_action(cx.listener(Self::dedupe_lines_cmd))
            .on_action(cx.listener(|this, _: &OpenSearchDialog, window, cx| {
                this.open_search_dialog(SearchTab::Find, window, cx);
            }))
            .on_action(cx.listener(|this, _: &OpenReplaceDialog, window, cx| {
                this.open_search_dialog(SearchTab::Replace, window, cx);
            }))
            .on_action(cx.listener(|this, _: &OpenFindInFiles, window, cx| {
                this.open_search_dialog(SearchTab::FindInFiles, window, cx);
            }))
            .on_action(cx.listener(|this, _: &OpenFindInProject, window, cx| {
                this.open_search_dialog(SearchTab::FindInProject, window, cx);
            }))
            .on_action(cx.listener(|this, _: &OpenMarkDialog, window, cx| {
                this.open_search_dialog(SearchTab::Mark, window, cx);
            }))
            .on_action(cx.listener(Self::search_find_next))
            .on_action(cx.listener(Self::search_find_previous))
            .on_action(cx.listener(|this, _: &SearchCancel, _, cx| this.search_cancel(cx)))
            .on_action(cx.listener(Self::dismiss_overlay))
            .on_action(cx.listener(Self::export_logs))
            .on_action(cx.listener(Self::toggle_focus))
            .on_action(cx.listener(Self::toggle_pin_window))
            .on_action(cx.listener(Self::lsp_hover))
            .on_action(cx.listener(Self::lsp_goto_definition))
            .on_action(cx.listener(Self::lsp_goto_declaration))
            .on_action(cx.listener(Self::lsp_goto_type_definition))
            .on_action(cx.listener(Self::lsp_goto_implementation))
            .on_action(cx.listener(Self::lsp_find_references))
            .on_action(cx.listener(Self::navigate_back))
            .on_action(cx.listener(Self::navigate_forward))
            .on_action(cx.listener(Self::open_workspace_symbols))
            .on_action(cx.listener(Self::modal_select_prev))
            .on_action(cx.listener(Self::modal_select_next))
            .on_action(cx.listener(Self::modal_confirm))
            .on_action(cx.listener(Self::modal_cancel))
            .on_action(cx.listener(Self::lsp_format_document))
            .on_action(cx.listener(Self::next_tab))
            .on_action(cx.listener(Self::export_html))
            .on_action(cx.listener(Self::export_pdf))
            .on_action(cx.listener(Self::toggle_chat))
            .on_action(cx.listener(Self::send_chat_message_action))
            .on_action(cx.listener(Self::chat_cancel_action))
            .on_action(cx.listener(Self::agent_cancel_action))
            .on_action(cx.listener(Self::chat_agent_toggle_action))
            .on_action(cx.listener(Self::open_containing_folder))
            .on_action(cx.listener(Self::sort_lines))
            .on_action(cx.listener(Self::trim_lines_cmd))
            .on_action(cx.listener(Self::delete_empty_lines_cmd))
            .on_action(cx.listener(Self::toggle_preview))
            .on_action(cx.listener(Self::toggle_open_docs))
            .on_action(cx.listener(Self::normalize_eol_lf))
            .on_action(cx.listener(Self::normalize_eol_crlf))
            .on_action(cx.listener(Self::tabs_to_spaces_cmd))
            .on_action(cx.listener(Self::spaces_to_tabs_cmd))
            .on_action(cx.listener(Self::toggle_command_palette))
            .on_action(cx.listener(Self::text_prompt_confirm))
            .on_action(cx.listener(Self::text_prompt_cancel))
            .on_action(cx.listener(Self::open_recent_workspace))
            .on_action(cx.listener(Self::toggle_split))
            .on_action(cx.listener(Self::set_work_mode_create))
            .on_action(cx.listener(Self::set_work_mode_craft))
            .on_action(cx.listener(Self::macro_record_toggle))
            .on_action(cx.listener(Self::macro_play))
            .when(!self.focus_mode, |el| {
                el.child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .h(toolbar_h())
                        .pl_2()
                        .w_full()
                        .bg(toolbar_row_bg())
                        .child(titlebar_app_icon())
                        .child(
                            // Menu items moved into `menu_bar_chrome`
                            // (plan 三期 U1.2); this spacer keeps the
                            // drag region from sitting under them.
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .flex_shrink_0()
                                .w(px(menu_bar_row_width(window))),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(space_xs())
                                .flex_shrink_0()
                                .child(tool_separator())
                                .child(
                                    icon_button(IconName::FilePlus, t("command.file.new"))
                                        .on_mouse_down(
                                            MouseButton::Left,
                                            cx.listener(|this, _, window, cx| {
                                                this.new_file(&NewFile, window, cx);
                                            }),
                                        ),
                                )
                                .child(
                                    icon_button(IconName::FileText, t("command.file.open"))
                                        .on_mouse_down(
                                            MouseButton::Left,
                                            cx.listener(|this, _, window, cx| {
                                                this.open_file(&OpenFile, window, cx);
                                            }),
                                        ),
                                )
                                .child(
                                    icon_button(IconName::FolderOpen, t("command.file.open_folder"))
                                        .on_mouse_down(
                                            MouseButton::Left,
                                            cx.listener(|this, _, window, cx| {
                                                this.open_folder(&OpenFolder, window, cx);
                                            }),
                                        ),
                                )
                                .child(
                                    icon_button(IconName::Save, t("command.file.save"))
                                        .when(doc_dirty, |el| {
                                            el.bg(crate::ui::style::ghost_icon_dirty_bg())
                                        })
                                        .on_mouse_down(
                                            MouseButton::Left,
                                            cx.listener(|this, _, window, cx| {
                                                this.save_file(&SaveFile, window, cx);
                                            }),
                                        ),
                                )
                                .child(tool_separator())
                                .child(
                                    if can_undo {
                                        icon_button(IconName::Undo, t("action.undo"))
                                    } else {
                                        icon_button_disabled(IconName::Undo, t("action.undo"))
                                    }
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|this, _, window, cx| {
                                            if this.editor.read(cx).can_undo() {
                                                this.undo(&Undo, window, cx);
                                            }
                                        }),
                                    ),
                                )
                                .child(
                                    if can_redo {
                                        icon_button(IconName::Redo, t("action.redo"))
                                    } else {
                                        icon_button_disabled(IconName::Redo, t("action.redo"))
                                    }
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|this, _, window, cx| {
                                            if this.editor.read(cx).can_redo() {
                                                this.redo(&Redo, window, cx);
                                            }
                                        }),
                                    ),
                                )
                        )
                        .child(
                            div()
                                .flex_1()
                                .h_full()
                                .flex()
                                .items_center()
                                .justify_center()
                                .window_control_area(WindowControlArea::Drag)
                                .child(
                                    CaptureLeft::new(
                                        self.workspace_menu_anchor.clone(),
                                        div()
                                            .id("titlebar-workspace-pill")
                                            .flex()
                                            .flex_row()
                                            .items_center()
                                            .gap_1p5()
                                            .px_2p5()
                                            .py(px(2.))
                                            .rounded(crate::ui::metrics::radius_sm())
                                            .bg(theme_token("surface.subtle"))
                                            .border_1()
                                            .border_color(crate::ui::style::faint_separator())
                                            .cursor_pointer()
                                            .hover(|s| s.bg(theme_token("surface.hover")))
                                            .child(crate::icons::icon_sized(
                                                workspace_icon,
                                                px(12.),
                                                if self.workspace.is_some() {
                                                    theme_token("accent.primary")
                                                } else {
                                                    theme_token("text.muted")
                                                },
                                            ))
                                            .child(
                                                div()
                                                    .text_size(px(12.))
                                                    .font_weight(gpui::FontWeight::MEDIUM)
                                                    .text_color(theme_token("text.primary"))
                                                    .child(workspace_name),
                                            )
                                            .child(crate::icons::icon_sized(
                                                IconName::ChevronDown,
                                                px(9.),
                                                theme_token("text.muted"),
                                            ))
                                            .on_mouse_down(
                                                MouseButton::Left,
                                                cx.listener(|this, _, _, cx| {
                                                    this.toolbar_overflow_open = false;
                                                    this.chat_mode_menu_open = false;
                                                    this.workspace_menu_open =
                                                        !this.workspace_menu_open;
                                                    cx.notify();
                                                }),
                                            ),
                                    ),
                                ),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(space_xs())
                                .flex_shrink_0()
                                .mr(space_md())
                                .when(self.update_controller.is_ready_to_restart(), |row| {
                                    row.child(
                                        div()
                                            .id("titlebar-restart-update-btn")
                                            .flex()
                                            .flex_row()
                                            .items_center()
                                            .gap(px(4.))
                                            .px_2p5()
                                            .py(px(2.))
                                            .rounded(crate::ui::metrics::radius_sm())
                                            .bg(gpui::rgb(0x2563eb))
                                            .hover(|s| s.bg(gpui::rgb(0x1d4ed8)))
                                            .active(|s| s.bg(gpui::rgb(0x1e40af)))
                                            .cursor_pointer()
                                            .child(
                                                crate::icons::icon_sized(
                                                    crate::icons::IconName::Sparkles,
                                                    crate::ui::metrics::icon_sm(),
                                                    gpui::rgb(0xffffff).into(),
                                                )
                                            )
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                                    .text_color(gpui::rgb(0xffffff))
                                                    .child(t("update.action.restart_now"))
                                            )
                                            .on_mouse_down(
                                                MouseButton::Left,
                                                cx.listener(|this, _, _, cx| {
                                                    this.on_titlebar_restart_click(cx);
                                                }),
                                            ),
                                    )
                                })
                                .when(crate::host::app_host().has_account_ui(), |row| {
                                    row.child(tool_separator()).child(
                                        CaptureLeft::new(
                                            self.account_menu_anchor.clone(),
                                            icon_button(IconName::CircleUser, photonix_i18n::t_or("account.menu", "Account"))
                                                .id("titlebar-account")
                                                .on_mouse_down(
                                                    MouseButton::Left,
                                                    cx.listener(|this, _, _, cx| {
                                                        this.toolbar_overflow_open = false;
                                                        this.workspace_menu_open = false;
                                                        this.account_menu_open =
                                                            !this.account_menu_open;
                                                        cx.notify();
                                                    }),
                                                ),
                                        ),
                                    )
                                })
                                .child(
                                    icon_button(IconName::Settings, t("command.settings.open"))
                                        .on_mouse_down(
                                            MouseButton::Left,
                                            cx.listener(|this, _, window, cx| {
                                                this.account_menu_open = false;
                                                this.toggle_settings(&ToggleSettings, window, cx);
                                            }),
                                        ),
                                ),
                        )
                        .child(titlebar_window_controls()),
                )
            })
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_1()
                    .min_h(work_area_min_h())
                    .min_w_0()
                    .w_full()
                    .overflow_hidden()
                    .relative()
                    .p(island_gap())
                    .gap(island_gap())
                    .when(!window.is_window_active(), |el| {
                        el.child(inactive_canvas_veil())
                    })
                    .when(!self.focus_mode, |el| {
                        el.child(
                            activity_stripe_shell()
                                .child(
                                    div()
                                        .flex_1()
                                        .min_h_0()
                                        .flex()
                                        .flex_col()
                                        .children(
                                            SidebarTab::left_tabs()
                                                .iter()
                                                .copied()
                                                .filter(|tab| {
                                                    sidebar_tab_visible(
                                                        *tab,
                                                        self.workspace.is_some(),
                                                        meta_language,
                                                        !self.subtitle_panel.rows.is_empty(),
                                                        !self.task_meta.title.is_empty()
                                                            || !self.task_meta.checklist.is_empty(),
                                                    )
                                                })
                                                .map(|tab| {
                                                    let active = self.sidebar_tab == tab;
                                                    let label = t(tab.label_key());
                                                    activity_tab(tab, active, label).on_mouse_down(
                                                        MouseButton::Left,
                                                        cx.listener(move |this, _, _, cx| {
                                                            this.select_sidebar_tab(tab, cx);
                                                        }),
                                                    )
                                                }),
                                        ),
                                ),
                        )
                    })
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_h_0()
                            .min_w_0()
                            .gap(island_gap())
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .flex_1()
                                    .min_h_0()
                                    .min_w_0()
                                    .gap(island_gap())
                    .when(self.sidebar_visible && !self.focus_mode, |el| {
                        el.child(sidebar_panel_slot(
                            &self.sidebar_panel_chrome,
                            self.sidebar_panel_width,
                        ))
                    })
                    .when(self.sidebar_visible && !self.focus_mode, |el| {
                        el.child(
                            panel_resize_handle("sidebar-resize", self.panel_resize_drag == Some(PanelResizeDrag::Sidebar)).on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, event, _, cx| {
                                    this.panel_resize_start(PanelResizeDrag::Sidebar, event, cx);
                                }),
                            ),
                        )
                    })
                    .child(
                        island_panel_shell()
                            .flex_1()
                            .min_h_0()
                            .min_w_0()
                            .h_full()
                            .child(
                                div()
                                    .flex_1()
                                    .min_h_0()
                                    .min_w_0()
                                    .h_full()
                                    .w_full()
                                    .overflow_hidden()
                                    .flex()
                                    .flex_col()
                                    .child(cached_chrome(
                                        &self.tab_strip_chrome,
                                        tab_strip_chrome_height(),
                                    ))
                                    .children(if self.documents.has_documents() {
                                        let doc = self.documents.active();
                                        let mut segments = Vec::new();
                                        if let Some(ref path) = doc.path {
                                            let rel_opt = if let Some(ref ws) = self.workspace {
                                                path.strip_prefix(&ws.root).ok().map(|p| p.to_path_buf()).or_else(|| {
                                                    let p_str = path.to_string_lossy();
                                                    let ws_str = ws.root.to_string_lossy();
                                                    if p_str.to_lowercase().starts_with(&ws_str.to_lowercase()) {
                                                        let sub = &p_str[ws_str.len()..];
                                                        let trimmed = sub.trim_start_matches(['/', '\\']);
                                                        Some(std::path::PathBuf::from(trimmed))
                                                    } else {
                                                        None
                                                    }
                                                })
                                            } else {
                                                None
                                            };
                                            if let Some(rel) = rel_opt {
                                                for comp in rel.components() {
                                                    let s = comp.as_os_str().to_string_lossy().to_string();
                                                    if !s.is_empty() && s != "." {
                                                        segments.push(s);
                                                    }
                                                }
                                            } else {
                                                segments.push(doc.title.clone());
                                            }
                                        } else {
                                            segments.push(doc.title.clone());
                                        }
                                        if segments.is_empty() {
                                            segments.push(doc.title.clone());
                                        }
                                        let last_idx = segments.len().saturating_sub(1);
                                        Some(
                                            div()
                                                .h(px(22.))
                                                .flex_shrink_0()
                                                .px_3()
                                                .flex()
                                                .flex_row()
                                                .items_center()
                                                .gap_1()
                                                .border_b_1()
                                                .border_color(crate::ui::style::faint_separator())
                                                .bg(theme_token("surface.canvas"))
                                                .children(segments.into_iter().enumerate().flat_map(|(idx, seg)| {
                                                    let is_last = idx == last_idx;
                                                    let is_dir = !is_last;
                                                    let icon = if is_dir {
                                                        IconName::Folder
                                                    } else {
                                                        IconName::FileText
                                                    };
                                                    let icon_color = if is_last {
                                                        theme_token("accent.primary")
                                                    } else {
                                                        theme_token("text.muted")
                                                    };
                                                    let text_color = if is_last {
                                                        theme_token("text.primary")
                                                    } else {
                                                        theme_token("text.secondary")
                                                    };
                                                    let mut items = vec![
                                                        div()
                                                            .flex_shrink_0()
                                                            .flex()
                                                            .flex_row()
                                                            .items_center()
                                                            .gap_1()
                                                            .child(crate::icons::icon_sized(icon, px(11.), icon_color))
                                                            .child(
                                                                div()
                                                                    .flex_shrink_0()
                                                                    .text_size(px(11.))
                                                                    .font_weight(if is_last {
                                                                        gpui::FontWeight::MEDIUM
                                                                    } else {
                                                                        gpui::FontWeight::NORMAL
                                                                    })
                                                                    .text_color(text_color)
                                                                    .child(seg),
                                                            )
                                                            .into_any_element(),
                                                    ];
                                                    if !is_last {
                                                        items.push(
                                                            div()
                                                                .flex_shrink_0()
                                                                .flex()
                                                                .items_center()
                                                                .child(
                                                                    crate::icons::icon_sized(
                                                                        IconName::ChevronRight,
                                                                        px(9.),
                                                                        theme_token("text.muted"),
                                                                    ),
                                                                )
                                                                .into_any_element(),
                                                        );
                                                    }
                                                    items
                                                })),
                                        )
                                    } else {
                                        None
                                    })
                                    .child(
                                        self.attach_external_file_drop(
                                            div()
                                                .flex_1()
                                                .min_h_0()
                                                .min_w_0()
                                                .w_full()
                                                .flex()
                                                .flex_row()
                                                .overflow_hidden(),
                                            file_drop_tint,
                                            cx,
                                        )
                                    .child(if show_center_md_preview {
                                        cached_flex_fill(&self.center_preview).into_any_element()
                                    } else if self.active_doc_is_pdf(cx) && self.pdf_view.is_some() {
                                        self.pdf_view.as_ref().unwrap().clone().into_any_element()
                                    } else if self.active_doc_is_image(cx) && self.image_view.is_some() {
                                        self.image_view.as_ref().unwrap().clone().into_any_element()
                                    } else if self.documents.has_documents() {
                                        let split_ratio = self.split_ratio.clamp(0.2, 0.8);
                                        let use_split = self.split_view && !show_center_md_preview;
                                        div()
                                            .when(use_split, |el| {
                                                el.w(relative(split_ratio))
                                            })
                                            .when(!use_split, |el| el.flex_1())
                                            .min_h_0()
                                            .min_w_0()
                                            .w_full()
                                            .overflow_hidden()
                                            .child(self.editor.clone())
                                            .into_any_element()
                                    } else {
                                        self.render_editor_empty_state(cx).into_any_element()
                                    })
                                    .when(
                                        self.split_view
                                            && self.documents.has_documents()
                                            && !show_center_md_preview,
                                        |el| {
                                        let split_ratio = self.split_ratio.clamp(0.2, 0.8);
                                        let secondary = self
                                            .editor_secondary
                                            .clone()
                                            .unwrap_or_else(|| self.editor.clone());
                                        el.child(
                                            panel_resize_handle("split-resize", self.panel_resize_drag == Some(PanelResizeDrag::Split)).on_mouse_down(
                                                MouseButton::Left,
                                                cx.listener(|this, event, _, cx| {
                                                    this.panel_resize_start(
                                                        PanelResizeDrag::Split,
                                                        event,
                                                        cx,
                                                    );
                                                }),
                                            ),
                                        )
                                        .child(
                                            div()
                                                .flex_1()
                                                .min_h_0()
                                                .min_w_0()
                                                .w(relative(1. - split_ratio))
                                                .border_l_1()
                                                .border_color(crate::ui::style::faint_separator())
                                                .child(secondary),
                                        )
                                    }),
                            ),
                        ),
                    )
                    .when(self.chat_visible && !self.focus_mode, |el| {
                        el.child(
                            panel_resize_handle("chat-resize", self.panel_resize_drag == Some(PanelResizeDrag::Chat)).on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, event, _, cx| {
                                    this.panel_resize_start(PanelResizeDrag::Chat, event, cx);
                                }),
                            ),
                        )
                    })
                    .when(self.chat_visible && !self.focus_mode, |el| {
                        el.child(
                            island_panel_shell()
                                .relative()
                                .w(px(self.chat_panel_width))
                                .flex_shrink_0()
                                .min_h_0()
                                .h_full()
                                .flex()
                                .flex_col()
                                .gap_1()
                                .child(
                                    island_header_shell()
                                        .child(
                                            div()
                                                .flex()
                                                .flex_row()
                                                .items_center()
                                                .gap_1p5()
                                                .flex_1()
                                                .min_w_0()
                                                .child(crate::icons::icon_sized(
                                                    IconName::Ai,
                                                    crate::ui::metrics::icon_md(),
                                                    theme_token("accent.primary"),
                                                ))
                                                .child(
                                                    div()
                                                        .text_size(px(crate::ui::metrics::ui_font_size()))
                                                        .font_weight(gpui::FontWeight::MEDIUM)
                                                        .child(t("sidebar.tab.chat")),
                                                )
                                                .child(CaptureRect::new(
                                                    self.chat_ai_help_anchor.clone(),
                                                    div()
                                                        .id("chat-header-help-icon")
                                                        .flex()
                                                        .items_center()
                                                        .justify_center()
                                                        .w(px(20.))
                                                        .h(px(20.))
                                                        .rounded(crate::ui::metrics::radius_sm())
                                                        .cursor_pointer()
                                                        .bg(if self.chat_ai_help_open {
                                                            theme_token("sem.error").opacity(0.20)
                                                        } else {
                                                            gpui::transparent_black()
                                                        })
                                                        .hover(|s| s.bg(theme_token("sem.error").opacity(0.15)))
                                                        .tooltip(|_, cx| {
                                                            cx.new(|_| crate::chrome::TooltipLabel(t("chat.help.tooltip"))).into()
                                                        })
                                                        .child(crate::icons::icon_sized(
                                                            IconName::CircleHelp,
                                                            crate::ui::metrics::icon_sm(),
                                                            theme_token("sem.error"),
                                                        ))
                                                        .on_mouse_down(
                                                            MouseButton::Left,
                                                            cx.listener(|this, _, _, cx| {
                                                                this.chat_ai_help_open = !this.chat_ai_help_open;
                                                                cx.notify();
                                                            }),
                                                        ),
                                                )),
                                        )
                                        .child(
                                            div()
                                                .flex()
                                                .flex_row()
                                                .items_center()
                                                .gap_1()
                                                .child(
                                                    div()
                                                        .id("chat-header-new-chat-icon")
                                                        .flex()
                                                        .items_center()
                                                        .justify_center()
                                                        .w(px(20.))
                                                        .h(px(20.))
                                                        .rounded(crate::ui::metrics::radius_sm())
                                                        .cursor_pointer()
                                                        .hover(|s| s.bg(theme_token("button.ghost.hover")))
                                                        .tooltip(|_, cx| {
                                                            cx.new(|_| crate::chrome::TooltipLabel(t("chat.new"))).into()
                                                        })
                                                        .child(crate::icons::icon_sized(
                                                            IconName::Plus,
                                                            crate::ui::metrics::icon_sm(),
                                                            theme_token("fg.primary"),
                                                        ))
                                                        .on_mouse_down(
                                                            MouseButton::Left,
                                                            cx.listener(|this, _, _, cx| {
                                                                this.new_chat(cx);
                                                            }),
                                                        ),
                                                )
                                                .child(
                                                    panel_close_button().on_mouse_down(
                                                        MouseButton::Left,
                                                        cx.listener(|this, _, _, cx| {
                                                            this.chat_visible = false;
                                                            this.chat_mode_menu_open = false;
                                                            this.chat_ai_help_open = false;
                                                            this.sync_minimap_for_chat(cx);
                                                            cx.notify();
                                                        }),
                                                    ),
                                                ),
                                        ),
                                )
                                .child(cached_flex_fill(&self.chat_messages_chrome))
                                .child(
                                    chat_input_bar().child(
                                        chat_composer_shell(chat_input_focused)
                                            .on_mouse_down(
                                                MouseButton::Left,
                                                cx.listener(|this, _, window, cx| {
                                                    cx.focus_view(&this.chat_input, window);
                                                    cx.notify();
                                                }),
                                            )
                                            .when(!self.chat_quotes.is_empty(), |el| {
                                                el.child(
                                                    div()
                                                        .flex()
                                                        .flex_row()
                                                        .flex_wrap()
                                                        .gap_1()
                                                        .w_full()
                                                        .children(
                                                            self.chat_quotes.iter().enumerate().map(
                                                                |(index, quote)| {
                                                                    crate::chrome::attach_tooltip(
                                                                        chat_quote_chip_with_icon(
                                                                            quote.to_chip().icon,
                                                                            quote.chip_label(),
                                                                        ),
                                                                        quote.full_chip_label(),
                                                                    )
                                                                        .on_mouse_down(
                                                                            MouseButton::Left,
                                                                            cx.listener(
                                                                                move |this, _, _, cx| {
                                                                                    cx.stop_propagation();
                                                                                    if index
                                                                                        < this.chat_quotes.len()
                                                                                    {
                                                                                        this.chat_quotes
                                                                                            .remove(index);
                                                                                    }
                                                                                    cx.notify();
                                                                                },
                                                                            ),
                                                                        )
                                                                },
                                                            ),
                                                        ),
                                                )
                                            })
                                            .child(div().w_full().min_w_0().child(chat_input))
                                            .child(
                                                chat_composer_footer()
                                                    .child(
                                                        div()
                                                            .flex()
                                                            .items_center()
                                                            .gap_2()
                                                            .child(
                                                                CaptureRect::new(
                                                                    self.chat_context_menu_anchor.clone(),
                                                                    div()
                                                                        .id("chat-add-context-btn")
                                                                        .flex()
                                                                        .items_center()
                                                                        .justify_center()
                                                                        .w(px(22.))
                                                                        .h(px(22.))
                                                                        .rounded(crate::ui::metrics::radius_sm())
                                                                        .cursor_pointer()
                                                                        .bg(if self.chat_context_menu_open {
                                                                            crate::color_util::theme_token("surface.hover")
                                                                        } else {
                                                                            gpui::hsla(0., 0., 0., 0.)
                                                                        })
                                                                        .hover(|s| s.bg(crate::color_util::theme_token("surface.hover")))
                                                                        .active(|s| s.bg(crate::color_util::theme_token("surface.active")))
                                                                        .tooltip(|_, cx| cx.new(|_| crate::chrome::TooltipLabel(t("chat.context.title"))).into())
                                                                        .child(crate::icons::icon_sized(
                                                                            IconName::Plus,
                                                                            crate::ui::icon_sm(),
                                                                            if self.chat_context_menu_open {
                                                                                crate::color_util::theme_token("fg.primary")
                                                                            } else {
                                                                                crate::color_util::theme_token("fg.muted")
                                                                            },
                                                                        ))
                                                                        .on_mouse_down(
                                                                            MouseButton::Left,
                                                                            cx.listener(|this, _, _, cx| {
                                                                                cx.stop_propagation();
                                                                                this.workspace_menu_open = false;
                                                                                this.account_menu_open = false;
                                                                                this.toolbar_overflow_open = false;
                                                                                this.chat_mode_menu_open = false;
                                                                                this.chat_model_menu_open = false;
                                                                                this.chat_context_menu_open = !this.chat_context_menu_open;
                                                                                cx.notify();
                                                                            }),
                                                                        ),
                                                                )
                                                            )
                                                            .child(
                                                                {
                                                                    let (current_model_display, _is_online, is_model_exhausted) = self.current_chat_model_display();
                                                                    CaptureRect::new(
                                                                        self.chat_model_menu_anchor.clone(),
                                                                        div()
                                                                            .id("chat-composer-model-pill")
                                                                            .flex()
                                                                            .flex_row()
                                                                            .items_center()
                                                                            .gap(px(4.))
                                                                            .px_2()
                                                                            .py(px(2.))
                                                                            .rounded(crate::ui::metrics::radius_sm())
                                                                            .bg(if self.chat_model_menu_open {
                                                                                crate::color_util::theme_token("surface.hover")
                                                                            } else {
                                                                                crate::color_util::theme_token("surface.canvas")
                                                                            })
                                                                            .border_1()
                                                                            .border_color(if is_model_exhausted {
                                                                                crate::color_util::theme_token("sem.warning")
                                                                            } else {
                                                                                crate::ui::style::faint_separator()
                                                                            })
                                                                            .cursor_pointer()
                                                                            .hover(|s| s.bg(crate::color_util::theme_token("surface.hover")))
                                                                            .tooltip(|_, cx| cx.new(|_| crate::chrome::TooltipLabel(t("settings.ai.model"))).into())
                                                                            .child(crate::icons::icon_sized(
                                                                                if is_model_exhausted {
                                                                                    IconName::CircleAlert
                                                                                } else {
                                                                                    IconName::Sparkles
                                                                                },
                                                                                px(11.),
                                                                                if is_model_exhausted {
                                                                                    crate::color_util::theme_token("sem.warning")
                                                                                } else {
                                                                                    crate::color_util::theme_token("accent.primary")
                                                                                },
                                                                            ))
                                                                            .child({
                                                                                let quota_label = if is_model_exhausted {
                                                                                    photonix_i18n::t_or("chat.model.quota_exhausted", "")
                                                                                } else {
                                                                                    String::new()
                                                                                };
                                                                                let mut model_label = current_model_display;
                                                                                if !quota_label.is_empty() {
                                                                                    model_label.push_str(" (");
                                                                                    model_label.push_str(&quota_label);
                                                                                    model_label.push(')');
                                                                                }
                                                                                div()
                                                                                    .text_size(px(11.))
                                                                                    .font_weight(gpui::FontWeight::MEDIUM)
                                                                                    .text_color(if is_model_exhausted {
                                                                                        crate::color_util::theme_token("sem.warning")
                                                                                    } else {
                                                                                        crate::color_util::theme_token("text.primary")
                                                                                    })
                                                                                    .child(model_label)
                                                                            })
                                                                            .child(crate::icons::icon_sized(
                                                                                IconName::ChevronDown,
                                                                                px(9.),
                                                                                crate::color_util::theme_token("text.muted"),
                                                                            ))
                                                                            .on_mouse_down(
                                                                                MouseButton::Left,
                                                                                cx.listener(|this, _, _, cx| {
                                                                                    cx.stop_propagation();
                                                                                    this.workspace_menu_open = false;
                                                                                    this.account_menu_open = false;
                                                                                    this.toolbar_overflow_open = false;
                                                                                    this.chat_mode_menu_open = false;
                                                                                    this.chat_context_menu_open = false;
                                                                                    this.chat_model_menu_open = !this.chat_model_menu_open;
                                                                                    cx.notify();
                                                                                }),
                                                                            ),
                                                                    )
                                                                }
                                                            )
                                                            .child(
                                                                div()
                                                                    .id("chat-ai-settings-btn")
                                                                    .flex()
                                                                    .items_center()
                                                                    .justify_center()
                                                                    .w(px(22.))
                                                                    .h(px(22.))
                                                                    .rounded(crate::ui::metrics::radius_sm())
                                                                    .cursor_pointer()
                                                                    .hover(|s| s.bg(crate::color_util::theme_token("surface.hover")))
                                                                    .active(|s| s.bg(crate::color_util::theme_token("surface.active")))
                                                                    .tooltip(|_, cx| cx.new(|_| crate::chrome::TooltipLabel(t("settings.title"))).into())
                                                                    .child(crate::icons::icon_sized(
                                                                        IconName::Settings,
                                                                        crate::ui::icon_sm(),
                                                                        crate::color_util::theme_token("fg.muted"),
                                                                    ))
                                                                    .on_mouse_down(
                                                                        MouseButton::Left,
                                                                        cx.listener(|this, _, _, cx| {
                                                                            this.open_ai_settings(cx);
                                                                        }),
                                                                    ),
                                                            ),
                                                    )
                                                    .child(
                                                        chat_action_button(
                                                            if self.chat_panel.busy {
                                                                t("action.ai_cancel")
                                                            } else {
                                                                t("chat.send")
                                                            },
                                                            self.chat_panel.busy,
                                                            self.chat_spinner_frame,
                                                        )
                                                        .on_mouse_down(
                                                            MouseButton::Left,
                                                            cx.listener(|this, _, window, cx| {
                                                                if this.chat_panel.busy {
                                                                    this.cancel_chat(cx);
                                                                } else {
                                                                    this.send_chat_message(
                                                                        window, cx,
                                                                    );
                                                                }
                                                            }),
                                                        ),
                                                    ),
                                            ),
                                    ),
                                )
                        )
                    })
                                )
                        .when(
                            !self.focus_mode && bottom_panel != BottomPanel::None,
                            |el| {
                                el.child(
                                    panel_resize_handle_h("bottom-resize", self.panel_resize_drag == Some(PanelResizeDrag::Bottom)).on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|this, event, _, cx| {
                                            this.panel_resize_start(
                                                PanelResizeDrag::Bottom,
                                                event,
                                                cx,
                                            );
                                        }),
                                    ),
                                )
                            },
                        )
                        .when(
                            !self.focus_mode && bottom_panel != BottomPanel::None,
                            |el| {
                                el.child(
                                    bottom_panel_shell()
                                        .h(px(self.bottom_panel_height))
                                        .flex()
                                        .flex_col()
                                        .min_h_0()
                                        .child(
                                            tool_window_tab_bar()
                                                .children(bottom_tabs.iter().copied().map(|tab| {
                                                    let label = if tab == BottomPanel::None {
                                                        String::new()
                                                    } else {
                                                        t(tab.label_key())
                                                    };
                                                    let active = bottom_panel == tab;
                                                    tool_window_tab(label, active).on_mouse_down(
                                                        MouseButton::Left,
                                                        cx.listener(move |this, _, _, cx| {
                                                            this.bottom_panel_preference = Some(tab);
                                                            cx.notify();
                                                        }),
                                                    )
                                                }))
                                                .child(div().flex_1())
                                                .child(
                                                    panel_close_button().on_mouse_down(
                                                        MouseButton::Left,
                                                        cx.listener(move |this, _, window, cx| {
                                                            this.close_bottom_tab(
                                                                bottom_panel,
                                                                window,
                                                                cx,
                                                            );
                                                        }),
                                                    ),
                                                ),
                                        )
                                        .when(bottom_panel == BottomPanel::AiPreview, |el| {
                                            el.child(
                                                div()
                                                    .flex()
                                                    .flex_row()
                                                    .items_center()
                                                    .gap_2()
                                                    .p_2()
                                                    .text_sm()
                                                    .child(self.status_cache.center.clone())
                                                    .child(
                                                        tool_button(t("action.ai_apply"))
                                                            .on_mouse_down(
                                                                MouseButton::Left,
                                                                cx.listener(
                                                                    |this, _, window, cx| {
                                                                        this.editor.update(
                                                                            cx,
                                                                            |ed, cx| {
                                                                                ed.ai_apply(
                                                                                    &AiApply,
                                                                                    window,
                                                                                    cx,
                                                                                );
                                                                            },
                                                                        );
                                                                        cx.notify();
                                                                    },
                                                                ),
                                                            ),
                                                    )
                                                    .child(
                                                        tool_button(t("action.ai_reject"))
                                                            .on_mouse_down(
                                                                MouseButton::Left,
                                                                cx.listener(
                                                                    |this, _, window, cx| {
                                                                        this.editor.update(
                                                                            cx,
                                                                            |ed, cx| {
                                                                                ed.ai_reject(
                                                                                    &AiReject,
                                                                                    window,
                                                                                    cx,
                                                                                );
                                                                            },
                                                                        );
                                                                        cx.notify();
                                                                    },
                                                                ),
                                                            ),
                                                    )
                                                    .child(
                                                        tool_button(t("action.ai_cancel"))
                                                            .on_mouse_down(
                                                                MouseButton::Left,
                                                                cx.listener(
                                                                    |this, _, window, cx| {
                                                                        this.ai_cancel(
                                                                            &AiCancel,
                                                                            window,
                                                                            cx,
                                                                        );
                                                                    },
                                                                ),
                                                            ),
                                                    ),
                                            )
                                        })
                                        .when(
                                            bottom_panel == BottomPanel::SearchResults,
                                            |el| {
                                                el.child(search_results_panel(
                                                    &self.search,
                                                    self.search_scroll.clone(),
                                                    bottom_body_h,
                                                    cx,
                                                ))
                                            },
                                        )
                                        .when(bottom_panel == BottomPanel::Terminal, |el| {
                                            el.child(
                                                terminal_cwd_shell()
                                                    .child(terminal_cwd_label.clone())
                                                    .child(
                                                        div()
                                                            .text_xs()
                                                            .text_color(
                                                                crate::ui::style::muted_fg(),
                                                            )
                                                            .child(t("terminal.external_opened")),
                                                    ),
                                            )
                                        })
                                        .when(bottom_panel == BottomPanel::Diagnostics, |el| {
                                            let message = self.lsp_panel.message.clone();
                                            let rows = self.lsp_panel.diagnostics.clone();
                                            let empty = message.is_empty() && rows.is_empty();
                                            el.child(vertical_scroll_panel(
                                                "bottom-diagnostics",
                                                self.diagnostics_scroll.clone(),
                                                div()
                                                    .w_full()
                                                    .flex()
                                                    .flex_col()
                                                    .p_2()
                                                    .gap_1()
                                                    .when(!message.is_empty(), |el| {
                                                        el.child(
                                                            div()
                                                                .text_xs()
                                                                .text_color(
                                                                    crate::ui::style::muted_fg(),
                                                                )
                                                                .child(message),
                                                        )
                                                    })
                                                    .children(rows.into_iter().map(|line| {
                                                        div().text_xs().child(line)
                                                    }))
                                                    .when(empty, |el| {
                                                        el.child(
                                                            div()
                                                                .text_xs()
                                                                .text_color(
                                                                    crate::ui::style::muted_fg(),
                                                                )
                                                                .child(t("lsp.diagnostics.empty")),
                                                        )
                                                    }),
                                            ))
                                        }),
                                )
                            },
                        )
                    )
            )
            .when(self.search.dialog.open && !self.focus_mode, |el| {
                let has_selection = {
                    let ed = self.editor.read(cx);
                    let r = ed.selected_range_char();
                    r.start < r.end
                };
                let project_roots: Vec<std::path::PathBuf> = self
                    .workspace
                    .as_ref()
                    .map(|ws| ws.all_roots().map(std::path::PathBuf::from).collect())
                    .unwrap_or_default();
                let position = self.search_dialog_position(window);
                let dragging = self.search_dialog_drag.is_some();
                el.child(
                    div()
                        .absolute()
                        .top_0()
                        .left_0()
                        .right_0()
                        .bottom_0()
                        .child(
                            modal_backdrop()
                                .id("search-dialog-backdrop")
                                .child(modal_positioned_shell(
                                    search_dialog(&self.search, has_selection, &project_roots, cx),
                                    position,
                                )),
                        )
                        .when(dragging, |host| {
                            host.child(
                                div()
                                    .id("search-dialog-drag-capture")
                                    .absolute()
                                    .top_0()
                                    .left_0()
                                    .right_0()
                                    .bottom_0()
                                    .occlude()
                                    .cursor(CursorStyle::ClosedHand)
                                    .on_mouse_move(cx.listener(|this, event, _, cx| {
                                        this.search_dialog_drag_move(event, cx);
                                    }))
                                    .on_mouse_up(
                                        MouseButton::Left,
                                        cx.listener(|this, event, _, cx| {
                                            this.search_dialog_drag_end(event, cx);
                                        }),
                                    ),
                            )
                        }),
                )
            })
            .when(self.unsaved_close_prompt && !self.focus_mode, |el| {
                el.child(modal_dialog(
                    elevated_panel_shell()
                        .w(modal_sm_w())
                        .max_w(modal_md_w())
                        .p_3()
                        .shadow_lg()
                        .child(
                            div()
                                .text_sm()
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .mb_2()
                                .child(t("dialog.unsaved.title")),
                        )
                        .child(
                            div()
                                .text_sm()
                                .text_color(theme_token("chrome.muted"))
                                .mb_3()
                                .child(t("dialog.unsaved.body")),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .gap_2()
                                .justify_end()
                                .child(primary_button(t("dialog.unsaved.save")).on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(|this, _, _, cx| {
                                        this.confirm_unsaved_close_save(cx);
                                    }),
                                ))
                                .child(tool_button(t("dialog.unsaved.discard")).on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(|this, _, _, cx| {
                                        this.discard_unsaved_close(cx);
                                    }),
                                ))
                                .child(tool_button(t("dialog.unsaved.cancel")).on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(|this, _, _, cx| {
                                        this.cancel_unsaved_close_prompt(cx);
                                    }),
                                )),
                        ),
                ))
            })
            .when(self.switch_confirm_prompt.is_some() && !self.focus_mode, |el| {
                el.child(modal_dialog(
                    elevated_panel_shell()
                        .w(modal_sm_w())
                        .max_w(modal_md_w())
                        .p_3()
                        .shadow_lg()
                        .child(
                            div()
                                .text_sm()
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .mb_2()
                                .child(t("dialog.switch_target.title")),
                        )
                        .child(
                            div()
                                .text_sm()
                                .text_color(theme_token("chrome.muted"))
                                .mb_3()
                                .child(t("dialog.switch_target.body")),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .gap_2()
                                .justify_end()
                                .child(primary_button(t("action.confirm")).on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(|this, _, _, cx| {
                                        this.confirm_switch_target(cx);
                                    }),
                                ))
                                .child(tool_button(t("dialog.unsaved.cancel")).on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(|this, _, _, cx| {
                                        this.cancel_switch_target(cx);
                                    }),
                                )),
                        ),
                ))
            })
            .when(self.switch_save_prompt.is_some() && !self.focus_mode, |el| {
                el.child(modal_dialog(
                    elevated_panel_shell()
                        .w(modal_sm_w())
                        .max_w(modal_md_w())
                        .p_3()
                        .shadow_lg()
                        .child(
                            div()
                                .text_sm()
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .mb_2()
                                .child(t("dialog.unsaved.title")),
                        )
                        .child(
                            div()
                                .text_sm()
                                .text_color(theme_token("chrome.muted"))
                                .mb_3()
                                .child(t("dialog.unsaved.body")),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .gap_2()
                                .justify_end()
                                .child(primary_button(t("dialog.unsaved.save")).on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(|this, _, _, cx| {
                                        this.confirm_switch_save(cx);
                                    }),
                                ))
                                .child(tool_button(t("dialog.unsaved.discard")).on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(|this, _, _, cx| {
                                        this.discard_switch_save(cx);
                                    }),
                                ))
                                .child(tool_button(t("dialog.unsaved.cancel")).on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(|this, _, _, cx| {
                                        this.cancel_switch_save(cx);
                                    }),
                                )),
                        ),
                ))
            })
            .when(self.text_prompt.is_some() && !self.search.dialog.open, |el| {
                let kind = self.text_prompt.expect("checked above");
                let prompt_input = self.text_prompt_input.clone();
                el.child(modal_dialog(
                    elevated_panel_shell()
                        .w(modal_sm_w())
                        .p_3()
                        .shadow_lg()
                        .child(
                            div()
                                .text_sm()
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .mb_2()
                                .child(t(kind.title_key())),
                        )
                        .child(prompt_input)
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .gap_2()
                                .mt_3()
                                .justify_end()
                                .child(tool_button(t("action.confirm")).on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(|this, _, window, cx| {
                                        this.apply_text_prompt(window, cx);
                                    }),
                                ))
                                .child(tool_button(t("action.cancel")).on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(|this, _, _, cx| {
                                        this.close_text_prompt(cx);
                                    }),
                                )),
                        ),
                ))
            })
            .when(self.locale_picker_open && !self.focus_mode, |el| {
                let current = load_user_settings().locale;
                el.child(modal_dialog(
                    elevated_panel_shell()
                        .w(modal_sm_w())
                        .p_3()
                        .shadow_lg()
                        .child(
                            div()
                                .text_sm()
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .mb_2()
                                .child(t("command.locale.pick")),
                        )
                        .child(
                            settings_radio_group(
                                locale_setting_tags()
                                    .into_iter()
                                    .map(|tag| {
                                        let label = label_for_setting_tag(tag);
                                        let tag_owned = tag.to_string();
                                        settings_radio_option(
                                            label,
                                            is_locale_selected(&current, tag),
                                        )
                                        .on_mouse_down(
                                            MouseButton::Left,
                                            cx.listener(move |this, _, window, cx| {
                                                this.pick_locale(tag_owned.clone(), window, cx);
                                            }),
                                        )
                                    })
                                    .collect(),
                            ),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .gap_2()
                                .mt_3()
                                .justify_end()
                                .child(tool_button(t("action.cancel")).on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(|this, _, _, cx| {
                                        this.close_locale_picker(cx);
                                    }),
                                )),
                        ),
                ))
            })
            .when(self.command_palette_open && !self.focus_mode, |el| {
                // Plan 三期 U4.4: re-filter only when the query changed.
                if self.palette_filter_cache.0 != self.palette_query {
                    self.palette_filter_cache.0 = self.palette_query.clone();
                    self.palette_filter_cache.1 = filter_commands_grouped(&self.palette_query);
                }
                let groups = self.palette_filter_cache.1.clone();
                let palette_input = self.palette_input.clone();
                el.child(modal_dialog(
                    elevated_panel_shell()
                        .w(modal_md_w())
                        .p_3()
                        .shadow_lg()
                        .key_context("CommandPalette")
                        .on_action(cx.listener(Self::palette_confirm))
                        .on_action(cx.listener(Self::palette_cancel))
                        .child(t("command.palette"))
                        .child(palette_input)
                        .child(
                            vertical_scroll_panel(
                                "command-palette-list",
                                self.palette_scroll.clone(),
                                div()
                                    .max_h(palette_list_max_h())
                                    .children(groups.into_iter().enumerate().flat_map(
                                        |(gi, (group, items))| {
                                            std::iter::once(
                                                div()
                                                    .text_xs()
                                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                                    .text_color(theme_token("chrome.muted"))
                                                    .when(gi > 0, |el| el.mt_2())
                                                    .py_1()
                                                    .child(group),
                                            )
                                            .chain(items.into_iter().take(16).map(
                                                |(reference, label)| {
                                                    let icon = command_icon(&reference);
                                                    menu_dropdown_item(label, Some(icon))
                                                        .on_mouse_down(
                                                            MouseButton::Left,
                                                            cx.listener(
                                                                move |this, _, window, cx| {
                                                                    this.run_palette_command(
                                                                        reference.clone(),
                                                                        window,
                                                                        cx,
                                                                    );
                                                                },
                                                            ),
                                                        )
                                                },
                                            ))
                                        },
                                    )),
                            ),
                        ),
                ))
            })
            .when(self.nav_picker_open && !self.focus_mode, |el| {
                if !self.nav_picker_focus.is_focused(window) {
                    self.nav_picker_focus.focus(window);
                }
                let candidates = self.nav_picker_candidates.clone();
                let selected = self.nav_picker_selected;
                let count = candidates.len();
                el.child(modal_dialog(
                    elevated_panel_shell()
                        .w(modal_md_w())
                        .p_3()
                        .shadow_lg()
                        .track_focus(&self.nav_picker_focus)
                        .key_context("NavModal")
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .justify_between()
                                .items_center()
                                .mb_2()
                                .child(
                                    div()
                                        .text_sm()
                                        .font_weight(gpui::FontWeight::SEMIBOLD)
                                        .child(
                                            photonix_i18n::translate(
                                                "nav.picker_title",
                                                &[("count", &count.to_string())],
                                            )
                                            .unwrap_or_else(|_| count.to_string()),
                                        ),
                                )
                                .child(
                                    panel_close_button().on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|this, _, _, cx| {
                                            this.nav_picker_open = false;
                                            cx.notify();
                                        }),
                                    ),
                                ),
                        )
                        .child(
                            vertical_scroll_panel(
                                "nav-picker-list",
                                self.nav_picker_scroll.clone(),
                                div()
                                    .max_h(palette_list_max_h())
                                    .children(candidates.into_iter().enumerate().map(|(idx, cand)| {
                                        let is_sel = idx == selected;
                                        let badge_str = cand.source.badge();
                                        let badge_bg = match cand.source {
                                            NavCandidateSource::Lsp => theme_token("sem.success"),
                                            NavCandidateSource::SymbolIndex => theme_token("accent.primary"),
                                            NavCandidateSource::TextSearch => theme_token("sem.warn"),
                                        };
                                        let kind_str = cand.symbol_kind.map(|k| k.badge()).unwrap_or("");
                                        let file_label = cand
                                            .path
                                            .file_name()
                                            .map(|n| n.to_string_lossy().to_string())
                                            .unwrap_or_else(|| cand.path.display().to_string());
                                        let loc_label = format!("{}:{}:{}", file_label, cand.line + 1, cand.col + 1);
                                        let preview = cand.preview_line.clone();
                                        let cand_clone = cand.clone();

                                        div()
                                            .flex()
                                            .flex_col()
                                            .p_2()
                                            .mb_1()
                                            .rounded_sm()
                                            .cursor(CursorStyle::PointingHand)
                                            .when(is_sel, |el| el.bg(theme_token("list.selected")))
                                            .when(!is_sel, |el| el.hover(|h| h.bg(theme_token("list.hover"))))
                                            .on_mouse_down(
                                                MouseButton::Left,
                                                cx.listener(move |this, _, _, cx| {
                                                    this.jump_to_candidate(&cand_clone, cx);
                                                }),
                                            )
                                            .child(
                                                div()
                                                    .flex()
                                                    .flex_row()
                                                    .items_center()
                                                    .gap_2()
                                                    .child(
                                                        div()
                                                            .text_xs()
                                                            .font_weight(gpui::FontWeight::BOLD)
                                                            .text_color(badge_bg)
                                                            .child(badge_str),
                                                    )
                                                    .when(!kind_str.is_empty(), |el| {
                                                        el.child(
                                                            div()
                                                                .text_xs()
                                                                .px_1()
                                                                .rounded_xs()
                                                                .bg(theme_token("chrome.button.bg"))
                                                                .text_color(theme_token("editor.fg"))
                                                                .child(kind_str),
                                                        )
                                                    })
                                                    .child(
                                                        div()
                                                            .text_xs()
                                                            .text_color(theme_token("chrome.muted"))
                                                            .child(loc_label),
                                                    ),
                                            )
                                            .when(!preview.is_empty(), |el| {
                                                el.child(
                                                    div()
                                                        .text_xs()
                                                        .mt_1()
                                                        .font_family(crate::design::typography::editor_font_family())
                                                        .child(preview),
                                                )
                                            })
                                    })),
                            ),
                        ),
                ))
            })
            .when(self.workspace_symbols_open && !self.focus_mode, |el| {
                self.sync_workspace_symbols_query(cx);
                let results = self.workspace_symbols_results.clone();
                let sym_input = self.workspace_symbols_input.clone();
                let count = results.len();
                el.child(modal_dialog(
                    elevated_panel_shell()
                        .w(modal_md_w())
                        .p_3()
                        .shadow_lg()
                        .key_context("NavModal")
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .justify_between()
                                .items_center()
                                .mb_2()
                                .child(
                                    div()
                                        .text_sm()
                                        .font_weight(gpui::FontWeight::SEMIBOLD)
                                        .child(
                                            photonix_i18n::translate(
                                                "workspace_symbols.title",
                                                &[("count", &count.to_string())],
                                            )
                                            .unwrap_or_else(|_| count.to_string()),
                                        ),
                                )
                                .child(
                                    panel_close_button().on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|this, _, _, cx| {
                                            this.workspace_symbols_open = false;
                                            cx.notify();
                                        }),
                                    ),
                                ),
                        )
                        .child(sym_input)
                        .child(
                            vertical_scroll_panel(
                                "ws-symbols-list",
                                self.workspace_symbols_scroll.clone(),
                                div()
                                    .max_h(palette_list_max_h())
                                    .children(results.into_iter().take(40).enumerate().map(|(idx, sym)| {
                                        let is_sel = idx == self.workspace_symbols_selected;
                                        let kind_str = sym.kind.badge();
                                        let file_label = sym
                                            .path
                                            .file_name()
                                            .map(|n| n.to_string_lossy().to_string())
                                            .unwrap_or_else(|| sym.path.display().to_string());
                                        let loc_label = format!("{}:{}:{}", file_label, sym.line + 1, sym.col + 1);
                                        let detail = sym.detail.clone().unwrap_or_default();
                                        let sym_cand = NavCandidate {
                                            source: NavCandidateSource::SymbolIndex,
                                            path: sym.path.clone(),
                                            line: sym.line,
                                            col: sym.col,
                                            end_line: sym.end_line,
                                            end_col: sym.end_col,
                                            symbol_kind: Some(sym.kind),
                                            preview_line: detail.clone(),
                                            container: sym.container_name.clone(),
                                        };

                                        div()
                                            .flex()
                                            .flex_col()
                                            .p_2()
                                            .mb_1()
                                            .rounded_sm()
                                            .cursor(CursorStyle::PointingHand)
                                            .when(is_sel, |el| el.bg(theme_token("list.selected")))
                                            .when(!is_sel, |el| el.hover(|h| h.bg(theme_token("list.hover"))))
                                            .on_mouse_down(
                                                MouseButton::Left,
                                                cx.listener(move |this, _, _, cx| {
                                                    this.workspace_symbols_open = false;
                                                    this.jump_to_candidate(&sym_cand, cx);
                                                }),
                                            )
                                            .child(
                                                div()
                                                    .flex()
                                                    .flex_row()
                                                    .items_center()
                                                    .gap_2()
                                                    .child(
                                                        div()
                                                            .text_xs()
                                                            .px_1()
                                                            .rounded_xs()
                                                            .bg(theme_token("chrome.button.bg"))
                                                            .text_color(theme_token("editor.fg"))
                                                            .child(kind_str),
                                                    )
                                                    .child(
                                                        div()
                                                            .text_xs()
                                                            .font_weight(gpui::FontWeight::SEMIBOLD)
                                                            .child(sym.name),
                                                    )
                                                    .child(
                                                        div()
                                                            .text_xs()
                                                            .text_color(theme_token("chrome.muted"))
                                                            .child(loc_label),
                                                    ),
                                            )
                                            .when(!detail.is_empty(), |el| {
                                                el.child(
                                                    div()
                                                        .text_xs()
                                                        .mt_1()
                                                        .font_family(crate::design::typography::editor_font_family())
                                                        .child(detail),
                                                )
                                            })
                                    })),
                            ),
                        ),
                ))
            })
            .when_some(self.chat_context_picker.as_ref(), |el, picker| {
                let items = self.filtered_chat_context_items(cx);
                let count = items.len();
                let title = match picker.kind {
                    ChatContextPickerKind::File => t("chat.context.select_file"),
                    ChatContextPickerKind::Folder => t("chat.context.select_folder"),
                };
                let picker_input = picker.input.clone();
                let scroll = picker.scroll.clone();
                let selected = picker.selected;
                let is_folder = picker.kind == ChatContextPickerKind::Folder;
                let ws_root = self.workspace.as_ref().map(|w| w.root.clone());

                el.child(modal_dialog(
                    elevated_panel_shell()
                        .w(modal_md_w())
                        .p_3()
                        .shadow_lg()
                        .key_context("NavModal")
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .justify_between()
                                .items_center()
                                .mb_2()
                                .child(
                                    div()
                                        .text_sm()
                                        .font_weight(gpui::FontWeight::SEMIBOLD)
                                        .child(format!("{title} ({count})")),
                                )
                                .child(
                                    panel_close_button().on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|this, _, window, cx| {
                                            this.chat_context_picker = None;
                                            cx.focus_view(&this.chat_input, window);
                                            cx.notify();
                                        }),
                                    ),
                                ),
                        )
                        .child(picker_input)
                        .child(
                            vertical_scroll_panel(
                                "chat-context-picker-list",
                                scroll,
                                div()
                                    .max_h(palette_list_max_h())
                                    .children(items.into_iter().take(50).enumerate().map(|(idx, path)| {
                                        let is_sel = idx == selected;
                                        let path_for_action = path.clone();
                                        let (name, rel_dir) = if let Some(root) = &ws_root {
                                            if path == *root {
                                                (
                                                    root.file_name()
                                                        .map(|n| n.to_string_lossy().to_string())
                                                        .unwrap_or_else(|| ".".to_string()),
                                                    ".".to_string(),
                                                )
                                            } else {
                                                let rel = path.strip_prefix(root).unwrap_or(&path);
                                                let file_name = path
                                                    .file_name()
                                                    .map(|n| n.to_string_lossy().to_string())
                                                    .unwrap_or_default();
                                                let parent_rel = rel
                                                    .parent()
                                                    .map(|p| p.to_string_lossy().replace('\\', "/"))
                                                    .unwrap_or_default();
                                                (file_name, parent_rel)
                                            }
                                        } else {
                                            let file_name = path
                                                .file_name()
                                                .map(|n| n.to_string_lossy().to_string())
                                                .unwrap_or_else(|| path.display().to_string());
                                            (file_name, String::new())
                                        };

                                        div()
                                            .flex()
                                            .flex_row()
                                            .items_center()
                                            .justify_between()
                                            .p_2()
                                            .mb_1()
                                            .rounded_sm()
                                            .cursor(CursorStyle::PointingHand)
                                            .when(is_sel, |el| el.bg(theme_token("list.selected")))
                                            .when(!is_sel, |el| el.hover(|h| h.bg(theme_token("list.hover"))))
                                            .on_mouse_down(
                                                MouseButton::Left,
                                                cx.listener(move |this, _, window, cx| {
                                                    this.confirm_chat_context_picker(&path_for_action, window, cx);
                                                }),
                                            )
                                            .child(
                                                div()
                                                    .flex()
                                                    .flex_row()
                                                    .items_center()
                                                    .gap_2()
                                                    .min_w_0()
                                                    .child(crate::ui::icons::file_icon_element(
                                                        &path,
                                                        is_folder,
                                                        false,
                                                        px(14.),
                                                    ))
                                                    .child(
                                                        div()
                                                            .text_xs()
                                                            .font_weight(gpui::FontWeight::MEDIUM)
                                                            .text_color(theme_token("text.primary"))
                                                            .child(name),
                                                    )
                                                    .when(!rel_dir.is_empty(), |el| {
                                                        el.child(
                                                            div()
                                                                .text_xs()
                                                                .text_color(theme_token("text.muted"))
                                                                .child(rel_dir),
                                                        )
                                                    }),
                                            )
                                    })),
                            ),
                        ),
                ))
            })
            .when(self.hover_card.is_some() && !self.focus_mode, |el| {
                let card = self.hover_card.as_ref().unwrap();
                let content = card.content.clone();
                el.child(
                    div()
                        .absolute()
                        .top(px(40.0))
                        .left(px(80.0))
                        .max_w(px(600.0))
                        .max_h(px(320.0))
                        .overflow_hidden()
                        .bg(theme_token("surface.elevated"))
                        .border_1()
                        .border_color(theme_token("border.subtle"))
                        .rounded_md()
                        .shadow_lg()
                        .p_3()
                        .font_family(crate::design::typography::editor_font_family())
                        .text_size(px(13.0))
                        .text_color(theme_token("editor.fg"))
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap_2()
                                .child(
                                    div()
                                        .flex()
                                        .flex_row()
                                        .justify_between()
                                        .items_center()
                                        .pb_1()
                                        .border_b_1()
                                        .border_color(theme_token("border.subtle"))
                                        .child(
                                            div()
                                                .text_xs()
                                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                                .text_color(theme_token("syntax.function"))
                                                .child(t("lsp.hover.title")),
                                        )
                                        .child(
                                            div()
                                                .cursor_pointer()
                                                .text_xs()
                                                .text_color(theme_token("chrome.muted"))
                                                .hover(|h| h.text_color(theme_token("editor.fg")))
                                                .child("✕")
                                                .on_mouse_down(
                                                    MouseButton::Left,
                                                    cx.listener(|this, _, _, cx| {
                                                        this.hover_card = None;
                                                        this.hover_generation = this.hover_generation.wrapping_add(1);
                                                        cx.notify();
                                                    }),
                                                ),
                                        ),
                                )
                                .child(
                                    div()
                                        .text_xs()
                                        .whitespace_normal()
                                        .line_height(px(18.0))
                                        .child(content),
                                ),
                        ),
                )
            })
            .when(self.ai_file_confirm.is_some() && !self.focus_mode, |el| {
                let confirm = self.ai_file_confirm.clone().unwrap();
                el.child(modal_dialog(
                    elevated_panel_shell()
                        .w(modal_sm_w())
                        .max_w(modal_md_w())
                        .p_3()
                        .shadow_lg()
                        .child(confirm.title())
                        .child(confirm.hint())
                        .children(confirm.paths.iter().enumerate().map(|(idx, path)| {
                            let checked = confirm.selected.get(idx).copied().unwrap_or(false);
                            checkbox_option(path.clone(), checked, true)
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(move |this, _, _, cx| {
                                        this.toggle_ai_file_confirm(idx, cx);
                                    }),
                                )
                        }))
                        .child(tool_button(t("dialog.ai.files_select_all")).on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, _, _, cx| {
                                this.select_all_ai_files(cx);
                            }),
                        ))
                        .child(tool_button(t("action.confirm")).on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, _, window, cx| {
                                this.confirm_ai_file_confirm(window, cx);
                            }),
                        ))
                        .child(tool_button(t("action.cancel")).on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, _, _, cx| {
                                this.cancel_ai_file_confirm(cx);
                            }),
                        )),
                ))
            })
            .when(self.agent_scope_waiting && !self.focus_mode, |el| {
                let open_files: Vec<String> = self
                    .documents
                    .tabs()
                    .map(|(_, t)| t.to_string())
                    .collect();
                let user_message = self
                    .chat_panel
                    .messages
                    .iter()
                    .rev()
                    .find(|m| m.role == crate::chat_panel::ChatRole::User)
                    .map(|m| m.content.as_str())
                    .unwrap_or("");
                let in_scope =
                    crate::agent_scope_confirm::predict_in_scope_files(user_message, &open_files);
                let scope = AgentScopeConfirmState {
                    workspace_root: self
                        .workspace
                        .as_ref()
                        .map(|w| w.root.display().to_string())
                        .unwrap_or_default(),
                    in_scope_files: in_scope,
                    touched_so_far: self.agent_touched_files.clone(),
                };
                el.child(modal_dialog(
                    elevated_panel_shell()
                        .w(modal_sm_w())
                        .max_w(modal_md_w())
                        .p_3()
                        .shadow_lg()
                        .child(scope.title())
                        .child(scope.hint())
                        .child(scope.workspace_label())
                        .child(scope.in_scope_label())
                        .children(
                            scope
                                .in_scope_files
                                .iter()
                                .map(|f| div().text_xs().child(f.clone())),
                        )
                        .when(!scope.touched_so_far.is_empty(), |el| {
                            el.child(scope.touched_label()).children(
                                scope
                                    .touched_so_far
                                    .iter()
                                    .map(|f| div().text_xs().child(f.clone())),
                            )
                        })
                        .child(tool_button(t("agent.scope.confirm")).on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, _, window, cx| {
                                this.confirm_agent_scope(window, cx);
                            }),
                        ))
                        .child(tool_button(t("action.cancel")).on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, _, _, cx| {
                                this.cancel_agent_scope(cx);
                            }),
                        )),
                ))
            })
            .when(self.permission_prompt.is_some() && !self.focus_mode, |el| {
                let prompt = self.permission_prompt.clone().unwrap();
                el.child(modal_dialog(
                    elevated_panel_shell()
                        .w(modal_sm_w())
                        .max_w(modal_md_w())
                        .p_3()
                        .shadow_lg()
                        .child(prompt.title())
                        .child(prompt.summary())
                        .child(prompt.hint())
                        .when_some(prompt.diff_preview.clone(), |el, diff| {
                            el.child(
                                div()
                                    .mt_1()
                                    .text_xs()
                                    .child(diff.chars().take(2000).collect::<String>()),
                            )
                        })
                        .child(tool_button(t("agent.permission.once")).on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, _, _, cx| {
                                this.reply_permission_once(cx);
                            }),
                        ))
                        .child(tool_button(t("agent.permission.always")).on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, _, _, cx| {
                                this.reply_permission_always(cx);
                            }),
                        ))
                        .child(tool_button(t("agent.permission.reject")).on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, _, _, cx| {
                                this.reply_permission_reject(cx);
                            }),
                        )),
                ))
            })

            .when(self.show_about && !self.focus_mode, |el| {
                let version = photonix_update::current_app_version();
                let channel = photonix_settings::with_user_settings(|s| s.update_channel.clone());
                let flavor = photonix_update::detect_flavor().to_string();
                let os = std::env::consts::OS;
                let arch = std::env::consts::ARCH;
                let platform_info = format!("{}/{}", os, arch);

                el.child(
                    modal_dialog(
                        modal_panel()
                            .w(px(460.))
                            .max_w(modal_md_w())
                            .p_5()
                            .flex()
                            .flex_col()
                            .gap_4()
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_start()
                                    .justify_between()
                                    .child(
                                        div()
                                            .flex()
                                            .flex_row()
                                            .items_center()
                                            .gap_3()
                                            .child(crate::icons::app_icon(px(48.)))
                                            .child(
                                                div()
                                                    .flex()
                                                    .flex_col()
                                                    .gap_1()
                                                    .child(
                                                        div()
                                                            .flex()
                                                            .flex_row()
                                                            .items_center()
                                                            .gap_2()
                                                            .child(
                                                                div()
                                                                    .text_lg()
                                                                    .font_weight(gpui::FontWeight::BOLD)
                                                                    .text_color(theme_token("fg.primary"))
                                                                    .child(t("app.title")),
                                                            )
                                                            .child(
                                                                div()
                                                                    .text_xs()
                                                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                                                    .px_2()
                                                                    .py(px(1.5))
                                                                    .rounded_md()
                                                                    .bg(theme_token("chrome.button.hover"))
                                                                    .text_color(theme_token("fg.primary"))
                                                                    .child(format!("v{}", version)),
                                                            ),
                                                    )
                                                    .child(
                                                        div()
                                                            .text_sm()
                                                            .text_color(theme_token("fg.primary"))
                                                            .child(t("about.description")),
                                                    ),
                                            ),
                                    )
                                    .child(
                                        panel_close_button().on_mouse_down(
                                            MouseButton::Left,
                                            cx.listener(|this, _, _, cx| {
                                                this.show_about = false;
                                                cx.notify();
                                            }),
                                        ),
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap_2()
                                    .p_3()
                                    .rounded_md()
                                    .bg(theme_token("chrome.button.hover").opacity(0.35))
                                    .border_1()
                                    .border_color(crate::ui::style::faint_separator())
                                    .when(crate::host::app_host().updater_enabled(), |el| {
                                        el.child(about_info_row(t("about.channel"), &channel))
                                    })
                                    .child(about_info_row(t("about.flavor"), &flavor))
                                    .child(about_info_row(
                                        photonix_i18n::t_or("about.license", "License"),
                                        "Apache-2.0 (+ TRADEMARKS.md)",
                                    ))
                                    .child(about_info_row(t("about.platform"), &platform_info)),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .justify_end()
                                    .pt_1()
                                    .child(
                                        primary_button(t("about.website")).on_mouse_down(
                                            MouseButton::Left,
                                            cx.listener(|this, _, _, _| {
                                                this.update_controller.open_external_url(
                                                    crate::host::app_host().website_url(),
                                                );
                                            }),
                                        ),
                                    ),
                            ),
                    )
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _, _, cx| {
                            this.show_about = false;
                            cx.notify();
                        }),
                    ),
                )
            })
            .when(self.update_prompt.is_some() && !self.focus_mode, |el| {
                let prompt = self.update_prompt.clone().unwrap();
                let icon = match prompt.action {
                    crate::update_ui::UpdatePromptAction::Error { .. } => IconName::CircleAlert,
                    _ => IconName::Sparkles,
                };

                el.child(
                    modal_dialog(
                        modal_panel()
                            .w(px(420.))
                            .max_w(modal_md_w())
                            .p_5()
                            .flex()
                            .flex_col()
                            .gap_4()
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .justify_between()
                                    .child(
                                        div()
                                            .flex()
                                            .flex_row()
                                            .items_center()
                                            .gap_2()
                                            .child(crate::icons::icon_sized(
                                                icon,
                                                crate::ui::metrics::icon_md(),
                                                theme_token("fg.primary"),
                                            ))
                                            .child(
                                                div()
                                                    .text_base()
                                                    .font_weight(gpui::FontWeight::BOLD)
                                                    .text_color(theme_token("fg.primary"))
                                                    .child(prompt.title),
                                            ),
                                    )
                                    .child(
                                        panel_close_button().on_mouse_down(
                                            MouseButton::Left,
                                            cx.listener(|this, _, _, cx| {
                                                this.update_prompt = None;
                                                cx.notify();
                                            }),
                                        ),
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap_2()
                                    .p_3()
                                    .rounded_md()
                                    .bg(theme_token("chrome.button.hover").opacity(0.35))
                                    .border_1()
                                    .border_color(crate::ui::style::faint_separator())
                                    .child(
                                        div()
                                            .text_sm()
                                            .text_color(theme_token("fg.primary"))
                                            .child(prompt.message),
                                    )
                                    .when_some(prompt.hint, |body, hint| {
                                        body.child(
                                            div()
                                                .text_xs()
                                                .text_color(theme_token("chrome.muted"))
                                                .child(hint),
                                        )
                                    }),
                            )
                            .child(match prompt.action {
                                crate::update_ui::UpdatePromptAction::Error { open_logs } => {
                                    div()
                                        .flex()
                                        .flex_row()
                                        .justify_end()
                                        .gap_2()
                                        .when(open_logs, |row| {
                                            row.child(
                                                tool_button(t("update.error.open_logs"))
                                                    .on_mouse_down(
                                                        MouseButton::Left,
                                                        cx.listener(|this, _, _, cx| {
                                                            this.update_controller
                                                                .open_logs_folder();
                                                            this.update_prompt = None;
                                                            cx.notify();
                                                        }),
                                                    ),
                                            )
                                        })
                                        .child(
                                            primary_button(t("action.confirm")).on_mouse_down(
                                                MouseButton::Left,
                                                cx.listener(|this, _, _, cx| {
                                                    this.update_prompt = None;
                                                    cx.notify();
                                                }),
                                            ),
                                        )
                                }
                                crate::update_ui::UpdatePromptAction::External { url } => {
                                    div()
                                        .flex()
                                        .flex_row()
                                        .justify_end()
                                        .gap_2()
                                        .child(
                                            tool_button(t("action.cancel")).on_mouse_down(
                                                MouseButton::Left,
                                                cx.listener(|this, _, _, cx| {
                                                    this.update_prompt = None;
                                                    cx.notify();
                                                }),
                                            ),
                                        )
                                        .child(
                                            primary_button(t("action.confirm")).on_mouse_down(
                                                MouseButton::Left,
                                                cx.listener(move |this, _, _, cx| {
                                                    this.update_controller
                                                        .open_external_url(&url);
                                                    this.update_prompt = None;
                                                    cx.notify();
                                                }),
                                            ),
                                        )
                                }
                                crate::update_ui::UpdatePromptAction::Managed
                                | crate::update_ui::UpdatePromptAction::UpToDate => {
                                    div()
                                        .flex()
                                        .flex_row()
                                        .justify_end()
                                        .child(
                                            primary_button(t("action.confirm")).on_mouse_down(
                                                MouseButton::Left,
                                                cx.listener(|this, _, _, cx| {
                                                    this.update_prompt = None;
                                                    cx.notify();
                                                }),
                                            ),
                                        )
                                }
                                crate::update_ui::UpdatePromptAction::Restart { notes_url } => {
                                    div()
                                        .flex()
                                        .flex_row()
                                        .justify_end()
                                        .gap_2()
                                        .when_some(notes_url, |row, url| {
                                            row.child(
                                                tool_button(t("about.website")).on_mouse_down(
                                                    MouseButton::Left,
                                                    cx.listener(move |this, _, _, _| {
                                                        this.update_controller
                                                            .open_external_url(&url);
                                                    }),
                                                ),
                                            )
                                        })
                                        .child(
                                            tool_button(t("action.cancel")).on_mouse_down(
                                                MouseButton::Left,
                                                cx.listener(|this, _, _, cx| {
                                                    this.update_prompt = None;
                                                    cx.notify();
                                                }),
                                            ),
                                        )
                                        .child(
                                            primary_button(t("update.action.restart_now"))
                                                .on_mouse_down(
                                                    MouseButton::Left,
                                                    cx.listener(|this, _, _, cx| {
                                                        this.update_prompt = None;
                                                        this.restart_for_update(cx);
                                                    }),
                                                ),
                                        )
                                }
                            }),
                    )
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _, _, cx| {
                            this.update_prompt = None;
                            cx.notify();
                        }),
                    ),
                )
            })
            .when(
                self.show_welcome
                    && !self.focus_mode
                    && !self.documents.has_documents()
                    && self.workspace.is_none(),
                |el| {
                let entries = self.welcome_entries_cache.clone();
                let draft_locale = self.welcome_draft_locale.clone();
                let draft_appearance = self.welcome_draft_appearance.clone();
                let draft_ai = self.welcome_draft_ai;
                el.child(modal_dialog(
                    modal_panel()
                        .w(modal_md_w())
                        .max_h(modal_md_w())
                        .flex()
                        .flex_col()
                        .p_4()
                        .gap_1()
                        .text_sm()
                        .child(empty_state_hero(t("welcome.title"), t("welcome.subtitle")))
                        .children(entries.into_iter().filter_map(|entry| {
                            match entry {
                                crate::welcome::WelcomeEntry::Heading(text) => {
                                    if text == t("welcome.title") || text == t("welcome.subtitle") {
                                        None
                                    } else {
                                        Some(empty_state_heading(text).into_any_element())
                                    }
                                }
                                crate::welcome::WelcomeEntry::Path {
                                    path,
                                    label,
                                    is_workspace,
                                } => {
                                    let icon = if is_workspace {
                                        IconName::Folder
                                    } else {
                                        IconName::FileText
                                    };
                                    Some(
                                        empty_state_action_row(icon, label)
                                            .on_mouse_down(
                                                MouseButton::Left,
                                                cx.listener(move |this, _, _, cx| {
                                                    this.open_welcome_path(
                                                        path.clone(),
                                                        is_workspace,
                                                        cx,
                                                    );
                                                }),
                                            )
                                            .into_any_element(),
                                    )
                                }
                            }
                        }))
                        .child(settings_section_heading(t("welcome.pick_language")))
                        .children(
                            locale_setting_tags()
                                .into_iter()
                                .map(|tag| {
                                    let label = label_for_setting_tag(tag);
                                    let tag_owned = tag.to_string();
                                    settings_radio_option(
                                        label,
                                        is_locale_selected(&draft_locale, tag),
                                    )
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(move |this, _, window, cx| {
                                            this.welcome_draft_locale = tag_owned.clone();
                                            apply_locale_setting(&tag_owned);
                                            this.after_appearance_change(Some(window), cx);
                                            cx.notify();
                                        }),
                                    )
                                })
                                .collect::<Vec<_>>(),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(theme_token("chrome.muted"))
                                .mt_2()
                                .child(photonix_i18n::format_shortcuts_hint()),
                        )
                        .child(settings_section_heading(t("welcome.pick_theme")))
                        .child(
                            settings_radio_option(t("theme.light"), draft_appearance == "light")
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(|this, _, _, cx| {
                                        this.welcome_draft_appearance = "light".into();
                                        cx.notify();
                                    }),
                                ),
                        )
                        .child(
                            settings_radio_option(t("theme.dark"), draft_appearance == "dark")
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(|this, _, _, cx| {
                                        this.welcome_draft_appearance = "dark".into();
                                        cx.notify();
                                    }),
                                ),
                        )
                        .child(
                            settings_radio_option(t("theme.system"), draft_appearance == "system")
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(|this, _, _, cx| {
                                        this.welcome_draft_appearance = "system".into();
                                        cx.notify();
                                    }),
                                ),
                        )
                        .child(
                            settings_toggle_option(t("settings.ai.enabled"), draft_ai)
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(|this, _, _, cx| {
                                        this.welcome_draft_ai = !this.welcome_draft_ai;
                                        cx.notify();
                                    }),
                                ),
                        )
                        .child(primary_button(t("welcome.get_started")).on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, _, window, cx| {
                                this.complete_first_run(window, cx);
                            }),
                        )),
                ))
            })
            .when(self.settings.open && !self.focus_mode, |el| {
                let category = self.settings.category;
                let draft = self.settings.draft.clone();
                let has_workspace = self.workspace.is_some();
                let title = if self.settings.is_dirty() {
                    format!("{} *", t("settings.title"))
                } else {
                    t("settings.title")
                };
                let save_error = self.settings.save_error.clone();
                el.child(settings_modal_shell(
                    title,
                    settings_close_button().on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _, window, cx| {
                            this.cancel_settings(Some(window), cx);
                        }),
                    ),
                    div().children(SettingsCategory::all().iter().copied().map(|cat| {
                        settings_nav_item(category_label(cat), cat == category, cat.icon())
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |this, _, _, cx| {
                                    this.settings.category = cat;
                                    this.settings.open_select = None;
                                    cx.notify();
                                }),
                            )
                    })),
                    self.settings_scroll.clone(),
                    Self::settings_category_body(self, category, &draft, has_workspace, cx),
                    settings_footer(
                        settings_save_button().on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, _, window, cx| {
                                this.save_settings(window, cx);
                            }),
                        ),
                        save_error,
                    ),
                ))
            })
            .when(self.panel_resize_drag.is_some(), |el| {
                let cursor = match self.panel_resize_drag {
                    Some(PanelResizeDrag::Bottom) => CursorStyle::ResizeUpDown,
                    _ => CursorStyle::ResizeLeftRight,
                };
                el.child(
                    div()
                        .absolute()
                        .top_0()
                        .left_0()
                        .right_0()
                        .bottom_0()
                        .cursor(cursor)
                        .on_mouse_move(cx.listener(|this, event, _, cx| {
                            this.panel_resize_move(event, cx);
                        }))
                        .on_mouse_up(
                            MouseButton::Left,
                            cx.listener(|this, event, _, cx| {
                                this.panel_resize_end(event, cx);
                            }),
                        ),
                )
            })
            .when_some(active_context_menu, |el, (pos, selected)| {
                let win_bounds = window.bounds();
                let safe_x = if win_bounds.size.width > px(220.) {
                    pos.x.min(win_bounds.size.width - px(200.)).max(px(0.))
                } else {
                    pos.x
                };
                let safe_y = if win_bounds.size.height > px(240.) {
                    pos.y.min(win_bounds.size.height - px(220.)).max(px(0.))
                } else {
                    pos.y
                };
                let ed = self.editor.read(cx);
                let is_code_file = !is_preview_context_menu && ed.buffer.meta().language.is_code();
                let is_readonly = is_preview_context_menu || ed.buffer.meta().readonly;
                let has_selection = !selected.is_empty();
                let can_cut = !is_readonly && has_selection;
                let can_copy = has_selection;
                let has_clipboard_text = cx
                    .read_from_clipboard()
                    .and_then(|item| item.text())
                    .map(|t| !t.is_empty())
                    .unwrap_or(false);
                let can_paste = !is_readonly && has_clipboard_text;
                let word_under_cursor = ed.word_under_cursor();
                let has_symbol = is_code_file
                    && !word_under_cursor.trim().is_empty()
                    && word_under_cursor
                        .chars()
                        .any(|c| c.is_alphanumeric() || c == '_' || c == '$')
                    && !word_under_cursor.trim().chars().all(|c| c.is_ascii_punctuation());
                let can_navigate = is_code_file && has_symbol;
                let can_ai_rewrite = !is_preview_context_menu && has_selection;
                let can_ai_quote = has_selection;

                el.child(
                    div()
                        .absolute()
                        .top_0()
                        .left_0()
                        .right_0()
                        .bottom_0()
                        .occlude()
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, _, _, cx| {
                                this.editor.update(cx, |ed, cx| {
                                    ed.dismiss_context_menu();
                                    cx.notify();
                                });
                                this.center_preview.update(cx, |p, cx| {
                                    p.dismiss_context_menu(cx);
                                });
                                cx.notify();
                            }),
                        )
                        .on_mouse_down(
                            MouseButton::Right,
                            cx.listener(|this, _, _, cx| {
                                this.editor.update(cx, |ed, cx| {
                                    ed.dismiss_context_menu();
                                    cx.notify();
                                });
                                this.center_preview.update(cx, |p, cx| {
                                    p.dismiss_context_menu(cx);
                                });
                                cx.notify();
                            }),
                        )
                        .child(
                            floating_menu_shell()
                                .absolute()
                                .left(safe_x)
                                .top(safe_y)
                                .min_w(context_menu_min_w())
                                .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                    cx.stop_propagation();
                                })
                                .when(!is_preview_context_menu, |el| {
                                    if can_cut {
                                        el.child(
                                            menu_dropdown_item(t("action.cut"), Some(IconName::Scissors))
                                                .on_mouse_down(
                                                    MouseButton::Left,
                                                    cx.listener(|this, _, window, cx| {
                                                        cx.stop_propagation();
                                                        this.editor.update(cx, |ed, cx| {
                                                            ed.context_menu_cut(window, cx);
                                                        });
                                                        cx.notify();
                                                    }),
                                                ),
                                        )
                                    } else {
                                        el.child(menu_dropdown_item_disabled(
                                            t("action.cut"),
                                            Some(IconName::Scissors),
                                        ))
                                    }
                                })
                                .child({
                                    if can_copy {
                                        menu_dropdown_item(t("action.copy"), Some(IconName::Copy))
                                            .on_mouse_down(
                                                MouseButton::Left,
                                                cx.listener({
                                                    let selected = selected.clone();
                                                    move |this, _, window, cx| {
                                                        cx.stop_propagation();
                                                        if is_preview_context_menu {
                                                            this.center_preview.update(cx, |p, cx| {
                                                                p.context_menu_copy(&selected, cx);
                                                            });
                                                        } else {
                                                            this.editor.update(cx, |ed, cx| {
                                                                ed.context_menu_copy(window, cx);
                                                            });
                                                        }
                                                        cx.notify();
                                                    }
                                                }),
                                            )
                                    } else {
                                        menu_dropdown_item_disabled(t("action.copy"), Some(IconName::Copy))
                                    }
                                })
                                .when(!is_preview_context_menu, |el| {
                                    if can_paste {
                                        el.child(
                                            menu_dropdown_item(t("action.paste"), Some(IconName::ClipboardPaste))
                                                .on_mouse_down(
                                                    MouseButton::Left,
                                                    cx.listener(move |this, _, window, cx| {
                                                        cx.stop_propagation();
                                                        this.editor.update(cx, |ed, cx| {
                                                            ed.context_menu_paste(window, cx);
                                                        });
                                                        cx.notify();
                                                    }),
                                                ),
                                        )
                                    } else {
                                        el.child(menu_dropdown_item_disabled(
                                            t("action.paste"),
                                            Some(IconName::ClipboardPaste),
                                        ))
                                    }
                                })
                                .when(is_code_file, |el| {
                                    el.child(menu_separator())
                                        .child({
                                            if can_navigate {
                                                menu_dropdown_item(t("command.lsp.goto_definition"), Some(IconName::ArrowRightToLine))
                                                    .on_mouse_down(
                                                        MouseButton::Left,
                                                        cx.listener(|this, _, _, cx| {
                                                            cx.stop_propagation();
                                                            this.editor.update(cx, |ed, cx| {
                                                                ed.dismiss_context_menu();
                                                                cx.notify();
                                                            });
                                                            this.trigger_navigation(NavQueryKind::Definition, cx);
                                                            cx.notify();
                                                        }),
                                                    )
                                            } else {
                                                menu_dropdown_item_disabled(
                                                    t("command.lsp.goto_definition"),
                                                    Some(IconName::ArrowRightToLine),
                                                )
                                            }
                                        })
                                        .child({
                                            if can_navigate {
                                                menu_dropdown_item(t("command.lsp.goto_type_definition"), Some(IconName::Type))
                                                    .on_mouse_down(
                                                        MouseButton::Left,
                                                        cx.listener(|this, _, _, cx| {
                                                            cx.stop_propagation();
                                                            this.editor.update(cx, |ed, cx| {
                                                                ed.dismiss_context_menu();
                                                                cx.notify();
                                                            });
                                                            this.trigger_navigation(NavQueryKind::TypeDefinition, cx);
                                                            cx.notify();
                                                        }),
                                                    )
                                            } else {
                                                menu_dropdown_item_disabled(
                                                    t("command.lsp.goto_type_definition"),
                                                    Some(IconName::Type),
                                                )
                                            }
                                        })
                                        .child({
                                            if can_navigate {
                                                menu_dropdown_item(t("command.lsp.goto_implementation"), Some(IconName::ListTree))
                                                    .on_mouse_down(
                                                        MouseButton::Left,
                                                        cx.listener(|this, _, _, cx| {
                                                            cx.stop_propagation();
                                                            this.editor.update(cx, |ed, cx| {
                                                                ed.dismiss_context_menu();
                                                                cx.notify();
                                                            });
                                                            this.trigger_navigation(NavQueryKind::Implementation, cx);
                                                            cx.notify();
                                                        }),
                                                    )
                                            } else {
                                                menu_dropdown_item_disabled(
                                                    t("command.lsp.goto_implementation"),
                                                    Some(IconName::ListTree),
                                                )
                                            }
                                        })
                                        .child({
                                            if can_navigate {
                                                menu_dropdown_item(t("command.lsp.find_references"), Some(IconName::Search))
                                                    .on_mouse_down(
                                                        MouseButton::Left,
                                                        cx.listener(|this, _, _, cx| {
                                                            cx.stop_propagation();
                                                            this.editor.update(cx, |ed, cx| {
                                                                ed.dismiss_context_menu();
                                                                cx.notify();
                                                            });
                                                            this.trigger_navigation(NavQueryKind::References, cx);
                                                            cx.notify();
                                                        }),
                                                    )
                                            } else {
                                                menu_dropdown_item_disabled(
                                                    t("command.lsp.find_references"),
                                                    Some(IconName::Search),
                                                )
                                            }
                                        })
                                })
                                .child(menu_separator())
                                .when(!is_preview_context_menu, |el| {
                                    if can_ai_rewrite {
                                        el.child(
                                            menu_dropdown_item(
                                                t("context.ai.rewrite"),
                                                Some(IconName::Sparkles),
                                            )
                                            .on_mouse_down(
                                                MouseButton::Left,
                                                cx.listener(|this, _, window, cx| {
                                                    cx.stop_propagation();
                                                    this.editor.update(cx, |ed, cx| {
                                                        ed.open_rewrite_from_context_menu(window, cx);
                                                    });
                                                    cx.notify();
                                                }),
                                            ),
                                        )
                                    } else {
                                        el.child(menu_dropdown_item_disabled(
                                            t("context.ai.rewrite"),
                                            Some(IconName::Sparkles),
                                        ))
                                    }
                                })
                                .child({
                                    if can_ai_quote {
                                        menu_dropdown_item(
                                            t("context.chat.quote"),
                                            Some(IconName::MessageSquare),
                                        )
                                        .on_mouse_down(
                                            MouseButton::Left,
                                            cx.listener({
                                                let selected = selected.clone();
                                                move |this, _, window, cx| {
                                                    cx.stop_propagation();
                                                    if is_preview_context_menu {
                                                        this.center_preview.update(cx, |p, cx| {
                                                            p.dismiss_context_menu(cx);
                                                        });
                                                    } else {
                                                        this.editor.update(cx, |ed, cx| {
                                                            ed.dismiss_context_menu();
                                                            cx.notify();
                                                        });
                                                    }
                                                    this.quote_selection_to_chat(
                                                        &selected, window, cx,
                                                    );
                                                }
                                            }),
                                        )
                                    } else {
                                        menu_dropdown_item_disabled(
                                            t("context.chat.quote"),
                                            Some(IconName::MessageSquare),
                                        )
                                    }
                                }),
                        ),
                )
            })
            .when_some(self.tab_context_menu.clone(), |el, menu_state| {
                let tab_idx = menu_state.tab_index;
                let total_docs = self.documents.len();
                let has_path = self.documents.docs.get(tab_idx).map_or(false, |doc| {
                    doc.path.is_some()
                        || (self.loaded_doc_identity_matches(tab_idx)
                            && self.editor.read(cx).buffer.meta().path.is_some())
                });
                let can_close_others = total_docs > 1;
                let can_close_left = tab_idx > 0;
                let can_close_right = tab_idx + 1 < total_docs;

                let pos = menu_state.position;
                let win_bounds = window.bounds();
                let menu_w = context_menu_min_w();
                let menu_h = px(165.);
                let safe_x = if win_bounds.size.width > menu_w + px(20.) {
                    pos.x.min(win_bounds.size.width - menu_w - px(8.)).max(px(4.))
                } else {
                    pos.x
                };
                let safe_y = if win_bounds.size.height > menu_h + px(20.) {
                    pos.y.min(win_bounds.size.height - menu_h - px(8.)).max(px(0.))
                } else {
                    pos.y
                };

                el.child(
                    div()
                        .absolute()
                        .top_0()
                        .left_0()
                        .right_0()
                        .bottom_0()
                        .occlude()
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, _, _, cx| {
                                this.dismiss_tab_context_menu(cx);
                            }),
                        )
                        .on_mouse_down(
                            MouseButton::Right,
                            cx.listener(|this, _, _, cx| {
                                this.dismiss_tab_context_menu(cx);
                            }),
                        )
                        .child(
                            floating_menu_shell()
                                .absolute()
                                .left(safe_x)
                                .top(safe_y)
                                .min_w(context_menu_min_w())
                                .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                    cx.stop_propagation();
                                })
                                .on_mouse_down(MouseButton::Right, |_, _, cx| {
                                    cx.stop_propagation();
                                })
                                .child(if has_path {
                                    menu_dropdown_item(t("tab.copy_path"), Some(IconName::Copy))
                                        .on_mouse_down(
                                            MouseButton::Left,
                                            cx.listener(move |this, _, _, cx| {
                                                cx.stop_propagation();
                                                this.copy_tab_absolute_path(tab_idx, cx);
                                            }),
                                        )
                                } else {
                                    menu_dropdown_item_disabled(t("tab.copy_path"), Some(IconName::Copy))
                                })
                                .child(menu_separator())
                                .child(
                                    menu_dropdown_item(t("tab.close"), Some(IconName::Close))
                                        .on_mouse_down(
                                            MouseButton::Left,
                                            cx.listener(move |this, _, _, cx| {
                                                cx.stop_propagation();
                                                this.close_tab_from_context_menu(tab_idx, cx);
                                            }),
                                        ),
                                )
                                .child(if can_close_others {
                                    menu_dropdown_item(t("tab.close_others"), Some(IconName::FileX))
                                        .on_mouse_down(
                                            MouseButton::Left,
                                            cx.listener(move |this, _, _, cx| {
                                                cx.stop_propagation();
                                                this.close_other_tabs(tab_idx, cx);
                                            }),
                                        )
                                } else {
                                    menu_dropdown_item_disabled(t("tab.close_others"), Some(IconName::FileX))
                                })
                                .child(if can_close_left {
                                    menu_dropdown_item(t("tab.close_left"), Some(IconName::ChevronLeft))
                                        .on_mouse_down(
                                            MouseButton::Left,
                                            cx.listener(move |this, _, _, cx| {
                                                cx.stop_propagation();
                                                this.close_tabs_to_left(tab_idx, cx);
                                            }),
                                        )
                                } else {
                                    menu_dropdown_item_disabled(t("tab.close_left"), Some(IconName::ChevronLeft))
                                })
                                .child(if can_close_right {
                                    menu_dropdown_item(t("tab.close_right"), Some(IconName::ChevronRight))
                                        .on_mouse_down(
                                            MouseButton::Left,
                                            cx.listener(move |this, _, _, cx| {
                                                cx.stop_propagation();
                                                this.close_tabs_to_right(tab_idx, cx);
                                            }),
                                        )
                                } else {
                                    menu_dropdown_item_disabled(t("tab.close_right"), Some(IconName::ChevronRight))
                                }),
                        ),
                )
            })

            .when_some(
                crate::host::app_ui_bridge().and_then(|b| b.render_reminder_banner(self)),
                |el, banner| el.child(banner),
            )
            .when_some(
                crate::host::app_ui_bridge().and_then(|b| b.render_activation_guard(self, cx)),
                |el, guard| el.child(guard),
            )
            .when_some(
                crate::host::app_ui_bridge().and_then(|b| b.render_purchase_prompt(self, cx)),
                |el, modal| el.child(modal),
            )
            // Menu bar overlay is the last child so it paints above everything
            // (plan 三期 U1.2); toggling it never re-renders the rest.
            .child(self.menu_bar_chrome.clone())
            .when(self.workspace_menu_open && !self.focus_mode, |el| {
                let anchor = self.workspace_menu_anchor.get();
                let recent = recent_workspaces.clone();
                let current = current_workspace_root.clone();
                el.child(
                    div()
                        .absolute()
                        .top_0()
                        .left_0()
                        .right_0()
                        .bottom_0()
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, _, _, cx| {
                                this.workspace_menu_open = false;
                                cx.notify();
                            }),
                        )
                        .child(
                            floating_menu_shell()
                                .absolute()
                                .top(toolbar_h())
                                .left(px(anchor))
                                .children(recent.into_iter().filter_map(|path| {
                                    let p = Path::new(&path);
                                    if !p.exists() {
                                        return None;
                                    }
                                    let icon = if p.is_dir() {
                                        IconName::Folder
                                    } else {
                                        IconName::FileText
                                    };
                                    let label = Self::workspace_menu_label(&path);
                                    let selected =
                                        current.as_deref() == Some(path.as_str());
                                    Some(
                                        menu_dropdown_item(label, Some(icon))
                                            .when(selected, |el| {
                                                el.bg(crate::color_util::theme_token(
                                                    "list.selected",
                                                ))
                                            })
                                            .on_mouse_down(
                                                MouseButton::Left,
                                                cx.listener(move |this, _, _, cx| {
                                                    this.workspace_menu_open = false;
                                                    this.request_open_path(
                                                        PathBuf::from(&path),
                                                        cx,
                                                    );
                                                    cx.notify();
                                                }),
                                            ),
                                    )
                                })),
                        ),
                )
            })
            .when(
                self.account_menu_open
                    && !self.focus_mode
                    && crate::host::app_host().has_account_ui(),
                |el| {
                    let anchor = self.account_menu_anchor.get();
                    if let Some(menu) = crate::host::app_ui_bridge()
                        .and_then(|b| b.render_account_menu(self, anchor, cx))
                    {
                        el.child(menu)
                    } else {
                        el
                    }
                },
            )
            .when(
                self.large_file_menu_open && !self.focus_mode,
                |el| {
                    let feature_buttons = self.editor.read(cx).feature_override_buttons();
                    let is_huge = self.editor.read(cx).file_scale() == crate::editor::FileScale::Huge;
                    let title = if is_huge {
                        t("status.huge_file_mode")
                    } else {
                        t("status.large_file_mode")
                    };
                    let hint = if is_huge {
                        t("status.huge_file_disabled")
                    } else {
                        t("status.large_file_disabled")
                    };
                    let win_w = window.bounds().size.width;
                    let menu_w = px(360.);
                    let left_pos = if win_w > menu_w {
                        (win_w - menu_w) * 0.5
                    } else {
                        px(10.)
                    };
                    el.child(
                        div()
                            .absolute()
                            .top_0()
                            .left_0()
                            .right_0()
                            .bottom_0()
                            .occlude()
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _, _, cx| {
                                    this.large_file_menu_open = false;
                                    cx.notify();
                                }),
                            )
                            .child(
                                floating_menu_shell()
                                    .absolute()
                                    .bottom(px(status_bar_chrome_height() + 6.))
                                    .left(left_pos)
                                    .w(menu_w)
                                    .p_3()
                                    .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                        cx.stop_propagation();
                                    })
                                    .child(
                                        div()
                                            .flex()
                                            .flex_col()
                                            .gap_2()
                                            .child(
                                                div()
                                                    .flex()
                                                    .flex_row()
                                                    .justify_between()
                                                    .items_center()
                                                    .child(
                                                        div()
                                                            .text_sm()
                                                            .font_weight(gpui::FontWeight::SEMIBOLD)
                                                            .text_color(theme_token("fg.primary"))
                                                            .child(title),
                                                    )
                                                    .child(
                                                        div()
                                                            .cursor_pointer()
                                                            .text_xs()
                                                            .text_color(theme_token("fg.muted"))
                                                            .child("✕")
                                                            .on_mouse_down(
                                                                MouseButton::Left,
                                                                cx.listener(|this, _, _, cx| {
                                                                    this.large_file_menu_open = false;
                                                                    cx.notify();
                                                                }),
                                                            ),
                                                    ),
                                            )
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .text_color(theme_token("fg.muted"))
                                                    .child(hint),
                                            )
                                            .child(
                                                div()
                                                    .h(px(1.))
                                                    .w_full()
                                                    .bg(crate::color_util::theme_token_alpha("separator", 0.28)),
                                            )
                                            .child(
                                                div()
                                                    .flex()
                                                    .flex_col()
                                                    .gap_1()
                                                    .children(feature_buttons.into_iter().map(|(label, kind, on)| {
                                                        div()
                                                            .flex()
                                                            .flex_row()
                                                            .justify_between()
                                                            .items_center()
                                                            .px_2()
                                                            .py_1()
                                                            .rounded(crate::ui::metrics::radius_sm())
                                                            .cursor_pointer()
                                                            .hover(|s| s.bg(theme_token("list.hover")))
                                                            .on_mouse_down(
                                                                MouseButton::Left,
                                                                cx.listener(move |this, _, _, cx| {
                                                                    this.toggle_large_file_feature(kind, cx);
                                                                }),
                                                            )
                                                            .child(
                                                                div()
                                                                    .text_xs()
                                                                    .text_color(theme_token("fg.primary"))
                                                                    .child(label),
                                                            )
                                                            .child(
                                                                div()
                                                                    .text_xs()
                                                                    .font_weight(gpui::FontWeight::BOLD)
                                                                    .when(on, |s| s.text_color(theme_token("accent.primary")).child("✓"))
                                                                    .when(!on, |s| s.text_color(theme_token("fg.muted")).child("—")),
                                                            )
                                                    })),
                                            ),
                                    ),
                            ),
                    )
                },
            )
            .when(self.toolbar_overflow_open && !self.focus_mode, |el| {
                let anchor = self.toolbar_overflow_anchor.get();
                el.child(
                    div()
                        .absolute()
                        .top_0()
                        .left_0()
                        .right_0()
                        .bottom_0()
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, _, _, cx| {
                                this.toolbar_overflow_open = false;
                                cx.notify();
                            }),
                        )
                        .child(
                            floating_menu_shell()
                                .absolute()
                                .top(toolbar_h())
                                .left(px(anchor))
                                .child(
                                    menu_dropdown_item(
                                        t("command.palette"),
                                        Some(IconName::Command),
                                    )
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|this, _, window, cx| {
                                            this.toolbar_overflow_open = false;
                                            this.toggle_command_palette(
                                                &CommandPalette,
                                                window,
                                                cx,
                                            );
                                        }),
                                    ),
                                )
                                .child(
                                    menu_dropdown_item(t("action.redo"), Some(IconName::Redo))
                                        .on_mouse_down(
                                            MouseButton::Left,
                                            cx.listener(|this, _, window, cx| {
                                                this.toolbar_overflow_open = false;
                                                if this.editor.read(cx).can_redo() {
                                                    this.redo(&Redo, window, cx);
                                                }
                                            }),
                                        ),
                                )
                                .child(
                                    menu_dropdown_item(
                                        t("action.ai_rewrite"),
                                        Some(IconName::Sparkles),
                                    )
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|this, _, window, cx| {
                                            this.toolbar_overflow_open = false;
                                            this.ai_rewrite(&AiRewrite, window, cx);
                                        }),
                                    ),
                                )
                                .child(
                                    menu_dropdown_item(
                                        t("command.focus.toggle"),
                                        Some(IconName::Maximize),
                                    )
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|this, _, window, cx| {
                                            this.toolbar_overflow_open = false;
                                            this.toggle_focus(&ToggleFocusMode, window, cx);
                                        }),
                                    ),
                                ),
                        ),
                )
            })
            .when(
                self.chat_context_menu_open && self.chat_visible && !self.focus_mode,
                |el| {
                    let rect = self.chat_context_menu_anchor.get();
                    let item_h = f32::from(crate::ui::metrics::menu_item_h());
                    let menu_h = item_h * 2. + 12.;
                    let top = (rect.y - menu_h - 4.).max(10.);
                    let left = (rect.x - 8.).max(10.);

                    el.child(
                        div()
                            .absolute()
                            .top_0()
                            .left_0()
                            .right_0()
                            .bottom_0()
                            .occlude()
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _, _, cx| {
                                    this.chat_context_menu_open = false;
                                    cx.notify();
                                }),
                            )
                            .child(
                                floating_menu_shell()
                                    .absolute()
                                    .top(px(top))
                                    .left(px(left))
                                    .min_w(px(160.))
                                    .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                        cx.stop_propagation();
                                    })
                                    .child(
                                        menu_dropdown_item(
                                            t("chat.context.files"),
                                            Some(IconName::FileText),
                                        )
                                        .on_mouse_down(
                                            MouseButton::Left,
                                            cx.listener(|this, _, window, cx| {
                                                this.open_chat_context_picker(
                                                    ChatContextPickerKind::File,
                                                    window,
                                                    cx,
                                                );
                                            }),
                                        ),
                                    )
                                    .child(
                                        menu_dropdown_item(
                                            t("chat.context.folder"),
                                            Some(IconName::Folder),
                                        )
                                        .on_mouse_down(
                                            MouseButton::Left,
                                            cx.listener(|this, _, window, cx| {
                                                this.open_chat_context_picker(
                                                    ChatContextPickerKind::Folder,
                                                    window,
                                                    cx,
                                                );
                                            }),
                                        ),
                                    ),
                            ),
                    )
                },
            )
            .when(
                self.chat_model_menu_open && self.chat_visible && !self.focus_mode,
                |el| {
                    let rect = self.chat_model_menu_anchor.get();
                    let models = self.resolve_available_chat_models();
                    let current_model_id = self.settings.draft.ai.model.clone();
                    let current_provider = self.settings.draft.ai.provider.clone();
                    let models_len = models.len();
                    let item_count = models_len.max(1);
                    let item_h = f32::from(crate::ui::metrics::menu_item_h());
                    let menu_h = (item_count as f32) * item_h + 16.;
                    let top = (rect.y - menu_h - 4.).max(10.);
                    let left = (rect.x - 4.).max(10.);

                    el.child(
                        div()
                            .absolute()
                            .top_0()
                            .left_0()
                            .right_0()
                            .bottom_0()
                            .occlude()
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _, _, cx| {
                                    this.chat_model_menu_open = false;
                                    cx.notify();
                                }),
                            )
                            .child(
                                floating_menu_shell()
                                    .absolute()
                                    .top(px(top))
                                    .left(px(left))
                                    .min_w(px(240.))
                                    .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                        cx.stop_propagation();
                                    })
                                    .children(models.into_iter().map(|m| {
                                        let is_selected = (!m.is_disabled) && (
                                            (m.provider == current_provider && (m.id == current_model_id || current_model_id.is_empty()))
                                            || m.id == current_model_id
                                            || (m.is_online && (current_provider == "platform" || current_provider.is_empty() || current_provider == "deepseek"))
                                            || models_len == 1
                                        );
                                        let model_id = m.id.clone();
                                        let provider = m.provider.clone();

                                        if m.is_disabled {
                                            menu_dropdown_item_disabled(
                                                m.label,
                                                Some(if m.is_online { IconName::Sparkles } else { IconName::Settings }),
                                            )
                                        } else {
                                            menu_dropdown_item(
                                                m.label,
                                                if is_selected { Some(IconName::Check) } else { None },
                                            )
                                            .on_mouse_down(
                                                MouseButton::Left,
                                                cx.listener(move |this, _, _, cx| {
                                                    this.select_chat_model(&model_id, Some(&provider), cx);
                                                }),
                                            )
                                        }
                                    })),
                            ),
                    )
                },
            )
            // Cached chrome (plan 三期 U1.1): definite-height views whose state
            // lives in their own entities — skipped entirely on frames where
            // only some other subtree is dirty.
            .child(cached_chrome(
                &self.status_bar_chrome,
                status_bar_chrome_height(),
            ))
            .when(
                self.chat_ai_help_open && self.chat_visible && !self.focus_mode,
                |el| {
                    let rect = self.chat_ai_help_anchor.get();
                    let top = if rect.y > 0. { rect.y + rect.h + 6. } else { 72. };

                    el.child(
                        div()
                            .absolute()
                            .top_0()
                            .left_0()
                            .right_0()
                            .bottom_0()
                            .occlude()
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _, _, cx| {
                                    this.chat_ai_help_open = false;
                                    cx.notify();
                                }),
                            )
                            .child(crate::ai_help_dialog::render_chat_ai_help_popover(
                                photonix_i18n::current_locale(),
                                top,
                                cx.listener(|this, _, _, cx| {
                                    this.chat_ai_help_open = false;
                                    cx.notify();
                                }),
                            )),
                    )
                },
            )
    }
}

/// Definite-height cached embedding for chrome bars (plan 三期 U1.1).
fn cached_chrome<V: gpui::Render>(entity: &Entity<V>, height: f32) -> gpui::AnyView {
    let style = gpui::StyleRefinement::default().w_full().h(px(height));
    gpui::AnyView::from(entity.clone()).cached(style)
}

/// Flex-fill cached embedding for side/chat lists (plan 三期 U1.1 第二批).
///
/// Editor keystrokes dirty `RootView` via ancestor invalidation. Without
/// `.cached()`, GPUI re-runs the file-tree/chat `render+layout+prepaint+paint`
/// on every keystroke — that is why typing stutters only while the panel is open.
fn cached_flex_fill<V: gpui::Render>(entity: &Entity<V>) -> gpui::AnyView {
    let style = gpui::StyleRefinement::default()
        .w_full()
        .flex_1()
        .min_h(px(0.))
        .min_w(px(0.))
        .overflow_hidden();
    gpui::AnyView::from(entity.clone()).cached(style)
}

fn sidebar_panel_slot(entity: &Entity<SidebarPanelChrome>, width: f32) -> gpui::Div {
    div()
        .w(px(width))
        .flex_shrink_0()
        .h_full()
        .min_h(px(0.))
        .min_w(px(0.))
        .overflow_hidden()
        .child(entity.clone())
}

/// True when a path looks like a Markdown document regardless of detected
/// language (custom-language configs can override `LanguageHint`).
fn is_markdown_path(path: Option<&std::path::Path>) -> bool {
    path.and_then(|p| p.extension())
        .and_then(|e| e.to_str())
        .map(|e| {
            matches!(
                e.to_ascii_lowercase().as_str(),
                "md" | "markdown" | "mdx" | "mdown" | "mkd"
            )
        })
        .unwrap_or(false)
}

fn about_info_row(label: impl Into<String>, value: &str) -> gpui::Div {
    div()
        .flex()
        .flex_row()
        .justify_between()
        .items_center()
        .text_xs()
        .child(
            div()
                .text_color(theme_token("chrome.muted"))
                .child(label.into()),
        )
        .child(
            div()
                .font_weight(gpui::FontWeight::MEDIUM)
                .text_color(theme_token("fg.primary"))
                .child(value.to_string()),
        )
}

