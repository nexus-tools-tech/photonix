//! Application-level host & optional commercial UI bridge registration.
//!
//! By default, open-source builds run with [`OssHost`] and no UI bridge.
//! Official / commercial binaries invoke [`photonix_app::run_with_host`] to
//! attach cloud account, credits, checkout, and activation UI overlays.

use std::sync::{Arc, OnceLock};

use gpui::Context;
pub use photonix_host_api::{
    FeatureVerdict, HostChatModel, HostCreditsChip, HostExtension, OssHost,
};

use crate::root::RootView;

/// Optional GPUI UI bridge implemented by external commercial edition overlays.
pub trait AppHostUiBridge: Send + Sync + 'static {
    fn on_root_init(&self, view: &mut RootView, cx: &mut Context<RootView>);
    fn on_deeplink(&self, view: &mut RootView, url: &str, cx: &mut Context<RootView>);
    fn on_login(&self, view: &mut RootView, cx: &mut Context<RootView>);
    fn on_logout(&self, view: &mut RootView, cx: &mut Context<RootView>);
    fn on_open_account_settings(&self, view: &mut RootView, cx: &mut Context<RootView>);
    fn on_open_credits(&self, view: &mut RootView);
    fn on_open_purchase(&self, view: &mut RootView, feature_id: &str, cx: &mut Context<RootView>);
    fn on_license_pending(&self, view: &mut RootView, cx: &mut Context<RootView>);
    fn render_reminder_banner(&self, view: &RootView) -> Option<gpui::Div>;
    fn render_activation_guard(
        &self,
        view: &RootView,
        cx: &mut Context<RootView>,
    ) -> Option<gpui::Div>;
    fn render_purchase_prompt(
        &self,
        view: &RootView,
        cx: &mut Context<RootView>,
    ) -> Option<gpui::Div>;
    fn render_account_menu(
        &self,
        view: &RootView,
        anchor_x: f32,
        cx: &mut Context<RootView>,
    ) -> Option<gpui::Div>;
    fn render_settings_account_page(
        &self,
        view: &RootView,
        filter: &str,
        cx: &mut Context<RootView>,
    ) -> gpui::Div;
    fn settings_nav_card(&self, _view: &RootView) -> Option<(String, String)> {
        None
    }
}

static HOST_EXTENSION: OnceLock<Arc<dyn HostExtension>> = OnceLock::new();
static HOST_UI_BRIDGE: OnceLock<Arc<dyn AppHostUiBridge>> = OnceLock::new();

pub fn set_app_host(host: Arc<dyn HostExtension>) {
    let _ = HOST_EXTENSION.set(host);
}

pub fn set_app_ui_bridge(bridge: Arc<dyn AppHostUiBridge>) {
    let _ = HOST_UI_BRIDGE.set(bridge);
}

pub fn app_host() -> Arc<dyn HostExtension> {
    HOST_EXTENSION
        .get()
        .cloned()
        .unwrap_or_else(|| Arc::new(OssHost))
}

pub fn app_ui_bridge() -> Option<Arc<dyn AppHostUiBridge>> {
    HOST_UI_BRIDGE.get().cloned()
}
