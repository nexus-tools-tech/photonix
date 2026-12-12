//! Keymap presets (modern vs classic bindings).

use gpui::{App, KeyBinding};

use crate::actions::{
    AcceptGhostCompletion, AcceptGhostLine, AcceptGhostWord, AddSelection, AiApply, AiReject,
    AiRewrite, AiWorkspaceRewrite, CloseTab, ColumnInsert, CommandPalette, Copy,
    CopyBookmarkLines, Cut, CutBookmarkLines, DeleteBookmarkLines, DismissOverlay, DuplicateLine,
    ExportHtml, ExportLogs, GoToLine, LspFindReferences, LspGotoDefinition,
    LspGotoImplementation, LspGotoTypeDefinition, MergeLines, ModalCancel, ModalConfirm,
    ModalSelectNext, ModalSelectPrev, MoveDocEnd, MoveDocStart, MoveDown, MoveLeft,
    MoveLineDown, MoveLineEnd, MoveLineStart, MoveLineUp, MoveRight, MoveUp, MoveWordLeft,
    MoveWordRight, NavigateBack, NavigateForward, NewFile, NextBookmark, NextModified, NextTab, NormalizeEolCrlf, NormalizeEolLf,
    OpenContainingFolder, OpenFile, OpenFindInFiles, OpenFolder, OpenRecentWorkspace, OpenReplaceDialog,
    OpenSearchDialog, OpenTerminal, OpenWorkspaceSymbols, PageDown, PageUp, PaletteCancel, PaletteConfirm,
    Paste, PrevBookmark, PrevModified, Redo, ReopenEncoding, SaveAll, SaveFile, SaveFileAs,
    SearchCancel, SearchFindNext, SearchFindPrevious, SelectAll, SelectAllOccurrences,
    SelectBetweenBrackets, SelectDocEnd, SelectDocStart, SelectDown, SelectLeft, SelectLineEnd,
    SelectLineStart, SelectNextOccurrence, SelectRight, SelectUp, SelectWordLeft, SelectWordRight,
    SortLines, SpacesToTabs, SplitLine, TabsToSpaces, ToggleBookmark, ToggleChat, ToggleComment,
    ToggleFocusMode, ToggleGhostCompletion, ToggleLanguage, ToggleMark, ToggleOpenDocs,
    TogglePinWindow, TogglePreview, ToggleSettings, ToggleSplit, ToggleTailFollow, ToggleTheme,
    TriggerGhostCompletion, TriggerGhostPrompt, Undo, Uppercase,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeymapPreset {
    Modern,
    Classic,
}

impl KeymapPreset {
    pub fn parse(s: &str) -> Self {
        match s.to_ascii_lowercase().as_str() {
            "classic" | "vscode-classic" | "legacy" => Self::Classic,
            _ => Self::Modern,
        }
    }
}

pub fn register_all_bindings(cx: &mut App, preset: KeymapPreset) {
    register_root_bindings(cx, preset);
    crate::editor::register_editor_bindings(cx, preset);
    crate::inline_input::register_inline_input_bindings(cx);
    register_preview_bindings(cx);
}

pub fn register_preview_bindings(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("ctrl-c", Copy, Some("CenterPreview")),
        KeyBinding::new("ctrl-a", SelectAll, Some("CenterPreview")),
    ]);
}

/// Re-register keymap after settings change (GPUI merges bindings per context).
pub fn reload_keymap(cx: &mut App, preset: KeymapPreset) {
    register_all_bindings(cx, preset);
}

