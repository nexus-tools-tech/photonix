//! Tree-style search results panel with viewport virtualization.
//!
//! Critical: never clone all `LineMatch` values when building the row list.
//! Large find-all sessions (thousands of hits) used to freeze the UI on every
//! paint / dialog close because `flatten` cloned every match's `line_text`.

use gpui::{div, prelude::*, px, MouseButton, ScrollHandle};
use std::time::Instant;

use crate::color_util::theme_token;
use crate::icons::{self, IconName};
use crate::scroll_panel::vertical_scroll_panel;
use crate::ui::style::{list_hover_bg, muted_fg, primary_fg};
use photonix_i18n::{t, t_plural};
use photonix_search::{LineMatch, SearchMode, SearchSession};

use super::controller::SearchController;
use super::state::CollapseId;

const ROW_HEIGHT: f32 = 18.0;
const ROW_OVERSCAN: usize = 6;
/// When a group is expanded, only materialize this many match rows for scrolling.
/// Prevents O(n) UI work on 7k+ hit sessions.
const MAX_EXPANDED_MATCH_ROWS: usize = 500;

fn mode_label(mode: SearchMode) -> String {
    t(mode.label_key())
}

fn session_summary(session: &SearchSession) -> String {
    let fm = session.summary.files_matched;
    let mc = session.summary.match_count;
    let fs = session.summary.files_searched;
    let base = if fm == 1 && mc == 1 && fs == 1 {
        "search.result.summary.one"
    } else {
        "search.result.summary.other"
    };
    let mut summary = photonix_i18n::translate(
        base,
        &[
            ("query", &session.query),
            ("files_matched", &fm.to_string()),
            ("match_count", &mc.to_string()),
            ("files_searched", &fs.to_string()),
            ("mode", &mode_label(session.mode)),
        ],
    )
    .unwrap_or_else(|_| t("search.status.done"));
    if session.summary.truncated {
        summary.push(' ');
        summary.push_str(&t("search.result.truncated"));
    }
    summary
}

fn render_highlighted_line(line: &LineMatch) -> gpui::Div {
    let text = &line.line_text;
    let mut children: Vec<gpui::AnyElement> = Vec::new();
    let mut last = 0usize;
    for range in &line.highlight_ranges {
        let start = range.start.min(text.len());
        let end = range.end.min(text.len());
        if last < start {
            children.push(div().child(text[last..start].to_string()).into_any());
        }
        if start < end {
            children.push(
                div()
                    .text_color(theme_token("search.match"))
                    .child(text[start..end].to_string())
                    .into_any(),
            );
            last = end;
        }
    }
    if last < text.len() {
        children.push(div().child(text[last..].to_string()).into_any());
    }
    div().flex().flex_row().children(children)
}

#[derive(Clone, Copy)]
enum SearchRowKind {
    SessionHeader,
    GroupHeader,
    Match,
    CollapsedNote,
    TruncationNote,
}

/// Lightweight row descriptor — no owned line text.
#[derive(Clone, Copy)]
struct SearchRow {
    kind: SearchRowKind,
    session_id: u64,
    group_index: usize,
    match_index: usize,
    /// For TruncationNote: number of hidden matches.
    extra: usize,
}

fn flatten_search_rows(search: &SearchController) -> Vec<SearchRow> {
    let mut rows = Vec::new();
    for session in search.sessions.iter().rev() {
        let session_id = session.id;
        let session_collapsed = search.collapsed.contains(&CollapseId::Session(session_id));
        rows.push(SearchRow {
            kind: SearchRowKind::SessionHeader,
            session_id,
            group_index: 0,
            match_index: 0,
            extra: 0,
        });
        if session_collapsed {
            continue;
        }
        for (group_index, group) in session.groups.iter().enumerate() {
            let gid = CollapseId::Group {
                session_id,
                group_index,
            };
            let group_collapsed = search.collapsed.contains(&gid);
            rows.push(SearchRow {
                kind: SearchRowKind::GroupHeader,
                session_id,
                group_index,
                match_index: 0,
                extra: 0,
            });
            if group_collapsed {
                if !group.matches.is_empty() {
                    rows.push(SearchRow {
                        kind: SearchRowKind::CollapsedNote,
                        session_id,
                        group_index,
                        match_index: 0,
                        extra: group.matches.len(),
                    });
                }
                continue;
            }
            let shown = group.matches.len().min(MAX_EXPANDED_MATCH_ROWS);
            for match_index in 0..shown {
                rows.push(SearchRow {
                    kind: SearchRowKind::Match,
                    session_id,
                    group_index,
                    match_index,
                    extra: 0,
                });
            }
            if group.matches.len() > shown {
                rows.push(SearchRow {
                    kind: SearchRowKind::TruncationNote,
                    session_id,
                    group_index,
                    match_index: 0,
                    extra: group.matches.len() - shown,
                });
            }
        }
    }
    rows
}

fn session_by_id(search: &SearchController, id: u64) -> Option<&SearchSession> {
    search.sessions.iter().find(|s| s.id == id)
}

fn line_match_at(
    search: &SearchController,
    session_id: u64,
    group_index: usize,
    match_index: usize,
) -> Option<&LineMatch> {
    session_by_id(search, session_id)?
        .groups
        .get(group_index)?
        .matches
        .get(match_index)
}

fn visible_row_range(
    scroll: &ScrollHandle,
    total_rows: usize,
    fallback_h: f32,
) -> std::ops::Range<usize> {
    if total_rows == 0 {
        return 0..0;
    }
    let offset_y = f32::from((-scroll.offset().y).max(px(0.)));
    let viewport_h = f32::from(scroll.bounds().size.height.max(px(fallback_h)));
    let first = (offset_y / ROW_HEIGHT).floor() as usize;
    let visible = (viewport_h / ROW_HEIGHT).ceil() as usize + ROW_OVERSCAN;
    let start = first.saturating_sub(ROW_OVERSCAN);
    let end = (start + visible).min(total_rows);
    start..end
}

