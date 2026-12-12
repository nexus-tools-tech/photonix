//! Chrome panel entities — isolate repaint from editor keystrokes.

use std::cell::{Cell, RefCell};
use std::ops::Range;
use std::path::PathBuf;
use std::rc::Rc;

use gpui::{
    div, prelude::*, px, AnyView, App, Context, Entity, EventEmitter, FocusHandle, Focusable,
    MouseButton, Render, ScrollHandle, StyleRefinement, Styled, Window,
};

use crate::actions::{Copy, SelectAll};
use crate::chat_panel::{ChatPanelMessage, ChatRole};
use crate::chrome::{
    document_tab, file_tree_row, file_tree_row_height,
    menu_dropdown_item_with_shortcut, menu_top_item_state, statusbar_bg,
    tab_close_button_visible, tab_dirty_close, tab_scroll_button,
};
use crate::color_util::{theme_token, theme_token_alpha};
use crate::design::spacing;
use crate::file_tree::VisibleTreeRow;
use crate::icons::{self, icon_for_action, IconName};
use crate::inline_input::InlineInput;
use crate::keymap::shortcut_label_for_action;
use crate::menu_bar::{
    dropdown_left_px_for_labels, menu_bar_height_px, menu_bar_row_left_px, menu_rows, MenuAction,
    MenuId, MenuRow,
};
use crate::markdown::{
    MarkdownBlock, MarkdownPreviewElement, MarkdownStyle, PreviewLayoutCache,
};
use crate::preview::markdown_preview_compact_cached;
use crate::scroll_panel::vertical_scroll_panel;
use crate::sidebar::SidebarTab;
use crate::ui::capture::CaptureLeft;
use crate::ui::metrics::{close_icon, island_radius};
use crate::ui::style::{
    chat_assistant_bubble_shell, chat_quote_chip_static_with_icon_and_tip,
    chat_tool_card_shell, checkbox_option, empty_state_action_row, empty_state_content,
    empty_state_shell, faint_separator, filter_field_shell, floating_menu_shell, island_header_shell,
    island_panel_shell, menu_separator, panel_close_button,
    sidebar_plain_row, status_widget, status_widget_muted,
    tab_strip_shell, tool_card_status_icon,
};
use crate::virtual_list::virtual_fixed_list;
use photonix_i18n::t;

// --- Menu bar (plan 三期 U1.2/U4.1) ---

/// One dropdown entry; labels resolved once per locale change.
#[derive(Clone, Debug)]
pub enum MenuItem {
    Action {
        label: String,
        action_id: &'static str,
        icon: Option<IconName>,
    },
    Separator,
}

/// Prebuilt menu model: render never calls `t()` / rebuilds action lists.
#[derive(Clone, Debug, Default)]
pub struct MenuModel {
    pub menus: Vec<(MenuId, String, std::sync::Arc<Vec<MenuItem>>)>,
}

impl MenuModel {
    pub fn build() -> Self {
        let menus = MenuId::all()
            .iter()
            .map(|menu| {
                let items: Vec<MenuItem> = menu_rows(*menu)
                    .into_iter()
                    .map(|row| match row {
                        MenuRow::Separator => MenuItem::Separator,
                        MenuRow::Item(MenuAction { label, action_id }) => MenuItem::Action {
                            icon: Some(icon_for_action(action_id)),
                            label,
                            action_id,
                        },
                    })
                    .collect();
                (*menu, t(menu.label_key()), std::sync::Arc::new(items))
            })
            .collect();
        Self { menus }
    }

    pub fn items(&self, id: MenuId) -> Option<&std::sync::Arc<Vec<MenuItem>>> {
        self.menus
            .iter()
            .find(|(mid, _, _)| *mid == id)
            .map(|(_, _, items)| items)
    }

    /// Left edge of the open dropdown (tests / debug last resort only).
    #[cfg(test)]
    #[allow(dead_code)]
    pub fn dropdown_left_px(&self, id: MenuId, window: &gpui::Window) -> f32 {
        let labels: Vec<&str> = self
            .menus
            .iter()
            .map(|(_, label, _)| label.as_str())
            .collect();
        let idx = self
            .menus
            .iter()
            .position(|(mid, _, _)| *mid == id)
            .unwrap_or(0);
        crate::menu_bar::dropdown_left_px_for_labels(window, &labels, idx)
    }
}

#[derive(Clone, Debug)]
pub enum MenuBarChromeEvent {
    ActionSelected(&'static str),
}

pub struct MenuBarChrome {
    pub model: std::sync::Arc<MenuModel>,
    pub open_menu: Option<MenuId>,
    hover_menu: Option<MenuId>,
    item_lefts: Vec<Rc<Cell<f32>>>,
}

impl EventEmitter<MenuBarChromeEvent> for MenuBarChrome {}

impl MenuBarChrome {
    pub fn new() -> Self {
        Self {
            model: std::sync::Arc::new(MenuModel::build()),
            open_menu: None,
            hover_menu: None,
            item_lefts: Vec::new(),
        }
    }

    /// Locale switch: labels are baked into the model, so rebuild it.
    pub fn rebuild_locale(&mut self, cx: &mut Context<Self>) {
        self.model = std::sync::Arc::new(MenuModel::build());
        cx.notify();
    }

    fn ensure_item_lefts(&mut self) {
        let n = self.model.menus.len();
        if self.item_lefts.len() != n {
            self.item_lefts = (0..n).map(|_| Rc::new(Cell::new(0.))).collect();
        }
    }

    pub fn dismiss_open_menu(&mut self) {
        self.open_menu = None;
        self.hover_menu = None;
    }
}

impl Render for MenuBarChrome {
    fn render(&mut self, window: &mut gpui::Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.ensure_item_lefts();
        let open = self.open_menu;
        let hover = self.hover_menu;
        let model = std::sync::Arc::clone(&self.model);
        let item_lefts = self.item_lefts.clone();
        let menu_labels: Vec<&str> = model
            .menus
            .iter()
            .map(|(_, label, _)| label.as_str())
            .collect();
        let dropdown_left = open
            .and_then(|menu_id| {
                let idx = model.menus.iter().position(|(mid, _, _)| *mid == menu_id)?;
                let captured = item_lefts.get(idx).map(|c| c.get()).unwrap_or(0.);
                Some(if captured > 0.5 {
                    captured
                } else {
                    dropdown_left_px_for_labels(window, &menu_labels, idx)
                })
            })
            .unwrap_or(menu_bar_row_left_px());
        let show_dropdown = open.is_some();
        // Top-level items row, absolutely positioned over the titlebar spacer
        // so opening a menu re-renders only THIS entity.
        let row = div()
            .absolute()
            .top_0()
            .left(px(menu_bar_row_left_px()))
            .h(px(menu_bar_height_px()))
            .flex()
            .flex_row()
            .items_center()
            .gap(crate::ui::metrics::space_xs())
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    if this.hover_menu.is_some() {
                        this.hover_menu = None;
                        cx.notify();
                    }
                }),
            )
            .children(model.menus.iter().enumerate().map(|(idx, (id, label, _))| {
                let menu_id = *id;
                let is_open = open == Some(menu_id);
                let is_hovered = hover == Some(menu_id);
                let slot = item_lefts[idx].clone();
                CaptureLeft::new(
                    slot,
                    menu_top_item_state(label.clone(), is_hovered, is_open)
                        .id(("menu-top", idx))
                        .occlude()
                        .on_mouse_move({
                            cx.listener(move |this, _, _, cx| {
                                let mut changed = false;
                                if this.hover_menu != Some(menu_id) {
                                    this.hover_menu = Some(menu_id);
                                    changed = true;
                                }
                                if this.open_menu.is_some() && this.open_menu != Some(menu_id) {
                                    this.open_menu = Some(menu_id);
                                    changed = true;
                                }
                                if changed {
                                    cx.notify();
                                }
                            })
                        })
                        .on_mouse_down(MouseButton::Left, {
                            cx.listener(move |this, _, _, cx| {
                                if this.open_menu == Some(menu_id) {
                                    this.dismiss_open_menu();
                                } else {
                                    this.open_menu = Some(menu_id);
                                }
                                tracing::debug!(target: "ui", menu = ?menu_id, "menu toggled");
                                crate::perf_counters::count_ui_interaction();
                                cx.notify();
                            })
                        }),
                )
            }));
        // The wrapper itself must be a full-window overlay: taffy resolves
        // `absolute` children against their DIRECT parent (no CSS-style
        // "nearest positioned ancestor" walk), so a plain zero-size flow
        // child would anchor the row/dropdown to its own bottom-of-window
        // origin and make the menus invisible. A bare div creates no hitbox,
        // so this overlay never blocks clicks outside the menu elements.
        div()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .child(row)
            .when(show_dropdown, |el| {
                let menu_id = open.expect("show_dropdown implies open menu");
                let items = model.items(menu_id).cloned().unwrap_or_default();
                el.child(
                    // Click-away below the menu bar closes the open dropdown.
                    div()
                        .absolute()
                        .top(px(menu_bar_height_px()))
                        .left_0()
                        .right_0()
                        .bottom_0()
                        .on_mouse_down(MouseButton::Left, {
                            cx.listener(|this, _, _, cx| {
                                this.dismiss_open_menu();
                                cx.notify();
                            })
                        }),
                )
                .child(
                    floating_menu_shell()
                        .absolute()
                        .top(px(menu_bar_height_px()))
                        .left(px(dropdown_left))
                        .children(items.iter().map(|item| match item {
                            MenuItem::Separator => menu_separator().into_any_element(),
                            MenuItem::Action {
                                label,
                                action_id,
                                icon,
                            } => {
                                let action_id = *action_id;
                                let shortcut = shortcut_label_for_action(action_id);
                                menu_dropdown_item_with_shortcut(label.clone(), *icon, shortcut)
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(move |this, _, _, cx| {
                                            this.dismiss_open_menu();
                                            cx.notify();
                                            cx.emit(MenuBarChromeEvent::ActionSelected(action_id));
                                        }),
                                    )
                                    .into_any_element()
                            }
                        })),
                )
            })
    }
}

// --- Status bar ---

#[derive(Clone, Debug)]
#[allow(dead_code)]
pub enum StatusBarChromeEvent {
    ReopenEncoding,
    CycleEol,
    ToggleTheme,
    ToggleLocale,
    /// Re-enable a single gated feature (status-bar chip).
    ToggleLargeFileFeature(u8),
    /// Open/close the large-file features menu popover.
    ToggleLargeFileMenu,
    /// Cancel an in-progress background file load.
    CancelFileLoad,
    UpdateChipClick,
    UpdateChipDismiss,
    OpenCredits,
}

pub struct StatusBarChrome {
    pub left: String,
    pub line_col: String,
    pub modified: bool,
    pub center: String,
    pub center_text: String,
    pub ai_status: String,
    pub encoding: String,
    pub eol: String,
    pub language: String,
    pub theme: String,
    pub locale: String,
    pub crumbs: Vec<String>,
    pub epoch: u64,
    pub center_clickable: bool,
    pub center_cancel_load: bool,
    /// (label, kind id, override on)
    pub feature_buttons: Vec<(String, u8, bool)>,
    pub is_large_file: bool,
    pub large_file_badge: String,
    pub large_file_tooltip: Option<String>,
    pub update_chip: Option<String>,
    pub update_ready: bool,
    pub plan_badge: Option<String>,
    pub credits_label: Option<String>,
    pub credits_low: bool,
    // Notepad++ status bar cells:
    pub doc_size: String,
    pub cursor_pos: String,
    pub typing_mode: String,
    pub branch: String,
    pub error_count: usize,
    pub warning_count: usize,
    pub indent_label: String,
}

impl EventEmitter<StatusBarChromeEvent> for StatusBarChrome {}