pub fn register_root_bindings(cx: &mut App, preset: KeymapPreset) {
    let bindings: &[KeyBinding] = match preset {
        KeymapPreset::Modern => &[
            KeyBinding::new("ctrl-z", Undo, None),
            KeyBinding::new("ctrl-y", Redo, None),
            // Global clipboard: Editor/InlineInput bindings win when focused
            // (deeper context, stop_propagation). These fire when the editor
            // has lost focus after clicking tabs/chrome.
            KeyBinding::new("ctrl-x", Cut, None),
            KeyBinding::new("ctrl-c", Copy, None),
            KeyBinding::new("ctrl-v", Paste, None),
            KeyBinding::new("ctrl-a", SelectAll, None),
            KeyBinding::new("ctrl-shift-t", ToggleTheme, None),
            KeyBinding::new("ctrl-l", ToggleLanguage, None),
            KeyBinding::new("ctrl-shift-a", AiRewrite, None),
            KeyBinding::new("ctrl-n", NewFile, None),
            KeyBinding::new("ctrl-o", OpenFile, None),
            KeyBinding::new("ctrl-s", SaveFile, None),
            KeyBinding::new("ctrl-shift-s", SaveFileAs, None),
            KeyBinding::new("ctrl-alt-s", SaveAll, None),
            KeyBinding::new("ctrl-w", CloseTab, None),
            KeyBinding::new("ctrl-shift-o", OpenFolder, None),
            KeyBinding::new("ctrl-shift-f", OpenFindInFiles, None),
            KeyBinding::new("ctrl-f", OpenSearchDialog, None),
            KeyBinding::new("ctrl-h", OpenReplaceDialog, None),
            KeyBinding::new("f3", SearchFindNext, None),
            KeyBinding::new("shift-f3", SearchFindPrevious, None),
            KeyBinding::new("ctrl-shift-e", ExportLogs, None),
            KeyBinding::new("ctrl-comma", ToggleSettings, None),
            KeyBinding::new("f11", ToggleFocusMode, None),
            KeyBinding::new("ctrl-tab", NextTab, None),
            KeyBinding::new("ctrl-shift-h", ExportHtml, None),
            KeyBinding::new("ctrl-q ctrl-c", ToggleChat, None),
            KeyBinding::new("ctrl-q v", TogglePreview, None),
            KeyBinding::new("ctrl-q ctrl-s", SortLines, None),
            KeyBinding::new("ctrl-q ctrl-r", OpenContainingFolder, None),
            KeyBinding::new("ctrl-q ctrl-t", OpenTerminal, None),
            KeyBinding::new("ctrl-q ctrl-d", ToggleOpenDocs, None),
            KeyBinding::new("ctrl-q ctrl-n", NormalizeEolLf, None),
            KeyBinding::new("ctrl-q ctrl-m", NormalizeEolCrlf, None),
            KeyBinding::new("ctrl-q ctrl-u", TabsToSpaces, None),
            KeyBinding::new("ctrl-q ctrl-shift-u", SpacesToTabs, None),
            KeyBinding::new("ctrl-shift-w", AiWorkspaceRewrite, None),
            KeyBinding::new("ctrl-shift-p", CommandPalette, None),
            KeyBinding::new("enter", PaletteConfirm, Some("CommandPalette")),
            KeyBinding::new("escape", PaletteCancel, Some("CommandPalette")),
            KeyBinding::new("escape", SearchCancel, Some("SearchDialog")),
            KeyBinding::new("escape", DismissOverlay, None),
            KeyBinding::new("ctrl-q ctrl-j", OpenRecentWorkspace, None),
            KeyBinding::new("ctrl-q ctrl-\\", ToggleSplit, None),
            KeyBinding::new("ctrl-q ctrl-p", TogglePinWindow, None),
            KeyBinding::new("ctrl-alt-g", ToggleGhostCompletion, None),
            KeyBinding::new("ctrl-space", TriggerGhostCompletion, None),
            KeyBinding::new("ctrl-.", TriggerGhostCompletion, None),
            KeyBinding::new("ctrl-k", TriggerGhostPrompt, None),
            KeyBinding::new("f12", LspGotoDefinition, None),
            KeyBinding::new("ctrl-f12", LspGotoImplementation, None),
            KeyBinding::new("alt-f12", LspGotoTypeDefinition, None),
            KeyBinding::new("shift-f12", LspFindReferences, None),
            KeyBinding::new("alt-left", NavigateBack, None),
            KeyBinding::new("alt-right", NavigateForward, None),
            KeyBinding::new("ctrl-t", OpenWorkspaceSymbols, None),
            KeyBinding::new("up", ModalSelectPrev, Some("NavModal")),
            KeyBinding::new("down", ModalSelectNext, Some("NavModal")),
            KeyBinding::new("enter", ModalConfirm, Some("NavModal")),
            KeyBinding::new("escape", ModalCancel, Some("NavModal")),
        ],
        KeymapPreset::Classic => &[
            KeyBinding::new("ctrl-z", Undo, None),
            KeyBinding::new("ctrl-y", Redo, None),
            // Global clipboard: Editor/InlineInput bindings win when focused
            // (deeper context, stop_propagation). These fire when the editor
            // has lost focus after clicking tabs/chrome.
            KeyBinding::new("ctrl-x", Cut, None),
            KeyBinding::new("ctrl-c", Copy, None),
            KeyBinding::new("ctrl-v", Paste, None),
            KeyBinding::new("ctrl-a", SelectAll, None),
            KeyBinding::new("ctrl-shift-t", ToggleTheme, None),
            KeyBinding::new("ctrl-l", ToggleLanguage, None),
            KeyBinding::new("ctrl-shift-a", AiRewrite, None),
            KeyBinding::new("ctrl-n", NewFile, None),
            KeyBinding::new("ctrl-o", OpenFile, None),
            KeyBinding::new("ctrl-s", SaveFile, None),
            KeyBinding::new("ctrl-shift-s", SaveFileAs, None),
            KeyBinding::new("ctrl-alt-s", SaveAll, None),
            KeyBinding::new("ctrl-w", CloseTab, None),
            KeyBinding::new("ctrl-shift-o", OpenFolder, None),
            KeyBinding::new("ctrl-shift-f", OpenFindInFiles, None),
            KeyBinding::new("ctrl-f", OpenSearchDialog, None),
            KeyBinding::new("ctrl-h", OpenReplaceDialog, None),
            KeyBinding::new("f3", SearchFindNext, None),
            KeyBinding::new("shift-f3", SearchFindPrevious, None),
            KeyBinding::new("ctrl-shift-e", ExportLogs, None),
            KeyBinding::new("ctrl-comma", ToggleSettings, None),
            KeyBinding::new("f11", ToggleFocusMode, None),
            KeyBinding::new("ctrl-page-down", NextTab, None),
            KeyBinding::new("ctrl-shift-h", ExportHtml, None),
            KeyBinding::new("ctrl-q ctrl-c", ToggleChat, None),
            KeyBinding::new("ctrl-q v", TogglePreview, None),
            KeyBinding::new("ctrl-shift-w", AiWorkspaceRewrite, None),
            KeyBinding::new("ctrl-p", CommandPalette, None),
            KeyBinding::new("enter", PaletteConfirm, Some("CommandPalette")),
            KeyBinding::new("escape", PaletteCancel, Some("CommandPalette")),
            KeyBinding::new("escape", SearchCancel, Some("SearchDialog")),
            KeyBinding::new("escape", DismissOverlay, None),
            KeyBinding::new("ctrl-q ctrl-j", OpenRecentWorkspace, None),
            KeyBinding::new("ctrl-\\", ToggleSplit, None),
            KeyBinding::new("ctrl-q ctrl-shift-p", TogglePinWindow, None),
            KeyBinding::new("ctrl-alt-g", ToggleGhostCompletion, None),
            KeyBinding::new("ctrl-space", TriggerGhostCompletion, None),
            KeyBinding::new("ctrl-.", TriggerGhostCompletion, None),
            KeyBinding::new("ctrl-k", TriggerGhostPrompt, None),
            KeyBinding::new("f12", LspGotoDefinition, None),
            KeyBinding::new("ctrl-f12", LspGotoImplementation, None),
            KeyBinding::new("alt-f12", LspGotoTypeDefinition, None),
            KeyBinding::new("shift-f12", LspFindReferences, None),
            KeyBinding::new("alt-left", NavigateBack, None),
            KeyBinding::new("alt-right", NavigateForward, None),
            KeyBinding::new("ctrl-t", OpenWorkspaceSymbols, None),
            KeyBinding::new("up", ModalSelectPrev, Some("NavModal")),
            KeyBinding::new("down", ModalSelectNext, Some("NavModal")),
            KeyBinding::new("enter", ModalConfirm, Some("NavModal")),
            KeyBinding::new("escape", ModalCancel, Some("NavModal")),
        ],
    };
    cx.bind_keys(bindings.to_vec());
}

