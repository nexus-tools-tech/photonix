//! Global window refresh for theme / locale / density changes.

use gpui::Window;

/// What cached chrome must do after Theme Manager applies a new snapshot.
///
/// Product 8.1: switching appearance must dirty `.cached()` tab strip / status
/// bar / tree / chat, then either `window.refresh()` immediately or set
/// `pending_appearance_refresh` for the next RootView frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AppearanceFanout {
    /// Call [`refresh_window_appearance`] now (caller has a `Window`).
    pub refresh_window_now: bool,
    /// Set `pending_appearance_refresh` for the next RootView render.
    pub pending_window_refresh: bool,
    /// Notify and bump epoch on tab_strip / status_bar / file_tree / chat.
    pub notify_cached_chrome: bool,
    /// Notify primary (and secondary) editors so ghost text / syntax follow 8.1.
    pub notify_editors: bool,
}

impl AppearanceFanout {
    pub fn after_theme_apply(has_window: bool) -> Self {
        Self {
            refresh_window_now: has_window,
            pending_window_refresh: !has_window,
            notify_cached_chrome: true,
            notify_editors: true,
        }
    }

    pub fn next_epoch(epoch: u64) -> u64 {
        epoch.wrapping_add(1)
    }
}

/// Bypass `.cached()` chrome views after global appearance changes (plan U1.4).
pub fn refresh_window_appearance(window: &mut Window) {
    window.refresh();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fanout_without_window_sets_pending_refresh() {
        let fanout = AppearanceFanout::after_theme_apply(false);
        assert!(fanout.pending_window_refresh);
        assert!(!fanout.refresh_window_now);
        assert!(fanout.notify_cached_chrome);
        assert!(fanout.notify_editors);
    }

    #[test]
    fn fanout_with_window_refreshes_immediately() {
        let fanout = AppearanceFanout::after_theme_apply(true);
        assert!(fanout.refresh_window_now);
        assert!(!fanout.pending_window_refresh);
        assert!(fanout.notify_cached_chrome);
        assert!(fanout.notify_editors);
    }

    #[test]
    fn chrome_epoch_bumps_on_appearance() {
        assert_eq!(AppearanceFanout::next_epoch(0), 1);
        assert_eq!(AppearanceFanout::next_epoch(u64::MAX), 0);
    }
}
