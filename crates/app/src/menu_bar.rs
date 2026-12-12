//! Top menu bar (4 menus).

use gpui::{px, FontWeight, TextRun, Window};

use photonix_i18n::{t, t_or};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MenuId {
    File,
    Edit,
    View,
    Help,
}

impl MenuId {
    pub fn label_key(self) -> &'static str {
        match self {
            Self::File => "menu.file",
            Self::Edit => "menu.edit",
            Self::View => "menu.view",
            Self::Help => "menu.help",
        }
    }

    pub fn all() -> &'static [MenuId] {
        &[MenuId::File, MenuId::Edit, MenuId::View, MenuId::Help]
    }
}

/// Horizontal padding inside each `menu_top_item` (`space_md` × 2).
pub fn menu_top_item_pad_x() -> f32 {
    crate::ui::metrics::metrics().space_md * 2.
}

/// Gap between menu buttons in the titlebar row.
pub fn menu_top_item_gap_px() -> f32 {
    crate::ui::metrics::metrics().space_xs
}

/// Left edge of the menu row (pad + app icon + pad).
pub fn menu_bar_row_left_px() -> f32 {
    let m = crate::ui::metrics::metrics();
    m.space_sm + m.toolbar_btn * 0.78 + m.space_sm
}

/// Menu overlay height — matches merged titlebar/toolbar row.
pub fn menu_bar_height_px() -> f32 {
    crate::ui::metrics::menu_bar_height()
}

/// Measure a top-level menu button width using the live text system.
pub fn measure_menu_top_item_width(label: &str, window: &Window) -> f32 {
    let font_size = px(crate::ui::metrics::ui_font_size());
    let mut font = window.text_style().font();
    font.family = crate::ui::style::ui_font_family();
    font.weight = FontWeight::NORMAL;
    let color = crate::color_util::theme_token("fg.primary");
    let len = label.len().max(1);
    let text = label.to_string();
    let shaped = window.text_system().shape_line(
        text.into(),
        font_size,
        &[TextRun {
            len,
            font,
            color,
            background_color: None,
            underline: None,
            strikethrough: None,
        }],
        None,
    );
    menu_top_item_pad_x() + f32::from(shaped.width).max(28.)
}

/// Estimate top-level menu button width (unit tests only).
#[cfg(test)]
pub fn menu_top_item_estimated_width(label: &str) -> f32 {
    let char_w = crate::ui::metrics::ui_font_size() * 0.58;
    let units: f32 = label
        .chars()
        .map(|c| if c.is_ascii() { 1.0 } else { 2.0 })
        .sum();
    menu_top_item_pad_x() + (units * char_w).max(28.)
}

/// Total width occupied by all top-level menu labels (measured).
pub fn menu_bar_row_width(window: &Window) -> f32 {
    let labels: Vec<String> = MenuId::all().iter().map(|id| t(id.label_key())).collect();
    row_width_for_labels_measured(
        window,
        &labels.iter().map(|s| s.as_str()).collect::<Vec<_>>(),
    )
}

/// Total width occupied by all top-level menu labels (estimated, unit tests only).
#[cfg(test)]
pub fn menu_bar_row_width_px() -> f32 {
    let labels: Vec<String> = MenuId::all().iter().map(|id| t(id.label_key())).collect();
    row_width_for_labels_estimated(&labels.iter().map(|s| s.as_str()).collect::<Vec<_>>())
}

fn row_width_for_labels_measured(window: &Window, labels: &[&str]) -> f32 {
    if labels.is_empty() {
        return 0.;
    }
    let mut width = 0.;
    for (idx, label) in labels.iter().enumerate() {
        width += measure_menu_top_item_width(label, window);
        if idx + 1 < labels.len() {
            width += menu_top_item_gap_px();
        }
    }
    width
}

#[cfg(test)]
fn row_width_for_labels_estimated(labels: &[&str]) -> f32 {
    if labels.is_empty() {
        return 0.;
    }
    let mut width = 0.;
    for (idx, label) in labels.iter().enumerate() {
        width += menu_top_item_estimated_width(label);
        if idx + 1 < labels.len() {
            width += menu_top_item_gap_px();
        }
    }
    width
}

/// Cumulative left offset for a dropdown aligned under its top-level menu label (measured).
pub fn dropdown_left_px_for_labels(window: &Window, labels: &[&str], target_index: usize) -> f32 {
    let mut left = menu_bar_row_left_px();
    for (idx, label) in labels.iter().enumerate() {
        if idx == target_index {
            return left;
        }
        left += measure_menu_top_item_width(label, window) + menu_top_item_gap_px();
    }
    left
}

