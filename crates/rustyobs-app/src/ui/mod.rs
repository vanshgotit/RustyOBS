//! Phase 1 & Phase 2 Studio UI for rustyOBS.
//!
//! Provides the dark-themed OBS-like studio layout and live screen/window
//! capture preview across macOS, Windows, and Linux.

mod panels;
mod theme;

use std::sync::Arc;
use std::time::Duration;

use gpui::{
    AnyElement, App, AppContext, Context, InteractiveElement, IntoElement, ObjectFit,
    ParentElement, RenderImage, StatefulInteractiveElement, Styled, StyledImage, Window, div, img,
    px, rgb,
};
use rustyobs_core::capture::{
    CaptureConfig, CaptureManager, CapturePipelineEvent, CaptureTarget, DisplayInfo, WindowInfo,
    XcapCaptureBackend,
};
use rustyobs_core::{
    AppCommand, AppState, CaptureState, RecordingState, SceneId, SourceId, StreamingState, platform,
};
use smallvec::smallvec;

use self::panels::{action_button, control_button, panel_shell};

const RENAME_PRESETS: [&str; 4] = ["Main Scene", "Screen Share", "Coding", "Presentation"];
const PREVIEW_POLL_INTERVAL: Duration = Duration::from_millis(16);

/// Root GPUI view for the Studio interface.
pub(crate) struct StudioView {
    state: AppState,
    capture_backend: XcapCaptureBackend,
    displays: Vec<DisplayInfo>,
    windows: Vec<WindowInfo>,
    selected_target: Option<CaptureTarget>,
    preview_image: Option<Arc<RenderImage>>,
    preview_polling: bool,
    selected_source_id: Option<SourceId>,
    scene_counter: u32,
    source_counter: u32,
    rename_cursor: usize,
    status_message: String,
}

impl StudioView {
    /// Creates a new studio view backed by the centralized [`AppState`].
    #[must_use]
    pub(crate) fn new(state: AppState) -> Self {
        let capture_backend = XcapCaptureBackend::new();
        let displays = capture_backend.list_displays().unwrap_or_default();
        let windows = capture_backend.list_windows().unwrap_or_default();
        let selected_target = displays
            .iter()
            .find(|d| d.is_primary)
            .or_else(|| displays.first())
            .map(|d| CaptureTarget::Display { display_id: d.id });

        Self {
            state,
            capture_backend,
            displays,
            windows,
            selected_target,
            preview_image: None,
            preview_polling: false,
            selected_source_id: None,
            scene_counter: 2,
            source_counter: 1,
            rename_cursor: 0,
            status_message: "Ready".to_owned(),
        }
    }

    fn refresh_targets(&mut self, cx: &mut Context<Self>) {
        match self.capture_backend.list_displays() {
            Ok(displays) => {
                self.displays = displays;
            }
            Err(err) => {
                tracing::warn!(error = %err, "failed to enumerate displays");
                self.status_message = err.to_string();
            }
        }
        match self.capture_backend.list_windows() {
            Ok(windows) => {
                self.windows = windows;
            }
            Err(err) => {
                tracing::warn!(error = %err, "failed to enumerate windows");
            }
        }

        if self.selected_target.is_none()
            && let Some(d) = self.displays.first()
        {
            self.selected_target = Some(CaptureTarget::Display { display_id: d.id });
        }
        self.status_message = format!(
            "Found {} display(s), {} window(s)",
            self.displays.len(),
            self.windows.len()
        );
        cx.notify();
    }

    fn toggle_capture(&mut self, cx: &mut Context<Self>) {
        if self.state.capture_state == CaptureState::Active {
            self.stop_capture_session(cx);
        } else {
            self.start_capture_session(cx);
        }
    }

    fn start_capture_session(&mut self, cx: &mut Context<Self>) {
        let Some(target) = self.selected_target.clone() else {
            self.status_message = "No display or window selected for capture".to_owned();
            cx.notify();
            return;
        };

        let config = CaptureConfig {
            target,
            target_fps: self.state.config.fps.clamp(1, 60),
            show_cursor: true,
        };

        if let Err(err) = self.capture_backend.start(config) {
            tracing::error!(error = %err, "failed to start capture");
            self.status_message = err.to_string();
            cx.notify();
            return;
        }

        self.dispatch(AppCommand::StartCapture, "Capture started", cx);
        self.spawn_preview_loop(cx);
    }