fn editor_caret_bindings() -> Vec<KeyBinding> {
    vec![
        KeyBinding::new("left", MoveLeft, Some("Editor")),
        KeyBinding::new("right", MoveRight, Some("Editor")),
        KeyBinding::new("shift-left", SelectLeft, Some("Editor")),
        KeyBinding::new("shift-right", SelectRight, Some("Editor")),
        KeyBinding::new("shift-up", SelectUp, Some("Editor")),
        KeyBinding::new("shift-down", SelectDown, Some("Editor")),
        KeyBinding::new("home", MoveLineStart, Some("Editor")),
        KeyBinding::new("end", MoveLineEnd, Some("Editor")),
        KeyBinding::new("shift-home", SelectLineStart, Some("Editor")),
        KeyBinding::new("shift-end", SelectLineEnd, Some("Editor")),
        KeyBinding::new("ctrl-left", MoveWordLeft, Some("Editor")),
        KeyBinding::new("ctrl-right", MoveWordRight, Some("Editor")),
        KeyBinding::new("ctrl-shift-left", SelectWordLeft, Some("Editor")),
        KeyBinding::new("ctrl-shift-right", SelectWordRight, Some("Editor")),
        KeyBinding::new("ctrl-home", MoveDocStart, Some("Editor")),
        KeyBinding::new("ctrl-end", MoveDocEnd, Some("Editor")),
        KeyBinding::new("ctrl-shift-home", SelectDocStart, Some("Editor")),
        KeyBinding::new("ctrl-shift-end", SelectDocEnd, Some("Editor")),
    ]
}

