//! Search orchestration: options sync, sessions, jump targets.

use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use gpui::{AppContext, Context, Entity};
use photonix_i18n::t;
use photonix_search::{
    replace_one_at, SearchMode, SearchSession, DEFAULT_MAX_MATCHES, MAX_QUERY_LEN,
};

use crate::documents::DocumentManager;
use crate::editor::buffer_search::{find_matches_in_buffer, search_open_buffers, OpenBufferDoc};
use crate::editor::{selection_byte_range, EditorView};
use crate::inline_input::InlineInput;
use photonix_settings::SearchSettings;

use super::history::SearchHistory;
use super::state::{CollapseId, SearchDialogState, SearchTab};

#[derive(Debug, Clone)]
pub enum JumpTarget {
    OpenTab {
        tab_index: usize,
        line: usize,
        column: usize,
    },
    Disk {
        path: PathBuf,
        line: usize,
        column: usize,
    },
}

pub struct SearchController {
    pub dialog: SearchDialogState,
    pub sessions: Vec<SearchSession>,
    pub collapsed: HashSet<CollapseId>,
    pub history: SearchHistory,
    pub next_session_id: u64,
    pub cancel: Option<Arc<AtomicBool>>,

    pub find_input: Entity<InlineInput>,
    pub replace_input: Entity<InlineInput>,
    pub directory_input: Entity<InlineInput>,
    pub include_input: Entity<InlineInput>,
    pub exclude_input: Entity<InlineInput>,
}

impl SearchController {
    pub fn new(cx: &mut Context<crate::root::RootView>, history: SearchHistory) -> Self {
        Self {
            dialog: SearchDialogState::default(),
            sessions: Vec::new(),
            collapsed: HashSet::new(),
            history,
            next_session_id: 1,
            cancel: None,
            find_input: cx.new(|cx| InlineInput::new(cx, "find.placeholder")),
            replace_input: cx.new(|cx| InlineInput::new(cx, "find.replace_placeholder")),
            directory_input: cx.new(|cx| InlineInput::new(cx, "search.directory.placeholder")),
            include_input: cx.new(|cx| InlineInput::new(cx, "search.include.placeholder")),
            exclude_input: cx.new(|cx| InlineInput::new(cx, "search.exclude.placeholder")),
        }
    }

    pub fn has_results(&self) -> bool {
        !self.sessions.is_empty()
    }

    pub fn clear_results(&mut self) {
        self.sessions.clear();
        self.collapsed.clear();
    }

    pub fn apply_settings(
        &mut self,
        settings: &SearchSettings,
        cx: &mut Context<crate::root::RootView>,
    ) {
        self.history = SearchHistory::from_settings(
            settings.find_history.clone(),
            settings.replace_history.clone(),
        );
        if let Some(tab) = SearchTab::from_settings_key(&settings.last_tab) {
            self.dialog.active_tab = tab;
        }
        self.dialog.options.query = settings.last_query.clone();
        self.dialog.options.replacement = Some(settings.last_replacement.clone());
        self.dialog.options.case_sensitive = settings.case_sensitive;
        self.dialog.options.whole_word = settings.whole_word;
        self.dialog.options.backward = settings.backward;
        self.dialog.options.wrap_around = settings.wrap_around;
        self.dialog.options.regex_dot_matches_newline = settings.regex_dot_matches_newline;
        self.dialog.options.mode = if settings.regex {
            SearchMode::Regex
        } else if settings.extended_mode {
            SearchMode::Extended
        } else {
            SearchMode::Normal
        };
        self.dialog.mark_color = settings.mark_color;
        if !settings.directory.is_empty() {
            self.dialog.file_scope.directory = Some(PathBuf::from(&settings.directory));
        }
        self.dialog.file_scope.include_globs =
            photonix_search::parse_glob_list(&settings.include_globs);
        if self.dialog.file_scope.include_globs.is_empty() {
            self.dialog.file_scope.include_globs = vec!["*".into()];
        }
        self.dialog.file_scope.exclude_globs =
            photonix_search::parse_glob_list(&settings.exclude_globs);
        self.dialog.file_scope.recurse_subdirs = settings.recurse_subdirs;

        self.find_input.update(cx, |input, cx| {
            input.set_value(settings.last_query.clone());
            cx.notify();
        });
        self.replace_input.update(cx, |input, cx| {
            input.set_value(settings.last_replacement.clone());
            cx.notify();
        });
        if !settings.directory.is_empty() {
            self.directory_input.update(cx, |input, cx| {
                input.set_value(settings.directory.clone());
                cx.notify();
            });
        }
        self.include_input.update(cx, |input, cx| {
            input.set_value(settings.include_globs.clone());
            cx.notify();
        });
        self.exclude_input.update(cx, |input, cx| {
            input.set_value(settings.exclude_globs.clone());
            cx.notify();
        });
    }