    fn stop_capture_session(&mut self, cx: &mut Context<Self>) {
        if let Err(err) = self.capture_backend.stop() {
            tracing::warn!(error = %err, "error stopping capture backend");
        }
        if let Some(prev) = self.preview_image.take() {
            cx.drop_image(prev, None);
        }
        if self.state.capture_state == CaptureState::Active {
            self.dispatch(AppCommand::StopCapture, "Capture stopped", cx);
        } else {
            cx.notify();
        }
    }

    fn spawn_preview_loop(&mut self, cx: &mut Context<Self>) {
        if self.preview_polling {
            return;
        }
        self.preview_polling = true;

        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(PREVIEW_POLL_INTERVAL).await;

                let keep_running = this.update(cx, |view, cx| {
                    if view.state.capture_state != CaptureState::Active {
                        view.preview_polling = false;
                        return false;
                    }

                    let mut should_notify = false;

                    while let Some(event) = view.capture_backend.try_recv_event() {
                        match event {
                            CapturePipelineEvent::ResolutionChanged { width, height } => {
                                view.status_message =
                                    format!("Resolution changed to {width}x{height}");
                                should_notify = true;
                            }
                            CapturePipelineEvent::PermissionDenied(msg)
                            | CapturePipelineEvent::Error(msg) => {
                                view.status_message = msg;
                                view.stop_capture_session(cx);
                                view.preview_polling = false;
                                return false;
                            }
                            CapturePipelineEvent::Stopped => {
                                view.stop_capture_session(cx);
                                view.preview_polling = false;
                                return false;
                            }
                        }
                    }

                    if let Some(mut frame) = view.capture_backend.try_recv_frame() {
                        frame.convert_rgba_to_bgra_in_place();
                        if let Some(rgba) =
                            image::RgbaImage::from_raw(frame.width, frame.height, frame.bytes)
                        {
                            let render_img =
                                Arc::new(RenderImage::new(smallvec![image::Frame::new(rgba)]));
                            if let Some(prev) = view.preview_image.replace(render_img) {
                                cx.drop_image(prev, None);
                            }
                            should_notify = true;
                        }
                    }

                    if should_notify {
                        cx.notify();
                    }
                    true
                });

                match keep_running {
                    Ok(true) => {}
                    _ => break,
                }
            }
        })
        .detach();
    }

    fn dispatch(&mut self, command: AppCommand, label: &str, cx: &mut Context<Self>) {
        match self.state.apply(command) {
            Ok(events) => {
                self.sync_selected_source();
                self.status_message = if events.is_empty() {
                    label.to_owned()
                } else {
                    format!("{label} ({} event)", events.len())
                };
            }
            Err(err) => {
                tracing::warn!(error = %err, "command rejected");
                self.status_message = err.to_string();
            }
        }
        cx.notify();
    }

    fn sync_selected_source(&mut self) {
        let Some(active) = self.state.scenes.active_scene() else {
            self.selected_source_id = None;
            return;
        };
        let still_exists = self
            .selected_source_id
            .as_ref()
            .is_some_and(|id| active.sources.iter().any(|s| &s.id == id));
        if !still_exists {
            self.selected_source_id = active.sources.first().map(|s| s.id.clone());
        }
    }

    fn active_scene_index(&self) -> Option<(SceneId, usize, usize)> {
        let active_id = self.state.scenes.active_scene_id()?.clone();
        let scenes = self.state.scenes.scenes();
        let idx = scenes.iter().position(|s| s.id == active_id)?;
        Some((active_id, idx, scenes.len()))
    }

    fn selected_source_index(&self) -> Option<(SceneId, SourceId, usize, usize)> {
        let scene = self.state.scenes.active_scene()?;
        let source_id = self.selected_source_id.as_ref()?;
        let idx = scene.sources.iter().position(|s| &s.id == source_id)?;
        Some((
            scene.id.clone(),
            source_id.clone(),
            idx,
            scene.sources.len(),
        ))
    }

    fn render_toolbar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let active_scene_name = self
            .state
            .scenes
            .active_scene()
            .map_or("None", |s| s.name.as_str())
            .to_owned();
        let canvas_label = format!(
            "{}x{} @ {} fps",
            self.state.config.canvas_width, self.state.config.canvas_height, self.state.config.fps
        );
        let capture_active = self.state.capture_state == CaptureState::Active;

        div()
            .flex()
            .items_center()
            .justify_between()
            .w_full()
            .px(px(14.0))
            .py(px(8.0))
            .bg(rgb(theme::BG_PANEL))
            .border_b_1()
            .border_color(rgb(theme::BORDER_SUBTLE))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.0))
                    .child(
                        div()
                            .text_size(px(15.0))
                            .text_color(rgb(theme::TEXT_PRIMARY))
                            .child("rustyOBS"),
                    )
                    .child(
                        div()
                            .px(px(8.0))
                            .py(px(2.0))
                            .rounded(px(4.0))
                            .bg(rgb(theme::BG_ELEVATED))
                            .text_size(px(11.0))
                            .text_color(rgb(theme::TEXT_SECONDARY))
                            .child(platform::active_platform_name()),
                    )
                    .child(
                        div()
                            .px(px(8.0))
                            .py(px(2.0))
                            .rounded(px(4.0))
                            .bg(rgb(theme::ACCENT_BLUE_SOFT))
                            .text_size(px(11.0))
                            .text_color(rgb(theme::TEXT_PRIMARY))
                            .child(format!("Scene: {active_scene_name}")),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(
                        div()
                            .text_size(px(12.0))
                            .text_color(rgb(theme::TEXT_SECONDARY))
                            .child(canvas_label),
                    )
                    .child(action_button(
                        "toolbar-refresh",
                        "Refresh Devices",
                        theme::BG_ELEVATED,
                        |this, cx| this.refresh_targets(cx),
                        cx,
                    ))
                    .child(action_button(
                        "toolbar-capture",
                        if capture_active {
                            "Stop Capture"
                        } else {
                            "Start Capture"
                        },
                        if capture_active {
                            theme::STATUS_WARNING
                        } else {
                            theme::ACCENT_BLUE
                        },
                        |this, cx| this.toggle_capture(cx),
                        cx,
                    )),
            )
    }

    fn render_target_bar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let mut chips: Vec<AnyElement> = Vec::with_capacity(self.displays.len() + 4);

        for (idx, d) in self.displays.iter().enumerate() {
            let target = CaptureTarget::Display { display_id: d.id };
            let is_selected = self.selected_target.as_ref() == Some(&target);
            let label = format!("Display: {} ({}x{})", d.name, d.width, d.height);
            chips.push(
                action_button(
                    ("target-display", idx),
                    &label,
                    if is_selected {
                        theme::ACCENT_BLUE_SOFT
                    } else {
                        theme::BG_ELEVATED
                    },
                    move |this, cx| {
                        this.selected_target = Some(target.clone());
                        if this.state.capture_state == CaptureState::Active {
                            this.start_capture_session(cx);
                        } else {
                            cx.notify();
                        }
                    },
                    cx,
                )
                .into_any_element(),
            );
        }

        for (idx, w) in self.windows.iter().take(4).enumerate() {
            let target = CaptureTarget::Window { window_id: w.id };
            let is_selected = self.selected_target.as_ref() == Some(&target);
            let short_title: String = w.title.chars().take(22).collect();
            let label = format!("Win: {short_title}");
            chips.push(
                action_button(
                    ("target-window", idx),
                    &label,
                    if is_selected {
                        theme::ACCENT_BLUE_SOFT
                    } else {
                        theme::BG_ELEVATED
                    },
                    move |this, cx| {
                        this.selected_target = Some(target.clone());
                        if this.state.capture_state == CaptureState::Active {
                            this.start_capture_session(cx);
                        } else {
                            cx.notify();
                        }
                    },
                    cx,
                )
                .into_any_element(),
            );
        }

        div()
            .flex()
            .items_center()
            .flex_wrap()
            .w_full()
            .px(px(14.0))
            .py(px(6.0))
            .gap(px(6.0))
            .bg(rgb(theme::BG_APP))
            .border_b_1()
            .border_color(rgb(theme::BORDER_SUBTLE))
            .child(
                div()
                    .text_size(px(11.0))
                    .text_color(rgb(theme::TEXT_MUTED))
                    .child("Capture Target:"),
            )
            .children(chips)
    }

    fn render_preview_canvas(&self) -> impl IntoElement {
        let active_scene = self.state.scenes.active_scene();
        let scene_name = active_scene
            .map_or("No Active Scene", |s| s.name.as_str())
            .to_owned();
        let enabled_sources: Vec<String> = active_scene
            .map(|scene| {
                scene
                    .sources
                    .iter()
                    .filter(|src| src.enabled)
                    .map(|src| src.name.clone())
                    .collect()
            })
            .unwrap_or_default();

        let metrics = self.capture_backend.metrics();
        let capture_badge = match self.state.capture_state {
            CaptureState::Active => {
                if metrics.last_width > 0 {
                    format!(
                        "LIVE · {}x{} · {} frames ({} dropped)",
                        metrics.last_width,
                        metrics.last_height,
                        metrics.frames_received,
                        metrics.frames_dropped
                    )
                } else {
                    "CAPTURE ACTIVE · WAITING FOR FIRST FRAME".to_owned()
                }
            }
            CaptureState::Idle => "PREVIEW IDLE".to_owned(),
            CaptureState::Starting => "STARTING CAPTURE".to_owned(),
            CaptureState::Stopping => "STOPPING CAPTURE".to_owned(),
        };

        let center_content = if let Some(ref preview) = self.preview_image {
            div()
                .flex()
                .flex_1()
                .w_full()
                .min_h(px(180.0))
                .justify_center()
                .items_center()
                .overflow_hidden()
                .child(
                    img(Arc::clone(preview))
                        .size_full()
                        .object_fit(ObjectFit::Contain),
                )
        } else if enabled_sources.is_empty() {
            div()
                .flex()
                .flex_1()
                .justify_center()
                .items_center()
                .text_size(px(13.0))
                .text_color(rgb(theme::TEXT_MUTED))
                .child("Select a Display or Window above and click Start Capture.")
        } else {
            div()
                .flex()
                .flex_1()
                .flex_wrap()
                .gap(px(10.0))
                .justify_center()
                .items_center()
                .children(enabled_sources.into_iter().map(|name| {
                    div()
                        .px(px(14.0))
                        .py(px(10.0))
                        .rounded(px(5.0))
                        .bg(rgb(theme::BG_ELEVATED))
                        .border_1()
                        .border_color(rgb(theme::BORDER_ACTIVE))
                        .text_size(px(12.0))
                        .text_color(rgb(theme::TEXT_PRIMARY))
                        .child(name)
                }))
        };

        div()
            .flex()
            .flex_1()
            .w_full()
            .p(px(12.0))
            .bg(rgb(theme::BG_PREVIEW_STAGE))
            .justify_center()
            .items_center()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .w_full()
                    .h_full()
                    .max_w(px(960.0))
                    .bg(rgb(theme::BG_PREVIEW_CANVAS))
                    .border_1()
                    .border_color(rgb(if self.state.capture_state == CaptureState::Active {
                        theme::BORDER_ACTIVE
                    } else {
                        theme::BORDER_SUBTLE
                    }))
                    .rounded(px(6.0))
                    .p(px(12.0))
                    .gap(px(8.0))
                    .justify_between()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_size(px(12.0))
                                    .text_color(rgb(theme::TEXT_SECONDARY))
                                    .child(format!("Preview Canvas · {scene_name}")),
                            )
                            .child(
                                div()
                                    .px(px(8.0))
                                    .py(px(3.0))
                                    .rounded(px(4.0))
                                    .bg(rgb(theme::BG_ELEVATED))
                                    .text_size(px(11.0))
                                    .text_color(rgb(theme::TEXT_PRIMARY))
                                    .child(capture_badge),
                            ),
                    )
                    .child(center_content)
                    .child(
                        div()
                            .text_size(px(11.0))
                            .text_color(rgb(theme::TEXT_MUTED))
                            .child(format!(
                                "Output: {}x{} · {} fps · {:?}",
                                self.state.config.canvas_width,
                                self.state.config.canvas_height,
                                self.state.config.fps,
                                self.state.config.container
                            )),
                    ),
            )
    }

    fn render_scenes_panel(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let active_id = self.state.scenes.active_scene_id().cloned();

        let header_actions = div()
            .flex()
            .gap(px(4.0))
            .child(action_button(
                "scene-add",
                "+",
                theme::BG_PANEL,
                |this, cx| {
                    let name = format!("Scene {}", this.scene_counter);
                    this.scene_counter += 1;
                    this.dispatch(AppCommand::CreateScene { name }, "Created scene", cx);
                },
                cx,
            ))
            .child(action_button(
                "scene-del",
                "-",
                theme::BG_PANEL,
                |this, cx| {
                    if let Some((id, _, _)) = this.active_scene_index() {
                        this.dispatch(
                            AppCommand::DeleteScene { scene_id: id },
                            "Deleted scene",
                            cx,
                        );
                    }
                },
                cx,
            ))
            .child(action_button(
                "scene-up",
                "↑",
                theme::BG_PANEL,
                |this, cx| {
                    if let Some((id, idx, _)) = this.active_scene_index()
                        && idx > 0
                    {
                        this.dispatch(
                            AppCommand::ReorderScene {
                                scene_id: id,
                                new_index: idx - 1,
                            },
                            "Moved scene up",
                            cx,
                        );
                    }
                },
                cx,
            ))
            .child(action_button(
                "scene-down",
                "↓",
                theme::BG_PANEL,
                |this, cx| {
                    if let Some((id, idx, len)) = this.active_scene_index()
                        && idx + 1 < len
                    {
                        this.dispatch(
                            AppCommand::ReorderScene {
                                scene_id: id,
                                new_index: idx + 1,
                            },
                            "Moved scene down",
                            cx,
                        );
                    }
                },
                cx,
            ))
            .child(action_button(
                "scene-rename",
                "Rename",
                theme::BG_PANEL,
                |this, cx| {
                    if let Some((id, _, _)) = this.active_scene_index() {
                        let preset = RENAME_PRESETS[this.rename_cursor % RENAME_PRESETS.len()];
                        this.rename_cursor += 1;
                        this.dispatch(
                            AppCommand::RenameScene {
                                scene_id: id,
                                name: preset.to_owned(),
                            },
                            "Renamed scene",
                            cx,
                        );
                    }
                },
                cx,
            ))
            .into_any_element();

        let items = self
            .state
            .scenes
            .scenes()
            .iter()
            .enumerate()
            .map(|(idx, scene)| {
                let is_active = active_id.as_ref() == Some(&scene.id);
                let scene_id = scene.id.clone();
                let count = scene.sources.len();

                div()
                    .id(("scene-row", idx))
                    .flex()
                    .items_center()
                    .justify_between()
                    .px(px(10.0))
                    .py(px(6.0))
                    .rounded(px(4.0))
                    .bg(rgb(if is_active {
                        theme::ACCENT_BLUE_SOFT
                    } else {
                        theme::BG_PANEL
                    }))
                    .border_1()
                    .border_color(rgb(if is_active {
                        theme::BORDER_ACTIVE
                    } else {
                        theme::BG_PANEL
                    }))
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _event, _window, cx| {
                        this.dispatch(
                            AppCommand::SelectScene {
                                scene_id: scene_id.clone(),
                            },
                            "Switched scene",
                            cx,
                        );
                    }))
                    .child(
                        div()
                            .text_size(px(12.0))
                            .text_color(rgb(theme::TEXT_PRIMARY))
                            .child(scene.name.clone()),
                    )
                    .child(
                        div()
                            .text_size(px(11.0))
                            .text_color(rgb(theme::TEXT_MUTED))
                            .child(format!("{count}")),
                    )
            });

        panel_shell("Scenes", Some(header_actions)).child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .p(px(6.0))
                .gap(px(4.0))
                .children(items),
        )
    }

    fn render_sources_panel(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let header_actions = div()
            .flex()
            .gap(px(4.0))
            .child(action_button(
                "source-add",
                "+",
                theme::BG_PANEL,
                |this, cx| {
                    if let Some(scene_id) = this.state.scenes.active_scene_id().cloned() {
                        let name = format!("Display Capture {}", this.source_counter);
                        this.source_counter += 1;
                        this.dispatch(AppCommand::AddSource { scene_id, name }, "Added source", cx);
                    }
                },
                cx,
            ))
            .child(action_button(
                "source-del",
                "-",
                theme::BG_PANEL,
                |this, cx| {
                    if let Some((scene_id, source_id, _, _)) = this.selected_source_index() {
                        this.dispatch(
                            AppCommand::RemoveSource {
                                scene_id,
                                source_id,
                            },
                            "Removed source",
                            cx,
                        );
                    }
                },
                cx,
            ))
            .child(action_button(
                "source-up",
                "↑",
                theme::BG_PANEL,
                |this, cx| {
                    if let Some((scene_id, source_id, idx, _)) = this.selected_source_index()
                        && idx > 0
                    {
                        this.dispatch(
                            AppCommand::ReorderSource {
                                scene_id,
                                source_id,
                                new_index: idx - 1,
                            },
                            "Moved source up",
                            cx,
                        );
                    }
                },
                cx,
            ))
            .child(action_button(
                "source-down",
                "↓",
                theme::BG_PANEL,
                |this, cx| {
                    if let Some((scene_id, source_id, idx, len)) = this.selected_source_index()
                        && idx + 1 < len
                    {
                        this.dispatch(
                            AppCommand::ReorderSource {
                                scene_id,
                                source_id,
                                new_index: idx + 1,
                            },
                            "Moved source down",
                            cx,
                        );
                    }
                },
                cx,
            ))
            .into_any_element();

        let body = if let Some(scene) = self.state.scenes.active_scene() {
            if scene.sources.is_empty() {
                div()
                    .flex()
                    .flex_1()
                    .justify_center()
                    .items_center()
                    .text_size(px(12.0))
                    .text_color(rgb(theme::TEXT_MUTED))
                    .child("Click + to add a source")
            } else {
                let scene_id = scene.id.clone();
                let selected_id = self.selected_source_id.clone();
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .p(px(6.0))
                    .gap(px(4.0))
                    .children(scene.sources.iter().enumerate().map(|(idx, source)| {
                        let is_selected = selected_id.as_ref() == Some(&source.id);
                        let select_id = source.id.clone();
                        let toggle_scene_id = scene_id.clone();
                        let toggle_source_id = source.id.clone();
                        let next_enabled = !source.enabled;

                        div()
                            .id(("source-row", idx))
                            .flex()
                            .items_center()
                            .justify_between()
                            .px(px(8.0))
                            .py(px(5.0))
                            .rounded(px(4.0))
                            .bg(rgb(if is_selected {
                                theme::ACCENT_BLUE_SOFT
                            } else {
                                theme::BG_PANEL
                            }))
                            .border_1()
                            .border_color(rgb(if is_selected {
                                theme::BORDER_ACTIVE
                            } else {
                                theme::BG_PANEL
                            }))
                            .cursor_pointer()
                            .on_click(cx.listener(move |this, _event, _window, cx| {
                                this.selected_source_id = Some(select_id.clone());
                                cx.notify();
                            }))
                            .child(
                                div()
                                    .text_size(px(12.0))
                                    .text_color(rgb(if source.enabled {
                                        theme::TEXT_PRIMARY
                                    } else {
                                        theme::TEXT_MUTED
                                    }))
                                    .child(source.name.clone()),
                            )
                            .child(action_button(
                                ("source-toggle", idx),
                                if source.enabled { "ON" } else { "OFF" },
                                if source.enabled {
                                    theme::STATUS_LIVE
                                } else {
                                    theme::BG_ELEVATED
                                },
                                move |this, cx| {
                                    this.dispatch(
                                        AppCommand::SetSourceEnabled {
                                            scene_id: toggle_scene_id.clone(),
                                            source_id: toggle_source_id.clone(),
                                            enabled: next_enabled,
                                        },
                                        "Toggled source visibility",
                                        cx,
                                    );
                                },
                                cx,
                            ))
                    }))
            }
        } else {
            div()
                .flex()
                .flex_1()
                .justify_center()
                .items_center()
                .text_size(px(12.0))
                .text_color(rgb(theme::TEXT_MUTED))
                .child("No active scene")
        };

        panel_shell("Sources", Some(header_actions)).child(body)
    }

    fn render_audio_mixer_panel(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let channels = self
            .state
            .audio_mixer
            .channels()
            .iter()
            .enumerate()
            .map(|(idx, ch)| {
                let dec_id = ch.id.clone();
                let inc_id = ch.id.clone();
                let mute_id = ch.id.clone();
                let current_vol = ch.volume_percent;
                let next_muted = !ch.muted;

                div()
                    .flex()
                    .flex_col()
                    .gap(px(5.0))
                    .p(px(8.0))
                    .rounded(px(4.0))
                    .bg(rgb(theme::BG_ELEVATED))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_size(px(12.0))
                                    .text_color(rgb(theme::TEXT_PRIMARY))
                                    .child(ch.name.clone()),
                            )
                            .child(
                                div()
                                    .text_size(px(11.0))
                                    .text_color(rgb(theme::TEXT_SECONDARY))
                                    .child(if ch.muted {
                                        "MUTED".to_owned()
                                    } else {
                                        format!("{}%", ch.volume_percent)
                                    }),
                            ),
                    )
                    .child(
                        div()
                            .w_full()
                            .h(px(6.0))
                            .rounded(px(3.0))
                            .bg(rgb(theme::BG_PREVIEW_STAGE))
                            .overflow_hidden()
                            .child(div().h_full().w(px(f32::from(ch.volume_percent) * 1.5)).bg(
                                rgb(if ch.muted {
                                    theme::TEXT_MUTED
                                } else {
                                    theme::STATUS_LIVE
                                }),
                            )),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(4.0))
                            .child(action_button(
                                ("audio-dec", idx),
                                "-10%",
                                theme::BG_PANEL,
                                move |this, cx| {
                                    this.dispatch(
                                        AppCommand::SetAudioVolume {
                                            channel_id: dec_id.clone(),
                                            volume_percent: current_vol.saturating_sub(10),
                                        },
                                        "Decreased volume",
                                        cx,
                                    );
                                },
                                cx,
                            ))
                            .child(action_button(
                                ("audio-inc", idx),
                                "+10%",
                                theme::BG_PANEL,
                                move |this, cx| {
                                    this.dispatch(
                                        AppCommand::SetAudioVolume {
                                            channel_id: inc_id.clone(),
                                            volume_percent: current_vol.saturating_add(10).min(100),
                                        },
                                        "Increased volume",
                                        cx,
                                    );
                                },
                                cx,
                            ))
                            .child(action_button(
                                ("audio-mute", idx),
                                if ch.muted { "Unmute" } else { "Mute" },
                                if ch.muted {
                                    theme::STATUS_MUTED_RED
                                } else {
                                    theme::BG_PANEL
                                },
                                move |this, cx| {
                                    this.dispatch(
                                        AppCommand::SetAudioMuted {
                                            channel_id: mute_id.clone(),
                                            muted: next_muted,
                                        },
                                        "Toggled mute",
                                        cx,
                                    );
                                },
                                cx,
                            )),
                    )
            });

        panel_shell("Audio Mixer", None).child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .p(px(8.0))
                .gap(px(8.0))
                .children(channels),
        )
    }

    fn render_controls_panel(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let is_recording = self.state.recording_state == RecordingState::Recording;
        let is_streaming = self.state.streaming_state == StreamingState::Live;
        let is_capturing = self.state.capture_state == CaptureState::Active;

        panel_shell("Controls", None).child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .p(px(8.0))
                .gap(px(8.0))
                .child(control_button(
                    "ctrl-record",
                    if is_recording {
                        "Stop Recording"
                    } else {
                        "Start Recording"
                    },
                    is_recording,
                    theme::STATUS_RECORDING,
                    |this, cx| {
                        let cmd = if this.state.recording_state == RecordingState::Recording {
                            AppCommand::StopRecording
                        } else {
                            AppCommand::StartRecording
                        };
                        this.dispatch(cmd, "Toggled recording", cx);
                    },
                    cx,
                ))
                .child(control_button(
                    "ctrl-stream",
                    if is_streaming {
                        "Stop Streaming"
                    } else {
                        "Start Streaming"
                    },
                    is_streaming,
                    theme::STATUS_LIVE,
                    |this, cx| {
                        let cmd = if this.state.streaming_state == StreamingState::Live {
                            AppCommand::StopStreaming
                        } else {
                            AppCommand::StartStreaming
                        };
                        this.dispatch(cmd, "Toggled streaming", cx);
                    },
                    cx,
                ))
                .child(control_button(
                    "ctrl-capture",
                    if is_capturing {
                        "Stop Capture"
                    } else {
                        "Start Capture"
                    },
                    is_capturing,
                    theme::STATUS_WARNING,
                    |this, cx| this.toggle_capture(cx),
                    cx,
                )),
        )
    }

    fn render_status_bar(&self) -> impl IntoElement {
        let rec_label = match self.state.recording_state {
            RecordingState::Recording => "REC: ON",
            RecordingState::Stopped => "REC: OFF",
            RecordingState::Starting | RecordingState::Stopping => "REC: ...",
        };
        let live_label = match self.state.streaming_state {
            StreamingState::Live => "LIVE: ON",
            StreamingState::Offline => "LIVE: OFF",
            StreamingState::Connecting | StreamingState::Stopping => "LIVE: ...",
        };

        div()
            .flex()
            .items_center()
            .justify_between()
            .w_full()
            .px(px(14.0))
            .py(px(6.0))
            .bg(rgb(theme::BG_PANEL))
            .border_t_1()
            .border_color(rgb(theme::BORDER_SUBTLE))
            .text_size(px(11.0))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(12.0))
                    .child(
                        div()
                            .text_color(rgb(
                                if self.state.recording_state == RecordingState::Recording {
                                    theme::STATUS_RECORDING
                                } else {
                                    theme::TEXT_SECONDARY
                                },
                            ))
                            .child(rec_label),
                    )
                    .child(
                        div()
                            .text_color(rgb(
                                if self.state.streaming_state == StreamingState::Live {
                                    theme::STATUS_LIVE
                                } else {
                                    theme::TEXT_SECONDARY
                                },
                            ))
                            .child(live_label),
                    )
                    .child(
                        div()
                            .text_color(rgb(theme::TEXT_MUTED))
                            .child(self.status_message.clone()),
                    ),
            )
            .child(div().text_color(rgb(theme::TEXT_SECONDARY)).child(format!(
                "{} fps · {}x{}",
                self.state.config.fps,
                self.state.config.canvas_width,
                self.state.config.canvas_height
            )))
    }
}