impl StatusBarChrome {
    pub fn new() -> Self {
        Self {
            left: String::new(),
            line_col: String::new(),
            modified: false,
            center: String::new(),
            center_text: String::new(),
            ai_status: String::new(),
            encoding: String::new(),
            eol: String::new(),
            language: String::new(),
            theme: String::new(),
            locale: String::new(),
            crumbs: Vec::new(),
            epoch: 0,
            center_clickable: false,
            center_cancel_load: false,
            feature_buttons: Vec::new(),
            is_large_file: false,
            large_file_badge: String::new(),
            large_file_tooltip: None,
            update_chip: None,
            update_ready: false,
            plan_badge: None,
            credits_label: None,
            credits_low: false,
            doc_size: String::new(),
            cursor_pos: String::new(),
            typing_mode: "INS".into(),
            branch: "main".into(),
            error_count: 0,
            warning_count: 0,
            indent_label: "Spaces: 4".into(),
        }
    }
}

impl Render for StatusBarChrome {
    fn render(&mut self, _: &mut gpui::Window, cx: &mut Context<Self>) -> impl IntoElement {
        let _ = self.epoch;
        let _ = &self.left;
        let _ = &self.line_col;
        let _ = &self.center;
        let _ = &self.crumbs;
        let _ = &self.theme;
        let _ = &self.locale;
        let _ = &self.plan_badge;

        let doc_type = if self.language.is_empty() {
            "Plain Text".to_string()
        } else {
            self.language.clone()
        };

        // Left Section: Git Branch + Problems / Diagnostics
        let left_section = div()
            .flex()
            .flex_row()
            .items_center()
            .h_full()
            .child(
                div()
                    .id("status-git-branch")
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_1()
                    .px_2p5()
                    .h_full()
                    .cursor_pointer()
                    .hover(|h| h.bg(theme_token("list.hover")))
                    .child(icons::icon_sized(IconName::ListTree, px(12.), theme_token("fg.muted")))
                    .child(
                        div()
                            .text_xs()
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .child(if self.branch.is_empty() { "main".to_string() } else { self.branch.clone() }),
                    ),
            )
            .child(
                div()
                    .id("status-diagnostics")
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_2()
                    .px_2()
                    .h_full()
                    .cursor_pointer()
                    .hover(|h| h.bg(theme_token("list.hover")))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(2.))
                            .child(icons::icon_sized(
                                IconName::CircleAlert,
                                px(11.),
                                if self.error_count > 0 { theme_token("sem.error") } else { theme_token("fg.muted") },
                            ))
                            .child(div().text_xs().child(self.error_count.to_string())),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(2.))
                            .child(icons::icon_sized(
                                IconName::CircleAlert,
                                px(11.),
                                if self.warning_count > 0 { theme_token("sem.warn") } else { theme_token("fg.muted") },
                            ))
                            .child(div().text_xs().child(self.warning_count.to_string())),
                    ),
            );

        // Center Section: Message or Loading
        let center_section = div()
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .flex_row()
            .items_center()
            .px_2()
            .when(self.center_cancel_load, |el| {
                el.gap_2()
                    .child(
                        div()
                            .text_xs()
                            .whitespace_nowrap()
                            .text_color(theme_token("fg.muted"))
                            .child(self.center_text.clone()),
                    )
                    .child(
                        div()
                            .px_1()
                            .cursor_pointer()
                            .hover(|h| h.bg(theme_token("list.hover")))
                            .text_color(theme_token("accent.primary"))
                            .child(format!("[{}]", t("action.cancel")))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|_, _, _, cx| {
                                    cx.emit(StatusBarChromeEvent::CancelFileLoad);
                                }),
                            ),
                    )
            })
            .when(!self.center_cancel_load, |el| {
                let ai = self.ai_status.clone();
                let msg = if self.is_large_file {
                    String::new()
                } else {
                    self.center_text.clone()
                };

                el.when(self.is_large_file && !self.large_file_badge.is_empty(), |s| {
                    let badge = format!("[{}]", self.large_file_badge);
                    let tip = self.large_file_tooltip.clone().unwrap_or_default();
                    let badge_el = div()
                        .text_xs()
                        .text_color(theme_token("accent.primary"))
                        .cursor_pointer()
                        .hover(|h| h.underline())
                        .child(badge);
                    let stateful = if !tip.is_empty() {
                        crate::chrome::attach_tooltip(badge_el, tip)
                    } else {
                        badge_el.id("large-file-badge")
                    };
                    s.child(
                        stateful.on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|_, _, _, cx| {
                                cx.emit(StatusBarChromeEvent::ToggleLargeFileMenu);
                            }),
                        ),
                    )
                })
                .when(!ai.is_empty(), |s| {
                    s.child(
                        div()
                            .ml_2()
                            .text_xs()
                            .text_color(theme_token("fg.muted"))
                            .child(format!("[{}]", ai)),
                    )
                })
                .when(!msg.is_empty(), |s| {
                    s.child(
                        div()
                            .ml_2()
                            .text_xs()
                            .text_color(theme_token("fg.muted"))
                            .child(msg),
                    )
                })
            });

        // Right Section: Ln/Col, Spaces, Encoding, EOL, Language, Credits
        let right_pos = div()
            .flex_shrink_0()
            .h_full()
            .flex()
            .flex_row()
            .items_center()
            .gap_1p5()
            .px_2p5()
            .cursor_pointer()
            .hover(|h| h.bg(theme_token("list.hover")))
            .child(
                div()
                    .text_xs()
                    .whitespace_nowrap()
                    .child(if self.cursor_pos.is_empty() { photonix_i18n::translate("status.cur_pos", &[("line", "1"), ("col", "1")]).unwrap_or_else(|_| "Ln: 1    Col: 1".to_string()) } else { self.cursor_pos.clone() }),
            )
            .when(self.modified, |s| {
                s.child(
                    div()
                        .w(px(crate::ui::metrics::metrics().dirty_dot))
                        .h(px(crate::ui::metrics::metrics().dirty_dot))
                        .rounded_full()
                        .bg(theme_token("accent.primary"))
                        .flex_shrink_0(),
                )
            });

        let right_indent = div()
            .flex_shrink_0()
            .h_full()
            .flex()
            .flex_row()
            .items_center()
            .px_2p5()
            .cursor_pointer()
            .hover(|h| h.bg(theme_token("list.hover")))
            .child(
                div()
                    .text_xs()
                    .whitespace_nowrap()
                    .child(self.indent_label.clone()),
            );

        let right_encoding = div()
            .flex_shrink_0()
            .h_full()
            .flex()
            .flex_row()
            .items_center()
            .px_2p5()
            .cursor_pointer()
            .hover(|h| h.bg(theme_token("list.hover")))
            .child(
                div()
                    .text_xs()
                    .whitespace_nowrap()
                    .child(self.encoding.clone()),
            )
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|_, _, _, cx| {
                    cx.emit(StatusBarChromeEvent::ReopenEncoding);
                }),
            );

        let right_eol = div()
            .flex_shrink_0()
            .h_full()
            .flex()
            .flex_row()
            .items_center()
            .px_2p5()
            .cursor_pointer()
            .hover(|h| h.bg(theme_token("list.hover")))
            .child(
                div()
                    .text_xs()
                    .whitespace_nowrap()
                    .child(self.eol.clone()),
            )
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|_, _, _, cx| {
                    cx.emit(StatusBarChromeEvent::CycleEol);
                }),
            );

        let right_lang = div()
            .flex_shrink_0()
            .h_full()
            .flex()
            .flex_row()
            .items_center()
            .px_2p5()
            .cursor_pointer()
            .hover(|h| h.bg(theme_token("list.hover")))
            .child(
                div()
                    .text_xs()
                    .whitespace_nowrap()
                    .child(doc_type),
            );

        // Credits status chip (visible whenever credits_label is present; highlighted amber when low)
        let extra_credits = if let Some(credits) = self.credits_label.clone() {
            let _is_low = self.credits_low;
            Some(
                div()
                    .flex_shrink_0()
                    .h_full()
                    .flex()
                    .flex_row()
                    .items_center()
                    .px_2()
                    .border_r_1()
                    .border_color(theme_token("chrome.border"))
                    .cursor_pointer()
                    .child(status_widget_muted(credits))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|_, _, _, cx| {
                            cx.emit(StatusBarChromeEvent::OpenCredits);
                        }),
                    ),
            )
        } else {
            None
        };

        let extra_update = self.update_chip.clone().map(|label| {
            let is_ready = self.update_ready;
            div()
                .flex_shrink_0()
                .h_full()
                .flex()
                .flex_row()
                .items_center()
                .px_2()
                .gap_1()
                .border_r_1()
                .border_color(theme_token("chrome.border"))
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(3.))
                        .px_2()
                        .py_0p5()
                        .text_xs()
                        .whitespace_nowrap()
                        .cursor_pointer()
                        .rounded(crate::ui::metrics::radius_sm())
                        .when(is_ready, |s| {
                            s.bg(theme_token("accent.primary"))
                                .text_color(gpui::white())
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .hover(|h| h.opacity(0.9))
                        })
                        .when(!is_ready, |s| {
                            s.text_color(theme_token("fg.primary"))
                                .hover(|h| h.bg(theme_token("list.hover")))
                        })
                        .when(is_ready, |s| {
                            s.child(crate::icons::icon_sized(
                                crate::icons::IconName::Sparkles,
                                crate::ui::metrics::icon_sm(),
                                gpui::white(),
                            ))
                        })
                        .child(label)
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|_, _, _, cx| {
                                cx.emit(StatusBarChromeEvent::UpdateChipClick);
                            }),
                        ),
                )
                .child(
                    status_widget("×".to_string()).on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|_, _, _, cx| {
                            cx.emit(StatusBarChromeEvent::UpdateChipDismiss);
                        }),
                    ),
                )
        });

        div()
            .flex()
            .flex_row()
            .overflow_hidden()
            .h(px(crate::ui::metrics::status_h()))
            .border_t_1()
            .border_color(faint_separator())
            .bg(statusbar_bg())
            .text_xs()
            .whitespace_nowrap()
            .text_color(theme_token("fg.primary"))
            .child(left_section)
            .child(center_section)
            .child(right_pos)
            .child(right_indent)
            .child(right_encoding)
            .child(right_eol)
            .child(right_lang)
            .children(extra_credits)
            .children(extra_update)
    }
}

// --- Tab strip ---

#[derive(Clone, Debug)]
pub enum TabStripChromeEvent {
    SelectTab(usize),
    CloseTab(usize),
    ContextMenu(usize, gpui::Point<gpui::Pixels>),
    ScrollLeft,
    ScrollRight,
    TogglePreview,
}

pub struct TabStripChrome {
    pub tabs: Vec<(usize, String, bool, Option<PathBuf>)>,
    pub active: usize,
    pub show_arrows: bool,
    pub show_preview_toggle: bool,
    pub preview_active: bool,
    pub scroll: ScrollHandle,
    pub epoch: u64,
}

impl EventEmitter<TabStripChromeEvent> for TabStripChrome {}

impl TabStripChrome {
    pub fn new(scroll: ScrollHandle) -> Self {
        Self {
            tabs: Vec::new(),
            active: 0,
            show_arrows: false,
            show_preview_toggle: false,
            preview_active: false,
            scroll,
            epoch: 0,
        }
    }
}

