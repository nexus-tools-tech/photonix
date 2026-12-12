//! Search UI module: dialog, results panel, controller.

mod controller;
mod dialog;
mod history;
mod results_panel;
mod state;
mod widgets;

pub use controller::{JumpTarget, SearchController};
pub use dialog::search_dialog;
pub use history::SearchHistory;
pub use results_panel::search_results_panel;
pub use state::{search_dialog_height, search_dialog_width, SearchTab};