    pub fn to_settings(&self, cx: &Context<crate::root::RootView>) -> SearchSettings {
        let (find_history, replace_history) = self.history.clone().into_settings();
        let mode = self.dialog.options.mode;
        SearchSettings {
            find_history,
            replace_history,
            last_tab: self.dialog.active_tab.settings_key().into(),
            last_query: self.find_input.read(cx).value.clone(),
            last_replacement: self.replace_input.read(cx).value.clone(),
            case_sensitive: self.dialog.options.case_sensitive,
            whole_word: self.dialog.options.whole_word,
            backward: self.dialog.options.backward,
            wrap_around: self.dialog.options.wrap_around,
            regex: mode == SearchMode::Regex,
            extended_mode: mode == SearchMode::Extended,
            regex_dot_matches_newline: self.dialog.options.regex_dot_matches_newline,
            directory: self.directory_input.read(cx).value.clone(),
            include_globs: self.include_input.read(cx).value.clone(),
            exclude_globs: self.exclude_input.read(cx).value.clone(),
            recurse_subdirs: self.dialog.file_scope.recurse_subdirs,
            mark_color: self.dialog.mark_color,
        }
    }

    pub fn open_dialog(
        &mut self,
        tab: SearchTab,
        seed_query: Option<String>,
        cx: &mut Context<crate::root::RootView>,
    ) {
        self.dialog.open_tab(tab);
        if let Some(q) = seed_query {
            self.find_input.update(cx, |input, cx| {
                input.set_value(q);
                cx.notify();
            });
        }
    }

    pub fn close_dialog(&mut self, cx: &mut Context<crate::root::RootView>) {
        self.sync_from_inputs(cx);
        self.dialog.close();
        if let Some(c) = &self.cancel {
            c.store(true, Ordering::Relaxed);
        }
    }

    pub fn validate_query(&mut self) -> bool {
        if self.dialog.options.query.len() > MAX_QUERY_LEN {
            self.dialog.status_message =
                t("search.status.query_too_long").replace("{max}", &MAX_QUERY_LEN.to_string());
            return false;
        }
        true
    }

    pub fn sync_from_inputs(&mut self, cx: &Context<crate::root::RootView>) {
        self.dialog.options.query = self.find_input.read(cx).value.clone();
        self.dialog.options.replacement = Some(self.replace_input.read(cx).value.clone());
        let dir = self.directory_input.read(cx).value.trim();
        self.dialog.file_scope.directory = if dir.is_empty() {
            None
        } else {
            Some(PathBuf::from(dir))
        };
        self.dialog.file_scope.include_globs =
            photonix_search::parse_glob_list(&self.include_input.read(cx).value);
        if self.dialog.file_scope.include_globs.is_empty() {
            self.dialog.file_scope.include_globs = vec!["*".into()];
        }
        self.dialog.file_scope.exclude_globs =
            photonix_search::parse_glob_list(&self.exclude_input.read(cx).value);
    }

    pub(crate) fn editor_selection_byte_range(
        editor: &EditorView,
        in_selection: bool,
    ) -> Option<std::ops::Range<usize>> {
        selection_byte_range(&editor.buffer, editor.selected_range_char(), in_selection)
    }

    /// Groups with at least this many hits start collapsed so paint/close stay responsive.
    const AUTO_COLLAPSE_GROUP_MATCHES: usize = 64;