impl Render for TabStripChrome {
    fn render(&mut self, _: &mut gpui::Window, cx: &mut Context<Self>) -> impl IntoElement {
        let _ = self.epoch;
        let tab_scroll = self.scroll.clone();
        let tabs = self.tabs.clone();
        let active = self.active;
        let show_preview_toggle = self.show_preview_toggle;
        let preview_active = self.preview_active;
        tab_strip_shell()
            .child(
                div()
                    .id("tab-strip")
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_row()
                    .overflow_x_scroll()
                    .track_scroll(&tab_scroll)
                    .children(tabs.into_iter().map(|(i, label, dirty, path)| {
                        let is_active = i == active;
                        let close = if dirty {
                            tab_dirty_close().on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |_, _, _, cx| {
                                    cx.stop_propagation();
                                    cx.emit(TabStripChromeEvent::CloseTab(i));
                                }),
                            )
                        } else {
                            tab_close_button_visible(is_active).on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |_, _, _, cx| {
                                    cx.stop_propagation();
                                    cx.emit(TabStripChromeEvent::CloseTab(i));
                                }),
                            )
                        };
                        let tab_tip = path
                            .as_deref()
                            .map(|p| p.to_string_lossy().to_string())
                            .unwrap_or_else(|| label.clone());
                        document_tab(label, is_active, dirty, path.as_deref())
                            .id(("tab", i))
                            .tooltip(move |_, cx| {
                                cx.new(|_| crate::chrome::TooltipLabel(tab_tip.clone())).into()
                            })
                            .on_mouse_down(MouseButton::Left, {
                                cx.listener(move |_, _, _, cx| {
                                    cx.emit(TabStripChromeEvent::SelectTab(i));
                                })
                            })
                            .on_mouse_down(MouseButton::Right, {
                                cx.listener(move |_, event: &gpui::MouseDownEvent, _, cx| {
                                    cx.stop_propagation();
                                    cx.emit(TabStripChromeEvent::ContextMenu(i, event.position));
                                })
                            })
                            .child(close)
                    })),
            )
            .when(self.show_arrows, |el| {
                el.child(
                    div()
                        .flex()
                        .flex_row()
                        .flex_shrink_0()
                        .ml_1()
                        .child(
                            tab_scroll_button(IconName::ChevronLeft, true).on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|_, _, _, cx| {
                                    cx.emit(TabStripChromeEvent::ScrollLeft);
                                }),
                            ),
                        )
                        .child(
                            tab_scroll_button(IconName::ChevronRight, true).on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|_, _, _, cx| {
                                    cx.emit(TabStripChromeEvent::ScrollRight);
                                }),
                            ),
                        ),
                )
            })
            .when(show_preview_toggle, |el| {
                el.child(
                    div()
                        .flex_shrink_0()
                        .ml_1()
                        .mr_1()
                        .h(px(22.))
                        .rounded(px(4.))
                        .border_1()
                        .border_color(faint_separator())
                        .bg(theme_token("surface.subtle"))
                        .p(px(1.))
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(1.))
                        .child(
                            div()
                                .px_2()
                                .h_full()
                                .flex()
                                .items_center()
                                .rounded(px(3.))
                                .text_size(px(11.))
                                .cursor_pointer()
                                .when(!preview_active, |s| {
                                    s.bg(theme_token("surface.canvas"))
                                        .shadow_sm()
                                        .font_weight(gpui::FontWeight::MEDIUM)
                                        .text_color(theme_token("text.primary"))
                                })
                                .when(preview_active, |s| {
                                    s.text_color(theme_token("text.secondary"))
                                        .hover(|h| h.text_color(theme_token("text.primary")))
                                        .on_mouse_down(
                                            MouseButton::Left,
                                            cx.listener(|_, _, _, cx| {
                                                cx.emit(TabStripChromeEvent::TogglePreview);
                                            }),
                                        )
                                })
                                .child(t("preview.source")),
                        )
                        .child(
                            div()
                                .px_2()
                                .h_full()
                                .flex()
                                .items_center()
                                .rounded(px(3.))
                                .text_size(px(11.))
                                .cursor_pointer()
                                .when(preview_active, |s| {
                                    s.bg(theme_token("surface.canvas"))
                                        .shadow_sm()
                                        .font_weight(gpui::FontWeight::MEDIUM)
                                        .text_color(theme_token("text.primary"))
                                })
                                .when(!preview_active, |s| {
                                    s.text_color(theme_token("text.secondary"))
                                        .hover(|h| h.text_color(theme_token("text.primary")))
                                        .on_mouse_down(
                                            MouseButton::Left,
                                            cx.listener(|_, _, _, cx| {
                                                cx.emit(TabStripChromeEvent::TogglePreview);
                                            }),
                                        )
                                })
                                .child(t("preview.tab.preview")),
                        ),
                )
            })
    }
}

// --- File tree ---

#[derive(Clone, Copy, Debug)]
pub enum FileTreeChromeEvent {
    /// Index into the precomputed visible row list (no PathBuf clone on paint).
    Activate(usize),
}

pub struct FileTreeChrome {
    /// Precomputed on sync; render only indexes this Arc (scroll/parent paint stays cheap).
    pub visible: std::sync::Arc<Vec<VisibleTreeRow>>,
    pub scroll: ScrollHandle,
    pub epoch: u64,
}

impl EventEmitter<FileTreeChromeEvent> for FileTreeChrome {}

impl FileTreeChrome {
    pub fn new(scroll: ScrollHandle) -> Self {
        Self {
            visible: std::sync::Arc::new(Vec::new()),
            scroll,
            epoch: 0,
        }
    }
}

impl Render for FileTreeChrome {
    fn render(&mut self, _: &mut gpui::Window, cx: &mut Context<Self>) -> impl IntoElement {
        crate::perf_counters::count_chrome_collateral_render();
        let _ = self.epoch;
        let scroll = self.scroll.clone();
        let visible = std::sync::Arc::clone(&self.visible);
        let count = visible.len();
        vertical_scroll_panel(
            "file-tree-scroll",
            scroll,
            virtual_fixed_list(&self.scroll, count, file_tree_row_height(), |index| {
                let row = &visible[index];
                let is_dir = row.is_dir;
                file_tree_row(
                    row.name.clone(),
                    row.depth,
                    &row.path,
                    row.selected,
                    row.expanded,
                    is_dir,
                )
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |_, _, _, cx| {
                        cx.emit(FileTreeChromeEvent::Activate(index));
                    }),
                )
            }),
        )
    }
}

fn cached_flex_fill_view<V: gpui::Render>(entity: &Entity<V>) -> AnyView {
    AnyView::from(entity.clone()).cached(
        StyleRefinement::default()
            .w_full()
            .flex_1()
            .min_h(px(0.))
            .min_w(px(0.))
            .overflow_hidden(),
    )
}

// --- Left sidebar island (plan 三期 U1.1 第二批) ---

/// True when the Files island must stay cached across editor BufferEdit.
///
/// Shell changes (tab / workspace / appearance epoch) always refresh. Nested
/// file-tree rows live in `FileTreeChrome` and must not invalidate this shell
/// while the Files tab is showing — that is the typing-lag path.
pub fn sidebar_panel_needs_refresh(
    tab: SidebarTab,
    shell_changed: bool,
    body_changed: bool,
) -> bool {
    if shell_changed {
        return true;
    }
    match tab {
        SidebarTab::Files | SidebarTab::Preview => false,
        _ => body_changed,
    }
}

#[derive(Clone, Debug)]
pub enum SidebarPanelChromeEvent {
    Hide,
    OpenFolder,
    NewFile,
    CollapseAll,
    ToggleTask(usize),
    EditTask,
    JumpOutlineLine(usize),
    JumpSubtitle(usize),
}

pub struct SidebarPanelChrome {
    pub tab: SidebarTab,
    pub has_workspace: bool,
    pub epoch: u64,
    pub filter: Entity<InlineInput>,
    pub file_tree: Entity<FileTreeChrome>,
    pub subtitle_scroll: ScrollHandle,
    pub task_title: String,
    pub checklist: Vec<(String, bool)>,
    pub outline: std::sync::Arc<Vec<(usize, String)>>,
    pub preview_disabled: bool,
    pub preview_version: u64,
    pub preview: std::sync::Arc<Vec<MarkdownBlock>>,
    pub sidebar_preview: Entity<SidebarPreviewChrome>,
    pub subtitle_version: u64,
    pub subtitle_labels: std::sync::Arc<Vec<String>>,
    pub lsp_message: String,
    pub lsp_diagnostics: std::sync::Arc<Vec<String>>,
}

impl EventEmitter<SidebarPanelChromeEvent> for SidebarPanelChrome {}

impl SidebarPanelChrome {
    pub fn new(
        filter: Entity<InlineInput>,
        file_tree: Entity<FileTreeChrome>,
        subtitle_scroll: ScrollHandle,
        sidebar_preview: Entity<SidebarPreviewChrome>,
    ) -> Self {
        Self {
            tab: SidebarTab::Files,
            has_workspace: false,
            epoch: 0,
            filter,
            file_tree,
            subtitle_scroll,
            task_title: String::new(),
            checklist: Vec::new(),
            outline: std::sync::Arc::new(Vec::new()),
            preview_disabled: false,
            preview_version: 0,
            preview: std::sync::Arc::new(Vec::new()),
            sidebar_preview,
            subtitle_version: 0,
            subtitle_labels: std::sync::Arc::new(Vec::new()),
            lsp_message: String::new(),
            lsp_diagnostics: std::sync::Arc::new(Vec::new()),
        }
    }
}

impl Render for SidebarPanelChrome {
    fn render(&mut self, _: &mut gpui::Window, cx: &mut Context<Self>) -> impl IntoElement {
        let _ = self.epoch;
        island_panel_shell()
            .size_full()
            .flex()
            .flex_col()
            .child(
                island_header_shell()
                    .child(
                        div()
                            .text_size(px(11.))
                            .font_weight(gpui::FontWeight::BOLD)
                            .text_color(theme_token("text.muted"))
                            .child(if self.tab == SidebarTab::Files {
                                t("command.explorer").to_uppercase()
                            } else {
                                t(self.tab.label_key())
                            })
                    )
                    .when(self.tab == SidebarTab::Files && self.has_workspace, |el| {
                        el.child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(2.))
                                .child(
                                    crate::chrome::attach_tooltip(
                                        div()
                                            .cursor_pointer()
                                            .p(px(2.))
                                            .rounded(crate::ui::metrics::radius_sm())
                                            .hover(|h| h.bg(theme_token("surface.hover")))
                                            .child(icons::icon_sized(IconName::FilePlus, px(13.), theme_token("fg.muted"))),
                                        t("command.file.new").to_string(),
                                    )
                                    .id("explorer-new-file")
                                    .on_mouse_down(MouseButton::Left, cx.listener(|_, _, _, cx| {
                                        cx.emit(SidebarPanelChromeEvent::NewFile);
                                    })),
                                )
                                .child(
                                    crate::chrome::attach_tooltip(
                                        div()
                                            .cursor_pointer()
                                            .p(px(2.))
                                            .rounded(crate::ui::metrics::radius_sm())
                                            .hover(|h| h.bg(theme_token("surface.hover")))
                                            .child(icons::icon_sized(IconName::FolderOpen, px(13.), theme_token("fg.muted"))),
                                        t("command.file.open_folder").to_string(),
                                    )
                                    .id("explorer-open-folder")
                                    .on_mouse_down(MouseButton::Left, cx.listener(|_, _, _, cx| {
                                        cx.emit(SidebarPanelChromeEvent::OpenFolder);
                                    })),
                                )
                                .child(
                                    crate::chrome::attach_tooltip(
                                        div()
                                            .cursor_pointer()
                                            .p(px(2.))
                                            .rounded(crate::ui::metrics::radius_sm())
                                            .hover(|h| h.bg(theme_token("surface.hover")))
                                            .child(icons::icon_sized(IconName::ListTree, px(13.), theme_token("fg.muted"))),
                                        "Collapse All".to_string(),
                                    )
                                    .id("explorer-collapse-all")
                                    .on_mouse_down(MouseButton::Left, cx.listener(|_, _, _, cx| {
                                        cx.emit(SidebarPanelChromeEvent::CollapseAll);
                                    })),
                                )
                        )
                    })
                    .when(self.tab != SidebarTab::Files, |el| {
                        el.child(panel_close_button().id("sidebar-hide").on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|_, _, _, cx| {
                                cx.emit(SidebarPanelChromeEvent::Hide);
                            }),
                        ))
                    }),
            )
            .when(self.tab == SidebarTab::Files && self.has_workspace, |el| {
                // Live (uncached) input: `.cached()` on a Focusable steals
                // key dispatch / IME handlers after a cache hit, which killed
                // Editor Ctrl+Space and Ctrl+K.
                el.child(filter_field_shell().child(self.filter.clone()))
            })
            .when(self.tab == SidebarTab::Files, |el| {
                el.when(self.has_workspace, |el| {
                    el.child(cached_flex_fill_view(&self.file_tree))
                })
                .when(!self.has_workspace, |el| {
                    el.child(
                        empty_state_shell().child(
                            empty_state_content()
                                .child(div().text_sm().child(t("folder.none_open")))
                                .child(
                                    empty_state_action_row(
                                        IconName::FolderOpen,
                                        t("command.file.open_folder"),
                                    )
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|_, _, _, cx| {
                                            cx.emit(SidebarPanelChromeEvent::OpenFolder);
                                        }),
                                    ),
                                ),
                        ),
                    )
                })
            })
            .when(self.tab == SidebarTab::Tasks, |el| {
                el.when(!self.task_title.is_empty(), |el| {
                    el.child(div().px_2().py_1().text_sm().child(format!(
                        "{}: {}",
                        t("task.title"),
                        self.task_title
                    )))
                })
                .children(self.checklist.iter().enumerate().map(|(idx, item)| {
                    let text = item.0.clone();
                    checkbox_option(text, item.1, true).on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |_, _, _, cx| {
                            cx.emit(SidebarPanelChromeEvent::ToggleTask(idx));
                        }),
                    )
                }))
                .child(
                    empty_state_action_row(IconName::Pencil, t("task.edit")).on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|_, _, _, cx| {
                            cx.emit(SidebarPanelChromeEvent::EditTask);
                        }),
                    ),
                )
            })
            .when(self.tab == SidebarTab::Outline, |el| {
                el.children(self.outline.iter().take(32).map(|(line, title)| {
                    let line = *line;
                    let title = title.clone();
                    sidebar_plain_row(title).on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |_, _, _, cx| {
                            cx.emit(SidebarPanelChromeEvent::JumpOutlineLine(line));
                        }),
                    )
                }))
            })
            .when(self.tab == SidebarTab::Preview, |el| {
                el.child(cached_flex_fill_view(&self.sidebar_preview))
            })
            .when(self.tab == SidebarTab::Subtitles, |el| {
                let labels = std::sync::Arc::clone(&self.subtitle_labels);
                el.child(virtual_fixed_list(
                    &self.subtitle_scroll,
                    labels.len(),
                    crate::ui::style::file_tree_row_height(),
                    move |i| {
                        let label = labels[i].clone();
                        sidebar_plain_row(label).on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |_, _, _, cx| {
                                cx.emit(SidebarPanelChromeEvent::JumpSubtitle(i));
                            }),
                        )
                    },
                ))
            })
            .when(self.tab == SidebarTab::Diagnostics, |el| {
                el.child(self.lsp_message.clone())
                    .children(self.lsp_diagnostics.iter().cloned())
            })
    }
}

