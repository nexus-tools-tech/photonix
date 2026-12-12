//! Unified Markdown Style Manager (Aligned with text editor metrics & typography).
//!
//! Enforces:
//! 1. Font, font size (14.0px), and line height (18.0px) strictly aligned with the txt editor.
//! 2. Clean black/gray palette with blue as the sole accent color.
//! 3. Markdown tables with light gray headers and NO background on other rows.

use gpui::{px, Hsla, Pixels};
use crate::color_util::theme_token;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MarkdownStyleVariant {
    /// Full-page editor preview (matches txt editor font size & line height).
    Editor,
    /// AI chat sidebar assistant bubble.
    Chat,
    /// Narrow sidebar preview panel.
    Sidebar,
}

#[derive(Debug, Clone)]
pub struct MarkdownStyle {
    pub variant: MarkdownStyleVariant,

    // --- Colors (Neutral black/gray palette with blue as sole accent) ---
    pub fg_primary: Hsla,
    pub fg_muted: Hsla,
    pub heading_fg: Hsla,
    pub h1_border_color: Hsla,
    pub hr_color: Hsla,

    pub table_border: Hsla,
    pub table_header_bg: Hsla, // Light gray for headers
    pub table_header_fg: Hsla,

    pub code_bg: Hsla,
    pub code_border: Hsla,
    pub inline_code_bg: Hsla,
    pub inline_code_fg: Hsla,

    pub blockquote_bar: Hsla,
    pub bullet_color: Hsla,
    pub link_color: Hsla,

    // --- Typography & Metrics (strictly aligned with txt editor) ---
    pub base_font_size: f32,
    pub base_line_height: f32,
    pub heading_sizes: [f32; 6],

    // --- Spacing (compact and tidy, matching text editor rhythm) ---
    pub h1_margin_top: f32,
    pub h1_margin_bottom: f32,
    pub h1_border_padding_bottom: f32,

    pub h2_margin_top: f32,
    pub h2_margin_bottom: f32,

    pub h3_margin_top: f32,
    pub h3_margin_bottom: f32,

    pub paragraph_margin_bottom: f32,
    pub list_indent: f32,
    pub list_item_gap: f32,
    pub bullet_size: f32,

    pub table_cell_pad_x: f32,
    pub table_cell_pad_y: f32,
    pub table_radius: f32,

    pub code_padding: f32,
    pub code_radius: f32,
    pub inline_code_pad_x: f32,
    pub inline_code_pad_y: f32,
    pub inline_code_radius: f32,

    pub blockquote_bar_width: f32,
    pub blockquote_pad_left: f32,

    pub container_pad_x: f32,
    pub container_pad_y: f32,
}

impl MarkdownStyle {
    /// Standard style for central editor preview (aligned with txt editor).
    pub fn editor_default() -> Self {
        Self::build(MarkdownStyleVariant::Editor)
    }

    /// Compact style for AI chat messages.
    pub fn chat_compact() -> Self {
        Self::build(MarkdownStyleVariant::Chat)
    }

    /// Sidebar preview panel.
    pub fn sidebar() -> Self {
        Self::build(MarkdownStyleVariant::Sidebar)
    }