    fn push_session(&mut self, session: SearchSession) {
        let session_id = session.id;
        // Auto-collapse large groups: expanding still virtualizes, but default paint
        // only builds a few header rows instead of thousands of match rows.
        if session.summary.match_count >= Self::AUTO_COLLAPSE_GROUP_MATCHES {
            for (group_index, group) in session.groups.iter().enumerate() {
                if group.matches.len() >= Self::AUTO_COLLAPSE_GROUP_MATCHES {
                    self.collapsed.insert(CollapseId::Group {
                        session_id,
                        group_index,
                    });
                }
            }
            photonix_logging::px_debug!(
                target: "search",
                op = "search.workspace",
                phase = "ok",
                session_id,
                match_count = session.summary.match_count,
                groups = session.groups.len(),
                reason = "auto_collapse",
                "search results auto-collapsed"
            );
        }
        self.sessions.push(session);
        // Keep memory bounded: retain recent sessions only.
        const MAX_SESSIONS: usize = 8;
        if self.sessions.len() > MAX_SESSIONS {
            let drop_n = self.sessions.len() - MAX_SESSIONS;
            self.sessions.drain(0..drop_n);
        }
    }

    fn alloc_session_id(&mut self) -> u64 {
        let id = self.next_session_id;
        self.next_session_id += 1;
        id
    }

    fn scaled_search_options(
        editor: &EditorView,
        options: &photonix_search::SearchOptions,
    ) -> photonix_search::SearchOptions {
        crate::editor::buffer_search::scaled_search_options_for_editor(editor, options)
    }

    pub fn apply_find_match(
        editor: &mut EditorView,
        m: photonix_search::FindMatch,
        cx: &mut Context<EditorView>,
    ) {
        let start = editor.buffer.byte_to_char(m.start);
        let end = editor.buffer.byte_to_char(m.end);
        editor.apply_search_selection(start, end, cx);
    }

    pub fn apply_find_next(
        editor: &mut EditorView,
        options: &photonix_search::SearchOptions,
        cx: &mut Context<EditorView>,
    ) -> String {
        let options = Self::scaled_search_options(editor, options);
        let cursor_byte = editor.buffer.char_to_byte(editor.cursor_char_index());
        let range = Self::editor_selection_byte_range(editor, options.in_selection);
        if let Some(m) = crate::editor::buffer_search::find_next_in_buffer(
            &editor.buffer,
            &options,
            cursor_byte,
            range,
        ) {
            let start = editor.buffer.byte_to_char(m.start);
            let end = editor.buffer.byte_to_char(m.end);
            editor.apply_search_selection(start, end, cx);
            t("status.ready")
        } else {
            editor.clear_search_match_lines(cx);
            t("status.find_none")
        }
    }

    pub fn apply_find_previous(
        editor: &mut EditorView,
        options: &photonix_search::SearchOptions,
        cx: &mut Context<EditorView>,
    ) -> String {
        let mut opts = options.clone();
        opts.backward = true;
        Self::apply_find_next(editor, &opts, cx)
    }

    pub fn find_next(&mut self, editor: &mut EditorView, cx: &mut Context<EditorView>) {
        self.dialog.status_message = Self::apply_find_next(editor, &self.dialog.options, cx);
    }

    pub fn find_previous(&mut self, editor: &mut EditorView, cx: &mut Context<EditorView>) {
        self.dialog.status_message = Self::apply_find_previous(editor, &self.dialog.options, cx);
    }

    pub fn count_current(&mut self, editor: &EditorView) -> bool {
        let options = Self::scaled_search_options(editor, &self.dialog.options);
        let max = crate::editor::buffer_search::max_matches_for_scale(
            editor.file_scale() == crate::editor::FileScale::Huge,
            DEFAULT_MAX_MATCHES,
        );
        let range = Self::editor_selection_byte_range(editor, options.in_selection);
        let (n, truncated) = crate::editor::buffer_search::count_matches_in_buffer(
            &editor.buffer,
            &options,
            range,
            max,
        );
        self.dialog.last_count = Some(n);
        self.dialog.status_message = if truncated {
            format!(
                "{}+",
                photonix_i18n::t_plural("search.status.count", n as u32)
            )
        } else {
            photonix_i18n::t_plural("search.status.count", n as u32)
        };
        truncated
    }