// --- Isolated Markdown Preview Chrome Entities (docs/Markdown预览性能方案.md §6 & §7) ---

pub struct SidebarPreviewChrome {
    pub blocks: std::sync::Arc<Vec<MarkdownBlock>>,
    pub version: u64,
    pub preview_disabled: bool,
    pub scroll: ScrollHandle,
    pub cache: Rc<RefCell<PreviewLayoutCache>>,
    pub epoch: u64,
}

impl SidebarPreviewChrome {
    pub fn new(scroll: ScrollHandle) -> Self {
        Self {
            blocks: std::sync::Arc::new(Vec::new()),
            version: u64::MAX,
            preview_disabled: false,
            scroll,
            cache: Rc::new(RefCell::new(PreviewLayoutCache::default())),
            epoch: 0,
        }
    }

    pub fn set_preview(
        &mut self,
        blocks: std::sync::Arc<Vec<MarkdownBlock>>,
        version: u64,
        preview_disabled: bool,
    ) {
        if self.version != version
            || self.preview_disabled != preview_disabled
            || !std::sync::Arc::ptr_eq(&self.blocks, &blocks)
        {
            self.blocks = blocks;
            self.version = version;
            self.preview_disabled = preview_disabled;
            self.epoch = self.epoch.wrapping_add(1);
            self.cache.borrow_mut().invalidate();
        }
    }
}

impl Render for SidebarPreviewChrome {
    fn render(&mut self, _: &mut gpui::Window, _cx: &mut Context<Self>) -> impl IntoElement {
        let _ = self.epoch;
        if self.preview_disabled {
            div()
                .size_full()
                .p_4()
                .text_sm()
                .text_color(theme_token("chrome.muted"))
                .child(t("sidebar.preview.disabled_large_file"))
                .into_any_element()
        } else {
            let style = MarkdownStyle::sidebar();
            let el = MarkdownPreviewElement::new(
                std::sync::Arc::clone(&self.blocks),
                self.version,
                self.scroll.clone(),
                style,
                None,
                Rc::clone(&self.cache),
            );
            vertical_scroll_panel("sidebar-preview-scroll", self.scroll.clone(), el)
                .cursor(gpui::CursorStyle::IBeam)
                .into_any_element()
        }
    }
}

#[derive(Debug, Clone)]
pub enum CenterPreviewChromeEvent {
    ForceEnablePreview,
    ContextMenuChanged,
}

impl EventEmitter<CenterPreviewChromeEvent> for CenterPreviewChrome {}

pub struct CenterPreviewChrome {
    pub blocks: std::sync::Arc<Vec<MarkdownBlock>>,
    pub version: u64,
    pub path: Option<PathBuf>,
    pub scroll_handle: ScrollHandle,
    pub preview_disabled: bool,
    pub selection: Option<Range<usize>>,
    pub selection_anchor: Option<usize>,
    pub selecting: bool,
    pub context_menu: Option<crate::preview_select::PreviewContextMenu>,
    pub cache: Rc<RefCell<PreviewLayoutCache>>,
    pub epoch: u64,
    pub is_loading_more: bool,
    pub estimated_total_lines: usize,
    pub spinner_frame: u8,
    pub focus_handle: FocusHandle,
}

impl Focusable for CenterPreviewChrome {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl CenterPreviewChrome {
    pub fn new(cx: &Context<Self>, scroll_handle: ScrollHandle) -> Self {
        Self {
            blocks: std::sync::Arc::new(Vec::new()),
            version: u64::MAX,
            path: None,
            scroll_handle,
            preview_disabled: false,
            selection: None,
            selection_anchor: None,
            selecting: false,
            context_menu: None,
            cache: Rc::new(RefCell::new(PreviewLayoutCache::default())),
            epoch: 0,
            is_loading_more: false,
            estimated_total_lines: 0,
            spinner_frame: 0,
            focus_handle: cx.focus_handle(),
        }
    }

    #[allow(dead_code)]
    pub fn with_focus_handle(focus_handle: FocusHandle, scroll_handle: ScrollHandle) -> Self {
        Self {
            blocks: std::sync::Arc::new(Vec::new()),
            version: u64::MAX,
            path: None,
            scroll_handle,
            preview_disabled: false,
            selection: None,
            selection_anchor: None,
            selecting: false,
            context_menu: None,
            cache: Rc::new(RefCell::new(PreviewLayoutCache::default())),
            epoch: 0,
            is_loading_more: false,
            estimated_total_lines: 0,
            spinner_frame: 0,
            focus_handle,
        }
    }

    pub fn copy(&mut self, _: &Copy, _: &mut Window, cx: &mut Context<Self>) {
        self.copy_selection_to_clipboard(cx);
    }

    pub fn select_all(&mut self, _: &SelectAll, _: &mut Window, cx: &mut Context<Self>) {
        self.select_all_text(cx);
    }

    pub fn dismiss_context_menu(&mut self, cx: &mut Context<Self>) {
        if self.context_menu.is_some() {
            self.context_menu = None;
            cx.emit(CenterPreviewChromeEvent::ContextMenuChanged);
            cx.notify();
        }
    }

    pub fn context_menu_copy(&mut self, selected_text: &str, cx: &mut Context<Self>) {
        if !selected_text.is_empty() {
            crate::text_util::write_clipboard_text(cx, selected_text.to_string());
        } else {
            self.copy_selection_to_clipboard(cx);
        }
        self.dismiss_context_menu(cx);
    }

    #[allow(dead_code)]
    pub fn context_menu_cut(&mut self, selected_text: &str, cx: &mut Context<Self>) {
        if !selected_text.is_empty() {
            crate::text_util::write_clipboard_text(cx, selected_text.to_string());
        } else {
            self.copy_selection_to_clipboard(cx);
        }
        self.dismiss_context_menu(cx);
    }

    pub fn copy_selection_to_clipboard(&mut self, cx: &mut Context<Self>) -> bool {
        let full_text = self.full_text();
        let selected_text = if let Some(sel) = &self.selection {
            let (start, end) = (sel.start.min(sel.end), sel.start.max(sel.end));
            if start < end {
                crate::preview_select::safe_slice(&full_text, start, end).to_string()
            } else {
                String::new()
            }
        } else {
            String::new()
        };

        if !selected_text.is_empty() {
            crate::text_util::write_clipboard_text(cx, selected_text);
            true
        } else {
            false
        }
    }

    pub fn select_all_text(&mut self, cx: &mut Context<Self>) {
        let full_text = self.full_text();
        if !full_text.is_empty() {
            self.selection = Some(0..full_text.len());
            self.selection_anchor = Some(0);
            self.selecting = false;
            cx.notify();
        }
    }

    pub fn set_blocks_partial(
        &mut self,
        blocks: std::sync::Arc<Vec<MarkdownBlock>>,
        version: u64,
        path: Option<PathBuf>,
        estimated_total_lines: usize,
    ) {
        if self.path != path {
            self.scroll_handle.set_offset(gpui::point(px(0.), px(0.)));
        }
        self.blocks = blocks;
        self.version = version;
        self.path = path;
        self.preview_disabled = false;
        self.selection = None;
        self.selection_anchor = None;
        self.context_menu = None;
        self.is_loading_more = true;
        self.estimated_total_lines = estimated_total_lines;
        self.epoch = self.epoch.wrapping_add(1);
        self.cache.borrow_mut().invalidate();
    }

    pub fn set_blocks_full(
        &mut self,
        blocks: std::sync::Arc<Vec<MarkdownBlock>>,
        version: u64,
        path: Option<PathBuf>,
    ) {
        if self.path != path {
            self.scroll_handle.set_offset(gpui::point(px(0.), px(0.)));
        }
        self.blocks = blocks;
        self.version = version;
        self.path = path;
        self.preview_disabled = false;
        self.selection = None;
        self.selection_anchor = None;
        self.context_menu = None;
        self.is_loading_more = false;
        self.estimated_total_lines = 0;
        self.epoch = self.epoch.wrapping_add(1);
        self.cache.borrow_mut().invalidate();
    }

    pub fn set_blocks(
        &mut self,
        blocks: std::sync::Arc<Vec<MarkdownBlock>>,
        version: u64,
        path: Option<PathBuf>,
        disabled: bool,
    ) {
        if self.path != path {
            self.scroll_handle.set_offset(gpui::point(px(0.), px(0.)));
        }
        self.blocks = blocks;
        self.version = version;
        self.path = path;
        self.preview_disabled = disabled;
        self.selection = None;
        self.selection_anchor = None;
        self.context_menu = None;
        self.is_loading_more = false;
        self.estimated_total_lines = 0;
        self.epoch = self.epoch.wrapping_add(1);
        self.cache.borrow_mut().invalidate();
    }

    pub fn set_scroll_offset(&self, offset: gpui::Point<gpui::Pixels>) {
        self.scroll_handle.set_offset(offset);
    }

    #[allow(dead_code)]
    pub fn scroll_handle(&self) -> &ScrollHandle {
        &self.scroll_handle
    }

    pub fn offset_at_point(&self, point: gpui::Point<gpui::Pixels>) -> usize {
        crate::markdown::offset_at_point(&self.cache.borrow(), point, &self.scroll_handle)
    }