pub fn editor_bindings(preset: KeymapPreset) -> Vec<KeyBinding> {
    let mut keys = editor_caret_bindings();
    keys.extend(match preset {
        KeymapPreset::Modern => vec![
            KeyBinding::new("up", MoveUp, Some("Editor")),
            KeyBinding::new("down", MoveDown, Some("Editor")),
            KeyBinding::new("pageup", PageUp, Some("Editor")),
            KeyBinding::new("pagedown", PageDown, Some("Editor")),
            KeyBinding::new("escape", DismissOverlay, Some("Editor")),
            KeyBinding::new("ctrl-g", GoToLine, Some("Editor")),
            KeyBinding::new("ctrl-enter", AiApply, Some("Editor")),
            KeyBinding::new("ctrl-shift-enter", AiReject, Some("Editor")),
            KeyBinding::new("ctrl-b", ToggleBookmark, Some("Editor")),
            KeyBinding::new("f2", NextBookmark, Some("Editor")),
            KeyBinding::new("shift-f2", PrevBookmark, Some("Editor")),
            KeyBinding::new("ctrl-x", Cut, Some("Editor")),
            KeyBinding::new("ctrl-c", Copy, Some("Editor")),
            KeyBinding::new("ctrl-v", Paste, Some("Editor")),
            KeyBinding::new("ctrl-a", SelectAll, Some("Editor")),
            KeyBinding::new("ctrl-d", SelectNextOccurrence, Some("Editor")),
            KeyBinding::new("ctrl-shift-l", SelectAllOccurrences, Some("Editor")),
            KeyBinding::new("alt-click", AddSelection, Some("Editor")),
            KeyBinding::new("tab", AcceptGhostCompletion, Some("Editor")),
            KeyBinding::new("alt-]", AcceptGhostWord, Some("Editor")),
            KeyBinding::new("alt-\\", AcceptGhostLine, Some("Editor")),
            KeyBinding::new("ctrl-space", TriggerGhostCompletion, Some("Editor")),
            KeyBinding::new("ctrl-.", TriggerGhostCompletion, Some("Editor")),
            KeyBinding::new("ctrl-k", TriggerGhostPrompt, Some("Editor")),
            KeyBinding::new("alt-shift-d", DuplicateLine, Some("Editor")),
            KeyBinding::new("alt-up", MoveLineUp, Some("Editor")),
            KeyBinding::new("alt-down", MoveLineDown, Some("Editor")),
            KeyBinding::new("ctrl-shift-j", MergeLines, Some("Editor")),
            KeyBinding::new("ctrl-shift-m", ToggleMark, Some("Editor")),
            KeyBinding::new("ctrl-shift-u", Uppercase, Some("Editor")),
            KeyBinding::new("ctrl-u", crate::actions::Lowercase, Some("Editor")),
            KeyBinding::new("ctrl-shift-i", crate::actions::TitleCase, Some("Editor")),
            KeyBinding::new("enter", SplitLine, Some("Editor")),
            KeyBinding::new("alt-enter", SplitLine, Some("Editor")),
            KeyBinding::new("ctrl-alt-i", ColumnInsert, Some("Editor")),
            KeyBinding::new("ctrl-alt-t", ToggleTailFollow, Some("Editor")),
            KeyBinding::new("ctrl-shift-b", CopyBookmarkLines, Some("Editor")),
            KeyBinding::new("ctrl-alt-x", CutBookmarkLines, Some("Editor")),
            KeyBinding::new("ctrl-alt-d", DeleteBookmarkLines, Some("Editor")),
            KeyBinding::new("f7", PrevModified, Some("Editor")),
            KeyBinding::new("f8", NextModified, Some("Editor")),
            KeyBinding::new("ctrl-slash", ToggleComment, Some("Editor")),
            KeyBinding::new("ctrl-shift-]", SelectBetweenBrackets, Some("Editor")),
            KeyBinding::new("ctrl-shift-e", ReopenEncoding, Some("Editor")),
            KeyBinding::new("f12", LspGotoDefinition, Some("Editor")),
            KeyBinding::new("ctrl-f12", LspGotoImplementation, Some("Editor")),
            KeyBinding::new("alt-f12", LspGotoTypeDefinition, Some("Editor")),
            KeyBinding::new("shift-f12", LspFindReferences, Some("Editor")),
            KeyBinding::new("alt-left", NavigateBack, Some("Editor")),
            KeyBinding::new("alt-right", NavigateForward, Some("Editor")),
            KeyBinding::new("ctrl-t", OpenWorkspaceSymbols, Some("Editor")),
        ],
        KeymapPreset::Classic => vec![
            KeyBinding::new("up", MoveUp, Some("Editor")),
            KeyBinding::new("down", MoveDown, Some("Editor")),
            KeyBinding::new("pageup", PageUp, Some("Editor")),
            KeyBinding::new("pagedown", PageDown, Some("Editor")),
            KeyBinding::new("escape", DismissOverlay, Some("Editor")),
            KeyBinding::new("ctrl-g", GoToLine, Some("Editor")),
            KeyBinding::new("ctrl-enter", AiApply, Some("Editor")),
            KeyBinding::new("ctrl-shift-enter", AiReject, Some("Editor")),
            KeyBinding::new("ctrl-f2", ToggleBookmark, Some("Editor")),
            KeyBinding::new("f2", NextBookmark, Some("Editor")),
            KeyBinding::new("shift-f2", PrevBookmark, Some("Editor")),
            KeyBinding::new("ctrl-x", Cut, Some("Editor")),
            KeyBinding::new("ctrl-c", Copy, Some("Editor")),
            KeyBinding::new("ctrl-v", Paste, Some("Editor")),
            KeyBinding::new("ctrl-a", SelectAll, Some("Editor")),
            KeyBinding::new("ctrl-d", SelectNextOccurrence, Some("Editor")),
            KeyBinding::new("ctrl-shift-l", SelectAllOccurrences, Some("Editor")),
            KeyBinding::new("alt-click", AddSelection, Some("Editor")),
            KeyBinding::new("tab", AcceptGhostCompletion, Some("Editor")),
            KeyBinding::new("alt-]", AcceptGhostWord, Some("Editor")),
            KeyBinding::new("alt-\\", AcceptGhostLine, Some("Editor")),
            KeyBinding::new("ctrl-space", TriggerGhostCompletion, Some("Editor")),
            KeyBinding::new("ctrl-.", TriggerGhostCompletion, Some("Editor")),
            KeyBinding::new("ctrl-k", TriggerGhostPrompt, Some("Editor")),
            KeyBinding::new("ctrl-d", DuplicateLine, Some("Editor")),
            KeyBinding::new("alt-up", MoveLineUp, Some("Editor")),
            KeyBinding::new("alt-down", MoveLineDown, Some("Editor")),
            KeyBinding::new("ctrl-j", MergeLines, Some("Editor")),
            KeyBinding::new("ctrl-shift-m", ToggleMark, Some("Editor")),
            KeyBinding::new("ctrl-shift-u", Uppercase, Some("Editor")),
            KeyBinding::new("enter", SplitLine, Some("Editor")),
            KeyBinding::new("ctrl-alt-i", ColumnInsert, Some("Editor")),
            KeyBinding::new("ctrl-alt-t", ToggleTailFollow, Some("Editor")),
            KeyBinding::new("ctrl-shift-b", CopyBookmarkLines, Some("Editor")),
            KeyBinding::new("ctrl-alt-x", CutBookmarkLines, Some("Editor")),
            KeyBinding::new("ctrl-alt-d", DeleteBookmarkLines, Some("Editor")),
            KeyBinding::new("f7", PrevModified, Some("Editor")),
            KeyBinding::new("f8", NextModified, Some("Editor")),
            KeyBinding::new("ctrl-q", ToggleComment, Some("Editor")),
            KeyBinding::new("ctrl-shift-]", SelectBetweenBrackets, Some("Editor")),
            KeyBinding::new("ctrl-shift-e", ReopenEncoding, Some("Editor")),
            KeyBinding::new("f12", LspGotoDefinition, Some("Editor")),
            KeyBinding::new("ctrl-f12", LspGotoImplementation, Some("Editor")),
            KeyBinding::new("alt-f12", LspGotoTypeDefinition, Some("Editor")),
            KeyBinding::new("shift-f12", LspFindReferences, Some("Editor")),
            KeyBinding::new("alt-left", NavigateBack, Some("Editor")),
            KeyBinding::new("alt-right", NavigateForward, Some("Editor")),
            KeyBinding::new("ctrl-t", OpenWorkspaceSymbols, Some("Editor")),
        ],
    });
    keys
}