impl gpui::Render for StudioView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .flex()
            .flex_col()
            .size_full()
            .bg(rgb(theme::BG_APP))
            .text_color(rgb(theme::TEXT_PRIMARY))
            .child(self.render_toolbar(cx))
            .child(self.render_target_bar(cx))
            .child(self.render_preview_canvas())
            .child(
                div()
                    .flex()
                    .w_full()
                    .h(px(230.0))
                    .px(px(10.0))
                    .pb(px(10.0))
                    .gap(px(8.0))
                    .child(self.render_scenes_panel(cx))
                    .child(self.render_sources_panel(cx))
                    .child(self.render_audio_mixer_panel(cx))
                    .child(self.render_controls_panel(cx)),
            )
            .child(self.render_status_bar())
    }
}

/// Opens the main Studio application window asynchronously.
///
/// Logs any window creation failure and quits the application cleanly instead of
/// silently dropping the error.
pub(crate) fn open_main_window(cx: &mut App, state: AppState) {
    let bounds = gpui::Bounds::centered(None, gpui::size(px(1180.0), px(760.0)), cx);

    let task = cx.open_window(
        gpui::WindowOptions {
            window_bounds: Some(gpui::WindowBounds::Windowed(bounds)),
            titlebar: Some(gpui::TitlebarOptions {
                title: Some("rustyOBS Studio".into()),
                ..Default::default()
            }),
            ..Default::default()
        },
        move |_, cx| cx.new(|_| StudioView::new(state)),
    );

    cx.spawn(async move |cx| {
        if let Err(err) = task.await {
            tracing::error!(error = %err, "failed to open main window");
            cx.update(|cx| cx.quit());
        }
    })
    .detach();
}
