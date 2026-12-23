//! Initial native GPUI window for Phase 0.
//!
//! Full studio panels (Scenes, Sources, Preview, Audio Mixer, Controls)
//! belong to Phase 1.

use gpui::{
    App, AppContext, Context, IntoElement, ParentElement, Render, Styled, Window, div, px, rgb,
};
use rustyobs_core::{AppState, platform};

/// Root view rendered inside the initial Phase 0 window.
pub(crate) struct FoundationView {
    state: AppState,
}

impl FoundationView {
    /// Creates the root view backed by the centralized [`AppState`].
    #[must_use]
    pub(crate) fn new(state: AppState) -> Self {
        Self { state }
    }
}

impl Render for FoundationView {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        let scene_count = self.state.scenes.len();
        let active_scene = self
            .state
            .scenes
            .active_scene()
            .map(|s| s.name.as_str())
            .unwrap_or("None");
        let canvas = format!(
            "{}x{} @ {} fps",
            self.state.config.canvas_width, self.state.config.canvas_height, self.state.config.fps
        );
        let status_summary = format!(
            "Capture: {:?}  ·  Recording: {:?}  ·  Streaming: {:?}",
            self.state.capture_state, self.state.recording_state, self.state.streaming_state
        );
        let platform_label = format!("Platform: {}", platform::active_platform_name());
        let scenes_label = format!("Scenes: {scene_count} (Active: {active_scene})");

        div()
            .flex()
            .flex_col()
            .size_full()
            .bg(rgb(0x111318))
            .text_color(rgb(0xe5e7eb))
            .justify_center()
            .items_center()
            .gap(px(12.0))
            .child(
                div()
                    .text_size(px(28.0))
                    .text_color(rgb(0xffffff))
                    .child("rustyOBS"),
            )
            .child(
                div()
                    .text_size(px(14.0))
                    .text_color(rgb(0x9ca3af))
                    .child("Phase 0 — Native GPUI Foundation"),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(6.0))
                    .mt(px(12.0))
                    .p(px(16.0))
                    .rounded(px(8.0))
                    .bg(rgb(0x1a1d24))
                    .border_1()
                    .border_color(rgb(0x2a2f3a))
                    .text_size(px(13.0))
                    .child(platform_label)
                    .child(format!("Canvas: {canvas}"))
                    .child(scenes_label)
                    .child(status_summary),
            )
    }
}

/// Opens the main Phase 0 application window asynchronously.
///
/// Logs any window creation failure and quits the application cleanly instead of
/// silently dropping the error.
pub(crate) fn open_main_window(cx: &mut App, state: AppState) {
    let bounds = gpui::Bounds::centered(None, gpui::size(px(960.0), px(600.0)), cx);

    let task = cx.open_window(
        gpui::WindowOptions {
            window_bounds: Some(gpui::WindowBounds::Windowed(bounds)),
            titlebar: Some(gpui::TitlebarOptions {
                title: Some("rustyOBS".into()),
                ..Default::default()
            }),
            ..Default::default()
        },
        move |_, cx| cx.new(|_| FoundationView::new(state)),
    );

    cx.spawn(async move |cx| {
        if let Err(err) = task.await {
            tracing::error!(error = %err, "failed to open main window");
            cx.update(|cx| cx.quit());
        }
    })
    .detach();
}