#[derive(Debug, Clone)]
pub struct KeymapEntry {
    pub group: &'static str,
    pub label: String,
    pub shortcut: String,
}

type CatalogRow = (&'static str, &'static str, &'static str);

fn push_rows(out: &mut Vec<KeymapEntry>, rows: &[CatalogRow]) {
    for (group, label_key, shortcut) in rows {
        out.push(KeymapEntry {
            group,
            label: photonix_i18n::t(label_key),
            shortcut: photonix_i18n::format_shortcut(shortcut),
        });
    }
}

fn modern_root_rows() -> &'static [CatalogRow] {
    &[
        ("command.group.file", "command.file.new", "Ctrl+N"),
        ("command.group.file", "command.file.open", "Ctrl+O"),
        ("command.group.file", "command.file.open_folder", "Ctrl+Shift+O"),
        ("command.group.file", "command.file.save", "Ctrl+S"),
        ("command.group.file", "command.file.save_as", "Ctrl+Shift+S"),
        ("command.group.file", "command.file.save_all", "Ctrl+Alt+S"),
        ("command.group.file", "command.file.close_tab", "Ctrl+W"),
        ("command.group.edit", "action.undo", "Ctrl+Z"),
        ("command.group.edit", "action.redo", "Ctrl+Y"),
        ("command.group.edit", "action.cut", "Ctrl+X"),
        ("command.group.edit", "action.copy", "Ctrl+C"),
        ("command.group.edit", "action.paste", "Ctrl+V"),
        (
            "command.group.edit",
            "command.transform.sort_lines",
            "Ctrl+Q Ctrl+S",
        ),
        (
            "command.group.edit",
            "command.normalize.lf",
            "Ctrl+Q Ctrl+N",
        ),
        (
            "command.group.edit",
            "command.normalize.crlf",
            "Ctrl+Q Ctrl+M",
        ),
        (
            "command.group.edit",
            "command.transform.tabs_to_spaces",
            "Ctrl+Q Ctrl+U",
        ),
        (
            "command.group.edit",
            "command.transform.spaces_to_tabs",
            "Ctrl+Q Ctrl+Shift+U",
        ),
        ("command.group.view", "command.find.toggle", "Ctrl+F"),
        ("command.group.view", "command.find.replace_one", "Ctrl+H"),
        ("command.group.view", "command.find.next", "F3"),
        ("command.group.view", "command.find.prev", "Shift+F3"),
        ("command.group.view", "command.palette", "Ctrl+Shift+P"),
        ("command.group.view", "command.settings.open", "Ctrl+,"),
        ("command.group.view", "command.theme.toggle", "Ctrl+Shift+T"),
        ("command.group.view", "command.locale.pick", "Ctrl+L"),
        ("command.group.view", "command.focus.toggle", "F11"),
        (
            "command.group.view",
            "command.split.toggle",
            "Ctrl+Q Ctrl+\\",
        ),
        ("command.group.view", "preview.toggle", "Ctrl+Q V"),
        ("command.group.view", "command.window.pin", "Ctrl+Q Ctrl+P"),
        (
            "command.group.view",
            "command.open.terminal",
            "Ctrl+Q Ctrl+T",
        ),
        ("command.group.view", "command.open.folder", "Ctrl+Q Ctrl+R"),
        ("command.group.view", "command.docs.toggle", "Ctrl+Q Ctrl+D"),
        ("command.group.view", "command.file.next_tab", "Ctrl+Tab"),
        ("command.group.export", "export.html", "Ctrl+Shift+H"),
        (
            "command.group.advanced",
            "command.logs.export",
            "Ctrl+Shift+E",
        ),
        ("command.group.ai", "command.ai.document", "Ctrl+Shift+A"),
        ("command.group.ai", "command.ai.workspace", "Ctrl+Shift+W"),
        ("command.group.ai", "chat.toggle", "Ctrl+Q Ctrl+C"),
    ]
}