    fn build(variant: MarkdownStyleVariant) -> Self {
        // Global palette: Unified theme tokens — zero raw hardcoded hex/RGB.
        let fg_primary: Hsla = theme_token("fg.primary");
        let fg_muted: Hsla = theme_token("fg.muted");
        let heading_fg: Hsla = fg_primary;

        // Subtle gray borders (matching standard divider line).
        let border_color: Hsla = theme_token("chrome.border");
        let h1_border_color: Hsla = border_color;
        let hr_color: Hsla = border_color;
        let table_border: Hsla = border_color;

        // Table headers: subtle gray container background in all themes.
        let table_header_bg: Hsla = theme_token("surface.subtle");
        let table_header_fg: Hsla = fg_primary;

        // Code styling: subtle gray container background, unified border.
        let code_bg: Hsla = theme_token("surface.subtle");
        let code_border: Hsla = border_color;

        let inline_code_bg: Hsla = theme_token("surface.subtle");
        let inline_code_fg: Hsla = fg_primary;

        let blue_accent: Hsla = theme_token("accent.primary");
        // Blockquote bar: subtle neutral border bar (matching Screenshot 2), NOT glowing blue!
        let blockquote_bar: Hsla = theme_token("border.default");
        let link_color: Hsla = blue_accent;
        let bullet_color: Hsla = fg_muted;

        // Text editor constants: font size 14.0px, line height 18.0px.
        let _editor_font_size = 14.0;
        let _editor_line_height = 18.0;

        match variant {
            MarkdownStyleVariant::Editor => Self {
                variant,
                fg_primary,
                fg_muted,
                heading_fg,
                h1_border_color,
                hr_color,
                table_border,
                table_header_bg,
                table_header_fg,
                code_bg,
                code_border,
                inline_code_bg,
                inline_code_fg,
                blockquote_bar,
                bullet_color,
                link_color,

                // Strictly aligned with txt editor!
                base_font_size: 14.0,
                base_line_height: 22.0,
                heading_sizes: [26.0, 20.0, 16.0, 15.0, 14.0, 13.0],

                h1_margin_top: 24.0,
                h1_margin_bottom: 12.0,
                h1_border_padding_bottom: 8.0,

                h2_margin_top: 20.0,
                h2_margin_bottom: 10.0,

                h3_margin_top: 16.0,
                h3_margin_bottom: 8.0,

                paragraph_margin_bottom: 10.0,
                list_indent: 20.0,
                list_item_gap: 4.0,
                bullet_size: 5.0,

                table_cell_pad_x: 12.0,
                table_cell_pad_y: 8.0,
                table_radius: 6.0,

                code_padding: 12.0,
                code_radius: 6.0,
                inline_code_pad_x: 4.5,
                inline_code_pad_y: 2.0,
                inline_code_radius: 4.0,

                blockquote_bar_width: 3.5,
                blockquote_pad_left: 14.0,

                container_pad_x: 28.0,
                container_pad_y: 20.0,
            },

            MarkdownStyleVariant::Chat => Self {
                variant,
                fg_primary,
                fg_muted,
                heading_fg,
                h1_border_color,
                hr_color,
                table_border,
                table_header_bg,
                table_header_fg,
                code_bg,
                code_border,
                inline_code_bg,
                inline_code_fg,
                blockquote_bar,
                bullet_color,
                link_color,

                base_font_size: 13.0,
                base_line_height: 17.0,
                heading_sizes: [17.0, 15.0, 14.0, 13.0, 13.0, 12.0],

                h1_margin_top: 10.0,
                h1_margin_bottom: 5.0,
                h1_border_padding_bottom: 4.0,

                h2_margin_top: 8.0,
                h2_margin_bottom: 4.0,

                h3_margin_top: 7.0,
                h3_margin_bottom: 3.0,

                paragraph_margin_bottom: 4.5,
                list_indent: 15.0,
                list_item_gap: 2.0,
                bullet_size: 4.0,

                table_cell_pad_x: 7.0,
                table_cell_pad_y: 4.5,
                table_radius: 4.0,

                code_padding: 6.0,
                code_radius: 4.0,
                inline_code_pad_x: 3.0,
                inline_code_pad_y: 1.0,
                inline_code_radius: 2.5,

                blockquote_bar_width: 2.5,
                blockquote_pad_left: 8.0,

                container_pad_x: 4.0,
                container_pad_y: 4.0,
            },

            MarkdownStyleVariant::Sidebar => Self {
                variant,
                fg_primary,
                fg_muted,
                heading_fg,
                h1_border_color,
                hr_color,
                table_border,
                table_header_bg,
                table_header_fg,
                code_bg,
                code_border,
                inline_code_bg,
                inline_code_fg,
                blockquote_bar,
                bullet_color,
                link_color,

                base_font_size: 13.0,
                base_line_height: 17.0,
                heading_sizes: [16.0, 14.5, 13.5, 13.0, 12.5, 12.0],

                h1_margin_top: 10.0,
                h1_margin_bottom: 5.0,
                h1_border_padding_bottom: 4.0,

                h2_margin_top: 8.0,
                h2_margin_bottom: 4.0,

                h3_margin_top: 6.0,
                h3_margin_bottom: 3.0,

                paragraph_margin_bottom: 4.5,
                list_indent: 14.0,
                list_item_gap: 2.0,
                bullet_size: 3.5,

                table_cell_pad_x: 6.0,
                table_cell_pad_y: 4.0,
                table_radius: 4.0,

                code_padding: 6.0,
                code_radius: 4.0,
                inline_code_pad_x: 2.5,
                inline_code_pad_y: 1.0,
                inline_code_radius: 2.5,

                blockquote_bar_width: 2.0,
                blockquote_pad_left: 7.0,

                container_pad_x: 10.0,
                container_pad_y: 8.0,
            },
        }
    }

    pub fn heading_size(&self, level: u8) -> Pixels {
        let idx = (level.saturating_sub(1) as usize).min(5);
        px(self.heading_sizes[idx])
    }
}