    pub fn full_text(&self) -> String {
        self.cache.borrow().full_text.clone()
    }
}

impl Render for CenterPreviewChrome {
    fn render(&mut self, _: &mut gpui::Window, cx: &mut Context<Self>) -> impl IntoElement {
        crate::perf_counters::count_preview_entity_render();
        let started = std::time::Instant::now();
        let _ = self.epoch;

        let res = if self.preview_disabled {
            div()
                .size_full()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap_3()
                .text_sm()
                .text_color(theme_token("chrome.muted"))
                .child(t("sidebar.preview.disabled_large_file"))
                .child(
                    div()
                        .px_3()
                        .py_1()
                        .rounded_md()
                        .bg(theme_token("button.secondary.bg"))
                        .hover(|s| s.bg(theme_token("button.secondary.hover_bg")))
                        .text_color(theme_token("fg.primary"))
                        .cursor_pointer()
                        .child(t("action.force_enable_preview"))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|_, _, _, cx| {
                                cx.emit(CenterPreviewChromeEvent::ForceEnablePreview);
                            }),
                        ),
                )
                .into_any_element()
        } else {
            let style = MarkdownStyle::editor_default();
            let el = MarkdownPreviewElement::new(
                std::sync::Arc::clone(&self.blocks),
                self.version,
                self.scroll_handle.clone(),
                style,
                self.selection.clone(),
                Rc::clone(&self.cache),
            )
            .with_progressive(self.is_loading_more, self.estimated_total_lines);

            let preview_panel = vertical_scroll_panel(
                "center-preview-scroll",
                self.scroll_handle.clone(),
                el,
            );

            div()
                .id("center-preview")
                .size_full()
                .relative()
                .overflow_hidden()
                .cursor(gpui::CursorStyle::IBeam)
                .track_focus(&self.focus_handle)
                .key_context("CenterPreview")
                .on_action(cx.listener(Self::copy))
                .on_action(cx.listener(Self::select_all))
                .on_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, _, cx| {
                    if (event.keystroke.modifiers.control || event.keystroke.modifiers.platform) && event.keystroke.key == "c" {
                        this.copy_selection_to_clipboard(cx);
                    } else if (event.keystroke.modifiers.control || event.keystroke.modifiers.platform) && event.keystroke.key == "a" {
                        this.select_all_text(cx);
                    } else if event.keystroke.key == "escape" {
                        if this.context_menu.is_some() {
                            this.context_menu = None;
                            cx.emit(CenterPreviewChromeEvent::ContextMenuChanged);
                            cx.notify();
                        }
                    }
                }))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, event: &gpui::MouseDownEvent, window, cx| {
                        window.focus(&this.focus_handle);
                        if this.context_menu.is_some() {
                            this.context_menu = None;
                            cx.emit(CenterPreviewChromeEvent::ContextMenuChanged);
                        }
                        let idx = this.offset_at_point(event.position);
                        if event.click_count == 2 {
                            let full_text = this.full_text();
                            let range = crate::preview_select::word_range_at(&full_text, idx);
                            this.selection = Some(range.clone());
                            this.selection_anchor = Some(range.start);
                            this.selecting = false;
                        } else if event.click_count >= 3 {
                            let full_text = this.full_text();
                            let text_len = full_text.len();
                            let mut safe_idx = idx.min(text_len);
                            while safe_idx > 0 && !full_text.is_char_boundary(safe_idx) {
                                safe_idx -= 1;
                            }
                            let line_start = full_text[..safe_idx].rfind('\n').map(|p| p + 1).unwrap_or(0);
                            let line_end = full_text[safe_idx..].find('\n').map(|p| safe_idx + p).unwrap_or(text_len);
                            this.selection = Some(line_start..line_end);
                            this.selection_anchor = Some(line_start);
                            this.selecting = false;
                        } else {
                            this.selecting = true;
                            this.selection_anchor = Some(idx);
                            this.selection = Some(idx..idx);
                        }
                        cx.notify();
                    }),
                )
                .on_mouse_move(
                    cx.listener(|this, event: &gpui::MouseMoveEvent, _, cx| {
                        if this.selecting {
                            if let Some(anchor) = this.selection_anchor {
                                let idx = this.offset_at_point(event.position);
                                let (a, b) = (anchor.min(idx), anchor.max(idx));
                                this.selection = Some(a..b);

                                // Auto-scroll when dragging near or outside top/bottom boundaries
                                let bounds = this.cache.borrow().bounds;
                                if bounds.size.height > px(0.) {
                                    if event.position.y < bounds.top() {
                                        let delta = bounds.top() - event.position.y;
                                        let current_y = this.scroll_handle.offset().y;
                                        this.scroll_handle.set_offset(gpui::point(px(0.), current_y + delta.min(px(32.))));
                                    } else if event.position.y > bounds.bottom() {
                                        let delta = event.position.y - bounds.bottom();
                                        let current_y = this.scroll_handle.offset().y;
                                        this.scroll_handle.set_offset(gpui::point(px(0.), current_y - delta.min(px(32.))));
                                    }
                                }

                                cx.notify();
                            }
                        }
                    }),
                )
                .on_mouse_up(
                    MouseButton::Left,
                    cx.listener(|this, _, _, cx| {
                        this.selecting = false;
                        cx.notify();
                    }),
                )
                .on_mouse_down(
                    MouseButton::Right,
                    cx.listener(|this, event: &gpui::MouseDownEvent, window, cx| {
                        window.focus(&this.focus_handle);
                        let idx = this.offset_at_point(event.position);
                        let full_text = this.full_text();
                        let (start, end) = if let Some(sel) = &this.selection {
                            let (a, b) = (sel.start.min(sel.end), sel.start.max(sel.end));
                            if a < b {
                                (a, b)
                            } else {
                                let range = crate::preview_select::word_range_at(&full_text, idx);
                                (range.start, range.end)
                            }
                        } else {
                            let range = crate::preview_select::word_range_at(&full_text, idx);
                            (range.start, range.end)
                        };

                        let selected_text = if start < end {
                            this.selection = Some(start..end);
                            this.selection_anchor = Some(start);
                            this.selecting = false;
                            crate::preview_select::safe_slice(&full_text, start, end).to_string()
                        } else {
                            String::new()
                        };

                        if !selected_text.is_empty() {
                            this.context_menu = Some(crate::preview_select::PreviewContextMenu {
                                position: event.position,
                                selected_text,
                            });
                            cx.emit(CenterPreviewChromeEvent::ContextMenuChanged);
                            cx.notify();
                        }
                    }),
                )
                .child(preview_panel)
                .when(self.is_loading_more, |el| {
                    el.child(
                        div()
                            .absolute()
                            .bottom(px(18.))
                            .left_1_2()
                            .ml(px(-85.))
                            .w(px(170.))
                            .h(px(32.))
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_center()
                            .gap_2()
                            .rounded_full()
                            .bg(theme_token("bg.surface"))
                            .border_1()
                            .border_color(theme_token("border.variant"))
                            .shadow_lg()
                            .child(icons::icon_sized(
                                icons::loader_for_frame(self.spinner_frame),
                                px(14.),
                                theme_token("accent.primary"),
                            ))
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(theme_token("fg.primary"))
                                    .child(t("preview.loading_more")),
                            ),
                    )
                })
                .into_any_element()
        };

        crate::perf_counters::record_preview_frame_us(started.elapsed().as_micros() as usize);
        res
    }
}

// --- Chat messages ---

#[derive(Clone, Debug)]
pub enum ChatMessagesChromeEvent {
    ToggleToolCard { message_idx: usize, card_idx: usize },
    ToggleThinkingCard { message_idx: usize, thinking_idx: usize },
    ToggleReviewCard { message_idx: usize, review_idx: usize },
    SelectSuggestion(String),
}

impl EventEmitter<ChatMessagesChromeEvent> for ChatMessagesChrome {}

pub const CHAT_MD_VIEWPORT_THRESHOLD: usize = 2000;

pub struct ChatMessagesChrome {
    /// Shared with `RootView.chat_panel` snapshots (plan 三期 U3.2): O(1)
    /// hand-off so drag/width changes never deep-copy the message history.
    pub messages: std::sync::Arc<Vec<ChatPanelMessage>>,
    pub md_caches: Vec<(u64, Vec<MarkdownBlock>)>,
    pub large_caches: std::collections::HashMap<usize, Rc<RefCell<PreviewLayoutCache>>>,
    pub bubble_max_w: gpui::Pixels,
    /// Definite content width so text wraps inside the scroll panel.
    pub content_w: gpui::Pixels,
    /// While streaming, render this assistant index as plain wrapped text.
    pub streaming_index: Option<usize>,
    /// Tracks which copy button currently shows the success feedback ("已复制" / checkmark).
    pub copied_key: Option<String>,
    pub scroll: ScrollHandle,
    pub diff_scrolls: std::collections::HashMap<(usize, usize), ScrollHandle>,
    pub epoch: u64,
}

impl ChatMessagesChrome {
    pub fn new(scroll: ScrollHandle) -> Self {
        Self {
            messages: std::sync::Arc::new(Vec::new()),
            md_caches: Vec::new(),
            large_caches: std::collections::HashMap::new(),
            bubble_max_w: crate::ui::metrics::chat_bubble_max_w(),
            content_w: crate::ui::metrics::chat_bubble_max_w(),
            streaming_index: None,
            copied_key: None,
            scroll,
            diff_scrolls: std::collections::HashMap::new(),
            epoch: 0,
        }
    }

    fn hash_string(value: &str) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        value.hash(&mut hasher);
        hasher.finish()
    }
}

/// Structured chat error for rendering an aesthetic, user-friendly error card.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FormattedChatError {
    pub title: String,
    pub status_badge: Option<String>,
    pub friendly_message: String,
    pub detail_message: Option<String>,
}

