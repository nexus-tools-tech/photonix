//! Notepad++-style search dialog with five tabs.

use std::path::PathBuf;

use gpui::{div, prelude::*, px, CursorStyle, MouseButton};

use crate::actions::SearchCancel;
use crate::actions::SearchFindNext;
use crate::chrome::{modal_frame, panel_close_button, tool_button};
use crate::ui::style::{chrome_border, dialog_chrome_row, dialog_status_row, primary_fg};
use photonix_i18n::t;
use photonix_search::SearchMode;

use super::controller::SearchController;
use super::state::{search_dialog_height, search_dialog_width, SearchTab};
use super::widgets::{
    mark_color_label, search_action_button, search_button_column, search_checkbox,
    search_find_history, search_input_row, search_mode_frame, search_radio, search_replace_history,
    MARK_COLOR_COUNT,
};

fn tab_nav(search: &SearchController, cx: &gpui::Context<crate::root::RootView>) -> gpui::Div {
    div()
        .flex()
        .flex_row()
        .items_center()
        .border_b_1()
        .border_color(chrome_border())
        .children(SearchTab::all().iter().map(|tab| {
            let active = search.dialog.active_tab == *tab;
            let tab = *tab;
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap_1p5()
                .px_3()
                .py_2()
                .text_xs()
                .cursor_pointer()
                .when(active, |el| {
                    el.border_b_2()
                        .border_color(crate::color_util::theme_token("accent.primary"))
                        .text_color(crate::color_util::theme_token("accent.primary"))
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                })
                .when(!active, |el| {
                    el.text_color(crate::color_util::theme_token("fg.muted"))
                        .hover(|s| s.text_color(crate::color_util::theme_token("fg.primary")))
                })
                .child(crate::icons::icon_sized(
                    tab.icon(),
                    px(12.),
                    if active {
                        crate::color_util::theme_token("accent.primary")
                    } else {
                        crate::color_util::theme_token("fg.muted")
                    },
                ))
                .child(t(tab.label_key()))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, _, _, cx| {
                        this.search.dialog.active_tab = tab;
                        cx.notify();
                    }),
                )
        }))
}

fn options_panel(
    search: &SearchController,
    has_selection: bool,
    cx: &gpui::Context<crate::root::RootView>,
) -> gpui::Div {
    let opts = &search.dialog.options;
    let in_selection_enabled = has_selection;
    div()
        .flex()
        .flex_col()
        .gap_1()
        .child(
            search_checkbox(t("search.option.backward"), opts.backward, true).on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    this.search.dialog.toggle_backward();
                    cx.notify();
                }),
            ),
        )
        .child(
            search_checkbox(t("search.option.whole_word"), opts.whole_word, true).on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    this.search.dialog.toggle_whole_word();
                    cx.notify();
                }),
            ),
        )
        .child(
            search_checkbox(t("search.option.match_case"), opts.case_sensitive, true)
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _, _, cx| {
                        this.search.dialog.toggle_case_sensitive();
                        cx.notify();
                    }),
                ),
        )
        .child(
            search_checkbox(t("search.option.wrap"), opts.wrap_around, true).on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    this.search.dialog.toggle_wrap_around();
                    cx.notify();
                }),
            ),
        )
        .child(
            search_checkbox(
                t("search.option.in_selection"),
                opts.in_selection && in_selection_enabled,
                in_selection_enabled,
            )
            .on_mouse_down(MouseButton::Left, {
                let enabled = in_selection_enabled;
                cx.listener(move |this, _, _, cx| {
                    if enabled {
                        this.search.dialog.toggle_in_selection();
                        cx.notify();
                    }
                })
            }),
        )
        .child(search_mode_frame(
            t("search.mode.group"),
            div()
                .flex()
                .flex_col()
                .gap_1()
                .child(
                    search_radio(t("search.mode.normal"), opts.mode == SearchMode::Normal)
                        .on_mouse_down(MouseButton::Left, {
                            cx.listener(|this, _, _, cx| {
                                this.search.dialog.set_mode(SearchMode::Normal);
                                cx.notify();
                            })
                        }),
                )
                .child(
                    search_radio(t("search.mode.extended"), opts.mode == SearchMode::Extended)
                        .on_mouse_down(MouseButton::Left, {
                            cx.listener(|this, _, _, cx| {
                                this.search.dialog.set_mode(SearchMode::Extended);
                                cx.notify();
                            })
                        }),
                )
                .child(
                    search_radio(t("search.mode.regex"), opts.mode == SearchMode::Regex)
                        .on_mouse_down(MouseButton::Left, {
                            cx.listener(|this, _, _, cx| {
                                this.search.dialog.set_mode(SearchMode::Regex);
                                cx.notify();
                            })
                        }),
                )
                .child(
                    search_checkbox(
                        t("search.option.regex_dot_nl"),
                        opts.regex_dot_matches_newline,
                        opts.mode == SearchMode::Regex,
                    )
                    .when(opts.mode != SearchMode::Regex, |el| el.opacity(0.45))
                    .on_mouse_down(MouseButton::Left, {
                        cx.listener(|this, _, _, cx| {
                            if this.search.dialog.options.mode == SearchMode::Regex {
                                this.search.dialog.toggle_regex_dot_nl();
                                cx.notify();
                            }
                        })
                    }),
                ),
        ))
}

