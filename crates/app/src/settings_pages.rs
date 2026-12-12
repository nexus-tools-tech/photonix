//! Settings category page builders (`impl RootView`).

use gpui::{div, prelude::*, px, Context, Entity, MouseButton};

use super::RootView;
use crate::actions::{EditTask, ExportLogs};
use crate::fs_io::encoding_meta_label_from_setting;
use crate::inline_input::InlineInput;
use crate::keymap::{binding_catalog, KeymapPreset};
use crate::locale_ui::{is_locale_selected, label_for_setting_tag, locale_setting_tags};
use crate::settings_panel::{cloud_model_presets, SettingsCategory, SettingsSelectKind};
use crate::settings_ui::{
    optional_section, settings_action_button, settings_dropdown_item, settings_dropdown_menu,
    settings_dropdown_trigger, settings_field_row, settings_page_from_sections,
    settings_radio_group, settings_radio_option, settings_section, settings_stepper_row,
    settings_theme_preview, settings_toggle_option, settings_value_row,
};
use crate::ui::style::{settings_keymap_row, settings_segmented_item, settings_segmented_row};
use photonix_i18n::t;
use photonix_settings::{user_config_dir, UserSettings};

const ENCODINGS: &[&str] = &[
    "utf-8",
    "utf-16le",
    "gbk",
    "big5",
    "shift_jis",
    "windows-1252",
];

fn page_sections(sections: Vec<Option<gpui::Div>>) -> gpui::Div {
    crate::settings_ui::settings_page_from_sections(sections.into_iter().flatten().collect())
}

fn encoding_setting_label(enc: &str) -> String {
    encoding_meta_label_from_setting(enc)
}

fn dropdown_options(provider: &str, current: &str) -> Vec<String> {
    let mut options: Vec<String> = cloud_model_presets(provider)
        .iter()
        .map(|s| (*s).to_string())
        .collect();
    if !current.is_empty() && !options.iter().any(|o| o == current) {
        options.insert(0, current.to_string());
    }
    options
}

impl RootView {
    fn settings_text_field(&self, label: String, input: Entity<InlineInput>) -> gpui::Div {
        settings_field_row(label, input)
    }