/// Parse technical AI error strings (HTTP errors, JSON payloads, network timeouts) into friendly components.
pub fn parse_chat_error(raw: &str) -> FormattedChatError {
    let trimmed = raw.trim();
    let without_prefix = trimmed
        .strip_prefix("对话失败:")
        .or_else(|| trimmed.strip_prefix("对话失败："))
        .or_else(|| trimmed.strip_prefix(&t("error.chat_failed")))
        .map(|s| s.trim_start_matches(':').trim())
        .unwrap_or(trimmed);

    let clean_err = without_prefix
        .strip_prefix("provider failed:")
        .map(|s| s.trim())
        .unwrap_or(without_prefix);

    let mut json_message: Option<String> = None;
    let mut json_code: Option<String> = None;
    let mut json_type: Option<String> = None;
    if let (Some(start), Some(end)) = (clean_err.find('{'), clean_err.rfind('}')) {
        if start < end {
            if let Ok(val) = serde_json::from_str::<serde_json::Value>(&clean_err[start..=end]) {
                if let Some(err_obj) = val.get("error") {
                    if let Some(msg) = err_obj.get("message").and_then(|m| m.as_str()) {
                        json_message = Some(msg.to_string());
                    }
                    if let Some(code) = err_obj.get("code").and_then(|c| c.as_str()) {
                        json_code = Some(code.to_string());
                    }
                    if let Some(ty) = err_obj.get("type").and_then(|t| t.as_str()) {
                        json_type = Some(ty.to_string());
                    }
                }
            }
        }
    }

    let upper = clean_err.to_uppercase();

    let (title, status_badge, friendly_message) = if upper.contains("HTTP 401")
        || upper.contains("UNAUTHORIZED")
        || json_type.as_deref() == Some("authentication_error")
        || (json_code.as_deref() == Some("invalid_request_error") && upper.contains("KEY"))
    {
        (
            photonix_i18n::t_or("error.ai.auth_title", "API Authentication Failed"),
            Some("401 Unauthorized".to_string()),
            photonix_i18n::t_or(
                "error.ai.auth_message",
                "API key is invalid, expired, or misconfigured. Please check your API key in Settings -> AI.",
            ),
        )
    } else if upper.contains("HTTP 429")
        || upper.contains("TOO MANY REQUESTS")
        || upper.contains("INSUFFICIENT_QUOTA")
        || upper.contains("RATE LIMIT")
        || upper.contains("额度不足")
    {
        (
            photonix_i18n::t_or("error.ai.rate_limit_title", "Rate Limit or Quota Reached"),
            Some("429 Rate Limit".to_string()),
            photonix_i18n::t_or(
                "error.ai.rate_limit_message",
                "Rate limit exceeded or account balance depleted. Please try again later or check your provider quota.",
            ),
        )
    } else if upper.contains("HTTP 404") || upper.contains("NOT FOUND") {
        (
            photonix_i18n::t_or("error.ai.not_found_title", "Model Endpoint Not Found"),
            Some("404 Not Found".to_string()),
            photonix_i18n::t_or(
                "error.ai.not_found_message",
                "The requested model or endpoint was not found. Please verify the model name in Settings -> AI.",
            ),
        )
    } else if upper.contains("HTTP 500")
        || upper.contains("HTTP 502")
        || upper.contains("HTTP 503")
        || upper.contains("HTTP 504")
        || upper.contains("BAD GATEWAY")
        || upper.contains("SERVER ERROR")
    {
        let code = if upper.contains("502") {
            "502 Bad Gateway"
        } else if upper.contains("503") {
            "503 Service Unavailable"
        } else if upper.contains("504") {
            "504 Gateway Timeout"
        } else {
            "500 Internal Error"
        };
        (
            photonix_i18n::t_or("error.ai.upstream_title", "Upstream Service Error"),
            Some(code.to_string()),
            photonix_i18n::t_or(
                "error.ai.upstream_message",
                "The upstream model provider returned a server error. Please try again shortly.",
            ),
        )
    } else if upper.contains("TIMEOUT") || upper.contains("TIMED OUT") {
        (
            photonix_i18n::t_or("error.ai.timeout_title", "Request Timed Out"),
            Some("Timeout".to_string()),
            photonix_i18n::t_or(
                "error.ai.timeout_message",
                "Connection to the AI provider timed out. Check your network or system proxy configuration.",
            ),
        )
    } else if clean_err
        == photonix_i18n::t_or(
            "license.credits_exhausted",
            "Cloud AI quota exhausted. Local and BYOK providers continue to work normally.",
        )
        || clean_err
            == photonix_i18n::t_or(
                "error.ai.anonymous_daily_quota_exhausted",
                "Cloud AI daily quota exhausted. Use a configured BYOK API key or Ollama.",
            )
        || clean_err
            == photonix_i18n::t_or(
                "error.ai.anonymous_days_exhausted",
                "Cloud AI trial days exhausted. Use a configured BYOK API key or Ollama.",
            )
        || clean_err
            == photonix_i18n::t_or(
                "error.ai.login_required_for_llm",
                "No AI provider is active. Configure an API key or local Ollama endpoint in Settings -> AI.",
            )
        || upper.contains("CREDITS")
        || upper.contains("QUOTA_EXHAUSTED")
        || upper.contains("ANONYMOUS_DAYS_EXHAUSTED")
        || upper.contains("LOGIN_REQUIRED_FOR_LLM")
    {
        let msg = if clean_err
            == photonix_i18n::t_or(
                "error.ai.anonymous_daily_quota_exhausted",
                "Cloud AI daily quota exhausted. Use a configured BYOK API key or Ollama.",
            )
            || upper.contains("ANONYMOUS_DAILY_QUOTA_EXHAUSTED")
        {
            photonix_i18n::t_or(
                "error.ai.anonymous_daily_quota_exhausted",
                "Cloud AI daily quota exhausted. Use a configured BYOK API key or Ollama.",
            )
        } else if clean_err
            == photonix_i18n::t_or(
                "error.ai.anonymous_days_exhausted",
                "Cloud AI trial days exhausted. Use a configured BYOK API key or Ollama.",
            )
            || upper.contains("ANONYMOUS_DAYS_EXHAUSTED")
        {
            photonix_i18n::t_or(
                "error.ai.anonymous_days_exhausted",
                "Cloud AI trial days exhausted. Use a configured BYOK API key or Ollama.",
            )
        } else if clean_err
            == photonix_i18n::t_or(
                "error.ai.login_required_for_llm",
                "No AI provider is active. Configure an API key or local Ollama endpoint in Settings -> AI.",
            )
            || upper.contains("LOGIN_REQUIRED_FOR_LLM")
        {
            photonix_i18n::t_or(
                "error.ai.login_required_for_llm",
                "No AI provider is active. Configure an API key or local Ollama endpoint in Settings -> AI.",
            )
        } else {
            photonix_i18n::t_or(
                "error.ai.login_required_for_llm",
                "No AI provider is active. Configure an API key or local Ollama endpoint in Settings -> AI.",
            )
        };
        (
            photonix_i18n::t_or("error.ai.quota_title", "AI Quota Exhausted"),
            Some("Credits".to_string()),
            msg,
        )
    } else {
        (
            "对话请求失败".to_string(),
            None,
            "请求处理过程中遇到错误，请查看下方技术详情或重试。".to_string(),
        )
    };

    let detail_message = json_message.or_else(|| {
        if !clean_err.is_empty() {
            Some(clean_err.to_string())
        } else {
            None
        }
    });

    FormattedChatError {
        title,
        status_badge,
        friendly_message,
        detail_message,
    }
}

/// Render an aesthetic error card replacing the raw tech dump.
fn render_error_card(error: FormattedChatError, copy_button: impl IntoElement) -> gpui::Div {
    let sem_error = theme_token("sem.error");
    let border_color = theme_token("chrome.border");
    let bg_color = theme_token("sidebar.bg");
    let badge_bg = theme_token_alpha("sem.error", 0.12);

    div()
        .w_full()
        .p(spacing::md())
        .rounded(island_radius())
        .border_1()
        .border_color(border_color)
        .bg(bg_color)
        .flex()
        .flex_col()
        .gap_2()
        .child(
            div()
                .w_full()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap_1p5()
                        .child(icons::icon_sized(
                            IconName::CircleAlert,
                            crate::ui::metrics::icon_sm(),
                            sem_error,
                        ))
                        .child(
                            div()
                                .text_xs()
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .text_color(sem_error)
                                .child(error.title),
                        )
                        .when_some(error.status_badge, |el, badge| {
                            el.child(
                                div()
                                    .px_1p5()
                                    .py_0p5()
                                    .rounded_sm()
                                    .bg(badge_bg)
                                    .text_xs()
                                    .font_weight(gpui::FontWeight::MEDIUM)
                                    .text_color(sem_error)
                                    .child(badge),
                            )
                        }),
                )
                .child(copy_button),
        )
        .child(
            div()
                .w_full()
                .text_xs()
                .text_color(theme_token("fg.primary"))
                .line_height(px(18.))
                .whitespace_normal()
                .child(error.friendly_message),
        )
        .when_some(error.detail_message, |el, detail| {
            el.child(
                div()
                    .w_full()
                    .p(spacing::sm())
                    .rounded_sm()
                    .bg(theme_token_alpha("bg.base", 0.5))
                    .border_1()
                    .border_color(theme_token_alpha("sem.error", 0.15))
                    .text_xs()
                    .text_color(gpui::white())
                    .line_height(px(16.))
                    .whitespace_normal()
                    .child(detail),
            )
        })
}

/// Render a copy button with transient success visual feedback (green checkmark + "已复制" tooltip).
fn render_copy_button(
    copied_key: Option<&str>,
    key: &str,
    text_to_copy: String,
    cx: &mut Context<ChatMessagesChrome>,
) -> gpui::Stateful<gpui::Div> {
    let is_copied = copied_key == Some(key);
    let key_str = key.to_string();
    let tip = if is_copied {
        t("action.copied")
    } else {
        t("action.copy")
    };
    let icon = if is_copied {
        IconName::Check
    } else {
        IconName::Copy
    };
    let fg = if is_copied {
        theme_token("sem.success")
    } else {
        theme_token("chrome.muted")
    };
    let opacity = if is_copied { 1.0 } else { 0.55 };

    crate::chrome::attach_tooltip(
        div()
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_center()
            .p(px(2.))
            .rounded_sm()
            .cursor_pointer()
            .opacity(opacity)
            .hover(|s| s.opacity(1.).bg(theme_token("chrome.button.hover")))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    crate::text_util::write_clipboard_text(cx, text_to_copy.clone());
                    this.copied_key = Some(key_str.clone());
                    cx.notify();

                    let reset_key = key_str.clone();
                    cx.spawn(async move |this, cx| {
                        crate::async_util::sleep(std::time::Duration::from_millis(1500)).await;
                        let _ = this.update(cx, |chrome, cx| {
                            if chrome.copied_key.as_deref() == Some(&reset_key) {
                                chrome.copied_key = None;
                                cx.notify();
                            }
                        });
                    })
                    .detach();
                }),
            )
            .child(icons::icon_sized(icon, crate::ui::metrics::icon_sm(), fg)),
        tip,
    )
}

/// Soft-wrap plain text for chat streaming (avoids GPUI TextLayout stale-size cache).
#[allow(dead_code)]
pub(crate) fn wrap_text_chunks(text: &str, max_chars: usize) -> Vec<String> {
    let max_chars = max_chars.max(1);
    let mut out = Vec::new();
    for line in text.split('\n') {
        if line.is_empty() {
            out.push(" ".to_string());
            continue;
        }
        let chars: Vec<char> = line.chars().collect();
        for chunk in chars.chunks(max_chars) {
            out.push(chunk.iter().collect());
        }
    }
    if out.is_empty() {
        out.push(String::new());
    }
    out
}

/// CJK-safe column count: assume each cell is at least the font size wide.
#[allow(dead_code)]
pub(crate) fn stream_max_chars(inner_width: gpui::Pixels, font_px: gpui::Pixels) -> usize {
    let width: f32 = inner_width.into();
    let cell: f32 = f32::from(font_px).max(14.0);
    ((width / cell).floor() as usize).max(4)
}

fn render_diff_block(
    stats: &crate::chat_panel::FileDiffStats,
    fg_primary: gpui::Hsla,
    chat_muted: gpui::Hsla,
    scroll: ScrollHandle,
    id: impl Into<gpui::ElementId>,
) -> gpui::Div {
    let success = theme_token("sem.success");
    let error = theme_token("sem.error");
    let accent = theme_token("accent.primary");

    let line_count = stats.diff_content.lines().count();
    let content_h = ((line_count as f32) * 20.0 + 8.0).clamp(80.0, 300.0);

    div()
        .w_full()
        .mt_1()
        .rounded(crate::ui::metrics::radius_sm())
        .border_1()
        .border_color(theme_token("chrome.border"))
        .bg(theme_token("editor.bg"))
        .overflow_hidden()
        .child(
            div()
                .w_full()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .px_2()
                .py_1()
                .bg(theme_token("chrome.button.bg"))
                .border_b_1()
                .border_color(theme_token("chrome.border"))
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap_1()
                        .min_w_0()
                        .child(icons::icon_sized(IconName::FileText, gpui::px(12.0), chat_muted))
                        .child(
                            div()
                                .text_xs()
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .text_color(fg_primary)
                                .truncate()
                                .child(stats.file_display.clone()),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap_1p5()
                        .flex_shrink_0()
                        .child(
                            div()
                                .text_xs()
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .text_color(success)
                                .child(format!("+{}", stats.additions)),
                        )
                        .child(
                            div()
                                .text_xs()
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .text_color(error)
                                .child(format!("-{}", stats.deletions)),
                        ),
                ),
        )
        .child(
            div()
                .w_full()
                .h(gpui::px(content_h))
                .child(vertical_scroll_panel(
                    id,
                    scroll,
                    div()
                        .w_full()
                        .p_1()
                        .font_family(crate::design::typography::EDITOR_MONO)
                        .text_xs()
                        .children(stats.diff_content.lines().map(|line| {
                            let (bg, text_color) = if line.starts_with("+++") || line.starts_with("---") {
                                (gpui::transparent_black(), chat_muted)
                            } else if line.starts_with('+') {
                                (success.opacity(0.12), success)
                            } else if line.starts_with('-') {
                                (error.opacity(0.12), error)
                            } else if line.starts_with("@@") {
                                (accent.opacity(0.1), accent)
                            } else {
                                (gpui::transparent_black(), fg_primary)
                            };
                            let text = if line.is_empty() { " " } else { line };
                            div()
                                .w_full()
                                .flex()
                                .flex_row()
                                .px_1p5()
                                .py_0p5()
                                .rounded(gpui::px(2.0))
                                .bg(bg)
                                .text_color(text_color)
                                .child(
                                    div()
                                        .whitespace_nowrap()
                                        .child(text.to_string()),
                                )
                        })),
                )),
        )
}

