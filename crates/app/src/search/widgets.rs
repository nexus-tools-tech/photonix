//! Search dialog UI building blocks.

use gpui::{div, prelude::*, Entity, MouseButton};

use crate::inline_input::InlineInput;
use crate::ui::metrics::{search_action_col_w, search_chip_indent, search_label_w};
use crate::ui::style::{search_chip_shell, search_section_shell};

pub fn search_label(text: String) -> gpui::Div {
    div()
        .w(search_label_w())
        .text_xs()
        .font_weight(gpui::FontWeight::MEDIUM)
        .flex_shrink_0()
        .child(text)
}

pub fn search_input_row(label: String, input: Entity<InlineInput>) -> gpui::Div {
    div()
        .flex()
        .flex_row()
        .items_center()
        .gap_2()
        .mb_2()
        .child(search_label(label))
        .child(div().flex_1().child(input))
}

/// Recent find-query dropdown (ComboInput-style history).
pub fn search_find_history(
    history: &std::collections::VecDeque<String>,
    cx: &gpui::Context<crate::root::RootView>,
) -> gpui::Div {
    if history.is_empty() {
        return div();
    }
    div()
        .flex()
        .flex_row()
        .flex_wrap()
        .gap_1()
        .mb_2()
        .ml(search_chip_indent())
        .children(history.iter().take(8).enumerate().map(|(index, item)| {
            let label = if item.chars().count() > 40 {
                crate::text_util::truncate_chars(item, 40)
            } else {
                item.clone()
            };
            search_chip_shell()
                .child(label)
                .on_mouse_down(MouseButton::Left, {
                    cx.listener(move |this, _, _, cx| {
                        if let Some(q) = this.search.history.find.get(index) {
                            this.search.find_input.update(cx, |input, cx| {
                                input.set_value(q.clone());
                                cx.notify();
                            });
                        }
                        cx.notify();
                    })
                })
        }))
}

/// Recent replace-text dropdown.
pub fn search_replace_history(
    history: &std::collections::VecDeque<String>,
    cx: &gpui::Context<crate::root::RootView>,
) -> gpui::Div {
    if history.is_empty() {
        return div();
    }
    div()
        .flex()
        .flex_row()
        .flex_wrap()
        .gap_1()
        .mb_2()
        .ml(search_chip_indent())
        .children(history.iter().take(8).enumerate().map(|(index, item)| {
            let label = if item.chars().count() > 40 {
                crate::text_util::truncate_chars(item, 40)
            } else {
                item.clone()
            };
            search_chip_shell()
                .child(label)
                .on_mouse_down(MouseButton::Left, {
                    cx.listener(move |this, _, _, cx| {
                        if let Some(q) = this.search.history.replace.get(index) {
                            this.search.replace_input.update(cx, |input, cx| {
                                input.set_value(q.clone());
                                cx.notify();
                            });
                        }
                        cx.notify();
                    })
                })
        }))
}

pub fn search_checkbox(label: String, checked: bool, enabled: bool) -> gpui::Div {
    crate::ui::style::checkbox_option(label, checked, enabled)
}

pub fn search_radio(label: String, selected: bool) -> gpui::Div {
    crate::ui::style::radio_option(label, selected)
}

pub fn search_mode_frame(title: String, body: impl IntoElement) -> gpui::Div {
    search_section_shell()
        .child(
            div()
                .text_xs()
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .mb_1()
                .child(title),
        )
        .child(body)
}

pub fn search_action_button(label: String) -> gpui::Div {
    div()
        .w_full()
        .px_2p5()
        .py_1()
        .text_xs()
        .rounded(crate::ui::metrics::radius_sm())
        .border_1()
        .border_color(crate::color_util::theme_token("chrome.border"))
        .bg(crate::color_util::theme_token("chrome.button.bg"))
        .cursor_pointer()
        .hover(|s| {
            s.bg(crate::color_util::theme_token("chrome.button.hover"))
                .border_color(crate::color_util::theme_token("accent.primary"))
        })
        .flex()
        .items_center()
        .justify_center()
        .child(label)
}

pub fn search_button_column(children: impl IntoIterator<Item = gpui::Div>) -> gpui::Div {
    div()
        .flex()
        .flex_col()
        .gap_1()
        .w(search_action_col_w())
        .children(children)
}

pub const MARK_COLOR_COUNT: u8 = 5;

pub fn mark_color_label(index: u8) -> String {
    match index % MARK_COLOR_COUNT {
        0 => "1",
        1 => "2",
        2 => "3",
        3 => "4",
        _ => "5",
    }
    .into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mark_color_labels_cycle() {
        assert_eq!(mark_color_label(0), "1");
        assert_eq!(mark_color_label(5), "1");
    }
}