/// Cumulative left offset (estimated, unit tests only).
#[cfg(test)]
pub fn dropdown_left_px_for_labels_estimated(labels: &[&str], target_index: usize) -> f32 {
    let mut left = menu_bar_row_left_px();
    for (idx, label) in labels.iter().enumerate() {
        if idx == target_index {
            return left;
        }
        left += menu_top_item_estimated_width(label) + menu_top_item_gap_px();
    }
    left
}

#[derive(Debug, Clone)]
pub struct MenuAction {
    pub label: String,
    pub action_id: &'static str,
}

#[derive(Debug, Clone)]
pub enum MenuRow {
    Item(MenuAction),
    Separator,
}

pub fn menu_rows(menu: MenuId) -> Vec<MenuRow> {
    match menu {
        MenuId::File => vec![
            item("command.file.new", "file.new"),
            item("command.file.open", "file.open"),
            item("command.file.open_folder", "file.open_folder"),
            item("command.file.save", "file.save"),
            item("command.file.save_as", "file.save_as"),
            item("command.file.save_all", "file.save_all"),
            MenuRow::Separator,
            item("command.file.close_tab", "file.close_tab"),
            item("command.recent.files", "recent.files"),
        ],
        MenuId::Edit => vec![
            item("action.undo", "edit.undo"),
            item("action.redo", "edit.redo"),
            MenuRow::Separator,
            item("action.cut", "edit.cut"),
            item("action.copy", "edit.copy"),
            item("action.paste", "edit.paste"),
            item("command.editor.select_all", "edit.select_all"),
            MenuRow::Separator,
            item("command.find.toggle", "find.toggle"),
            item("search.tab.replace", "find.replace"),
            item("search.tab.project", "find.project"),
            item("search.tab.mark", "find.mark"),
            item("command.goto_line", "goto.line"),
            item("command.bookmark.next", "bookmark.next"),
        ],
        MenuId::View => vec![
            item("sidebar.tab.files", "view.sidebar.files"),
            item("sidebar.tab.tasks", "view.sidebar.tasks"),
            item("sidebar.tab.outline", "view.sidebar.outline"),
            item("sidebar.tab.preview", "view.sidebar.preview"),
            item("sidebar.tab.chat", "view.sidebar.chat"),
            MenuRow::Separator,
            item("command.split.toggle", "split.toggle"),
            item("command.sync_scroll", "sync_scroll.toggle"),
            item("command.focus.toggle", "focus.toggle"),
            item("command.view.whitespace", "view.whitespace"),
            item("command.view.indent", "view.indent"),
            item("chat.toggle", "chat.toggle"),
        ],
        MenuId::Help => {
            let mut rows = vec![
                item("command.palette", "command.palette"),
                item("command.settings.open", "settings.open"),
            ];
            if crate::host::app_host().has_account_ui() {
                rows.push(MenuRow::Item(MenuAction {
                    label: t_or("account.menu", "Account"),
                    action_id: "account.open",
                }));
            }
            rows.extend([
                MenuRow::Separator,
                item("command.check_updates", "check.updates"),
                item("menu.about", "about"),
            ]);
            rows
        }
    }
}

fn item(key: &str, id: &'static str) -> MenuRow {
    MenuRow::Item(MenuAction {
        label: t(key),
        action_id: id,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn menu_rows_include_separators() {
        let file = menu_rows(MenuId::File);
        assert!(file.iter().any(|row| matches!(row, MenuRow::Separator)));
    }

    #[test]
    fn menu_bar_row_width_matches_label_sum() {
        let labels: Vec<String> = MenuId::all().iter().map(|id| t(id.label_key())).collect();
        let refs: Vec<&str> = labels.iter().map(|s| s.as_str()).collect();
        let manual = row_width_for_labels_estimated(&refs);
        assert!((menu_bar_row_width_px() - manual).abs() < 0.01);
    }

    #[test]
    fn dropdown_left_increases_with_index() {
        let labels: Vec<String> = MenuId::all().iter().map(|id| t(id.label_key())).collect();
        let refs: Vec<&str> = labels.iter().map(|s| s.as_str()).collect();
        let left0 = dropdown_left_px_for_labels_estimated(&refs, 0);
        let left1 = dropdown_left_px_for_labels_estimated(&refs, 1);
        let left2 = dropdown_left_px_for_labels_estimated(&refs, 2);
        assert!(left1 > left0);
        assert!(left2 > left1);
        assert!((left0 - menu_bar_row_left_px()).abs() < 0.01);
    }

    #[test]
    fn menu_metrics_drive_pad_and_row_left() {
        let m = crate::ui::metrics::metrics();
        assert!((menu_top_item_pad_x() - m.space_md * 2.).abs() < 0.01);
        assert!((menu_top_item_gap_px() - m.space_xs).abs() < 0.01);
        let expected_left = m.space_sm + m.toolbar_btn * 0.78 + m.space_sm;
        assert!((menu_bar_row_left_px() - expected_left).abs() < 0.01);
    }
}