fn classic_root_rows() -> &'static [CatalogRow] {
    &[
        ("command.group.file", "command.file.new", "Ctrl+N"),
        ("command.group.file", "command.file.open", "Ctrl+O"),
        ("command.group.file", "command.file.open_folder", "Ctrl+Shift+O"),
        ("command.group.file", "command.file.save", "Ctrl+S"),
        ("command.group.file", "command.file.save_as", "Ctrl+Shift+S"),
        ("command.group.file", "command.file.save_all", "Ctrl+Alt+S"),
        ("command.group.file", "command.file.close_tab", "Ctrl+W"),
        ("command.group.edit", "action.undo", "Ctrl+Z"),
        ("command.group.edit", "action.redo", "Ctrl+Y"),
        ("command.group.edit", "action.cut", "Ctrl+X"),
        ("command.group.edit", "action.copy", "Ctrl+C"),
        ("command.group.edit", "action.paste", "Ctrl+V"),
        ("command.group.view", "command.find.toggle", "Ctrl+F"),
        ("command.group.view", "command.find.replace_one", "Ctrl+H"),
        ("command.group.view", "command.find.next", "F3"),
        ("command.group.view", "command.find.prev", "Shift+F3"),
        ("command.group.view", "command.palette", "Ctrl+P"),
        ("command.group.view", "command.settings.open", "Ctrl+,"),
        ("command.group.view", "command.theme.toggle", "Ctrl+Shift+T"),
        ("command.group.view", "command.locale.pick", "Ctrl+L"),
        ("command.group.view", "command.focus.toggle", "F11"),
        ("command.group.view", "command.split.toggle", "Ctrl+\\"),
        ("command.group.view", "preview.toggle", "Ctrl+Q V"),
        (
            "command.group.view",
            "command.window.pin",
            "Ctrl+Q Ctrl+Shift+P",
        ),
        (
            "command.group.view",
            "command.file.next_tab",
            "Ctrl+PageDown",
        ),
        ("command.group.export", "export.html", "Ctrl+Shift+H"),
        (
            "command.group.advanced",
            "command.logs.export",
            "Ctrl+Shift+E",
        ),
        ("command.group.ai", "command.ai.document", "Ctrl+Shift+A"),
        ("command.group.ai", "command.ai.workspace", "Ctrl+Shift+W"),
        ("command.group.ai", "chat.toggle", "Ctrl+Q Ctrl+C"),
    ]
}