impl Render for ChatMessagesChrome {
    fn render(&mut self, _window: &mut gpui::Window, cx: &mut Context<Self>) -> impl IntoElement {
        crate::perf_counters::count_chrome_collateral_render();
        let _ = self.epoch;
        while self.md_caches.len() < self.messages.len() {
            self.md_caches.push((0, Vec::new()));
        }
        let chat_user_bubble_bg = theme_token("chat.user");
        let chat_muted = theme_token("chrome.muted");
        let fg_primary = theme_token("fg.primary");
        let _content_w = self.content_w;
        let streaming_index = self.streaming_index;
        for (msg_idx, msg) in self.messages.iter().enumerate() {
            for (card_idx, card) in msg.tool_cards.iter().enumerate() {
                if card.diff_stats.is_some() {
                    self.diff_scrolls.entry((msg_idx, card_idx)).or_insert_with(ScrollHandle::new);
                }
            }
        }
        let diff_scrolls = self.diff_scrolls.clone();
        let messages = std::sync::Arc::clone(&self.messages);
        let copied_key = self.copied_key.clone();
        let content = if messages.is_empty() {
            let suggestions: [(&str, &str, IconName); 4] = [
                ("chat.suggestion.full_analysis", "全文分析", IconName::Sparkles),
                ("chat.suggestion.expand_first_paragraph", "第1段扩充", IconName::Pencil),
                ("chat.suggestion.summarize_and_append", "全文总结并增加到末尾", IconName::FileText),
                ("chat.suggestion.create_module", "创建新文件并增加xx模块", IconName::FilePlus),
            ];

            div()
                .w_full()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .py_10()
                .px_4()
                .gap_6()
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .items_center()
                        .gap_2()
                        .child(
                            div()
                                .w(px(36.))
                                .h(px(36.))
                                .rounded_full()
                                .bg(theme_token_alpha("accent.primary", 0.1))
                                .flex()
                                .items_center()
                                .justify_center()
                                .child(icons::icon_sized(
                                    IconName::Sparkles,
                                    crate::ui::metrics::icon_md(),
                                    theme_token("accent.primary"),
                                )),
                        )
                        .child(
                            div()
                                .text_sm()
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .text_color(theme_token("text.primary"))
                                .child(t("chat.welcome.title")),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(theme_token("text.secondary"))
                                .text_center()
                                .px_4()
                                .child(t("chat.welcome.subtitle")),
                        ),
                )
                .child(
                    div()
                        .w_full()
                        .px_2()
                        .flex()
                        .flex_col()
                        .gap_2()
                        .children(suggestions.iter().enumerate().map(|(idx, (key, fallback, icon))| {
                            let prompt_text = t(key);
                            let prompt_text = if prompt_text.contains("missing") || prompt_text == "…" {
                                fallback.to_string()
                            } else {
                                prompt_text
                            };
                            let prompt_clone = prompt_text.clone();
                            div()
                                .id(("chat-suggestion", idx))
                                .w_full()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap_2()
                                .px_3()
                                .py(px(8.))
                                .rounded(crate::ui::metrics::radius_sm())
                                .bg(theme_token("surface.canvas"))
                                .border_1()
                                .border_color(faint_separator())
                                .cursor_pointer()
                                .hover(|s| {
                                    s.bg(theme_token("surface.hover"))
                                        .border_color(theme_token("accent.primary"))
                                })
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(move |_, _, _, cx| {
                                        cx.emit(ChatMessagesChromeEvent::SelectSuggestion(prompt_clone.clone()));
                                    }),
                                )
                                .child(icons::icon_sized(*icon, crate::ui::metrics::icon_sm(), theme_token("accent.primary")))
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .text_xs()
                                        .text_color(theme_token("text.primary"))
                                        .child(prompt_text),
                                )
                        })),
                )
        } else {
            div().w_full().flex().flex_col().gap_2().px_2().py_2().children(
                messages
                    .iter()
                    .enumerate()
                    .map(|(index, msg)| match msg.role {
                        ChatRole::User => {
                            let copy = if msg.quote_chips.is_empty() {
                                msg.content.clone()
                            } else {
                                let mut s = msg
                                    .quote_chips
                                    .iter()
                                    .map(|c| c.full.as_str())
                                    .collect::<Vec<_>>()
                                    .join("\n");
                                if !msg.content.is_empty() {
                                    s.push_str("\n\n");
                                    s.push_str(&msg.content);
                                }
                                s
                            };
                            let copy_btn = render_copy_button(
                                copied_key.as_deref(),
                                &format!("user_{index}"),
                                copy,
                                cx,
                            );
                            let chips = msg.quote_chips.clone();
                            let body = msg.content.clone();
                            div().w_full().child(
                                div()
                                    .w_full()
                                    .px(spacing::lg())
                                    .py(spacing::sm())
                                    .rounded(crate::ui::metrics::radius_sm())
                                    .bg(chat_user_bubble_bg)
                                    .text_xs()
                                    .text_color(fg_primary)
                                    .child(
                                        div()
                                            .w_full()
                                            .flex()
                                            .flex_col()
                                            .gap_1()
                                            .when(!chips.is_empty(), |el| {
                                                el.child(
                                                    div()
                                                        .w_full()
                                                        .flex()
                                                        .flex_row()
                                                        .flex_wrap()
                                                        .justify_end()
                                                        .gap_1()
                                                        .children(
                                                            chips
                                                                .into_iter()
                                                                .map(|chip| {
                                                                    chat_quote_chip_static_with_icon_and_tip(
                                                                        chip.icon,
                                                                        chip.display,
                                                                        chip.full,
                                                                    )
                                                                }),
                                                        ),
                                                )
                                            })
                                            .child(
                                                div()
                                                    .w_full()
                                                    .flex()
                                                    .flex_row()
                                                    .items_start()
                                                    .justify_between()
                                                    .gap_2()
                                                    .when(!body.is_empty(), |el| {
                                                        el.child(
                                                            div()
                                                                .flex_1()
                                                                .min_w_0()
                                                                .text_left()
                                                                .whitespace_normal()
                                                                .child(body),
                                                        )
                                                    })
                                                    .child(
                                                        div()
                                                            .flex_shrink_0()
                                                            .child(copy_btn),
                                                    ),
                                            ),
                                    ),
                            )
                        }
                        ChatRole::Assistant => {
                            let is_error = msg.is_error
                                || msg.content.starts_with("对话失败:")
                                || msg.content.starts_with("对话失败：")
                                || msg.content.starts_with(&t("error.chat_failed"));
                            if is_error {
                                let err_copy_btn = render_copy_button(
                                    copied_key.as_deref(),
                                    &format!("err_{index}"),
                                    msg.content.clone(),
                                    cx,
                                );
                                let parsed = parse_chat_error(&msg.content);
                                div()
                                    .w_full()
                                    .flex()
                                    .flex_col()
                                    .flex_shrink_0()
                                    .child(render_error_card(parsed, err_copy_btn))
                            } else {
                                let display_content = if msg.content.to_ascii_uppercase().contains("DSML")
                                    || msg.content.contains("<tool_call")
                                    || msg.content.contains("tool call begin")
                                {
                                    let (cleaned, _) = photonix_ai::extract_embedded_tool_calls(&msg.content);
                                    cleaned
                                } else {
                                    msg.content.clone()
                                };
                                let asst_copy_btn = render_copy_button(
                                    copied_key.as_deref(),
                                    &format!("asst_{index}"),
                                    display_content.clone(),
                                    cx,
                                );
                                let cache_key = ChatMessagesChrome::hash_string(&display_content);
                                let is_streaming = streaming_index == Some(index);
                                let body = if is_streaming && display_content.is_empty() {
                                    div()
                                        .text_sm()
                                        .text_color(chat_muted)
                                        .child("...")
                                        .into_any_element()
                                } else if display_content.is_empty() {
                                    div().into_any_element()
                                } else if display_content.len() > CHAT_MD_VIEWPORT_THRESHOLD
                                    || (display_content.contains("```") && display_content.lines().count() > 40)
                                {
                                    if self.md_caches[index].0 != cache_key {
                                        self.md_caches[index].0 = cache_key;
                                        self.md_caches[index].1 = crate::preview::parse_markdown_blocks(&display_content);
                                    }
                                    let layout_cache = self.large_caches
                                        .entry(index)
                                        .or_insert_with(|| Rc::new(RefCell::new(PreviewLayoutCache::default())));
                                    let el = MarkdownPreviewElement::new(
                                        std::sync::Arc::new(self.md_caches[index].1.clone()),
                                        cache_key,
                                        ScrollHandle::new(),
                                        MarkdownStyle::chat_compact(),
                                        None,
                                        Rc::clone(layout_cache),
                                    );
                                    el.into_any_element()
                                } else {
                                    markdown_preview_compact_cached(
                                        &display_content,
                                        cache_key,
                                        &mut self.md_caches[index],
                                    )
                                    .into_any_element()
                                };
                                div().w_full().flex().flex_col().flex_shrink_0().child(
                                    chat_assistant_bubble_shell()
                                        .w_full()
                                        .children(msg.thinking_cards.iter().enumerate().map(|(think_idx, think)| {
                                            let is_collapsed = think.collapsed;
                                            let chevron = if is_collapsed {
                                                IconName::ChevronRight
                                            } else {
                                                IconName::ChevronDown
                                            };
                                            let title = if think.running {
                                                "正在思考...".to_string()
                                            } else {
                                                "思考过程 (已折叠)".to_string()
                                            };
                                            chat_tool_card_shell()
                                                .child(
                                                    div()
                                                        .w_full()
                                                        .flex()
                                                        .flex_row()
                                                        .items_center()
                                                        .justify_between()
                                                        .cursor_pointer()
                                                        .on_mouse_down(
                                                            MouseButton::Left,
                                                            cx.listener(move |_this, _, _, cx| {
                                                                cx.stop_propagation();
                                                                cx.emit(ChatMessagesChromeEvent::ToggleThinkingCard {
                                                                    message_idx: index,
                                                                    thinking_idx: think_idx,
                                                                });
                                                            }),
                                                        )
                                                        .child(
                                                            div()
                                                                .flex()
                                                                .flex_row()
                                                                .items_center()
                                                                .gap_1()
                                                                .min_w_0()
                                                                .child(if think.running {
                                                                    icons::icon_sized(IconName::Sparkles, close_icon(), theme_token("accent.primary"))
                                                                } else {
                                                                    icons::icon_sized(IconName::Check, close_icon(), theme_token("sem.success"))
                                                                })
                                                                .child(
                                                                    div()
                                                                        .text_xs()
                                                                        .font_weight(gpui::FontWeight::SEMIBOLD)
                                                                        .text_color(chat_muted)
                                                                        .truncate()
                                                                        .child(title),
                                                                ),
                                                        )
                                                        .child(icons::icon_sized(
                                                            chevron,
                                                            close_icon(),
                                                            chat_muted,
                                                        )),
                                                )
                                                .when(!is_collapsed && !think.content.is_empty(), |el| {
                                                    el.child(
                                                        div()
                                                            .w_full()
                                                            .mt_1()
                                                            .p_2()
                                                            .id(("thinking_content", (index * 1000 + think_idx)))
                                                            .max_h(gpui::px(260.0))
                                                            .overflow_y_scroll()
                                                            .rounded(crate::ui::metrics::radius_sm())
                                                            .bg(theme_token("chrome.button.bg"))
                                                            .border_1()
                                                            .border_color(theme_token("chrome.border"))
                                                            .font_family(crate::design::typography::EDITOR_MONO)
                                                            .text_xs()
                                                            .text_color(chat_muted)
                                                            .child(think.content.clone()),
                                                    )
                                                })
                                        }))
                                        .children(msg.tool_cards.iter().enumerate().map(|(card_idx, card)| {
                                            let detail = if card.running {
                                                card.args.as_str()
                                            } else {
                                                card.title.as_deref().unwrap_or(card.args.as_str())
                                            };
                                            let header = if detail.is_empty() {
                                                card.name.clone()
                                            } else {
                                                format!("{} — {}", card.name, detail)
                                            };
                                            let is_collapsed = card.collapsed;
                                            let chevron = if is_collapsed {
                                                IconName::ChevronRight
                                            } else {
                                                IconName::ChevronDown
                                            };
                                            chat_tool_card_shell()
                                                .child(
                                                    div()
                                                        .w_full()
                                                        .flex()
                                                        .flex_row()
                                                        .items_center()
                                                        .justify_between()
                                                        .cursor_pointer()
                                                        .on_mouse_down(
                                                            MouseButton::Left,
                                                            cx.listener(move |_this, _, _, cx| {
                                                                cx.stop_propagation();
                                                                cx.emit(ChatMessagesChromeEvent::ToggleToolCard {
                                                                    message_idx: index,
                                                                    card_idx,
                                                                });
                                                            }),
                                                        )
                                                        .child(
                                                            div()
                                                                .flex()
                                                                .flex_row()
                                                                .items_center()
                                                                .gap_1()
                                                                .min_w_0()
                                                                .child(tool_card_status_icon(
                                                                    card.running,
                                                                    card.ok,
                                                                ))
                                                                .child(
                                                                    div()
                                                                        .text_xs()
                                                                        .font_weight(gpui::FontWeight::SEMIBOLD)
                                                                        .text_color(chat_muted)
                                                                        .truncate()
                                                                        .child(header),
                                                                ),
                                                        )
                                                        .child(icons::icon_sized(
                                                            chevron,
                                                            close_icon(),
                                                            chat_muted,
                                                        )),
                                                )
                                                .when(!is_collapsed && !card.running && !card.output.is_empty(), |el| {
                                                    el.child(
                                                        div()
                                                            .id(("tool_output", card_idx))
                                                            .w_full()
                                                            .mt_1()
                                                            .max_h(gpui::px(240.0))
                                                            .overflow_y_scroll()
                                                            .overflow_x_scroll()
                                                            .p_2()
                                                            .rounded(crate::ui::metrics::radius_sm())
                                                            .bg(theme_token("chrome.button.bg"))
                                                            .border_1()
                                                            .border_color(theme_token("chrome.border"))
                                                            .font_family(crate::design::typography::EDITOR_MONO)
                                                            .text_xs()
                                                            .text_color(fg_primary)
                                                            .child(card.output.clone()),
                                                    )
                                                })
                                        }))
                                        .child(
                                            div()
                                                .w_full()
                                                .flex()
                                                .flex_row()
                                                .items_end()
                                                .gap_1()
                                                .child(div().flex_1().min_w_0().child(body))
                                                .child(asst_copy_btn),
                                        )
                                        .children(msg.turn_file_reviews.iter().enumerate().map(|(review_idx, rev)| {
                                            let diff_stats = &rev.stats;
                                            let is_collapsed = rev.review_collapsed;
                                            let chevron = if is_collapsed {
                                                IconName::ChevronRight
                                            } else {
                                                IconName::ChevronDown
                                            };
                                            let diff_scroll = diff_scrolls.get(&(index, review_idx)).cloned().unwrap_or_else(ScrollHandle::new);
                                            let scroll_elem_id = ("turn-diff-scroll", (index * 1000 + review_idx));
                                            chat_tool_card_shell()
                                                .child(
                                                    div()
                                                        .w_full()
                                                        .flex()
                                                        .flex_row()
                                                        .items_center()
                                                        .justify_between()
                                                        .cursor_pointer()
                                                        .on_mouse_down(
                                                            MouseButton::Left,
                                                            cx.listener(move |_this, _, _, cx| {
                                                                cx.stop_propagation();
                                                                cx.emit(ChatMessagesChromeEvent::ToggleReviewCard {
                                                                    message_idx: index,
                                                                    review_idx,
                                                                });
                                                            }),
                                                        )
                                                        .child(
                                                            div()
                                                                .flex()
                                                                .flex_row()
                                                                .items_center()
                                                                .gap_1p5()
                                                                .min_w_0()
                                                                .child(
                                                                    div()
                                                                        .text_xs()
                                                                        .font_weight(gpui::FontWeight::SEMIBOLD)
                                                                        .text_color(fg_primary)
                                                                        .truncate()
                                                                        .child(diff_stats.file_display.clone()),
                                                                )
                                                                .child(
                                                                    div()
                                                                        .text_xs()
                                                                        .font_weight(gpui::FontWeight::SEMIBOLD)
                                                                        .text_color(theme_token("sem.success"))
                                                                        .child(format!("+{}", diff_stats.additions)),
                                                                    )
                                                                .child(
                                                                    div()
                                                                        .text_xs()
                                                                        .font_weight(gpui::FontWeight::SEMIBOLD)
                                                                        .text_color(theme_token("sem.error"))
                                                                        .child(format!("-{}", diff_stats.deletions)),
                                                                    )
                                                                .child(icons::icon_sized(
                                                                    chevron,
                                                                    gpui::px(12.0),
                                                                    chat_muted,
                                                                )),
                                                        )
                                                        .child(
                                                            div()
                                                                .flex()
                                                                .flex_row()
                                                                .items_center()
                                                                .gap_1()
                                                                .px_2()
                                                                .py_0p5()
                                                                .rounded(crate::ui::metrics::radius_sm())
                                                                .border_1()
                                                                .border_color(theme_token("chrome.button.border"))
                                                                .bg(theme_token("chrome.button.bg"))
                                                                .hover(|s| s.bg(theme_token("chrome.button.hover")))
                                                                .child(icons::icon_sized(
                                                                    IconName::FileText,
                                                                    gpui::px(12.0),
                                                                    fg_primary,
                                                                ))
                                                                .child(
                                                                    div()
                                                                        .text_xs()
                                                                        .font_weight(gpui::FontWeight::MEDIUM)
                                                                        .text_color(fg_primary)
                                                                        .child(photonix_i18n::t("ai.action.review")),
                                                                ),
                                                        ),
                                                )
                                                .when(!is_collapsed, |el| {
                                                    el.child(render_diff_block(diff_stats, fg_primary, chat_muted, diff_scroll, scroll_elem_id))
                                                })
                                        }))
                                )
                            }
                        }
                    }),
            )
        };
        let panel = vertical_scroll_panel("chat-messages", self.scroll.clone(), content);
        div()
            .flex_1()
            .min_h_0()
            .h_full()
            .w_full()
            .overflow_hidden()
            .child(panel)
    }
}