    pub fn find_all_current(&mut self, editor: &EditorView, active_tab: usize) -> bool {
        self.history.push_find(&self.dialog.options.query);
        let range = Self::editor_selection_byte_range(editor, self.dialog.options.in_selection);
        let options = Self::scaled_search_options(editor, &self.dialog.options);
        let (hits, truncated) =
            find_matches_in_buffer(&editor.buffer, &options, range, DEFAULT_MAX_MATCHES);
        let matches = hits
            .into_iter()
            .map(|m| {
                let start_char = editor.buffer.byte_to_char(m.start);
                let end_char = editor.buffer.byte_to_char(m.end);
                let (line, column) = editor.buffer.offset_to_line_col(start_char);
                let line_start = editor.buffer.line_start_char(line);
                let highlight_start = start_char.saturating_sub(line_start);
                let highlight_end = end_char.saturating_sub(line_start);
                let line_text = editor.buffer.line_cow(line).to_string();
                photonix_search::LineMatch {
                    line,
                    column,
                    line_text,
                    highlight_ranges: std::iter::once(highlight_start..highlight_end).collect(),
                }
            })
            .collect::<Vec<photonix_search::LineMatch>>();
        let mut session = SearchSession::new(
            self.alloc_session_id(),
            self.dialog.options.query.clone(),
            self.dialog.options.mode,
        );
        if !matches.is_empty() {
            let title = editor
                .buffer
                .meta()
                .path
                .as_ref()
                .map(|p| p.display().to_string())
                .unwrap_or_else(|| t("editor.untitled"));
            session.groups.push(photonix_search::FileMatchGroup {
                source: photonix_search::MatchSource::OpenTab(active_tab),
                display_name: title,
                matches,
            });
        }
        session.summary.files_searched = 1;
        session.summary.truncated = truncated;
        session.recompute_summary();
        self.push_session(session);
        self.dialog.status_message = if truncated {
            t("search.status.truncated")
        } else {
            t("search.status.done")
        };
        truncated
    }

    pub fn find_all_open(
        &mut self,
        documents: &DocumentManager,
        loaded_doc_key: Option<u64>,
        editor: &crate::editor::EditorView,
    ) {
        let docs: Vec<OpenBufferDoc<'_>> = documents
            .docs
            .iter()
            .enumerate()
            .map(|(i, d)| {
                let live = loaded_doc_key == Some(d.key);
                OpenBufferDoc {
                    tab_index: i,
                    title: d.title.clone(),
                    path: if live {
                        editor.buffer.meta().path.clone()
                    } else {
                        d.path.clone().or_else(|| d.buffer.meta().path.clone())
                    },
                    buffer: if live { &editor.buffer } else { &d.buffer },
                    dirty: d.dirty,
                }
            })
            .collect();
        self.find_all_open_buffers(docs);
    }

    pub fn find_all_open_buffers(&mut self, docs: Vec<OpenBufferDoc<'_>>) {
        self.history.push_find(&self.dialog.options.query);
        let cancel = Arc::new(AtomicBool::new(false));
        let session_id = self.alloc_session_id();
        let opts = self.dialog.options.clone();
        let session = search_open_buffers(
            &docs,
            &opts,
            session_id,
            &cancel,
            photonix_search::DEFAULT_MAX_MATCHES,
            photonix_search::DEFAULT_MAX_MATCHES * 4,
        );
        self.push_session(session);
        self.dialog.status_message = t("search.status.done");
    }

    pub fn cancel_search(&mut self) {
        if let Some(c) = &self.cancel {
            c.store(true, Ordering::Relaxed);
        }
        self.dialog.searching = false;
        self.dialog.status_message = t("search.status.cancelled");
    }

    pub fn begin_async_op(&mut self) -> Arc<AtomicBool> {
        if let Some(c) = &self.cancel {
            c.store(true, Ordering::Relaxed);
        }
        let cancel = Arc::new(AtomicBool::new(false));
        self.cancel = Some(cancel.clone());
        self.dialog.searching = true;
        cancel
    }

    pub fn finish_async_op(&mut self) {
        self.dialog.searching = false;
        self.cancel = None;
    }

    pub fn finish_async_search(&mut self, session: SearchSession) {
        self.finish_async_op();
        let truncated = session.summary.truncated;
        let skipped = session.summary.files_skipped;
        let long_lines = session.summary.long_lines_skipped;
        self.push_session(session);
        if truncated {
            self.dialog.status_message = t("search.status.truncated");
        } else if skipped > 0 || long_lines > 0 {
            let key = if skipped == 1 && long_lines == 1 {
                "search.status.files_skipped.one"
            } else {
                "search.status.files_skipped.other"
            };
            self.dialog.status_message = photonix_i18n::translate(
                key,
                &[
                    ("files", &skipped.to_string()),
                    ("lines", &long_lines.to_string()),
                ],
            )
            .unwrap_or_else(|_| t("search.status.done"));
        } else {
            self.dialog.status_message = t("search.status.done");
        }
    }