fn find_tab(
    search: &SearchController,
    has_selection: bool,
    cx: &gpui::Context<crate::root::RootView>,
) -> gpui::Div {
    div()
        .flex()
        .flex_row()
        .gap_3()
        .child(
            div()
                .flex_1()
                .child(search_input_row(t("find.label"), search.find_input.clone()))
                .child(search_find_history(&search.history.find, cx))
                .child(options_panel(search, has_selection, cx)),
        )
        .child(search_button_column([
            search_action_button(t("search.action.find_next")).on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| {
                    this.search_find_next(&SearchFindNext, window, cx);
                }),
            ),
            search_action_button(t("search.action.count")).on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| this.search_count(cx)),
            ),
            search_action_button(t("search.action.find_all_current")).on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| this.search_find_all_current(cx)),
            ),
            search_action_button(t("search.action.find_all_open")).on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| this.search_find_all_open(cx)),
            ),
            search_action_button(t("action.cancel")).on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    this.search_close_dialog(cx);
                }),
            ),
        ]))
}

fn replace_tab(
    search: &SearchController,
    has_selection: bool,
    cx: &gpui::Context<crate::root::RootView>,
) -> gpui::Div {
    div()
        .flex()
        .flex_row()
        .gap_3()
        .child(
            div()
                .flex_1()
                .child(search_input_row(t("find.label"), search.find_input.clone()))
                .child(search_find_history(&search.history.find, cx))
                .child(search_input_row(
                    t("find.replace_label"),
                    search.replace_input.clone(),
                ))
                .child(search_replace_history(&search.history.replace, cx))
                .child(options_panel(search, has_selection, cx)),
        )
        .child(search_button_column([
            search_action_button(t("command.find.replace_one")).on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| this.search_replace_one(window, cx)),
            ),
            search_action_button(t("command.find.replace_all")).on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| this.search_replace_all(window, cx)),
            ),
            search_action_button(t("search.action.replace_and_find")).on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| this.search_replace_one(window, cx)),
            ),
            search_action_button(t("action.cancel")).on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    this.search_close_dialog(cx);
                }),
            ),
        ]))
}

fn project_roots_list(roots: &[PathBuf]) -> gpui::Div {
    div()
        .flex()
        .flex_col()
        .gap_1()
        .mb_2()
        .child(
            div()
                .text_xs()
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .child(t("search.project.roots")),
        )
        .children(roots.iter().map(|root| {
            div()
                .text_xs()
                .opacity(0.85)
                .child(root.display().to_string())
        }))
}

fn files_tab(
    search: &SearchController,
    project: bool,
    project_roots: &[PathBuf],
    cx: &gpui::Context<crate::root::RootView>,
) -> gpui::Div {
    div()
        .flex()
        .flex_col()
        .gap_2()
        .when(!project, |el| {
            el.child(search_input_row(
                t("search.directory.label"),
                search.directory_input.clone(),
            ))
        })
        .when(project, |el| {
            el.child(div().text_sm().child(t("search.project.hint")))
                .child(project_roots_list(project_roots))
        })
        .child(search_input_row(t("find.label"), search.find_input.clone()))
        .child(search_find_history(&search.history.find, cx))
        .child(search_input_row(
            t("search.include.label"),
            search.include_input.clone(),
        ))
        .child(search_input_row(
            t("search.exclude.label"),
            search.exclude_input.clone(),
        ))
        .child(
            search_checkbox(
                t("search.option.recurse"),
                search.dialog.file_scope.recurse_subdirs,
                true,
            )
            .on_mouse_down(MouseButton::Left, {
                cx.listener(|this, _, _, cx| {
                    this.search.dialog.toggle_recurse_subdirs();
                    cx.notify();
                })
            }),
        )
        .child(
            div()
                .flex()
                .flex_row()
                .gap_2()
                .justify_end()
                .child(if search.dialog.searching {
                    search_action_button(t("search.action.cancel")).on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _, _, cx| {
                            this.search_cancel(cx);
                        }),
                    )
                } else {
                    search_action_button(t("search.action.find_all_files")).on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _, _, cx| {
                            if project {
                                this.search_find_in_project(cx);
                            } else {
                                this.search_find_in_files(cx);
                            }
                        }),
                    )
                })
                .child(
                    tool_button(t("action.cancel")).on_mouse_down(MouseButton::Left, {
                        cx.listener(|this, _, _, cx| {
                            this.search_close_dialog(cx);
                        })
                    }),
                ),
        )
}