    fn settings_model_dropdown(
        &self,
        label: String,
        kind: SettingsSelectKind,
        current: String,
        provider: &str,
        cx: &Context<Self>,
    ) -> gpui::Div {
        if cloud_model_presets(provider).is_empty() {
            let input = match kind {
                SettingsSelectKind::AiModel => self.settings_form.model.clone(),
                SettingsSelectKind::CompletionModel => self.settings_form.completion_model.clone(),
            };
            return self.settings_text_field(label, input);
        }
        let options = dropdown_options(provider, &current);
        let open = self.settings.open_select == Some(kind);
        let trigger_value = current.clone();
        let trigger = settings_dropdown_trigger(trigger_value).on_mouse_down(
            MouseButton::Left,
            cx.listener(move |this, _, _, cx| {
                this.settings.open_select = if this.settings.open_select == Some(kind) {
                    None
                } else {
                    Some(kind)
                };
                cx.notify();
            }),
        );
        let mut body = div().flex().flex_col().w_full().child(trigger);
        if open {
            let selected_value = current.clone();
            body = body.child(
                settings_dropdown_menu().children(options.into_iter().map(|opt| {
                    let selected = opt == selected_value;
                    let captured = opt.clone();
                    settings_dropdown_item(opt, selected).on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _, _, cx| {
                            match kind {
                                SettingsSelectKind::AiModel => {
                                    this.settings.set_model(captured.clone());
                                    this.settings_form.model.update(cx, |input, cx| {
                                        input.set_value(captured.clone());
                                        cx.notify();
                                    });
                                }
                                SettingsSelectKind::CompletionModel => {
                                    this.settings.edit_completion_model(captured.clone());
                                    this.settings_form.completion_model.update(cx, |input, cx| {
                                        input.set_value(captured.clone());
                                        cx.notify();
                                    });
                                    if let Err(e) = this.settings.persist_draft_now() {
                                        this.report_settings_save_error(e, cx);
                                    } else {
                                        this.update_ghost_completion(cx);
                                    }
                                }
                            }
                            this.settings.open_select = None;
                            cx.notify();
                        }),
                    )
                })),
            );
        }
        settings_field_row(label, body)
    }

    pub(crate) fn settings_category_body(
        &self,
        category: SettingsCategory,
        draft: &UserSettings,
        has_workspace: bool,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let user_themes = user_config_dir()
            .map(|d| photonix_theme::list_user_theme_names(&d))
            .unwrap_or_default();
        let plugin_names: Vec<String> = self
            .plugin_bridge
            .commands()
            .map(|cmd| cmd.spec.title.clone())
            .collect();
        let filter = "";

        match category {
            SettingsCategory::Appearance => {
                self.settings_appearance_page(draft, &user_themes, &filter, cx)
            }
            SettingsCategory::Editor => self.settings_editor_page(draft, &filter, cx),
            SettingsCategory::Ai => self.settings_ai_page(draft, &filter, cx),
            SettingsCategory::Workspace => {
                self.settings_workspace_page(draft, has_workspace, &filter, cx)
            }
            SettingsCategory::Shortcuts => self.settings_shortcuts_page(draft, &filter, cx),
            SettingsCategory::Advanced => {
                self.settings_advanced_page(draft, &plugin_names, &filter, cx)
            }
            SettingsCategory::Account => crate::host::app_ui_bridge()
                .map(|b| b.render_settings_account_page(self, &filter, cx))
                .unwrap_or_else(gpui::div),
        }
    }

    fn settings_appearance_page(
        &self,
        draft: &UserSettings,
        user_themes: &[String],
        filter: &str,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        page_sections(vec![
            optional_section(
                filter,
                t("settings.section.language"),
                &[
                    "locale",
                    "language",
                    t("settings.search.aliases.language").as_str(),
                ],
                None,
                settings_radio_group(
                    locale_setting_tags()
                        .into_iter()
                        .map(|tag| {
                            let label = label_for_setting_tag(tag);
                            let selected = is_locale_selected(&draft.locale, tag);
                            let tag = tag.to_string();
                            settings_radio_option(label, selected).on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |this, _, window, cx| {
                                    this.settings.set_locale(&tag);
                                    this.preview_locale(window, cx);
                                }),
                            )
                        })
                        .collect(),
                ),
            ),
            optional_section(
                filter,
                t("settings.section.color"),
                &[
                    "theme",
                    "light",
                    "dark",
                    "contrast",
                    t("settings.search.aliases.color").as_str(),
                ],
                None,
                settings_radio_group(vec![
                    settings_radio_option(t("theme.system"), draft.appearance == "system")
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, _, window, cx| {
                                this.settings.set_appearance("system");
                                this.preview_settings_theme(window, cx);
                            }),
                        ),
                    settings_radio_option(t("theme.light"), draft.appearance == "light")
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, _, window, cx| {
                                this.settings.set_appearance("light");
                                this.preview_settings_theme(window, cx);
                            }),
                        ),
                    settings_radio_option(t("theme.dark"), draft.appearance == "dark")
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, _, window, cx| {
                                this.settings.set_appearance("dark");
                                this.preview_settings_theme(window, cx);
                            }),
                        ),
                    settings_radio_option(
                        t("theme.high_contrast"),
                        draft.appearance == "high-contrast",
                    )
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _, window, cx| {
                            this.settings.set_appearance("high-contrast");
                            this.preview_settings_theme(window, cx);
                        }),
                    ),
                ]),
            ),
            optional_section(
                filter,
                t("settings.user_themes"),
                &["theme", "toml", "custom"],
                Some(t("settings.user_themes.hint")),
                div()
                    .flex()
                    .flex_col()
                    .gap(px(1.))
                    .children(if user_themes.is_empty() {
                        vec![div()
                            .text_xs()
                            .child(t("settings.user_themes.empty"))
                            .into_any_element()]
                    } else {
                        user_themes
                            .iter()
                            .map(|name| {
                                let selected = draft.appearance == "custom" && draft.theme == *name;
                                let name = name.clone();
                                settings_radio_option(name.clone(), selected)
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(move |this, _, window, cx| {
                                            this.settings.set_user_theme(&name);
                                            this.preview_settings_theme(window, cx);
                                        }),
                                    )
                                    .into_any_element()
                            })
                            .collect()
                    }),
            ),
            optional_section(
                filter,
                t("theme.density"),
                &["compact", "default", "density"],
                None,
                settings_segmented_row()
                    .child(
                        settings_segmented_item(
                            t("theme.density.default"),
                            draft.ui_density == "default",
                        )
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, _, window, cx| {
                                this.settings.set_density("default");
                                this.preview_settings_theme(window, cx);
                            }),
                        ),
                    )
                    .child(
                        settings_segmented_item(
                            t("theme.density.compact"),
                            draft.ui_density == "compact",
                        )
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, _, window, cx| {
                                this.settings.set_density("compact");
                                this.preview_settings_theme(window, cx);
                            }),
                        ),
                    ),
            ),
            optional_section(
                filter,
                t("theme.preview"),
                &["preview"],
                None,
                settings_theme_preview(),
            ),
        ])
    }

    fn settings_editor_page(
        &self,
        draft: &UserSettings,
        filter: &str,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        page_sections(vec![
            optional_section(
                filter,
                t("settings.section.indent"),
                &["tab", "indent", "space"],
                None,
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        settings_segmented_row()
                            .child(
                                settings_segmented_item("2", draft.editor.tab_size == 2)
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|this, _, _, cx| {
                                            this.settings.set_tab_size(2);
                                            cx.notify();
                                        }),
                                    ),
                            )
                            .child(
                                settings_segmented_item("4", draft.editor.tab_size == 4)
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|this, _, _, cx| {
                                            this.settings.set_tab_size(4);
                                            cx.notify();
                                        }),
                                    ),
                            )
                            .child(
                                settings_segmented_item("8", draft.editor.tab_size == 8)
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|this, _, _, cx| {
                                            this.settings.set_tab_size(8);
                                            cx.notify();
                                        }),
                                    ),
                            ),
                    )
                    .child(
                        settings_toggle_option(
                            t("settings.insert_spaces"),
                            draft.editor.insert_spaces,
                        )
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, _, _, cx| {
                                this.settings
                                    .set_insert_spaces(!this.settings.draft.editor.insert_spaces);
                                cx.notify();
                            }),
                        ),
                    ),
            ),
            optional_section(
                filter,
                t("settings.section.display"),
                &["wrap", "whitespace", "font", "display"],
                None,
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        settings_toggle_option(t("settings.word_wrap"), draft.editor.word_wrap)
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _, window, cx| {
                                    this.settings
                                        .set_word_wrap(!this.settings.draft.editor.word_wrap);
                                    this.preview_editor_settings(window, cx);
                                }),
                            ),
                    )
                    .child(
                        settings_toggle_option(
                            t("settings.show_whitespace"),
                            draft.editor.show_whitespace,
                        )
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, _, window, cx| {
                                this.settings.set_show_whitespace(
                                    !this.settings.draft.editor.show_whitespace,
                                );
                                this.preview_editor_settings(window, cx);
                            }),
                        ),
                    )
                    .child(
                        settings_segmented_row()
                            .child(
                                settings_segmented_item(
                                    t("settings.font.small"),
                                    draft.editor.font_size == "small",
                                )
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(|this, _, window, cx| {
                                        this.settings.set_font_size("small");
                                        this.preview_editor_settings(window, cx);
                                    }),
                                ),
                            )
                            .child(
                                settings_segmented_item(
                                    t("settings.font.medium"),
                                    draft.editor.font_size == "medium",
                                )
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(|this, _, window, cx| {
                                        this.settings.set_font_size("medium");
                                        this.preview_editor_settings(window, cx);
                                    }),
                                ),
                            )
                            .child(
                                settings_segmented_item(
                                    t("settings.font.large"),
                                    draft.editor.font_size == "large",
                                )
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(|this, _, window, cx| {
                                        this.settings.set_font_size("large");
                                        this.preview_editor_settings(window, cx);
                                    }),
                                ),
                            ),
                    ),
            ),
            optional_section(
                filter,
                t("settings.section.new_file"),
                &["encoding", "eol", "utf", "gbk", "newline"],
                None,
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .children(ENCODINGS.iter().map(|enc| {
                        let enc = *enc;
                        let selected = draft.editor.default_encoding.eq_ignore_ascii_case(enc);
                        let label = encoding_setting_label(enc);
                        settings_radio_option(label, selected).on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |this, _, _, cx| {
                                this.settings.set_default_encoding(enc);
                                cx.notify();
                            }),
                        )
                    }))
                    .child(
                        settings_segmented_row()
                            .child(
                                settings_segmented_item("LF", draft.editor.default_eol == "lf")
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|this, _, _, cx| {
                                            this.settings.set_default_eol("lf");
                                            cx.notify();
                                        }),
                                    ),
                            )
                            .child(
                                settings_segmented_item("CRLF", draft.editor.default_eol == "crlf")
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|this, _, _, cx| {
                                            this.settings.set_default_eol("crlf");
                                            cx.notify();
                                        }),
                                    ),
                            ),
                    ),
            ),
            optional_section(
                filter,
                t("settings.section.long_line"),
                &["long", "readonly", "protect", "line"],
                Some(t("settings.section.long_line.hint")),
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(settings_stepper_row(
                        t("settings.max_line_length"),
                        draft.editor.max_line_length.to_string(),
                        settings_action_button("-".into()).on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, _, _, cx| {
                                let v = this.settings.draft.editor.max_line_length;
                                let next = v.saturating_sub(1000);
                                this.settings.set_max_line_length(next);
                                cx.notify();
                            }),
                        ),
                        settings_action_button("+".into()).on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, _, _, cx| {
                                let v = this.settings.draft.editor.max_line_length;
                                this.settings.set_max_line_length(v + 1000);
                                cx.notify();
                            }),
                        ),
                    ))
                    .child(
                        settings_toggle_option(
                            t("settings.protect_over_long_lines"),
                            draft.editor.protect_over_long_lines,
                        )
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, _, _, cx| {
                                this.settings.set_protect_over_long_lines(
                                    !this.settings.draft.editor.protect_over_long_lines,
                                );
                                cx.notify();
                            }),
                        ),
                    ),
            ),
            optional_section(
                filter,
                t("settings.large_file.title"),
                &["large", "huge", "file", "threshold"],
                None,
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(settings_stepper_row(
                        t("settings.large_file.lines"),
                        draft.editor.large_file_line_threshold.to_string(),
                        settings_action_button("-".into()).on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, _, _, cx| {
                                let v = this.settings.draft.editor.large_file_line_threshold;
                                this.settings
                                    .set_large_file_line_threshold(v.saturating_sub(100));
                                cx.notify();
                            }),
                        ),
                        settings_action_button("+".into()).on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, _, _, cx| {
                                let v = this.settings.draft.editor.large_file_line_threshold;
                                this.settings.set_large_file_line_threshold(v + 100);
                                cx.notify();
                            }),
                        ),
                    ))
                    .child(settings_stepper_row(
                        t("settings.large_file.mb"),
                        draft.editor.large_file_mb_threshold.to_string(),
                        settings_action_button("-".into()).on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, _, _, cx| {
                                let v = this.settings.draft.editor.large_file_mb_threshold;
                                this.settings
                                    .set_large_file_mb_threshold(v.saturating_sub(10));
                                cx.notify();
                            }),
                        ),
                        settings_action_button("+".into()).on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, _, _, cx| {
                                let v = this.settings.draft.editor.large_file_mb_threshold;
                                this.settings.set_large_file_mb_threshold(v + 10);
                                cx.notify();
                            }),
                        ),
                    ))
                    .child(settings_stepper_row(
                        t("settings.large_file.huge_lines"),
                        draft.editor.huge_file_line_threshold.to_string(),
                        settings_action_button("-".into()).on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, _, _, cx| {
                                let v = this.settings.draft.editor.huge_file_line_threshold;
                                this.settings
                                    .set_huge_file_line_threshold(v.saturating_sub(500));
                                cx.notify();
                            }),
                        ),
                        settings_action_button("+".into()).on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, _, _, cx| {
                                let v = this.settings.draft.editor.huge_file_line_threshold;
                                this.settings.set_huge_file_line_threshold(v + 500);
                                cx.notify();
                            }),
                        ),
                    ))
                    .child(
                        settings_toggle_option(
                            t("settings.large_file.suppress_huge_warning"),
                            draft.editor.suppress_huge_file_warning,
                        )
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, _, _, cx| {
                                let v = this.settings.draft.editor.suppress_huge_file_warning;
                                this.settings.set_suppress_huge_file_warning(!v);
                                cx.notify();
                            }),
                        ),
                    ),
            ),
        ])
    }

    fn settings_ai_page(
        &self,
        draft: &UserSettings,
        filter: &str,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let uses_local = draft.ai.uses_local();
        let uses_cloud = matches!(
            draft.ai.provider.as_str(),
            "deepseek" | "openai" | "anthropic" | "openai_compat"
        );
        let mut sections: Vec<Option<gpui::Div>> = Vec::new();
        if let Some(section) = optional_section(
            filter,
            t("settings.section.provider"),
            &["ai", "provider", "deepseek", "openai", "anthropic", "ollama", "mock"],
            None,
            div()
                .flex()
                .flex_col()
                .gap_1()
                .child(
                    settings_toggle_option(t("settings.ai.enabled"), draft.ai.enabled)
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, _, _, cx| {
                                this.settings
                                    .set_ai_enabled(!this.settings.draft.ai.enabled);
                                cx.notify();
                            }),
                        ),
                )
                .child(
                    settings_radio_option("DeepSeek".into(), draft.ai.provider == "deepseek")
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, _, _, cx| {
                                this.set_settings_provider("deepseek", cx);
                            }),
                        ),
                )
                .child(
                    settings_radio_option("OpenAI".into(), draft.ai.provider == "openai")
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, _, _, cx| {
                                this.set_settings_provider("openai", cx);
                            }),
                        ),
                )
                .child(
                    settings_radio_option("Anthropic".into(), draft.ai.provider == "anthropic")
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, _, _, cx| {
                                this.set_settings_provider("anthropic", cx);
                            }),
                        ),
                )
                .child(
                    settings_radio_option(
                        t("settings.ai.openai_compat"),
                        draft.ai.provider == "openai_compat",
                    )
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _, _, cx| {
                            this.set_settings_provider("openai_compat", cx);
                        }),
                    ),
                )
                .child(
                    settings_radio_option(t("settings.ai.local"), draft.ai.provider == "ollama")
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, _, _, cx| {
                                this.set_settings_provider("ollama", cx);
                            }),
                        ),
                )
                .child(
                    settings_radio_option(t("settings.ai.mock"), draft.ai.provider == "mock")
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, _, _, cx| {
                                this.set_settings_provider("mock", cx);
                            }),
                        ),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(crate::ui::style::muted_fg())
                        .child(t("settings.ai.mock.hint")),
                ),
        ) {
            sections.push(Some(section));
        }
        if let Some(section) = optional_section(
            filter,
            t("settings.section.cloud"),
            &["api", "key", "model", "url"],
            None,
            div()
                .flex()
                .flex_col()
                .gap_1()
                .when(uses_cloud, |el| {
                    el.child(self.settings_text_field(
                        t("settings.ai.key"),
                        self.settings_form.api_key.clone(),
                    ))
                    .child(self.settings_model_dropdown(
                        t("settings.ai.model"),
                        SettingsSelectKind::AiModel,
                        draft.ai.model.clone(),
                        &draft.ai.provider,
                        cx,
                    ))
                    .child(self.settings_text_field(
                        t("settings.ai.base_url"),
                        self.settings_form.base_url.clone(),
                    ))
                    .when(
                        crate::host::app_host().edition() == "oss"
                            && self.settings_form.api_key.read(cx).value.trim().is_empty(),
                        |el| {
                            el.child(
                                div()
                                    .mt_1()
                                    .p_2()
                                    .rounded(crate::ui::metrics::radius_sm())
                                    .bg(crate::color_util::theme_token("surface.subtle"))
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .gap_2()
                                    .child(
                                        div()
                                            .flex_1()
                                            .text_xs()
                                            .text_color(crate::ui::style::muted_fg())
                                            .child(t("settings.ai.oss_byok_hint")),
                                    )
                                    .child(
                                        settings_action_button(t("settings.ai.oss_byok_link"))
                                            .on_mouse_down(MouseButton::Left, |_, _, _| {
                                                crate::platform::open_url(
                                                    "https://nexustools.tech/apps/photonix?utm_source=photonix_oss&utm_medium=ai_settings",
                                                );
                                            }),
                                    ),
                            )
                        },
                    )
                })
                .when(!uses_cloud, |el| {
                    el.child(
                        div()
                            .text_xs()
                            .text_color(crate::ui::style::muted_fg())
                            .child(t("settings.section.cloud.empty")),
                    )
                }),
        ) {
            sections.push(Some(section));
        }
        if let Some(section) = optional_section(
            filter,
            t("settings.ai.ghost"),
            &["ghost", "completion", "inline", "tab"],
            None,
            div()
                .flex()
                .flex_col()
                .gap_1()
                .child(
                    div()
                        .text_xs()
                        .text_color(crate::ui::style::muted_fg())
                        .child(t("settings.ai.ghost.hint_off")),
                )
                .child(
                    settings_toggle_option(t("settings.ai.ghost"), draft.ai.ghost_completion)
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, _, window, cx| {
                                let enabled = !this.settings.draft.ai.ghost_completion;
                                this.settings.set_ghost(enabled);
                                this.settings.original.ai.ghost_completion = enabled;
                                if let Err(e) = this.settings.save() {
                                    this.report_settings_save_error(e, cx);
                                } else {
                                    this.apply_saved_settings(window, cx);
                                    this.apply_ghost_completion_state(cx);
                                }
                                cx.notify();
                            }),
                        ),
                )
                .when(draft.ai.ghost_completion, |el| {
                    el.child(
                        settings_toggle_option(
                            t("settings.ai.completion_follow_main"),
                            draft.ai.completion_follow_main,
                        )
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, _, _window, cx| {
                                let follow = !this.settings.draft.ai.completion_follow_main;
                                this.settings.set_completion_follow_main(follow);
                                this.settings.original.ai.completion_follow_main = follow;
                                if let Err(e) = this.settings.persist_draft_now() {
                                    this.report_settings_save_error(e, cx);
                                } else {
                                    this.update_ghost_completion(cx);
                                    cx.notify();
                                }
                            }),
                        ),
                    )
                    .when(!draft.ai.completion_follow_main, |el| {
                        let completion_provider = if draft.ai.completion_provider.is_empty() {
                            draft.ai.provider.as_str()
                        } else {
                            draft.ai.completion_provider.as_str()
                        };
                        el.child(
                            settings_radio_option(
                                t("settings.ai.provider.deepseek"),
                                completion_provider == "deepseek",
                            )
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _, _window, cx| {
                                    this.settings.set_completion_provider("deepseek");
                                    this.settings.original.ai.completion_provider =
                                        this.settings.draft.ai.completion_provider.clone();
                                    if let Err(e) = this.settings.persist_draft_now() {
                                        this.report_settings_save_error(e, cx);
                                    } else {
                                        this.update_ghost_completion(cx);
                                        cx.notify();
                                    }
                                }),
                            ),
                        )
                        .child(
                            settings_radio_option(
                                t("settings.ai.provider.openai"),
                                completion_provider == "openai",
                            )
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _, _window, cx| {
                                    this.settings.set_completion_provider("openai");
                                    this.settings.original.ai.completion_provider =
                                        this.settings.draft.ai.completion_provider.clone();
                                    if let Err(e) = this.settings.persist_draft_now() {
                                        this.report_settings_save_error(e, cx);
                                    } else {
                                        this.update_ghost_completion(cx);
                                        cx.notify();
                                    }
                                }),
                            ),
                        )
                        .child(
                            settings_radio_option(
                                t("settings.ai.openai_compat"),
                                completion_provider == "openai_compat",
                            )
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _, _window, cx| {
                                    this.settings.set_completion_provider("openai_compat");
                                    this.settings.original.ai.completion_provider =
                                        this.settings.draft.ai.completion_provider.clone();
                                    if let Err(e) = this.settings.persist_draft_now() {
                                        this.report_settings_save_error(e, cx);
                                    } else {
                                        this.update_ghost_completion(cx);
                                        cx.notify();
                                    }
                                }),
                            ),
                        )
                        .child(
                            settings_radio_option(
                                t("settings.ai.local"),
                                completion_provider == "ollama",
                            )
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _, _window, cx| {
                                    this.settings.set_completion_provider("ollama");
                                    this.settings.original.ai.completion_provider =
                                        this.settings.draft.ai.completion_provider.clone();
                                    if let Err(e) = this.settings.persist_draft_now() {
                                        this.report_settings_save_error(e, cx);
                                    } else {
                                        this.update_ghost_completion(cx);
                                        cx.notify();
                                    }
                                }),
                            ),
                        )
                        .child(
                            settings_radio_option(
                                t("settings.ai.mock"),
                                completion_provider == "mock",
                            )
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _, _window, cx| {
                                    this.settings.set_completion_provider("mock");
                                    this.settings.original.ai.completion_provider =
                                        this.settings.draft.ai.completion_provider.clone();
                                    if let Err(e) = this.settings.persist_draft_now() {
                                        this.report_settings_save_error(e, cx);
                                    } else {
                                        this.update_ghost_completion(cx);
                                        cx.notify();
                                    }
                                }),
                            ),
                        )
                        .child(self.settings_model_dropdown(
                            t("settings.ai.completion_model"),
                            SettingsSelectKind::CompletionModel,
                            if draft.ai.completion_model.is_empty() {
                                if draft.ai.uses_local() {
                                    draft.ai.local_model.clone()
                                } else {
                                    draft.ai.model.clone()
                                }
                            } else {
                                draft.ai.completion_model.clone()
                            },
                            if draft.ai.completion_provider.is_empty() {
                                draft.ai.provider.as_str()
                            } else {
                                draft.ai.completion_provider.as_str()
                            },
                            cx,
                        ))
                        .child(self.settings_text_field(
                            t("settings.ai.completion_base_url"),
                            self.settings_form.completion_url.clone(),
                        ))
                    })
                    .child(settings_field_row(
                        t("settings.ai.completion_length"),
                        settings_segmented_row()
                            .child(
                                settings_segmented_item(
                                    t("settings.ai.completion_length.short"),
                                    draft.ai.completion_length == "short",
                                )
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(|this, _, _, cx| {
                                        this.settings.set_completion_length("short");
                                        this.settings.original.ai.completion_length =
                                            this.settings.draft.ai.completion_length.clone();
                                        if let Err(e) = this.settings.persist_draft_now() {
                                            this.report_settings_save_error(e, cx);
                                        } else {
                                            this.update_ghost_completion(cx);
                                            cx.notify();
                                        }
                                    }),
                                ),
                            )
                            .child(
                                settings_segmented_item(
                                    t("settings.ai.completion_length.medium"),
                                    draft.ai.completion_length != "short"
                                        && draft.ai.completion_length != "long",
                                )
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(|this, _, _, cx| {
                                        this.settings.set_completion_length("medium");
                                        this.settings.original.ai.completion_length =
                                            this.settings.draft.ai.completion_length.clone();
                                        if let Err(e) = this.settings.persist_draft_now() {
                                            this.report_settings_save_error(e, cx);
                                        } else {
                                            this.update_ghost_completion(cx);
                                            cx.notify();
                                        }
                                    }),
                                ),
                            )
                            .child(
                                settings_segmented_item(
                                    t("settings.ai.completion_length.long"),
                                    draft.ai.completion_length == "long",
                                )
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(|this, _, _, cx| {
                                        this.settings.set_completion_length("long");
                                        this.settings.original.ai.completion_length =
                                            this.settings.draft.ai.completion_length.clone();
                                        if let Err(e) = this.settings.persist_draft_now() {
                                            this.report_settings_save_error(e, cx);
                                        } else {
                                            this.update_ghost_completion(cx);
                                            cx.notify();
                                        }
                                    }),
                                ),
                            ),
                    ))
                }),
        ) {
            sections.push(Some(section));
        }
        if let Some(section) = optional_section(
            filter,
            t("settings.section.agent"),
            &["agent", "tool", "permission"],
            None,
            div()
                .flex()
                .flex_col()
                .gap_1()
                .child(
                    settings_toggle_option(t("settings.ai.agent"), draft.ai.agent_enabled)
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, _, _, cx| {
                                this.settings
                                    .set_agent_enabled(!this.settings.draft.ai.agent_enabled);
                                cx.notify();
                            }),
                        ),
                )
                .child(
                    settings_toggle_option(
                        t("settings.ai.agent_auto_allow_read"),
                        draft.ai.agent_auto_allow_read,
                    )
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _, _, cx| {
                            this.settings.set_agent_auto_allow_read(
                                !this.settings.draft.ai.agent_auto_allow_read,
                            );
                            cx.notify();
                        }),
                    ),
                )
                .child(settings_stepper_row(
                    t("settings.ai.agent_max_steps"),
                    draft.ai.agent_max_steps.to_string(),
                    settings_action_button("-".into()).on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _, _, cx| {
                            let cur = this.settings.draft.ai.agent_max_steps;
                            this.settings.set_agent_max_steps(cur.saturating_sub(4));
                            cx.notify();
                        }),
                    ),
                    settings_action_button("+".into()).on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _, _, cx| {
                            let cur = this.settings.draft.ai.agent_max_steps;
                            this.settings.set_agent_max_steps(cur.saturating_add(4));
                            cx.notify();
                        }),
                    ),
                ))
                .when(draft.ai.agent_enabled, |el| {
                    let rules = self
                        .workspace
                        .as_ref()
                        .map(|ws| crate::agent_permissions::load_for_workspace(&ws.id.0))
                        .unwrap_or_default();
                    el.child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(div().text_xs().child(t("settings.ai.agent_permissions")))
                            .children(if rules.is_empty() {
                                vec![div()
                                    .text_xs()
                                    .child(t("settings.ai.agent_permissions_empty"))
                                    .into_any_element()]
                            } else {
                                rules
                                    .iter()
                                    .map(|(perm, pat)| {
                                        div()
                                            .text_xs()
                                            .child(format!("{perm} · {pat}"))
                                            .into_any_element()
                                    })
                                    .collect()
                            })
                            .child(
                                settings_action_button(t("settings.ai.agent_permissions_clear"))
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|this, _, _, cx| {
                                            this.clear_agent_permissions(cx);
                                        }),
                                    ),
                            ),
                    )
                }),
        ) {
            sections.push(Some(section));
        }
        if let Some(section) =
            optional_section(
                filter,
                t("settings.section.style"),
                &["tone", "style", "banned", "language", "response"],
                None,
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(settings_field_row(
                        t("settings.ai.response_language"),
                        settings_segmented_row()
                            .child(
                                settings_segmented_item(
                                    t("settings.ai.response_language.auto"),
                                    draft.ai.response_language == "auto" || draft.ai.response_language.is_empty(),
                                )
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(|this, _, _, cx| {
                                        this.settings.draft.ai.response_language = "auto".into();
                                        this.settings.original.ai.response_language = "auto".into();
                                        let _ = this.settings.persist_draft_now();
                                        cx.notify();
                                    }),
                                ),
                            )
                            .child(
                                settings_segmented_item(
                                    t("settings.ai.response_language.ui"),
                                    draft.ai.response_language == "ui",
                                )
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(|this, _, _, cx| {
                                        this.settings.draft.ai.response_language = "ui".into();
                                        this.settings.original.ai.response_language = "ui".into();
                                        let _ = this.settings.persist_draft_now();
                                        cx.notify();
                                    }),
                                ),
                            )
                            .child(
                                settings_segmented_item(
                                    t("settings.ai.response_language.zh"),
                                    draft.ai.response_language == "zh",
                                )
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(|this, _, _, cx| {
                                        this.settings.draft.ai.response_language = "zh".into();
                                        this.settings.original.ai.response_language = "zh".into();
                                        let _ = this.settings.persist_draft_now();
                                        cx.notify();
                                    }),
                                ),
                            )
                            .child(
                                settings_segmented_item(
                                    t("settings.ai.response_language.en"),
                                    draft.ai.response_language == "en",
                                )
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(|this, _, _, cx| {
                                        this.settings.draft.ai.response_language = "en".into();
                                        this.settings.original.ai.response_language = "en".into();
                                        let _ = this.settings.persist_draft_now();
                                        cx.notify();
                                    }),
                                ),
                            ),
                    ))
                    .child(self.settings_text_field(
                        t("settings.ai.tone"),
                        self.settings_form.tone.clone(),
                    ))
                    .child(self.settings_text_field(
                        t("settings.ai.banned.prompt"),
                        self.settings_form.banned.clone(),
                    )),
            )
        {
            sections.push(Some(section));
        }
        if uses_local {
            if let Some(section) = optional_section(
                filter,
                t("settings.ai.local"),
                &["ollama", "local", "model", "url"],
                None,
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(self.settings_text_field(
                        t("settings.ai.local.url"),
                        self.settings_form.local_url.clone(),
                    ))
                    .child(self.settings_text_field(
                        t("settings.ai.local.model"),
                        self.settings_form.local_model.clone(),
                    )),
            ) {
                sections.push(Some(section));
            }
        }
        page_sections(sections)
    }

    fn settings_workspace_page(
        &self,
        draft: &UserSettings,
        has_workspace: bool,
        filter: &str,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        if !has_workspace {
            return settings_page_from_sections(vec![div()
                .text_sm()
                .child(t("workspace.none_open"))]);
        }
        page_sections(vec![optional_section(
            filter,
            t("settings.category.workspace"),
            &["workspace", "glossary", "task", "theme"],
            Some(t("settings.workspace.side_effect_hint")),
            div()
                .flex()
                .flex_col()
                .gap_1()
                .child(settings_action_button(t("task.edit")).on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _, window, cx| {
                        this.edit_task(&EditTask, window, cx);
                    }),
                ))
                .child(
                    settings_action_button(t("settings.glossary.edit")).on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _, window, cx| {
                            this.edit_glossary(window, cx);
                        }),
                    ),
                )
                .child(
                    settings_toggle_option(
                        t("settings.workspace.theme_override"),
                        draft.use_workspace_theme,
                    )
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _, _, cx| {
                            this.settings
                                .set_use_workspace_theme(!this.settings.draft.use_workspace_theme);
                            cx.notify();
                        }),
                    ),
                )
                .child(div().text_xs().child(t("settings.workspace.ignore_hint"))),
        )])
    }

    fn keymap_group_sections(
        _filter: &str,
        entries: &[crate::keymap::KeymapEntry],
    ) -> Vec<gpui::Div> {
        const GROUPS: &[&str] = &[
            "command.group.file",
            "command.group.workspace",
            "command.group.edit",
            "command.group.view",
            "command.group.editor",
            "command.group.export",
            "command.group.advanced",
            "command.group.ai",
        ];
        GROUPS
            .iter()
            .filter_map(|group| {
                let rows: Vec<_> = entries.iter().filter(|e| e.group == *group).collect();
                if rows.is_empty() {
                    return None;
                }
                let title = t(group);
                Some(settings_section(
                    title,
                    None,
                    div().flex().flex_col().gap(px(1.)).children(
                        rows.into_iter()
                            .map(|e| settings_keymap_row(e.label.clone(), e.shortcut.clone())),
                    ),
                ))
            })
            .collect()
    }

    fn settings_shortcuts_page(
        &self,
        draft: &UserSettings,
        filter: &str,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let preset = KeymapPreset::parse(&draft.keymap);
        let catalog = binding_catalog(preset);
        let group_sections = Self::keymap_group_sections("", &catalog);
        page_sections(vec![
            optional_section(
                filter,
                t("settings.keymap"),
                &["modern", "classic", "preset", "keymap"],
                Some(t("settings.keymap.hint")),
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        settings_radio_option(
                            t("settings.keymap.modern"),
                            draft.keymap == "modern",
                        )
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, _, _, cx| {
                                this.settings.set_keymap("modern");
                                cx.notify();
                            }),
                        ),
                    )
                    .child(
                        settings_radio_option(
                            t("settings.keymap.classic"),
                            draft.keymap == "classic",
                        )
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, _, _, cx| {
                                this.settings.set_keymap("classic");
                                cx.notify();
                            }),
                        ),
                    ),
            ),
            optional_section(
                filter,
                t("settings.section.keymap_list"),
                &["shortcut", "keybinding", "ctrl"],
                Some(t("settings.shortcuts.hint")),
                div()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .child(
                        div()
                            .text_xs()
                            .text_color(crate::ui::style::muted_fg())
                            .mb_2()
                            .child(photonix_i18n::format_shortcuts_hint()),
                    )
                    .children(group_sections),
            ),
        ])
    }

    fn settings_advanced_page(
        &self,
        draft: &UserSettings,
        plugin_names: &[String],
        filter: &str,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        page_sections(vec![
            optional_section(
                filter,
                t("settings.logging"),
                &["log", "debug", "error", "verbose"],
                None,
                settings_radio_group(vec![
                    settings_radio_option(
                        t("settings.logging.minimal"),
                        draft.logging_level == "error",
                    )
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _, _, cx| {
                            this.settings.set_logging_preset("minimal");
                            cx.notify();
                        }),
                    ),
                    settings_radio_option(
                        t("settings.logging.standard"),
                        draft.logging_level == "info" || draft.logging_level == "warn",
                    )
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _, _, cx| {
                            this.settings.set_logging_preset("standard");
                            cx.notify();
                        }),
                    ),
                    settings_radio_option(
                        t("settings.logging.verbose"),
                        draft.logging_level == "debug",
                    )
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _, _, cx| {
                            this.settings.set_logging_preset("verbose");
                            cx.notify();
                        }),
                    ),
                ]),
            ),
            if crate::host::app_host().default_telemetry_dsn().is_some() {
                optional_section(
                    filter,
                    t("settings.telemetry"),
                    &["telemetry", "crash", "sentry", "error", "report"],
                    Some(t("settings.telemetry.hint")),
                    settings_radio_group(vec![
                        settings_radio_option(
                            t("settings.telemetry.enabled"),
                            draft.telemetry_enabled,
                        )
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, _, _, cx| {
                                this.settings.set_telemetry_enabled(true);
                                cx.notify();
                            }),
                        ),
                        settings_radio_option(
                            t("settings.telemetry.disabled"),
                            !draft.telemetry_enabled,
                        )
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, _, _, cx| {
                                this.settings.set_telemetry_enabled(false);
                                cx.notify();
                            }),
                        ),
                    ]),
                )
            } else {
                None
            },
            optional_section(
                filter,
                t("settings.pdf"),
                &["pdf", "render", "dpi", "resolution"],
                Some(t("settings.pdf.hint")),
                div()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .child(
                        settings_radio_group(vec![
                            settings_radio_option(
                                t("settings.pdf.dpi_144"),
                                draft.pdf.render_dpi <= 144,
                            )
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _, _, cx| {
                                    this.settings.set_pdf_render_dpi(144);
                                    cx.notify();
                                }),
                            ),
                            settings_radio_option(
                                t("settings.pdf.dpi_216"),
                                draft.pdf.render_dpi > 144 && draft.pdf.render_dpi <= 216,
                            )
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _, _, cx| {
                                    this.settings.set_pdf_render_dpi(216);
                                    cx.notify();
                                }),
                            ),
                            settings_radio_option(
                                t("settings.pdf.dpi_288"),
                                draft.pdf.render_dpi > 216,
                            )
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _, _, cx| {
                                    this.settings.set_pdf_render_dpi(288);
                                    cx.notify();
                                }),
                            ),
                        ])
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(
                                settings_radio_option(
                                    t("settings.pdf.extract_for_ai"),
                                    draft.pdf.extract_for_ai,
                                )
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(|this, _, _, cx| {
                                        let current = this.settings.draft.pdf.extract_for_ai;
                                        this.settings.set_pdf_extract_for_ai(!current);
                                        cx.notify();
                                    }),
                                ),
                            )
                    ),
            ),
            optional_section(
                filter,
                t("settings.update"),
                &["update", "upgrade", "release"],
                None,
                {
                    let updater_disabled = !crate::host::app_host().updater_enabled();
                    let managed = photonix_update::detect_flavor()
                        == photonix_update::InstallFlavor::Managed
                        || updater_disabled;
                    let managed_text = if updater_disabled {
                        t("settings.update.oss_disabled_hint")
                    } else {
                        photonix_update::managed_explanation()
                            .unwrap_or_else(|| t("settings.update.managed_hint"))
                    };
                    let channel = draft.update_channel.clone();
                    div()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .when(managed, |el| {
                            el.child(settings_value_row(
                                t("settings.update.channel"),
                                channel.to_string(),
                            ))
                            .child(
                                div()
                                    .text_sm()
                                    .text_color(crate::color_util::theme_token("fg.muted"))
                                    .child(managed_text),
                            )
                        })
                        .when(!managed, |el| {
                            let is_beta = draft.update_channel == "beta";
                            el.child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap_1()
                                    .child(settings_radio_group(vec![
                                        settings_radio_option(
                                            t("settings.update.channel_stable"),
                                            !is_beta,
                                        )
                                        .on_mouse_down(
                                            MouseButton::Left,
                                            cx.listener(|this, _, _, cx| {
                                                this.settings.set_update_channel("stable");
                                                cx.notify();
                                            }),
                                        ),
                                        settings_radio_option(
                                            t("settings.update.channel_beta"),
                                            is_beta,
                                        )
                                        .on_mouse_down(
                                            MouseButton::Left,
                                            cx.listener(|this, _, _, cx| {
                                                this.settings.set_update_channel("beta");
                                                cx.notify();
                                            }),
                                        ),
                                    ])),
                            )
                            .child(settings_radio_group(vec![
                                settings_radio_option(
                                    t("settings.update.auto_on"),
                                    draft.auto_update,
                                )
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(|this, _, _, cx| {
                                        this.settings.set_auto_update(true);
                                        cx.notify();
                                    }),
                                ),
                                settings_radio_option(
                                    t("settings.update.auto_off"),
                                    !draft.auto_update,
                                )
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(|this, _, _, cx| {
                                        this.settings.set_auto_update(false);
                                        cx.notify();
                                    }),
                                ),
                            ]))
                        })
                },
            ),
            optional_section(
                filter,
                t("settings.section.tools"),
                &["export", "logs", "grammar"],
                None,
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        settings_action_button(t("command.logs.export")).on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, _, window, cx| {
                                this.export_logs(&ExportLogs, window, cx);
                            }),
                        ),
                    )
                    .child(
                        settings_action_button(t("command.grammar.install")).on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, _, window, cx| {
                                this.install_grammar_pack(window, cx);
                            }),
                        ),
                    ),
            ),
            optional_section(
                filter,
                t("settings.plugins"),
                &["plugin", "extension"],
                None,
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .children(if plugin_names.is_empty() {
                        vec![div()
                            .text_xs()
                            .child(t("settings.plugins.empty"))
                            .into_any_element()]
                    } else {
                        plugin_names
                            .iter()
                            .map(|name| div().text_xs().child(name.clone()).into_any_element())
                            .collect()
                    }),
            ),
        ])
    }
}
