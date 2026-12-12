//! Headless GPUI SLA harness: real `shape_line`, cold-start, 500MB scroll frames.
//!
//! **Requires a display or virtual framebuffer** (CI: `xvfb-run`). These helpers measure
//! `shape_line` wall time and window open — **not** compositor frame rate or input-to-pixels SLA.
//! When no window can be opened, helpers return `None` and tests should skip (not fail).

use std::sync::mpsc;
use std::time::Instant;

use gpui::{
    div, prelude::*, size, App, Application, Bounds, Context, Render, WindowBounds, WindowOptions,
};
use photonix_core::Buffer;

use crate::assets::AppAssetSource;
use crate::editor::viewport_shape_line_work;
use crate::prepare_startup;

pub struct GpuiViewportSla {
    pub cold_start_ms: u128,
    pub frames_ms: u128,
    pub shape_checksum: usize,
}

struct SlaRoot;

impl Render for SlaRoot {
    fn render(&mut self, _: &mut gpui::Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
    }
}

pub fn run_viewport_shape_sla(buf: Buffer, frame_count: usize) -> Option<GpuiViewportSla> {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let started = Instant::now();
        prepare_startup();
        let cold_start_ms = started.elapsed().as_millis();
        Application::new()
            .with_assets(AppAssetSource)
            .run(move |cx: &mut App| {
                let bounds = Bounds::centered(
                    None,
                    size(crate::ui::window_default_w(), crate::ui::window_default_h()),
                    cx,
                );
                let tx_fail = tx.clone();
                let open = cx.open_window(
                    WindowOptions {
                        window_bounds: Some(WindowBounds::Windowed(bounds)),
                        ..Default::default()
                    },
                    move |window, cx| {
                        let frames_started = Instant::now();
                        let line_cap = buf.line_count().saturating_sub(32).max(1);
                        let mut checksum = 0usize;
                        for frame in 0..frame_count {
                            let scroll = (frame * 4096) % line_cap;
                            checksum = checksum
                                .wrapping_add(viewport_shape_line_work(window, &buf, scroll, 28));
                        }
                        let _ = tx.send(Some(GpuiViewportSla {
                            cold_start_ms,
                            frames_ms: frames_started.elapsed().as_millis(),
                            shape_checksum: checksum,
                        }));
                        cx.defer(|cx| cx.quit());
                        cx.new(|_| SlaRoot)
                    },
                );
                if open.is_err() {
                    let _ = tx_fail.send(None);
                    cx.defer(|cx| cx.quit());
                }
            });
    });
    rx.recv().ok().flatten()
}

pub fn measure_gpui_cold_start_ms() -> Option<u128> {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let started = Instant::now();
        prepare_startup();
        Application::new()
            .with_assets(AppAssetSource)
            .run(move |cx: &mut App| {
                let bounds = Bounds::centered(
                    None,
                    size(crate::ui::window_default_w(), crate::ui::window_default_h()),
                    cx,
                );
                let tx_fail = tx.clone();
                let open = cx.open_window(
                    WindowOptions {
                        window_bounds: Some(WindowBounds::Windowed(bounds)),
                        ..Default::default()
                    },
                    move |window, cx| {
                        let buf = Buffer::from_text("hello world\n");
                        let _ = viewport_shape_line_work(window, &buf, 0, 1);
                        let _ = tx.send(Some(started.elapsed().as_millis()));
                        cx.defer(|cx| cx.quit());
                        cx.new(|_| SlaRoot)
                    },
                );
                if open.is_err() {
                    let _ = tx_fail.send(None);
                    cx.defer(|cx| cx.quit());
                }
            });
    });
    rx.recv().ok().flatten()
}
