//! Unified UI manager — single appearance entry point for the GPUI shell.

pub mod capture;
pub mod icons;
pub mod manager;
pub mod metrics;
pub mod refresh;
pub mod style;

pub use manager::{AppliedAppearance, UiManager};
pub use metrics::*;
pub use refresh::{refresh_window_appearance, AppearanceFanout};
pub use style::*;

/// Plugin chrome must resolve colors through this API (product 8.1).
/// Never hardcode Hsla / hex in plugin UI.
pub fn plugin_token(name: &str) -> gpui::Hsla {
    crate::color_util::theme_token(name)
}