fn modern_editor_rows() -> &'static [CatalogRow] {
    &[
        ("command.group.editor", "command.editor.move_up", "Up"),
        ("command.group.editor", "command.editor.move_down", "Down"),
        ("command.group.editor", "command.editor.move_left", "Left"),
        ("command.group.editor", "command.editor.move_right", "Right"),
        ("command.group.editor", "command.editor.line_start", "Home"),
        ("command.group.editor", "command.editor.line_end", "End"),
        (
            "command.group.editor",
            "command.editor.word_left",
            "Ctrl+Left",
        ),
        (
            "command.group.editor",
            "command.editor.word_right",
            "Ctrl+Right",
        ),
        (
            "command.group.editor",
            "command.editor.doc_start",
            "Ctrl+Home",
        ),
        ("command.group.editor", "command.editor.doc_end", "Ctrl+End"),
        ("command.group.editor", "command.editor.page_up", "PageUp"),
        (
            "command.group.editor",
            "command.editor.page_down",
            "PageDown",
        ),
        ("command.group.editor", "command.goto_line", "Ctrl+G"),
        ("command.group.editor", "command.ai.apply", "Ctrl+Enter"),
        (
            "command.group.editor",
            "command.ai.reject",
            "Ctrl+Shift+Enter",
        ),
        ("command.group.editor", "action.cut", "Ctrl+X"),
        ("command.group.editor", "action.copy", "Ctrl+C"),
        ("command.group.editor", "action.paste", "Ctrl+V"),
        (
            "command.group.editor",
            "command.editor.select_all",
            "Ctrl+A",
        ),
        (
            "command.group.editor",
            "command.editor.select_next_occurrence",
            "Ctrl+D",
        ),
        (
            "command.group.editor",
            "command.editor.select_all_occurrences",
            "Ctrl+Shift+L",
        ),
        ("command.group.ai", "settings.ai.ghost.toggle", "Ctrl+Alt+G"),
        (
            "command.group.editor",
            "command.ghost.trigger",
            "Ctrl+Space",
        ),
        ("command.group.editor", "command.ghost.prompt", "Ctrl+K"),
        ("command.group.editor", "command.ghost.accept", "Tab"),
        ("command.group.editor", "command.ghost.accept_word", "Alt+]"),
        (
            "command.group.editor",
            "command.ghost.accept_line",
            "Alt+\\",
        ),
        (
            "command.group.editor",
            "command.line.duplicate",
            "Alt+Shift+D",
        ),
        ("command.group.editor", "command.line.move_up", "Alt+Up"),
        ("command.group.editor", "command.line.move_down", "Alt+Down"),
        ("command.group.editor", "command.line.merge", "Ctrl+Shift+J"),
        ("command.group.editor", "command.mark.toggle", "Ctrl+B"),
        ("command.group.editor", "command.bookmark.next", "F2"),
        ("command.group.editor", "command.bookmark.prev", "Shift+F2"),
        (
            "command.group.editor",
            "command.transform.uppercase",
            "Ctrl+Shift+U",
        ),
        (
            "command.group.editor",
            "command.transform.lowercase",
            "Ctrl+U",
        ),
        (
            "command.group.editor",
            "command.transform.titlecase",
            "Ctrl+Shift+I",
        ),
        ("command.group.editor", "command.line.split", "Enter"),
        (
            "command.group.editor",
            "command.column.insert",
            "Ctrl+Alt+I",
        ),
        ("command.group.editor", "command.tail.toggle", "Ctrl+Alt+T"),
        (
            "command.group.editor",
            "command.bookmark.copy",
            "Ctrl+Shift+B",
        ),
        ("command.group.editor", "command.bookmark.cut", "Ctrl+Alt+X"),
        (
            "command.group.editor",
            "command.bookmark.delete",
            "Ctrl+Alt+D",
        ),
        ("command.group.editor", "command.modified.prev", "F7"),
        ("command.group.editor", "command.modified.next", "F8"),
        ("command.group.editor", "command.toggle_comment", "Ctrl+/"),
        (
            "command.group.editor",
            "command.select_between_brackets",
            "Ctrl+Shift+]",
        ),
        (
            "command.group.editor",
            "command.file.reopen_encoding",
            "Ctrl+Shift+E",
        ),
        ("command.group.editor", "command.view.whitespace", "—"),
        ("command.group.editor", "command.view.indent", "—"),
    ]
}