    pub fn open_dirty_buffers_for_search(
        &self,
        documents: &DocumentManager,
        loaded_doc_key: Option<u64>,
        editor: &EditorView,
    ) -> Vec<(PathBuf, photonix_core::Buffer)> {
        let mut out = Vec::new();
        for doc in documents.docs.iter() {
            if !doc.dirty {
                continue;
            }
            let live = loaded_doc_key == Some(doc.key);
            let Some(path) = doc
                .path
                .clone()
                .or_else(|| doc.buffer.meta().path.clone())
                .or_else(|| {
                    if live {
                        editor.buffer.meta().path.clone()
                    } else {
                        None
                    }
                })
            else {
                continue;
            };
            let buffer = if live {
                let buf = &editor.buffer;
                if buf.byte_len() <= crate::editor::buffer_search::FULL_TEXT_CAP {
                    tracing::debug!(
                        target: "perf",
                        bytes = buf.byte_len(),
                        "dirty tab search uses shared read snapshot (Arc index)"
                    );
                }
                editor.buffer.shared_read_snapshot()
            } else {
                doc.buffer.shared_read_snapshot()
            };
            out.push((path, buffer));
        }
        out
    }

    pub fn apply_replace_one(
        editor: &mut EditorView,
        options: &photonix_search::SearchOptions,
        cx: &mut Context<EditorView>,
    ) -> String {
        let options = Self::scaled_search_options(editor, options);
        let replacement = options.replacement.clone().unwrap_or_default();
        let cursor_byte = editor.buffer.char_to_byte(editor.cursor_char_index());
        let byte_range = Self::editor_selection_byte_range(editor, options.in_selection)
            .unwrap_or(0..editor.buffer.byte_len());
        if let Some(m) = crate::editor::buffer_search::find_next_in_buffer(
            &editor.buffer,
            &options,
            cursor_byte,
            Some(byte_range),
        ) {
            let match_text = editor.buffer.slice_bytes(m.start..m.end);
            if let Some((new_local, _)) = replace_one_at(
                &match_text,
                &options,
                &replacement,
                0,
                Some(0..match_text.len()),
            ) {
                let start_char = editor.buffer.byte_to_char(m.start);
                let end_char = editor.buffer.byte_to_char(m.end);
                editor.apply_range_replace(start_char..end_char, &new_local, "replace", cx);
                return Self::apply_find_next(editor, &options, cx);
            }
        }
        t("status.find_none")
    }

    pub fn apply_replace_all(
        editor: &mut EditorView,
        options: &photonix_search::SearchOptions,
        cx: &mut Context<EditorView>,
    ) {
        let options = Self::scaled_search_options(editor, options);
        let byte_range = Self::editor_selection_byte_range(editor, options.in_selection)
            .unwrap_or(0..editor.buffer.byte_len());
        let mut scoped = options.clone();
        if scoped.in_selection {
            scoped.in_selection = false;
        }
        let huge = editor.file_scale() == crate::editor::FileScale::Huge;
        let max = crate::editor::buffer_search::max_matches_for_scale(
            huge,
            photonix_search::DEFAULT_MAX_MATCHES,
        );
        let label = t("command.find.replace_all");
        let tx = crate::editor::buffer_search::replace_all_transaction(
            &editor.buffer,
            &scoped,
            byte_range,
            max,
            &label,
        );
        if tx.is_none() {
            return;
        }
        let tx = tx.unwrap();
        let replace_count = tx.edits.len();
        let prepared = editor.buffer.prepare_transaction(&tx);
        if editor.buffer.apply_with_prepared(tx, prepared).is_ok() {
            editor.on_buffer_changed();
            editor.emit_buffer_edit(cx);
            photonix_logging::px_info!(
                target: "search",
                op = "search.replace",
                phase = "ok",
                count = replace_count,
                "replace all complete"
            );
        }
    }