pub fn search_results_panel(
    search: &SearchController,
    scroll: ScrollHandle,
    height: f32,
    cx: &gpui::Context<crate::root::RootView>,
) -> impl IntoElement {
    let t0 = Instant::now();
    let rows = flatten_search_rows(search);
    let flatten_ms = t0.elapsed().as_millis() as u64;
    let total_rows = rows.len();
    let match_count: usize = search.sessions.iter().map(|s| s.summary.match_count).sum();
    if flatten_ms >= 5 || match_count >= 500 {
        photonix_logging::px_debug!(
            target: "search",
            op = "search.workspace",
            phase = "ok",
            flatten_ms,
            total_rows,
            match_count,
            sessions = search.sessions.len(),
            "search results flattened"
        );
    }

    if total_rows == 0 {
        return div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .px_3()
            .py_2()
            .child(
                div()
                    .text_xs()
                    .text_color(muted_fg())
                    .child(t("search.results.empty")),
            );
    }
    let range = visible_row_range(&scroll, total_rows, height);
    let top_pad = px(range.start as f32 * ROW_HEIGHT);
    let bottom_pad = px((total_rows.saturating_sub(range.end)) as f32 * ROW_HEIGHT);

    div()
        .flex_1()
        .min_h_0()
        .child(vertical_scroll_panel("search-results", scroll, {
            div()
                .p_2()
                .text_xs()
                .flex()
                .flex_col()
                .gap_0()
                .child(div().h(top_pad))
                .children(range.clone().filter_map(|idx| {
                    let row = rows.get(idx)?;
                    Some(render_row(search, *row, cx))
                }))
                .child(div().h(bottom_pad))
        }))
}

fn render_row(
    search: &SearchController,
    row: SearchRow,
    cx: &gpui::Context<crate::root::RootView>,
) -> gpui::AnyElement {
    match row.kind {
        SearchRowKind::SessionHeader => {
            let session_id = row.session_id;
            let session_collapsed = search.collapsed.contains(&CollapseId::Session(session_id));
            let chevron = if session_collapsed {
                IconName::ChevronRight
            } else {
                IconName::ChevronDown
            };
            let label = session_by_id(search, session_id)
                .map(session_summary)
                .unwrap_or_default();
            div()
                .h(px(ROW_HEIGHT))
                .cursor_pointer()
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .text_color(primary_fg())
                .flex()
                .flex_row()
                .items_center()
                .gap_1()
                .child(icons::icon_sized(
                    chevron,
                    crate::ui::metrics::icon_sm(),
                    muted_fg(),
                ))
                .child(label)
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, _, _, cx| {
                        this.search
                            .toggle_collapsed(CollapseId::Session(session_id));
                        cx.notify();
                    }),
                )
                .into_any()
        }
        SearchRowKind::GroupHeader => {
            let session_id = row.session_id;
            let group_index = row.group_index;
            let gid = CollapseId::Group {
                session_id,
                group_index,
            };
            let group_collapsed = search.collapsed.contains(&gid);
            let chevron = if group_collapsed {
                IconName::ChevronRight
            } else {
                IconName::ChevronDown
            };
            let label = session_by_id(search, session_id)
                .and_then(|s| s.groups.get(group_index))
                .map(|g| {
                    t("search.result.file_matches")
                        .replace("{name}", &g.display_name)
                        .replace("{count}", &g.matches.len().to_string())
                })
                .unwrap_or_default();
            div()
                .h(px(ROW_HEIGHT))
                .ml_3()
                .cursor_pointer()
                .text_color(primary_fg())
                .flex()
                .flex_row()
                .items_center()
                .gap_1()
                .child(icons::icon_sized(
                    chevron,
                    crate::ui::metrics::icon_sm(),
                    muted_fg(),
                ))
                .child(label)
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, _, _, cx| {
                        this.search.toggle_collapsed(gid);
                        cx.notify();
                    }),
                )
                .into_any()
        }
        SearchRowKind::Match => {
            let sid = row.session_id;
            let gi = row.group_index;
            let mi = row.match_index;
            let Some(line_match) = line_match_at(search, sid, gi, mi) else {
                return div().h(px(ROW_HEIGHT)).into_any();
            };
            div()
                .h(px(ROW_HEIGHT))
                .ml_3()
                .cursor_pointer()
                .hover(|s| s.bg(list_hover_bg()))
                .flex()
                .flex_row()
                .gap_1()
                .child(
                    photonix_i18n::translate(
                        "search.result.line",
                        &[("line", &(line_match.line + 1).to_string())],
                    )
                    .unwrap_or_else(|_| {
                        t("search.result.line")
                            .replace("{line}", &(line_match.line + 1).to_string())
                    }),
                )
                .child(render_highlighted_line(line_match))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, _, _, cx| {
                        this.jump_search_match(sid, gi, mi, cx);
                    }),
                )
                .into_any()
        }
        SearchRowKind::CollapsedNote => div()
            .h(px(ROW_HEIGHT))
            .ml_3()
            .text_color(muted_fg())
            .child(t_plural("search.result.more_collapsed", row.extra as u32))
            .into_any(),
        SearchRowKind::TruncationNote => div()
            .h(px(ROW_HEIGHT))
            .ml_3()
            .text_color(muted_fg())
            .child(t_plural("search.result.more_capped", row.extra as u32))
            .into_any(),
    }
}
