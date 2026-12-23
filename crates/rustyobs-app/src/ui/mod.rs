//! Phase 1 Studio UI for rustyOBS.
//!
//! Provides the dark-themed OBS-like studio layout:
//! - Application toolbar
//! - Preview canvas
//! - Scenes panel (create, delete, rename, switch, reorder)
//! - Sources panel (add, remove, enable/disable, reorder)
//! - Audio mixer (volume & mute controls)
//! - Recording / Streaming / Capture controls
//! - Status bar

mod panels;
mod theme;

use gpui::{
    App, AppContext, Context, InteractiveElement, IntoElement, ParentElement,
    StatefulInteractiveElement, Styled, Window, div, px, rgb,
};
use rustyobs_core::{
    AppCommand, AppState, CaptureState, RecordingState, SceneId, SourceId, StreamingState, platform,
};

use self::panels::{action_button, control_button, panel_shell};

const RENAME_PRESETS: [&str; 4] = ["Main Scene", "Screen Share", "Coding", "Presentation"];

/// Root GPUI view for the Phase 1 Studio interface.
pub(crate) struct StudioView {
    state: AppState,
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
        Self {
            state,
            selected_source_id: None,
            scene_counter: 2,
            source_counter: 1,
            rename_cursor: 0,
            status_message: "Ready".to_owned(),
        }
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
                    .gap(px(10.0))
                    .child(
                        div()
                            .text_size(px(12.0))
                            .text_color(rgb(theme::TEXT_SECONDARY))
                            .child(canvas_label),
                    )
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
                        |this, cx| {
                            let cmd = if this.state.capture_state == CaptureState::Active {
                                AppCommand::StopCapture
                            } else {
                                AppCommand::StartCapture
                            };
                            this.dispatch(cmd, "Toggled capture", cx);
                        },
                        cx,
                    )),
            )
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

        let capture_badge = match self.state.capture_state {
            CaptureState::Active => "CAPTURE ACTIVE (PHASE 2 WILL RENDER LIVE FRAMES)",
            CaptureState::Idle => "PREVIEW IDLE",
            CaptureState::Starting => "STARTING CAPTURE",
            CaptureState::Stopping => "STOPPING CAPTURE",
        };

        div()
            .flex()
            .flex_1()
            .w_full()
            .p(px(14.0))
            .bg(rgb(theme::BG_PREVIEW_STAGE))
            .justify_center()
            .items_center()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .w_full()
                    .h_full()
                    .max_w(px(920.0))
                    .bg(rgb(theme::BG_PREVIEW_CANVAS))
                    .border_1()
                    .border_color(rgb(if self.state.capture_state == CaptureState::Active {
                        theme::BORDER_ACTIVE
                    } else {
                        theme::BORDER_SUBTLE
                    }))
                    .rounded(px(6.0))
                    .p(px(16.0))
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
                    .child(if enabled_sources.is_empty() {
                        div()
                            .flex()
                            .flex_1()
                            .justify_center()
                            .items_center()
                            .text_size(px(13.0))
                            .text_color(rgb(theme::TEXT_MUTED))
                            .child("No enabled sources in this scene. Add a source below.")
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
                    })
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
                    |this, cx| {
                        let cmd = if this.state.capture_state == CaptureState::Active {
                            AppCommand::StopCapture
                        } else {
                            AppCommand::StartCapture
                        };
                        this.dispatch(cmd, "Toggled capture", cx);
                    },
                    cx,
                )),
        )
    }

    fn render_status_bar(&self) -> impl IntoElement {
        let rec_label = match self.state.recording_state {
            RecordingState::Recording => "REC: ON",
            RecordingState::Stopped => "REC: OFF",
            RecordingState::Starting => "REC: ...",
            RecordingState::Stopping => "REC: ...",
        };
        let live_label = match self.state.streaming_state {
            StreamingState::Live => "LIVE: ON",
            StreamingState::Offline => "LIVE: OFF",
            StreamingState::Connecting => "LIVE: ...",
            StreamingState::Stopping => "LIVE: ...",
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

/// Opens the main Phase 1 Studio application window asynchronously.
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
