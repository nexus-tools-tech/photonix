//! Settings modal UI building blocks.

use gpui::{div, prelude::*, px, ScrollHandle};

use crate::chrome::{modal_frame, modal_overlay, primary_button};
use crate::icons::IconName;
use crate::scroll_panel::vertical_scroll_panel;
use crate::settings_panel::SettingsCategory;
use crate::ui::style::{
    muted_fg, settings_form_row, settings_modal_footer, settings_modal_nav,
    settings_section_hint, settings_section_shell, settings_section_title, settings_select_item,
    settings_select_menu, settings_select_trigger, settings_theme_preview_card,
};
use photonix_i18n::t;

pub fn settings_modal_shell(
    title: String,
    close_button: gpui::Div,
    nav: impl IntoElement,
    scroll: ScrollHandle,
    content: impl IntoElement,
    footer: impl IntoElement,
) -> impl IntoElement {
    modal_overlay(
        modal_frame()
            .flex()
            .flex_col()
            .overflow_hidden()
            .bg(crate::color_util::theme_token("chrome.bg"))
            .rounded(crate::ui::metrics::radius_lg())
            .border_1()
            .border_color(crate::ui::style::faint_separator())
            .shadow_lg()
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .px_5()
                    .py_3p5()
                    .border_b_1()
                    .border_color(crate::ui::style::faint_separator())
                    .child(
                        div()
                            .min_w_0()
                            .flex_1()
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .truncate()
                            .text_base()
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(crate::color_util::theme_token("fg.primary"))
                            .child(title),
                    )
                    .child(close_button),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_1()
                    .min_h_0()
                    .min_w_0()
                    .overflow_hidden()
                    .child(
                        settings_modal_nav()
                            .px_2()
                            .py_3()
                            .child(
                                // Top Account Card (Cursor style)
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap_2p5()
                                    .px_2p5()
                                    .py_2()
                                    .mb_2()
                                    .rounded(crate::ui::metrics::radius_sm())
                                    .hover(|s| s.bg(crate::color_util::theme_token("list.hover")))
                                    .child(
                                        div()
                                            .size(px(28.))
                                            .rounded_full()
                                            .bg(crate::color_util::theme_token("accent.primary"))
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .text_xs()
                                            .font_weight(gpui::FontWeight::BOLD)
                                            .text_color(gpui::rgb(0xffffff))
                                            .child("P"),
                                    )
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .flex()
                                            .flex_col()
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .font_weight(gpui::FontWeight::MEDIUM)
                                                    .truncate()
                                                    .text_color(crate::color_util::theme_token("fg.primary"))
                                                    .child(if crate::host::app_host().has_account_ui() {
                                                        "Photonix Pro"
                                                    } else {
                                                        "Photonix"
                                                    }),
                                            )
                                            .child(
                                                div()
                                                    .text_size(px(10.))
                                                    .text_color(crate::color_util::theme_token("fg.muted"))
                                                    .child(if crate::host::app_host().has_account_ui() {
                                                        photonix_i18n::t_or("account.plan.pro", "Pro")
                                                    } else {
                                                        "Apache-2.0 Open Source".to_string()
                                                    }),
                                            ),
                                    ),
                            )
                            .child(
                                // Search Settings Field (Cursor style)
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap_2()
                                    .px_2p5()
                                    .py_1p5()
                                    .mb_3()
                                    .rounded(crate::ui::metrics::radius_sm())
                                    .bg(crate::color_util::theme_token("editor.bg"))
                                    .border_1()
                                    .border_color(crate::ui::style::faint_separator())
                                    .child(
                                        crate::icons::icon_sized(
                                            IconName::Search,
                                            crate::ui::metrics::icon_sm(),
                                            crate::color_util::theme_token("fg.muted"),
                                        )
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(crate::color_util::theme_token("fg.muted"))
                                            .child(format!("{} {}", photonix_i18n::t("settings.filter.placeholder"), photonix_i18n::format_shortcut("Ctrl+F"))),
                                    ),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_h_0()
                                    .overflow_hidden()
                                    .child(nav),
                            ),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_h_0()
                            .min_w_0()
                            .overflow_hidden()
                            .bg(crate::color_util::theme_token("editor.bg"))
                            .p_6()
                            .child(vertical_scroll_panel("settings-content", scroll, content)),
                    ),
            )
            .child(settings_modal_footer().child(footer)),
    )
}

pub fn settings_nav_item(label: String, active: bool, icon: IconName) -> gpui::Div {
    crate::ui::style::settings_nav_pill(label, icon, active)
}

pub fn settings_section(title: String, hint: Option<String>, body: impl IntoElement) -> gpui::Div {
    let mut shell = settings_section_shell().child(settings_section_title(title));
    if let Some(h) = hint {
        shell = shell.child(settings_section_hint(h));
    }
    shell.child(body)
}

