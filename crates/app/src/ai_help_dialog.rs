//! AI usage help popover card and Chat panel header trigger button.
//!
//! Renders concise, documentation-style Markdown guidance for LLM features.

use gpui::{
    div, px, App, InteractiveElement, IntoElement, MouseButton, MouseDownEvent,
    ParentElement, Styled, Window,
};
use photonix_i18n::Locale;

use crate::chrome::panel_close_button;
use crate::color_util::theme_token;
use crate::icons::{icon_sized, IconName};
use crate::markdown::{render_markdown, MarkdownStyle};

pub fn get_ai_help_markdown(locale: Locale) -> &'static str {
    match locale {
        Locale::ZhCn => "\
- **Ctrl+K** 光标处或选中内容按 Ctrl+K，输入指令定向修改或就地生成 (Tab 采纳，Esc 取消)
- **Ctrl+Space** 光标停顿处按 Ctrl+Space，结合上下文智能预测续写 (Tab 采纳，Esc 忽略)
- **右键菜单** 选中文本后右键选择【AI修改】，原地对比红绿 Diff (浮动栏应用/放弃)
- **Chat 面板** 首页快捷任务一键执行（全文分析/扩充/总结/新建文件）；输入 @ 引用工作区文件",
        Locale::ZhTw => "\
- **Ctrl+K** 游標處或選取內容按 Ctrl+K，輸入指令定向修改或就地生成 (Tab 採納，Esc 取消)
- **Ctrl+Space** 游標停頓處按 Ctrl+Space，結合上下文智能預測續寫 (Tab 採納，Esc 忽略)
- **右鍵選單** 選取文字後右鍵選擇【AI修改】，原地呈現紅綠 Diff (浮動列套用/放棄)
- **Chat 面板** 首頁快捷任務一鍵執行（全文分析/擴充/總結/新建檔案）；輸入 @ 引用工作區檔案",
        _ => "\
- **Ctrl+K** Press Ctrl+K at cursor or selection to edit or generate with AI prompt (Tab accept, Esc cancel)
- **Ctrl+Space** Press Ctrl+Space at cursor to auto-predict and complete from context (Tab insert, Esc ignore)
- **Right-Click** Select text and right-click 'AI Rewrite' for side-by-side Diff preview (Apply/Reject)
- **Chat Panel** One-click tasks (Full analysis, Expand, Summarize, Create file); type @ to attach files",
    }
}

/// Compact, floating Markdown documentation card rendered inside the Chat / LLM panel.
/// Pinned to the top-right below the header, styled as a pure white floating doc window with no scrollbar.
pub fn render_chat_ai_help_popover(
    locale: Locale,
    top_px: f32,
    on_close: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    let md = get_ai_help_markdown(locale);
    let title = match locale {
        Locale::ZhCn | Locale::ZhTw => "AI 使用指南",
        _ => "AI Quick Guide",
    };

    div()
        .absolute()
        .top(px(top_px))
        .right(px(8.0))
        .w(px(350.0))
        .max_w(px(360.0))
        .flex()
        .flex_col()
        .occlude()
        .on_mouse_down(MouseButton::Left, |_, _, cx| {
            cx.stop_propagation();
        })
        .bg(theme_token("surface.canvas"))
        .border_1()
        .border_color(theme_token("border.default"))
        .rounded_lg()
        .shadow_xl()
        .child(
            // Header: Title + Close Icon
            div()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .px_3()
                .py_2()
                .border_b_1()
                .border_color(theme_token("border.subtle"))
                .bg(theme_token("surface.canvas"))
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap_1p5()
                        .child(icon_sized(
                            IconName::Sparkles,
                            crate::ui::metrics::icon_sm(),
                            theme_token("accent.primary"),
                        ))
                        .child(
                            div()
                                .text_xs()
                                .font_weight(gpui::FontWeight::BOLD)
                                .text_color(theme_token("text.primary"))
                                .child(title),
                        ),
                )
                .child(
                    panel_close_button()
                        .on_mouse_down(MouseButton::Left, on_close),
                ),
        )
        .child(
            // Markdown Documentation Content (Pure docs, no action buttons, NO scrollbar!)
            div()
                .px_3()
                .py_2p5()
                .child(render_markdown(md, &MarkdownStyle::chat_compact())),
        )
}
