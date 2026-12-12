//! Embedded static assets (Lucide SVG icons).

use std::borrow::Cow;
use std::sync::OnceLock;

use anyhow::Result;
use gpui::{AssetSource, SharedString};
use rust_embed::RustEmbed;

#[derive(RustEmbed)]
#[folder = "assets/"]
struct EmbeddedAssets;

pub struct AppAssetSource;

fn all_asset_paths() -> &'static [SharedString] {
    static PATHS: OnceLock<Vec<SharedString>> = OnceLock::new();
    PATHS.get_or_init(|| EmbeddedAssets::iter().map(SharedString::from).collect())
}

impl AssetSource for AppAssetSource {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        Ok(EmbeddedAssets::get(path).map(|file| file.data))
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        Ok(all_asset_paths()
            .iter()
            .filter(|entry| entry.starts_with(path))
            .cloned()
            .collect())
    }
}