pub fn settings_page_from_sections(sections: Vec<gpui::Div>) -> gpui::Div {
    settings_page_column(
        sections
            .into_iter()
            .map(|section| section.into_any_element())
            .collect(),
    )
}

pub fn settings_section_heading(text: String) -> impl IntoElement {
    settings_section_title(text)
}

pub fn settings_radio_option(label: String, selected: bool) -> gpui::Div {
    div()
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .w_full()
        .px_3()
        .py_2()
        .rounded(crate::ui::metrics::radius_sm())
        .cursor_pointer()
        .when(selected, |el| {
            el.bg(crate::color_util::theme_token("list.selected"))
                .border_1()
                .border_color(crate::color_util::theme_token("accent.primary"))
        })
        .when(!selected, |el| {
            el.hover(|s| s.bg(crate::color_util::theme_token("list.hover")))
                .border_1()
                .border_color(crate::color_util::theme_token("separator"))
        })
        .child(
            div()
                .text_xs()
                .font_weight(if selected {
                    gpui::FontWeight::MEDIUM
                } else {
                    gpui::FontWeight::NORMAL
                })
                .text_color(crate::color_util::theme_token("fg.primary"))
                .child(label),
        )
        .when(selected, |el| {
            el.child(crate::icons::icon_sized(
                IconName::Check,
                crate::ui::metrics::icon_sm(),
                crate::color_util::theme_token("accent.primary"),
            ))
        })
}

pub fn settings_toggle_option(label: String, on: bool) -> gpui::Div {
    div()
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .w_full()
        .py_1p5()
        .child(
            div()
                .text_xs()
                .text_color(crate::color_util::theme_token("fg.primary"))
                .child(label),
        )
        .child(crate::ui::style::cursor_switch(on))
}

pub fn settings_theme_preview() -> gpui::Div {
    settings_theme_preview_card(photonix_theme::current().name.to_string())
}

pub fn settings_footer(_save: gpui::Div, error: Option<String>) -> impl IntoElement {
    div()
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .px_4()
        .py_1p5()
        .when_some(error, |el, msg| {
            el.child(
                div()
                    .text_xs()
                    .min_w_0()
                    .text_color(crate::color_util::theme_token("sem.error"))
                    .child(msg),
            )
        })
        .child(div().flex_1())
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap_1p5()
                .text_xs()
                .text_color(crate::color_util::theme_token("fg.muted"))
                .child(crate::icons::icon_sized(
                    IconName::Check,
                    crate::ui::metrics::icon_sm(),
                    crate::color_util::theme_token("sem.success"),
                ))
                .child(photonix_i18n::t("settings.saved_automatically")),
        )
}

pub fn optional_section(
    _filter: &str,
    title: String,
    _keywords: &[&str],
    hint: Option<String>,
    body: impl IntoElement,
) -> Option<gpui::Div> {
    Some(settings_section(title, hint, body))
}

pub fn settings_save_button() -> gpui::Div {
    primary_button(t("settings.save"))
}

pub fn settings_close_button() -> gpui::Div {
    crate::ui::style::dialog_close_button()
}

pub fn settings_field_row(label: String, control: impl IntoElement) -> gpui::Div {
    settings_form_row(label, control)
}

pub fn settings_dropdown_trigger(value: String) -> gpui::Div {
    settings_select_trigger(value)
}

pub fn settings_dropdown_menu() -> gpui::Div {
    settings_select_menu()
}

pub fn settings_dropdown_item(label: String, selected: bool) -> gpui::Div {
    settings_select_item(label, selected)
}

pub fn category_label(cat: SettingsCategory) -> String {
    t(cat.label_key())
}

pub fn settings_action_button(label: String) -> gpui::Div {
    crate::ui::style::cursor_secondary_btn(label)
}

pub fn settings_value_row(label: String, value: String) -> gpui::Div {
    div()
        .flex()
        .flex_row()
        .items_center()
        .gap_3()
        .w_full()
        .min_w_0()
        .child(div().w(px(112.)).flex_shrink_0().text_xs().font_weight(gpui::FontWeight::MEDIUM).child(label))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .overflow_hidden()
                .whitespace_nowrap()
                .truncate()
                .text_xs()
                .text_color(muted_fg())
                .child(value),
        )
}

pub fn settings_stepper_row(
    label: String,
    value: String,
    minus: gpui::Div,
    plus: gpui::Div,
) -> gpui::Div {
    settings_value_row(label, value).child(minus).child(plus)
}

pub fn settings_page_column(children: Vec<gpui::AnyElement>) -> gpui::Div {
    div()
        .flex()
        .flex_col()
        .gap_2()
        .w_full()
        .min_w_0()
        .children(children)
}

pub fn settings_radio_group(children: Vec<gpui::Div>) -> gpui::Div {
    div().flex().flex_col().gap_1().children(children)
}