#[cfg(test)]
mod chrome_entity_tests {
    use super::*;

    /// Contract (plan 三期 U4.1): the menu model is prebuilt with resolved
    /// labels; render never re-translates items every frame.
    #[test]
    fn menu_model_builds_all_menus_with_labels() {
        let model = MenuModel::build();
        assert_eq!(model.menus.len(), MenuId::all().len());
        for (id, label, items) in &model.menus {
            assert!(!label.is_empty(), "menu {id:?} has an empty label");
            assert!(!items.is_empty(), "menu {id:?} has no items");
            for item in items.iter() {
                match item {
                    MenuItem::Separator => {}
                    MenuItem::Action {
                        label, action_id, ..
                    } => {
                        assert!(!label.is_empty(), "unresolved i18n key in {id:?}");
                        assert!(!action_id.is_empty());
                    }
                }
            }
        }
        // Items lookup by id must resolve.
        let file = MenuId::File;
        assert!(model.items(file).is_some());
    }

    /// Contract (plan 三期 U3.2): chat history is handed over as an Arc so
    /// width-only updates (drag) never deep-copy messages.
    #[test]
    fn chat_messages_chrome_shares_history_by_arc() {
        let scroll = ScrollHandle::new();
        let mut chrome = ChatMessagesChrome::new(scroll);
        let shared: std::sync::Arc<Vec<ChatPanelMessage>> = std::sync::Arc::new(Vec::new());
        chrome.messages = std::sync::Arc::clone(&shared);
        assert!(std::sync::Arc::ptr_eq(&shared, &chrome.messages));
    }

    #[test]
    fn wrap_text_chunks_splits_long_line_and_newlines() {
        let chunks = wrap_text_chunks("abcdefghij\nxyz", 4);
        assert_eq!(chunks, vec!["abcd", "efgh", "ij", "xyz"]);
        let empty_line = wrap_text_chunks("a\n\nb", 8);
        assert_eq!(empty_line.len(), 3);
        assert!(!wrap_text_chunks("", 8).is_empty());
    }

    #[test]
    fn wrap_text_chunks_splits_long_cjk_paragraph() {
        let text = "这是一段很长的中文用来测试流式输出必须拆成多行而不是始终一行哲学";
        let chunks = wrap_text_chunks(text, 8);
        assert!(chunks.len() > 1, "expected multiple rows, got {chunks:?}");
        assert!(chunks.iter().all(|c| c.chars().count() <= 8));
    }

    #[test]
    fn stream_max_chars_uses_font_cell_width() {
        assert_eq!(stream_max_chars(px(140.), px(14.)), 10);
        assert_eq!(stream_max_chars(px(40.), px(14.)), 4);
    }

    #[test]
    fn files_tab_ignores_body_churn_for_cached_shell() {
        assert!(!sidebar_panel_needs_refresh(
            crate::sidebar::SidebarTab::Files,
            false,
            true
        ));
        assert!(sidebar_panel_needs_refresh(
            crate::sidebar::SidebarTab::Files,
            true,
            false
        ));
        assert!(sidebar_panel_needs_refresh(
            crate::sidebar::SidebarTab::Outline,
            false,
            true
        ));
        assert!(!sidebar_panel_needs_refresh(
            crate::sidebar::SidebarTab::Tasks,
            false,
            false
        ));
    }

    #[test]
    fn parse_chat_error_extracts_json_and_401() {
        let raw = r#"对话失败: provider failed: HTTP 401 Unauthorized: {"error":{"message":"Incorrect API key provided: sk-639a***4327. You can find your API key at https://platform.deepseek.com/api_keys","type":"authentication_error","param":null,"code":"invalid_request_error"}}"#;
        let err = parse_chat_error(raw);
        assert_eq!(
            err.title,
            photonix_i18n::t_or("error.ai.auth_title", "API Authentication Failed")
        );
        assert_eq!(err.status_badge.as_deref(), Some("401 Unauthorized"));
        assert!(err.friendly_message.contains("API") || err.friendly_message.contains("key"));
        assert!(err.detail_message.unwrap().contains("Incorrect API key provided"));
    }

    #[test]
    fn parse_chat_error_handles_429_rate_limit() {
        let raw = "对话失败: provider failed: HTTP 429 Too Many Requests: rate limit exceeded";
        let err = parse_chat_error(raw);
        assert_eq!(
            err.title,
            photonix_i18n::t_or("error.ai.rate_limit_title", "Rate Limit or Quota Reached")
        );
        assert_eq!(err.status_badge.as_deref(), Some("429 Rate Limit"));
    }

    #[test]
    fn parse_chat_error_handles_timeout() {
        let raw = "对话失败: provider failed: connection timed out";
        let err = parse_chat_error(raw);
        assert_eq!(
            err.title,
            photonix_i18n::t_or("error.ai.timeout_title", "Request Timed Out")
        );
        assert_eq!(err.status_badge.as_deref(), Some("Timeout"));
    }

    #[test]
    fn parse_chat_error_handles_quota_exhausted() {
        let raw = "ANONYMOUS_DAILY_QUOTA_EXHAUSTED";
        let err = parse_chat_error(raw);
        assert_eq!(
            err.title,
            photonix_i18n::t_or("error.ai.quota_title", "AI Quota Exhausted")
        );
        assert_eq!(err.status_badge.as_deref(), Some("Credits"));
    }
}