fn mark_style_panel(
    search: &SearchController,
    cx: &gpui::Context<crate::root::RootView>,
) -> gpui::Div {
    div()
        .flex()
        .flex_col()
        .gap_1()
        .child(
            div()
                .text_xs()
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .child(t("search.mark.style")),
        )
        .children((0..MARK_COLOR_COUNT).map(|color| {
            let selected = search.dialog.mark_color == color;
            search_radio(
                t("search.mark.color").replace("{n}", &mark_color_label(color)),
                selected,
            )
            .on_mouse_down(MouseButton::Left, {
                cx.listener(move |this, _, _, cx| {
                    this.search.dialog.mark_color = color;
                    cx.notify();
                })
            })
        }))
}

fn mark_tab(
    search: &SearchController,
    has_selection: bool,
    cx: &gpui::Context<crate::root::RootView>,
) -> gpui::Div {
    div()
        .flex()
        .flex_col()
        .gap_2()
        .child(search_input_row(t("find.label"), search.find_input.clone()))
        .child(search_find_history(&search.history.find, cx))
        .child(options_panel(search, has_selection, cx))
        .child(mark_style_panel(search, cx))
        .child(
            div()
                .flex()
                .flex_row()
                .gap_2()
                .justify_end()
                .child(
                    search_action_button(t("search.action.mark_all")).on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _, window, cx| this.search_mark_all(window, cx)),
                    ),
                )
                .child(
                    search_action_button(t("search.action.clear_marks")).on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _, window, cx| this.search_clear_marks(window, cx)),
                    ),
                )
                .child(
                    search_action_button(t("search.action.copy_marks")).on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _, _, cx| this.search_copy_marks(cx)),
                    ),
                )
                .child(
                    tool_button(t("action.cancel")).on_mouse_down(MouseButton::Left, {
                        cx.listener(|this, _, _, cx| {
                            this.search_close_dialog(cx);
                        })
                    }),
                ),
        )
}

pub fn search_dialog(
    search: &SearchController,
    has_selection: bool,
    project_roots: &[PathBuf],
    cx: &gpui::Context<crate::root::RootView>,
) -> impl IntoElement {
    let status = if search.dialog.searching {
        let p = &search.dialog.progress;
        let file = p
            .current_file
            .as_ref()
            .map(|p| p.display().to_string())
            .unwrap_or_default();
        photonix_i18n::format_search_progress(
            p.files_searched as u32,
            p.matches_found as u32,
            &file,
        )
    } else {
        search.dialog.status_message.clone()
    };

    modal_frame()
        .w(search_dialog_width())
        .h(search_dialog_height())
        .flex()
        .flex_col()
        .text_color(primary_fg())
        .key_context("SearchDialog")
        .on_action(cx.listener(|this, _: &SearchCancel, _, cx| {
            this.search_cancel(cx);
        }))
        .child(
            dialog_chrome_row()
                .id("search-dialog-titlebar")
                .cursor(CursorStyle::OpenHand)
                .on_mouse_down(MouseButton::Left, {
                    cx.listener(|this, event, window, cx| {
                        this.search_dialog_drag_start(event, window, cx);
                    })
                })
                .on_mouse_up(MouseButton::Left, {
                    cx.listener(|this, event, _, cx| {
                        this.search_dialog_drag_end(event, cx);
                    })
                })
                .child(
                    div()
                        .text_sm()
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .child(t("search.dialog.title")),
                )
                .child(panel_close_button().on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _, _, cx| {
                        this.search_close_dialog(cx);
                    }),
                )),
        )
        .child(tab_nav(search, cx))
        .child(
            div()
                .flex_1()
                .p_3()
                .overflow_hidden()
                .when(search.dialog.active_tab == SearchTab::Find, |el| {
                    el.child(find_tab(search, has_selection, cx))
                })
                .when(search.dialog.active_tab == SearchTab::Replace, |el| {
                    el.child(replace_tab(search, has_selection, cx))
                })
                .when(search.dialog.active_tab == SearchTab::FindInFiles, |el| {
                    el.child(files_tab(search, false, project_roots, cx))
                })
                .when(search.dialog.active_tab == SearchTab::FindInProject, |el| {
                    el.child(files_tab(search, true, project_roots, cx))
                })
                .when(search.dialog.active_tab == SearchTab::Mark, |el| {
                    el.child(mark_tab(search, has_selection, cx))
                }),
        )
        .when(!status.is_empty(), |el| {
            el.child(dialog_status_row().child(status))
        })
}