fn classic_editor_rows() -> &'static [CatalogRow] {
    &[
        ("command.group.editor", "command.editor.move_up", "Up"),
        ("command.group.editor", "command.editor.move_down", "Down"),
        ("command.group.editor", "command.editor.move_left", "Left"),
        ("command.group.editor", "command.editor.move_right", "Right"),
        ("command.group.editor", "command.editor.line_start", "Home"),
        ("command.group.editor", "command.editor.line_end", "End"),
        (
            "command.group.editor",
            "command.editor.word_left",
            "Ctrl+Left",
        ),
        (
            "command.group.editor",
            "command.editor.word_right",
            "Ctrl+Right",
        ),
        (
            "command.group.editor",
            "command.editor.doc_start",
            "Ctrl+Home",
        ),
        ("command.group.editor", "command.editor.doc_end", "Ctrl+End"),
        ("command.group.editor", "command.editor.page_up", "PageUp"),
        (
            "command.group.editor",
            "command.editor.page_down",
            "PageDown",
        ),
        ("command.group.editor", "command.goto_line", "Ctrl+G"),
        ("command.group.editor", "command.ai.apply", "Ctrl+Enter"),
        (
            "command.group.editor",
            "command.ai.reject",
            "Ctrl+Shift+Enter",
        ),
        ("command.group.editor", "action.cut", "Ctrl+X"),
        ("command.group.editor", "action.copy", "Ctrl+C"),
        ("command.group.editor", "action.paste", "Ctrl+V"),
        (
            "command.group.editor",
            "command.editor.select_all",
            "Ctrl+A",
        ),
        (
            "command.group.editor",
            "command.editor.select_next_occurrence",
            "Ctrl+D",
        ),
        (
            "command.group.editor",
            "command.editor.select_all_occurrences",
            "Ctrl+Shift+L",
        ),
        ("command.group.ai", "settings.ai.ghost.toggle", "Ctrl+Alt+G"),
        (
            "command.group.editor",
            "command.ghost.trigger",
            "Ctrl+Space",
        ),
        ("command.group.editor", "command.ghost.prompt", "Ctrl+K"),
        ("command.group.editor", "command.ghost.accept", "Tab"),
        ("command.group.editor", "command.ghost.accept_word", "Alt+]"),
        (
            "command.group.editor",
            "command.ghost.accept_line",
            "Alt+\\",
        ),
        ("command.group.editor", "command.line.duplicate", "Ctrl+D"),
        ("command.group.editor", "command.line.move_up", "Alt+Up"),
        ("command.group.editor", "command.line.move_down", "Alt+Down"),
        ("command.group.editor", "command.line.merge", "Ctrl+J"),
        ("command.group.editor", "command.mark.toggle", "Ctrl+F2"),
        ("command.group.editor", "command.bookmark.next", "F2"),
        ("command.group.editor", "command.bookmark.prev", "Shift+F2"),
        (
            "command.group.editor",
            "command.transform.uppercase",
            "Ctrl+Shift+U",
        ),
        ("command.group.editor", "command.line.split", "Enter"),
        (
            "command.group.editor",
            "command.column.insert",
            "Ctrl+Alt+I",
        ),
        ("command.group.editor", "command.tail.toggle", "Ctrl+Alt+T"),
        (
            "command.group.editor",
            "command.bookmark.copy",
            "Ctrl+Shift+B",
        ),
        ("command.group.editor", "command.bookmark.cut", "Ctrl+Alt+X"),
        (
            "command.group.editor",
            "command.bookmark.delete",
            "Ctrl+Alt+D",
        ),
        ("command.group.editor", "command.modified.prev", "F7"),
        ("command.group.editor", "command.modified.next", "F8"),
        ("command.group.editor", "command.toggle_comment", "Ctrl+Q"),
        (
            "command.group.editor",
            "command.select_between_brackets",
            "Ctrl+Shift+]",
        ),
        (
            "command.group.editor",
            "command.file.reopen_encoding",
            "Ctrl+Shift+E",
        ),
    ]
}

pub fn binding_catalog(preset: KeymapPreset) -> Vec<KeymapEntry> {
    let mut out = Vec::new();
    match preset {
        KeymapPreset::Modern => {
            push_rows(&mut out, modern_root_rows());
            push_rows(&mut out, modern_editor_rows());
        }
        KeymapPreset::Classic => {
            push_rows(&mut out, classic_root_rows());
            push_rows(&mut out, classic_editor_rows());
        }
    }
    out
}

/// Human-readable shortcut label for menu display (modern preset).
pub fn shortcut_label_for_action(action_id: &str) -> Option<String> {
    let label = match action_id {
        "file.new" => "Ctrl+N",
        "file.open" => "Ctrl+O",
        "file.open_folder" => "Ctrl+Shift+O",
        "file.save" => "Ctrl+S",
        "file.save_as" => "Ctrl+Shift+S",
        "file.save_all" => "Ctrl+Alt+S",
        "file.close_tab" => "Ctrl+W",
        "edit.undo" => "Ctrl+Z",
        "edit.redo" => "Ctrl+Y",
        "edit.cut" => "Ctrl+X",
        "edit.copy" => "Ctrl+C",
        "edit.paste" => "Ctrl+V",
        "edit.select_all" => "Ctrl+A",
        "find.toggle" => "Ctrl+F",
        "find.replace" => "Ctrl+H",
        "goto.line" => "Ctrl+G",
        "view.sidebar.files" => "Ctrl+1",
        "split.toggle" => "Ctrl+\\",
        "focus.toggle" => "F11",
        "chat.toggle" => "Ctrl+Q Ctrl+C",
        "command.palette" => "Ctrl+Shift+P",
        "settings.open" => "Ctrl+,",
        "theme.toggle" => "Ctrl+Shift+T",
        "locale.toggle" => "Ctrl+L",
        "export.pdf" => "Ctrl+P",
        _ => return None,
    };
    Some(photonix_i18n::format_shortcut(label))
}