    /// Background prepare + UI apply for large buffers (search dialog + inline find).
    pub fn spawn_replace_all_async(
        editor: &mut EditorView,
        options: &photonix_search::SearchOptions,
        cx: &mut Context<EditorView>,
    ) {
        let options = Self::scaled_search_options(editor, options);
        let byte_range = Self::editor_selection_byte_range(editor, options.in_selection)
            .unwrap_or(0..editor.buffer.byte_len());
        let mut scoped = options.clone();
        if scoped.in_selection {
            scoped.in_selection = false;
        }
        let huge = editor.file_scale() == crate::editor::FileScale::Huge;
        let max = crate::editor::buffer_search::max_matches_for_scale(
            huge,
            photonix_search::DEFAULT_MAX_MATCHES,
        );
        let label = t("command.find.replace_all");
        let snapshot_version = editor.buffer.version();
        let buffer = editor.buffer.shared_read_snapshot();
        let entity = cx.entity();
        cx.spawn(async move |_, cx| {
            let work = crate::async_util::run_blocking(move || {
                crate::editor::buffer_search::prepare_replace_all(
                    &buffer, &scoped, byte_range, max, &label,
                )
            })
            .await;
            let _ = entity.update(cx, |ed, cx| {
                match work {
                    Some(work) if ed.buffer.version() == snapshot_version => {
                        let replace_count = work.tx.edits.len();
                        if ed
                            .buffer
                            .apply_with_prepared(work.tx, work.prepared)
                            .is_ok()
                        {
                            ed.on_buffer_changed();
                            ed.emit_buffer_edit(cx);
                            ed.status = t("search.status.done").into();
                            photonix_logging::px_info!(
                                target: "search",
                                op = "search.replace",
                                phase = "ok",
                                count = replace_count,
                                "replace all complete"
                            );
                        } else {
                            ed.status = t("status.find_none").into();
                        }
                    }
                    Some(_) => {
                        ed.status = t("search.status.stale").into();
                    }
                    None => {
                        ed.status = t("status.find_none").into();
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn apply_mark_all(
        editor: &mut EditorView,
        options: &photonix_search::SearchOptions,
        mark_color: u8,
        cx: &mut Context<EditorView>,
    ) {
        let range = Self::editor_selection_byte_range(editor, options.in_selection);
        let options = Self::scaled_search_options(editor, options);
        let (hits, _) =
            find_matches_in_buffer(&editor.buffer, &options, range, DEFAULT_MAX_MATCHES);
        let matches = hits
            .into_iter()
            .map(|m| {
                let line = editor
                    .buffer
                    .offset_to_line_col(editor.buffer.byte_to_char(m.start))
                    .0;
                photonix_search::LineMatch {
                    line,
                    column: 0,
                    line_text: String::new(),
                    highlight_ranges: vec![],
                }
            })
            .collect::<Vec<_>>();
        let lines: Vec<usize> = matches.iter().map(|m| m.line).collect();
        editor.set_mark_lines(&lines, mark_color);
        cx.notify();
    }

    pub fn clear_marks(&mut self, editor: &mut EditorView, cx: &mut Context<EditorView>) {
        editor.clear_marks();
        cx.notify();
        self.dialog.status_message = t("search.status.cleared");
    }

    pub fn copy_marked_text(&self, editor: &EditorView) -> Option<String> {
        editor.copy_marked_lines_text()
    }

    pub fn toggle_collapsed(&mut self, id: CollapseId) {
        if self.collapsed.contains(&id) {
            self.collapsed.remove(&id);
        } else {
            self.collapsed.insert(id);
        }
    }

    pub fn jump_target(
        &self,
        session_id: u64,
        group_index: usize,
        match_index: usize,
    ) -> Option<JumpTarget> {
        let session = self.sessions.iter().find(|s| s.id == session_id)?;
        let group = session.groups.get(group_index)?;
        let m = group.matches.get(match_index)?;
        match &group.source {
            photonix_search::MatchSource::OpenTab(idx) => Some(JumpTarget::OpenTab {
                tab_index: *idx,
                line: m.line,
                column: m.column,
            }),
            photonix_search::MatchSource::Disk(path) => Some(JumpTarget::Disk {
                path: path.clone(),
                line: m.line,
                column: m.column,
            }),
        }
    }

    pub fn seed_directory(&mut self, path: PathBuf, cx: &mut Context<crate::root::RootView>) {
        self.dialog.file_scope.directory = Some(path.clone());
        let display = path.display().to_string();
        self.directory_input.update(cx, |input, cx| {
            input.set_value(display);
            cx.notify();
        });
    }

    pub fn seed_from_selection(&mut self, query: String, cx: &mut Context<crate::root::RootView>) {
        if !query.is_empty() {
            self.find_input.update(cx, |input, cx| {
                input.set_value(query);
                cx.notify();
            });
        }
    }
}
