//! GPUI color conversion from theme tokens — lock-free read via `ArcSwap`.
//!
//! Plan Kate §3.4: hot paths resolve colors through an interned `StyleId →
//! Hsla` palette (array index) instead of hashing token names per run. The
//! string-keyed map remains for cold/chrome callers via [`theme_token`].

use std::collections::HashMap;
use std::sync::Arc;

use arc_swap::ArcSwap;
use parking_lot::RwLock;

static HSLA_CACHE: std::sync::OnceLock<ArcSwap<HashMap<String, gpui::Hsla>>> =
    std::sync::OnceLock::new();

fn hsla_cache() -> &'static ArcSwap<HashMap<String, gpui::Hsla>> {
    HSLA_CACHE.get_or_init(|| ArcSwap::from_pointee(HashMap::new()))
}

/// Interned style ids — name → dense index into [`PALETTE`].
static STYLE_IDS: std::sync::OnceLock<RwLock<HashMap<String, u32>>> = std::sync::OnceLock::new();
/// id → token name, kept so theme switches can recompute every slot.
static STYLE_NAMES: std::sync::OnceLock<RwLock<Vec<String>>> = std::sync::OnceLock::new();
/// Dense palette: O(1) array lookup on the shape/runs hot path.
static PALETTE: std::sync::OnceLock<ArcSwap<Box<[gpui::Hsla]>>> = std::sync::OnceLock::new();

fn style_ids() -> &'static RwLock<HashMap<String, u32>> {
    STYLE_IDS.get_or_init(|| RwLock::new(HashMap::new()))
}

fn style_names() -> &'static RwLock<Vec<String>> {
    STYLE_NAMES.get_or_init(|| RwLock::new(Vec::new()))
}

fn palette() -> &'static ArcSwap<Box<[gpui::Hsla]>> {
    PALETTE.get_or_init(|| ArcSwap::from_pointee(Box::new([])))
}

pub fn gpui_color(color: photonix_theme::Color) -> gpui::Hsla {
    let base: gpui::Hsla =
        gpui::rgb((color.r as u32) << 16 | (color.g as u32) << 8 | color.b as u32).into();
    if color.a == 255 {
        base
    } else {
        base.opacity(color.a as f32 / 255.0)
    }
}

/// Intern a token name and return its stable style id.
pub fn style_id(name: &str) -> u32 {
    if let Some(id) = style_ids().read().get(name) {
        return *id;
    }
    let mut ids = style_ids().write();
    if let Some(id) = ids.get(name) {
        return *id;
    }
    let id = {
        let mut names = style_names().write();
        names.push(name.to_string());
        (names.len() - 1) as u32
    };
    ids.insert(name.to_string(), id);
    // Grow the palette to cover the new slot with the current theme value.
    let mut next: Vec<gpui::Hsla> = palette().load().to_vec();
    debug_assert_eq!(next.len(), id as usize);
    next.resize(names_len(), gpui_color(photonix_theme::color(name)));
    next[id as usize] = gpui_color(photonix_theme::color(name));
    palette().store(Arc::from(next.into_boxed_slice()));
    id
}

fn names_len() -> usize {
    style_names().read().len()
}

/// Hot path: O(1) palette index — zero string hashing per call.
#[inline]
pub fn palette_color(id: u32) -> gpui::Hsla {
    crate::perf_counters::count_style_query();
    let pal = palette().load();
    pal.get(id as usize)
        .copied()
        .unwrap_or_else(|| gpui_color(photonix_theme::color("editor.fg")))
}

/// Intern + resolve in one call (still cheaper than the old cold-insert path).
pub fn style_color(name: &str) -> gpui::Hsla {
    palette_color(style_id(name))
}

/// Rebuild the full token→Hsla table when the active theme changes.
/// Also refreshes every interned palette slot.
///
/// Production callers must go through [`crate::ui::UiManager`]. Tests may
/// call this after `photonix_theme::init`.
pub(crate) fn rebuild_theme_cache() {
    let mut next = HashMap::new();
    photonix_theme::visit_tokens(|name, color| {
        next.insert(name.to_string(), gpui_color(*color));
    });
    hsla_cache().store(Arc::new(next));

    let names = style_names().read();
    let mut pal = Vec::with_capacity(names.len());
    for name in names.iter() {
        pal.push(gpui_color(photonix_theme::color(name)));
    }
    drop(names);
    palette().store(Arc::from(pal.into_boxed_slice()));
}

pub fn theme_token(name: &str) -> gpui::Hsla {
    style_color(name)
}

pub fn theme_token_alpha(name: &str, opacity: f32) -> gpui::Hsla {
    theme_token(name).opacity(opacity)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gpui_color_respects_theme_alpha() {
        photonix_theme::init(photonix_theme::ThemeId::Light).unwrap();
        rebuild_theme_cache();
        let ghost = photonix_theme::color("button.ghost.hover");
        assert_eq!(ghost.a, 0x0d);
        let hsla = gpui_color(ghost);
        assert!(
            (hsla.a - (0x0d as f32 / 255.0)).abs() < 0.01,
            "expected translucent ghost hover, got alpha {}",
            hsla.a
        );
    }
}
