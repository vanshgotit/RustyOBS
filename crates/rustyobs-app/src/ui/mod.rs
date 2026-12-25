//! Studio UI for rustyOBS (Phases 1–10).
//!
//! Provides the dark-themed OBS-like studio layout, live multi-source preview
//! compositing, scene transitions/persistence, CPAL audio mixer + DSP filters,
//! FFmpeg hardware-accelerated recording, RTMP streaming, replay buffer,
//! virtual camera sink, keyboard hotkeys, and onboarding/permission guidance.

mod panels;
mod theme;

use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui::{
    AnyElement, App, AppContext, Context, InteractiveElement, IntoElement, KeyDownEvent, ObjectFit,
    ParentElement, RenderImage, StatefulInteractiveElement, Styled, StyledImage, Window, div, img,
    px, rgb,
};
use rustyobs_core::audio::{
    AudioCaptureEvent, AudioDeviceInfo, AudioFilterConfig, CpalAudioEngine,
};
use rustyobs_core::capture::{
    CaptureConfig, CaptureManager, CapturePipelineEvent, CaptureTarget, DisplayInfo,
    VirtualCameraSink, VirtualCameraState, WebcamDeviceInfo, WindowInfo, XcapCaptureBackend,
    list_webcam_devices,
};
use rustyobs_core::config::ProfileManager;
use rustyobs_core::core::{HotkeyAction, HotkeyMap};
use rustyobs_core::encoder::{
    AvailableEncoders, FfmpegRecorder, OutputContainer, RecordingConfig, ReplayBuffer,
    default_recordings_dir, recover_incomplete_recordings,
};
use rustyobs_core::plugins::PluginHost;
use rustyobs_core::renderer::{PreviewRenderer, fit_aspect_ratio};
use rustyobs_core::streaming::{FfmpegStreamer, SecretKey, StreamConfig};
use rustyobs_core::{
    AppCommand, AppState, CaptureState, RecordingState, SceneId, SceneTransition, SourceCrop,
    SourceId, SourceKind, SourceTransform, StreamingState, default_config_path,
    default_scenes_path, platform,
};
use smallvec::smallvec;

use self::panels::{action_button, control_button, panel_shell};

const RENAME_PRESETS: [&str; 4] = ["Main Scene", "Screen Share", "Coding", "Presentation"];
const OVERLAY_COLORS: [u32; 4] = [0x1d4ed8, 0x0f766e, 0x7c3aed, 0xb45309];
const PREVIEW_POLL_INTERVAL: Duration = Duration::from_millis(16);
const AUDIO_METER_POLL_INTERVAL: Duration = Duration::from_millis(33);
const TARGET_AUDIO_SAMPLE_RATE: u32 = 48_000;

enum TransformOp {
    Move(f32, f32),
    Resize(f32),
    CropStep(f32),
    ResetCrop,
    ToggleAspect,
    Reset,
}

/// Root GPUI view for the Studio interface.
pub(crate) struct StudioView {
    state: AppState,
    profiles: ProfileManager,
    hotkeys: HotkeyMap,
    plugins: PluginHost,
    capture_backend: XcapCaptureBackend,
    audio_engine: CpalAudioEngine,
    recorder: Option<FfmpegRecorder>,
    streamer: Option<FfmpegStreamer>,
    stream_config: StreamConfig,
    replay_buffer: ReplayBuffer,
    replay_active: bool,
    vcam_sink: VirtualCameraSink,
    available_encoders: AvailableEncoders,
    recording_container: OutputContainer,
    displays: Vec<DisplayInfo>,
    windows: Vec<WindowInfo>,
    webcams: Vec<WebcamDeviceInfo>,
    audio_devices: Vec<AudioDeviceInfo>,
    selected_mic_idx: usize,
    selected_target: Option<CaptureTarget>,
    preview_image: Option<Arc<RenderImage>>,
    preview_polling: bool,
    audio_polling: bool,
    transition_started_at: Option<Instant>,
    selected_source_id: Option<SourceId>,
    scene_counter: u32,
    source_counter: u32,
    rename_cursor: usize,
    show_onboarding: bool,
    status_message: String,
}

impl StudioView {
    /// Creates a new studio view backed by the centralized [`AppState`].
    #[must_use]
    pub(crate) fn new(state: AppState) -> Self {
        let capture_backend = XcapCaptureBackend::new();
        let audio_engine = CpalAudioEngine::new();
        let displays = capture_backend.list_displays().unwrap_or_default();
        let windows = capture_backend.list_windows().unwrap_or_default();
        let webcams = list_webcam_devices();
        let audio_devices = audio_engine.list_input_devices().unwrap_or_default();
        let available_encoders = AvailableEncoders::probe();
        let selected_target = displays
            .iter()
            .find(|d| d.is_primary)
            .or_else(|| displays.first())
            .map(|d| CaptureTarget::Display { display_id: d.id });

        let rec_dir = default_recordings_dir();
        let status_message = match recover_incomplete_recordings(&rec_dir) {
            Ok(recovered) if !recovered.is_empty() => {
                format!("Recovered {} incomplete recording(s)", recovered.len())
            }
            _ => "Ready".to_owned(),
        };

        let replay_seconds = state.config.replay_buffer_seconds;
        let container = state.config.container;
        let stream_config = StreamConfig {
            width: state.config.canvas_width,
            height: state.config.canvas_height,
            fps: state.config.fps.clamp(1, 60),
            encoder_profile: state.config.encoder,
            stream_key: SecretKey::new(std::env::var("RUSTYOBS_STREAM_KEY").unwrap_or_default()),
            ..StreamConfig::default()
        };

        Self {
            state,
            profiles: ProfileManager::default(),
            hotkeys: HotkeyMap::default(),
            plugins: PluginHost::new(),
            capture_backend,
            audio_engine,
            recorder: None,
            streamer: None,
            stream_config,
            replay_buffer: ReplayBuffer::new(replay_seconds),
            replay_active: false,
            vcam_sink: VirtualCameraSink::default(),
            available_encoders,
            recording_container: container,
            displays,
            windows,
            webcams,
            audio_devices,
            selected_mic_idx: 0,
            selected_target,
            preview_image: None,
            preview_polling: false,
            audio_polling: false,
            transition_started_at: None,
            selected_source_id: None,
            scene_counter: 2,
            source_counter: 1,
            rename_cursor: 0,
            show_onboarding: false,
            status_message,
        }
    }

    fn refresh_targets(&mut self, cx: &mut Context<Self>) {
        match self.capture_backend.list_displays() {
            Ok(displays) => self.displays = displays,
            Err(err) => {
                tracing::warn!(error = %err, "failed to enumerate displays");
                self.status_message = err.to_string();
            }
        }
        if let Ok(windows) = self.capture_backend.list_windows() {
            self.windows = windows;
        }
        self.webcams = list_webcam_devices();
        if let Ok(devices) = self.audio_engine.list_input_devices() {
            self.audio_devices = devices;
            if self.selected_mic_idx >= self.audio_devices.len() {
                self.selected_mic_idx = 0;
            }
        }

        if self.selected_target.is_none()
            && let Some(d) = self.displays.first()
        {
            self.selected_target = Some(CaptureTarget::Display { display_id: d.id });
        }
        self.status_message = format!(
            "Found {} display(s), {} window(s), {} cam(s), {} audio input(s)",
            self.displays.len(),
            self.windows.len(),
            self.webcams.len(),
            self.audio_devices.len()
        );
        cx.notify();
    }

    fn persist_workspace(&self) {
        let _ = self.state.scenes.save_to_path(&default_scenes_path());
        let _ = self.state.config.save_to_path(&default_config_path());
    }

    fn toggle_mic_capture(&mut self, cx: &mut Context<Self>) {
        if self.audio_engine.is_mic_active() {
            self.audio_engine.stop_mic();
            self.status_message = "Microphone stopped".to_owned();
            cx.notify();
            return;
        }
        let dev_id = self
            .audio_devices
            .get(self.selected_mic_idx)
            .map(|d| d.id.as_str());
        match self
            .audio_engine
            .start_mic(dev_id, TARGET_AUDIO_SAMPLE_RATE)
        {
            Ok(()) => {
                self.status_message = "Microphone capture active".to_owned();
                self.spawn_audio_meter_loop(cx);
            }
            Err(err) => {
                tracing::warn!(error = %err, "failed to start microphone capture");
                self.status_message = err.to_string();
            }
        }
        cx.notify();
    }

    fn toggle_system_audio(&mut self, cx: &mut Context<Self>) {
        if self.audio_engine.is_system_active() {
            self.audio_engine.stop_system_audio();
            self.status_message = "System audio stopped".to_owned();
            cx.notify();
            return;
        }
        match self
            .audio_engine
            .start_system_audio(None, TARGET_AUDIO_SAMPLE_RATE)
        {
            Ok(()) => {
                self.status_message = "System audio capture active".to_owned();
                self.spawn_audio_meter_loop(cx);
            }
            Err(err) => {
                tracing::warn!(error = %err, "failed to start system audio capture");
                self.status_message = err.to_string();
            }
        }
        cx.notify();
    }

    fn cycle_mic_device(&mut self, cx: &mut Context<Self>) {
        if self.audio_devices.is_empty() {
            self.status_message = "No audio input devices found".to_owned();
            cx.notify();
            return;
        }
        self.selected_mic_idx = (self.selected_mic_idx + 1) % self.audio_devices.len();
        let name = self.audio_devices[self.selected_mic_idx].name.clone();
        self.status_message = format!("Selected mic: {name}");
        if self.audio_engine.is_mic_active() {
            let dev_id = self.audio_devices[self.selected_mic_idx].id.clone();
            if let Err(err) = self
                .audio_engine
                .start_mic(Some(&dev_id), TARGET_AUDIO_SAMPLE_RATE)
            {
                self.status_message = err.to_string();
            }
        }
        cx.notify();
    }

    fn spawn_audio_meter_loop(&mut self, cx: &mut Context<Self>) {
        if self.audio_polling {
            return;
        }
        self.audio_polling = true;

        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(AUDIO_METER_POLL_INTERVAL)
                    .await;

                let keep_running = this.update(cx, |view, cx| {
                    let mic_filter = view
                        .state
                        .audio_mixer
                        .channels()
                        .get(1)
                        .map(|c| c.filter)
                        .unwrap_or_default();
                    let sys_filter = view
                        .state
                        .audio_mixer
                        .channels()
                        .first()
                        .map(|c| c.filter)
                        .unwrap_or_default();

                    while let Some(mut buf) = view.audio_engine.try_recv_mic_buffer() {
                        mic_filter.process_in_place(&mut buf.samples);
                        view.fan_out_audio(buf);
                    }
                    while let Some(mut buf) = view.audio_engine.try_recv_system_buffer() {
                        sys_filter.process_in_place(&mut buf.samples);
                        view.fan_out_audio(buf);
                    }

                    while let Some(event) = view.audio_engine.try_recv_event() {
                        match event {
                            AudioCaptureEvent::Disconnected { bus, reason }
                            | AudioCaptureEvent::Error { bus, reason } => {
                                if bus == "mic" {
                                    view.audio_engine.stop_mic();
                                } else {
                                    view.audio_engine.stop_system_audio();
                                }
                                view.status_message = format!("Audio {bus} disconnected: {reason}");
                            }
                            AudioCaptureEvent::Stopped { .. } => {}
                        }
                    }

                    let active =
                        view.audio_engine.is_mic_active() || view.audio_engine.is_system_active();
                    if !active {
                        view.audio_polling = false;
                        cx.notify();
                        return false;
                    }
                    cx.notify();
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

    fn fan_out_audio(&mut self, buf: rustyobs_core::AudioBuffer) {
        if let Some(ref recorder) = self.recorder {
            recorder.push_audio_buffer(buf.clone());
        }
        if let Some(ref streamer) = self.streamer {
            streamer.push_audio_buffer(buf.clone());
        }
        if self.replay_active {
            self.replay_buffer.push_audio(buf);
        }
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

                    let mut should_notify = view.transition_started_at.is_some();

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

                    if let Some(raw_frame) = view.capture_backend.try_recv_frame() {
                        let width = raw_frame.width;
                        let height = raw_frame.height;
                        // Single Arc share across recorder, streamer, replay buffer, and virtual camera.
                        let shared = raw_frame.into_shared();
                        if let Some(ref mut recorder) = view.recorder {
                            recorder.push_shared_video_frame(Arc::clone(&shared));
                        }
                        if let Some(ref streamer) = view.streamer {
                            streamer.push_shared_video_frame(Arc::clone(&shared));
                        }
                        if view.replay_active {
                            view.replay_buffer.push_frame(Arc::clone(&shared));
                        }
                        if view.vcam_sink.state() == VirtualCameraState::Active {
                            view.vcam_sink.publish_frame(Arc::clone(&shared));
                        }

                        let bgra = shared.to_bgra_bytes();
                        if let Some(rgba) = image::RgbaImage::from_raw(width, height, bgra) {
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
        let is_scene_switch = matches!(command, AppCommand::SelectScene { .. });
        match self.state.apply_with_plugins(command, &mut self.plugins) {
            Ok(events) => {
                self.sync_selected_source();
                if is_scene_switch {
                    self.transition_started_at = Some(Instant::now());
                }
                self.persist_workspace();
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

    fn apply_transform_op(&mut self, op: TransformOp, cx: &mut Context<Self>) {
        let Some(scene) = self.state.scenes.active_scene() else {
            return;
        };
        let Some(source_id) = self.selected_source_id.clone() else {
            return;
        };
        let Some(source) = scene.sources.iter().find(|s| s.id == source_id) else {
            return;
        };

        let mut next = source.transform;
        match op {
            TransformOp::Move(dx, dy) => {
                next.x += dx;
                next.y += dy;
            }
            TransformOp::Resize(delta) => {
                next.width += delta;
                next.height += delta;
            }
            TransformOp::CropStep(delta) => {
                next.crop.left += delta;
                next.crop.right += delta;
                next.crop.top += delta;
                next.crop.bottom += delta;
            }
            TransformOp::ResetCrop => {
                next.crop = SourceCrop::default();
            }
            TransformOp::ToggleAspect => {
                next.preserve_aspect = !next.preserve_aspect;
            }
            TransformOp::Reset => {
                next = SourceTransform::default();
            }
        }

        self.dispatch(
            AppCommand::UpdateSourceTransform {
                scene_id: scene.id.clone(),
                source_id,
                transform: next,
            },
            "Updated source transform",
            cx,
        );
    }

    fn handle_key_down(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) {
        let mods = event.keystroke.modifiers;
        let cmd_or_ctrl = mods.platform || mods.control;
        let Some(action) = self
            .hotkeys
            .match_key(&event.keystroke.key, cmd_or_ctrl, mods.shift)
        else {
            return;
        };

        match action {
            HotkeyAction::ToggleRecording => self.toggle_recording(cx),
            HotkeyAction::ToggleStreaming => self.toggle_streaming(cx),
            HotkeyAction::ToggleCapture => self.toggle_capture(cx),
            HotkeyAction::SaveReplayBuffer => self.save_replay_now(cx),
            HotkeyAction::ToggleMuteMic => {
                if let Some(mic) = self.state.audio_mixer.channels().get(1) {
                    let id = mic.id.clone();
                    let next = !mic.muted;
                    self.dispatch(
                        AppCommand::SetAudioMuted {
                            channel_id: id,
                            muted: next,
                        },
                        "Toggled mic mute (hotkey)",
                        cx,
                    );
                }
            }
            HotkeyAction::NextScene => {
                if let Some((_, idx, len)) = self.active_scene_index()
                    && len > 1
                {
                    let next_id = self.state.scenes.scenes()[(idx + 1) % len].id.clone();
                    self.dispatch(
                        AppCommand::SelectScene { scene_id: next_id },
                        "Switched scene (hotkey)",
                        cx,
                    );
                }
            }
        }
    }

    fn cycle_encoder_profile(&mut self, cx: &mut Context<Self>) {
        let next = self.state.config.encoder.next();
        self.state.config.encoder = next;
        self.stream_config.encoder_profile = next;
        let (codec, hw) = self.available_encoders.resolve_codec(next, false);
        self.persist_workspace();
        self.status_message = format!("Encoder: {} -> {codec} (hw={hw})", next.label());
        cx.notify();
    }

    fn cycle_profile(&mut self, cx: &mut Context<Self>) {
        let list = self.profiles.profiles();
        let cur_idx = list
            .iter()
            .position(|p| p.name == self.profiles.active_name())
            .unwrap_or(0);
        let next_name = list[(cur_idx + 1) % list.len()].name.clone();
        if let Ok(cfg) = self.profiles.select_profile(&next_name) {
            self.state.config = cfg.clone();
            self.persist_workspace();
            self.status_message = format!("Profile: {next_name}");
            cx.notify();
        }
    }

    fn toggle_replay_buffer(&mut self, cx: &mut Context<Self>) {
        self.replay_active = !self.replay_active;
        if !self.replay_active {
            self.replay_buffer.clear();
        }
        self.status_message = if self.replay_active {
            format!(
                "Replay Buffer armed ({}s window)",
                self.state.config.replay_buffer_seconds
            )
        } else {
            "Replay Buffer stopped".to_owned()
        };
        cx.notify();
    }

    fn save_replay_now(&mut self, cx: &mut Context<Self>) {
        let cfg = RecordingConfig {
            container: self.recording_container,
            encoder_profile: self.state.config.encoder,
            fps: self.state.config.fps.clamp(1, 60),
            ..RecordingConfig::default()
        };
        match self.replay_buffer.save_replay(cfg) {
            Ok(summary) => {
                self.status_message = format!(
                    "Replay saved: {} ({} frames)",
                    summary.output_path.display(),
                    summary.frames_encoded
                );
            }
            Err(err) => self.status_message = err.to_string(),
        }
        cx.notify();
    }

    fn toggle_virtual_camera(&mut self, cx: &mut Context<Self>) {
        if self.vcam_sink.state() == VirtualCameraState::Active {
            self.vcam_sink.stop();
            self.status_message = "Virtual Camera stopped".to_owned();
        } else if self.vcam_sink.start().is_ok() {
            self.status_message = format!(
                "Virtual Camera active · {}",
                VirtualCameraSink::platform_driver_note()
            );
        }
        cx.notify();
    }

    fn toggle_streaming(&mut self, cx: &mut Context<Self>) {
        if self.state.streaming_state == StreamingState::Live {
            if let Some(streamer) = self.streamer.take() {
                let stats = streamer.stats();
                streamer.stop();
                self.status_message = format!(
                    "Stream stopped ({} frames sent, {} dropped)",
                    stats.frames_sent, stats.frames_dropped
                );
            }
            self.dispatch(AppCommand::StopStreaming, "Streaming stopped", cx);
            return;
        }

        if self.state.capture_state != CaptureState::Active {
            self.start_capture_session(cx);
            if self.state.capture_state != CaptureState::Active {
                return;
            }
        }

        let metrics = self.capture_backend.metrics();
        if metrics.last_width > 0 && metrics.last_height > 0 {
            self.stream_config.width = metrics.last_width;
            self.stream_config.height = metrics.last_height;
        }
        self.stream_config.encoder_profile = self.state.config.encoder;
        self.stream_config.include_audio =
            self.audio_engine.is_mic_active() || self.audio_engine.is_system_active();

        match FfmpegStreamer::start(self.stream_config.clone()) {
            Ok(streamer) => {
                let codec = streamer.codec_used();
                self.streamer = Some(streamer);
                self.dispatch(
                    AppCommand::StartStreaming,
                    &format!("Streaming live ({codec})"),
                    cx,
                );
            }
            Err(err) => {
                tracing::warn!(error = %err, "cannot start RTMP stream");
                self.status_message = format!("{err} (set RUSTYOBS_STREAM_KEY env var)");
                cx.notify();
            }
        }
    }

    fn toggle_recording(&mut self, cx: &mut Context<Self>) {
        if self.state.recording_state == RecordingState::Recording {
            if let Some(recorder) = self.recorder.take() {
                match recorder.stop() {
                    Ok(summary) => {
                        self.status_message = format!(
                            "Saved {} [{} hw={}] ({} frames, {} KB)",
                            summary.output_path.display(),
                            summary.codec_used,
                            summary.hardware_accelerated,
                            summary.frames_encoded,
                            summary.bytes_written / 1024
                        );
                    }
                    Err(err) => {
                        tracing::error!(error = %err, "recording stop failed");
                        self.status_message = err.to_string();
                    }
                }
            }
            self.dispatch(AppCommand::StopRecording, "Recording stopped", cx);
            return;
        }

        if self.state.capture_state != CaptureState::Active {
            self.start_capture_session(cx);
            if self.state.capture_state != CaptureState::Active {
                return;
            }
        }

        let metrics = self.capture_backend.metrics();
        let (width, height) = if metrics.last_width > 0 && metrics.last_height > 0 {
            (metrics.last_width, metrics.last_height)
        } else {
            (
                self.state.config.canvas_width,
                self.state.config.canvas_height,
            )
        };

        let include_audio =
            self.audio_engine.is_mic_active() || self.audio_engine.is_system_active();
        let rec_config = RecordingConfig {
            container: self.recording_container,
            encoder_profile: self.state.config.encoder,
            width,
            height,
            fps: self.state.config.fps.clamp(1, 60),
            include_audio,
            ..RecordingConfig::default()
        };

        match FfmpegRecorder::start(rec_config, width, height) {
            Ok(recorder) => {
                let codec = recorder.codec_used();
                let hw = recorder.is_hardware_accelerated();
                self.recorder = Some(recorder);
                self.dispatch(
                    AppCommand::StartRecording,
                    &format!("Recording ({codec}, hw={hw})"),
                    cx,
                );
            }
            Err(err) => {
                tracing::error!(error = %err, "failed to start recording");
                self.status_message = err.to_string();
                cx.notify();
            }
        }
    }

    fn toggle_container(&mut self, cx: &mut Context<Self>) {
        if self.state.recording_state == RecordingState::Recording {
            self.status_message = "Stop recording before changing container format".to_owned();
            cx.notify();
            return;
        }
        self.recording_container = match self.recording_container {
            OutputContainer::Mkv => OutputContainer::Mp4,
            OutputContainer::Mp4 => OutputContainer::Mkv,
        };
        self.state.config.container = self.recording_container;
        self.persist_workspace();
        self.status_message = format!(
            "Recording container set to {}",
            self.recording_container.extension().to_uppercase()
        );
        cx.notify();
    }

    fn render_toolbar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let active_scene_name = self
            .state
            .scenes
            .active_scene()
            .map_or("None", |s| s.name.as_str())
            .to_owned();
        let capture_active = self.state.capture_state == CaptureState::Active;
        let (codec_name, hw) = self
            .available_encoders
            .resolve_codec(self.state.config.encoder, false);

        div()
            .flex()
            .items_center()
            .justify_between()
            .w_full()
            .px(px(14.0))
            .py(px(7.0))
            .bg(rgb(theme::BG_PANEL))
            .border_b_1()
            .border_color(rgb(theme::BORDER_SUBTLE))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(
                        div()
                            .text_size(px(15.0))
                            .text_color(rgb(theme::TEXT_PRIMARY))
                            .child("rustyOBS"),
                    )
                    .child(
                        div()
                            .px(px(7.0))
                            .py(px(2.0))
                            .rounded(px(4.0))
                            .bg(rgb(theme::BG_ELEVATED))
                            .text_size(px(11.0))
                            .text_color(rgb(theme::TEXT_SECONDARY))
                            .child(platform::active_platform_name()),
                    )
                    .child(
                        div()
                            .px(px(7.0))
                            .py(px(2.0))
                            .rounded(px(4.0))
                            .bg(rgb(theme::ACCENT_BLUE_SOFT))
                            .text_size(px(11.0))
                            .text_color(rgb(theme::TEXT_PRIMARY))
                            .child(format!("Scene: {active_scene_name}")),
                    )
                    .child(action_button(
                        "toolbar-profile",
                        &format!("Profile: {}", self.profiles.active_name()),
                        theme::BG_ELEVATED,
                        |this, cx| this.cycle_profile(cx),
                        cx,
                    )),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .child(action_button(
                        "toolbar-encoder",
                        &format!("Enc: {codec_name} (hw={hw})"),
                        theme::BG_ELEVATED,
                        |this, cx| this.cycle_encoder_profile(cx),
                        cx,
                    ))
                    .child(action_button(
                        "toolbar-refresh",
                        "Refresh",
                        theme::BG_ELEVATED,
                        |this, cx| this.refresh_targets(cx),
                        cx,
                    ))
                    .child(action_button(
                        "toolbar-help",
                        if self.show_onboarding {
                            "Close Help"
                        } else {
                            "Help"
                        },
                        theme::BG_ELEVATED,
                        |this, cx| {
                            this.show_onboarding = !this.show_onboarding;
                            cx.notify();
                        },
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
            let short_title: String = w.title.chars().take(20).collect();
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
            .py(px(5.0))
            .gap(px(6.0))
            .bg(rgb(theme::BG_APP))
            .border_b_1()
            .border_color(rgb(theme::BORDER_SUBTLE))
            .child(
                div()
                    .text_size(px(11.0))
                    .text_color(rgb(theme::TEXT_MUTED))
                    .child("Target:"),
            )
            .children(chips)
    }

    fn render_onboarding_banner(&self) -> impl IntoElement {
        div()
            .flex()
            .flex_col()
            .w_full()
            .px(px(14.0))
            .py(px(8.0))
            .gap(px(4.0))
            .bg(rgb(theme::ACCENT_BLUE_SOFT))
            .border_b_1()
            .border_color(rgb(theme::BORDER_ACTIVE))
            .text_size(px(11.0))
            .child(format!("Permissions: {}", platform::screen_permission_guidance()))
            .child(format!(
                "Hotkeys: Cmd/Ctrl+R Record · Cmd/Ctrl+Shift+S Stream · Cmd/Ctrl+K Capture · Cmd/Ctrl+B Save Replay · Cmd/Ctrl+M Mute Mic · Webcams detected: {}",
                self.webcams.len()
            ))
    }

    fn render_preview_canvas(&self, window: &Window) -> impl IntoElement {
        let active_scene = self.state.scenes.active_scene();
        let scene_name = active_scene
            .map_or("No Active Scene", |s| s.name.as_str())
            .to_owned();

        let viewport = window.viewport_size();
        let avail_w = (f32::from(viewport.width) - 48.0).max(320.0);
        let avail_h = (f32::from(viewport.height) - 410.0).max(170.0);
        let stage_rect = fit_aspect_ratio(
            self.state.config.canvas_width as f32,
            self.state.config.canvas_height as f32,
            0.0,
            0.0,
            avail_w,
            avail_h,
        );

        let transition = self.state.scenes.transition;
        let progress = match self.transition_started_at {
            Some(started) if transition.duration_ms > 0 => {
                (started.elapsed().as_millis() as f32 / transition.duration_ms as f32).min(1.0)
            }
            _ => 1.0,
        };

        let layers = active_scene
            .map(|scene| {
                PreviewRenderer::compose_transition(
                    scene,
                    stage_rect.width,
                    stage_rect.height,
                    transition.kind,
                    progress,
                )
            })
            .unwrap_or_default();

        let metrics = self.capture_backend.metrics();
        let capture_badge = match self.state.capture_state {
            CaptureState::Active => {
                if metrics.last_width > 0 {
                    format!(
                        "LIVE · {}x{} · {} frames ({} dropped) · {} layers",
                        metrics.last_width,
                        metrics.last_height,
                        metrics.frames_received,
                        metrics.frames_dropped,
                        layers.len()
                    )
                } else {
                    "CAPTURE ACTIVE · WAITING FOR FIRST FRAME".to_owned()
                }
            }
            CaptureState::Idle => format!(
                "PREVIEW IDLE · {} layer(s) · {}",
                layers.len(),
                transition.kind.label()
            ),
            CaptureState::Starting => "STARTING CAPTURE".to_owned(),
            CaptureState::Stopping => "STOPPING CAPTURE".to_owned(),
        };

        let compositor_stage = if layers.is_empty() {
            div()
                .flex()
                .w(px(stage_rect.width))
                .h(px(stage_rect.height))
                .bg(rgb(theme::BG_PREVIEW_STAGE))
                .border_1()
                .border_color(rgb(theme::BORDER_SUBTLE))
                .justify_center()
                .items_center()
                .text_size(px(13.0))
                .text_color(rgb(theme::TEXT_MUTED))
                .child("Add a Capture or Overlay source below, or click Start Capture.")
        } else {
            let selected_id = self.selected_source_id.as_ref();
            let mut stage = div()
                .relative()
                .w(px(stage_rect.width))
                .h(px(stage_rect.height))
                .bg(rgb(theme::BG_PREVIEW_CANVAS))
                .border_1()
                .border_color(rgb(theme::BORDER_SUBTLE))
                .overflow_hidden();

            for layer in layers {
                let is_selected = selected_id == Some(&layer.source_id);
                let border_color = if is_selected {
                    theme::BORDER_ACTIVE
                } else {
                    theme::BORDER_SUBTLE
                };

                let mut layer_box = div()
                    .absolute()
                    .left(px(layer.bounds.x))
                    .top(px(layer.bounds.y))
                    .w(px(layer.bounds.width))
                    .h(px(layer.bounds.height))
                    .opacity(layer.opacity)
                    .border_1()
                    .border_color(rgb(border_color))
                    .overflow_hidden();

                match layer.kind {
                    SourceKind::LiveCapture => {
                        if let Some(ref preview) = self.preview_image {
                            let fit = if layer.preserve_aspect {
                                ObjectFit::Contain
                            } else {
                                ObjectFit::Fill
                            };
                            layer_box = layer_box
                                .child(img(Arc::clone(preview)).size_full().object_fit(fit));
                        } else {
                            layer_box = layer_box
                                .flex()
                                .justify_center()
                                .items_center()
                                .bg(rgb(theme::BG_ELEVATED))
                                .text_size(px(12.0))
                                .text_color(rgb(theme::TEXT_SECONDARY))
                                .child(format!("{} (Idle)", layer.name));
                        }
                    }
                    SourceKind::Webcam { device_id } => {
                        layer_box = layer_box
                            .flex()
                            .justify_center()
                            .items_center()
                            .bg(rgb(theme::BG_ELEVATED))
                            .text_size(px(12.0))
                            .text_color(rgb(theme::TEXT_PRIMARY))
                            .child(format!("Webcam: {} ({})", layer.name, device_id));
                    }
                    SourceKind::ColorOverlay { color_hex } => {
                        layer_box = layer_box
                            .flex()
                            .justify_center()
                            .items_center()
                            .bg(rgb(color_hex))
                            .text_size(px(12.0))
                            .text_color(rgb(theme::TEXT_PRIMARY))
                            .child(layer.name);
                    }
                }

                stage = stage.child(layer_box);
            }
            stage
        };

        div()
            .flex()
            .flex_1()
            .flex_col()
            .w_full()
            .px(px(12.0))
            .py(px(6.0))
            .gap(px(5.0))
            .bg(rgb(theme::BG_PREVIEW_STAGE))
            .justify_center()
            .items_center()
            .child(
                div()
                    .flex()
                    .w(px(stage_rect.width))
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
            .child(compositor_stage)
    }

    fn render_scenes_panel(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let active_id = self.state.scenes.active_scene_id().cloned();
        let transition_label = self.state.scenes.transition.kind.label();

        let header_actions = div()
            .flex()
            .gap(px(3.0))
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
                "scene-dup",
                "Dup",
                theme::BG_PANEL,
                |this, cx| {
                    if let Some((id, _, _)) = this.active_scene_index() {
                        this.dispatch(
                            AppCommand::DuplicateScene { scene_id: id },
                            "Duplicated scene",
                            cx,
                        );
                    }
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
                "Ren",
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
            .child(action_button(
                "scene-transition",
                transition_label,
                theme::BG_PANEL,
                |this, cx| {
                    let next = SceneTransition {
                        kind: this.state.scenes.transition.kind.next(),
                        duration_ms: 250,
                    };
                    this.dispatch(
                        AppCommand::SetTransition { transition: next },
                        "Updated transition",
                        cx,
                    );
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
            .gap(px(3.0))
            .child(action_button(
                "source-add",
                "+Cap",
                theme::BG_PANEL,
                |this, cx| {
                    if let Some(scene_id) = this.state.scenes.active_scene_id().cloned() {
                        let name = format!("Display Capture {}", this.source_counter);
                        this.source_counter += 1;
                        this.dispatch(
                            AppCommand::AddSource { scene_id, name },
                            "Added capture source",
                            cx,
                        );
                    }
                },
                cx,
            ))
            .child(action_button(
                "source-add-overlay",
                "+Layer",
                theme::BG_PANEL,
                |this, cx| {
                    if let Some(scene_id) = this.state.scenes.active_scene_id().cloned() {
                        let seq = this.source_counter;
                        this.source_counter += 1;
                        let color_hex = OVERLAY_COLORS[(seq as usize) % OVERLAY_COLORS.len()];
                        let offset = 0.05 * ((seq % 5) as f32);
                        this.dispatch(
                            AppCommand::AddOverlaySource {
                                scene_id,
                                name: format!("Overlay {seq}"),
                                kind: SourceKind::ColorOverlay { color_hex },
                                transform: SourceTransform {
                                    x: 0.60 - offset,
                                    y: 0.65 - offset,
                                    width: 0.35,
                                    height: 0.25,
                                    preserve_aspect: false,
                                    crop: SourceCrop::default(),
                                },
                            },
                            "Added overlay layer",
                            cx,
                        );
                    }
                },
                cx,
            ))
            .child(action_button(
                "source-add-cam",
                "+Cam",
                theme::BG_PANEL,
                |this, cx| {
                    if let Some(scene_id) = this.state.scenes.active_scene_id().cloned() {
                        let cam = this.webcams.first();
                        let name = cam
                            .map(|c| c.name.clone())
                            .unwrap_or_else(|| "Webcam".to_owned());
                        let device_id = cam.map(|c| c.id.clone()).unwrap_or_else(|| "0".to_owned());
                        this.dispatch(
                            AppCommand::AddOverlaySource {
                                scene_id,
                                name,
                                kind: SourceKind::Webcam { device_id },
                                transform: SourceTransform {
                                    x: 0.70,
                                    y: 0.68,
                                    width: 0.26,
                                    height: 0.26,
                                    preserve_aspect: true,
                                    crop: SourceCrop::default(),
                                },
                            },
                            "Added webcam source",
                            cx,
                        );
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
                    .child("Click +Cap, +Layer, or +Cam")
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

        let transform_bar = div()
            .flex()
            .items_center()
            .flex_wrap()
            .gap(px(3.0))
            .px(px(6.0))
            .py(px(4.0))
            .border_t_1()
            .border_color(rgb(theme::BORDER_SUBTLE))
            .bg(rgb(theme::BG_ELEVATED))
            .child(action_button(
                "xf-left",
                "←",
                theme::BG_PANEL,
                |this, cx| this.apply_transform_op(TransformOp::Move(-0.05, 0.0), cx),
                cx,
            ))
            .child(action_button(
                "xf-right",
                "→",
                theme::BG_PANEL,
                |this, cx| this.apply_transform_op(TransformOp::Move(0.05, 0.0), cx),
                cx,
            ))
            .child(action_button(
                "xf-up",
                "↑",
                theme::BG_PANEL,
                |this, cx| this.apply_transform_op(TransformOp::Move(0.0, -0.05), cx),
                cx,
            ))
            .child(action_button(
                "xf-down",
                "↓",
                theme::BG_PANEL,
                |this, cx| this.apply_transform_op(TransformOp::Move(0.0, 0.05), cx),
                cx,
            ))
            .child(action_button(
                "xf-shrink",
                "-Sz",
                theme::BG_PANEL,
                |this, cx| this.apply_transform_op(TransformOp::Resize(-0.1), cx),
                cx,
            ))
            .child(action_button(
                "xf-grow",
                "+Sz",
                theme::BG_PANEL,
                |this, cx| this.apply_transform_op(TransformOp::Resize(0.1), cx),
                cx,
            ))
            .child(action_button(
                "xf-crop",
                "Crop+",
                theme::BG_PANEL,
                |this, cx| this.apply_transform_op(TransformOp::CropStep(0.05), cx),
                cx,
            ))
            .child(action_button(
                "xf-uncrop",
                "Uncrop",
                theme::BG_PANEL,
                |this, cx| this.apply_transform_op(TransformOp::ResetCrop, cx),
                cx,
            ))
            .child(action_button(
                "xf-aspect",
                "Asp",
                theme::BG_PANEL,
                |this, cx| this.apply_transform_op(TransformOp::ToggleAspect, cx),
                cx,
            ))
            .child(action_button(
                "xf-reset",
                "Rst",
                theme::BG_PANEL,
                |this, cx| this.apply_transform_op(TransformOp::Reset, cx),
                cx,
            ));

        panel_shell("Sources", Some(header_actions))
            .child(body)
            .child(transform_bar)
    }

    fn render_audio_mixer_panel(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let mic_active = self.audio_engine.is_mic_active();
        let sys_active = self.audio_engine.is_system_active();
        let mic_label = self
            .audio_devices
            .get(self.selected_mic_idx)
            .map_or("No Mic", |d| d.name.as_str())
            .chars()
            .take(10)
            .collect::<String>();

        let header_actions = div()
            .flex()
            .gap(px(3.0))
            .child(action_button(
                "audio-dev-cycle",
                &mic_label,
                theme::BG_PANEL,
                |this, cx| this.cycle_mic_device(cx),
                cx,
            ))
            .child(action_button(
                "audio-mic-toggle",
                if mic_active { "Mic:ON" } else { "Mic:OFF" },
                if mic_active {
                    theme::STATUS_LIVE
                } else {
                    theme::BG_PANEL
                },
                |this, cx| this.toggle_mic_capture(cx),
                cx,
            ))
            .child(action_button(
                "audio-sys-toggle",
                if sys_active { "Sys:ON" } else { "Sys:OFF" },
                if sys_active {
                    theme::STATUS_LIVE
                } else {
                    theme::BG_PANEL
                },
                |this, cx| this.toggle_system_audio(cx),
                cx,
            ))
            .into_any_element();

        let mic_raw = self.audio_engine.mic_peak_raw();
        let sys_raw = self.audio_engine.system_peak_raw();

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
                let filter_id = ch.id.clone();
                let current_vol = ch.volume_percent;
                let next_muted = !ch.muted;
                let next_filter = AudioFilterConfig {
                    enabled: !ch.filter.enabled,
                    ..ch.filter
                };

                let raw_peak = if ch.id.as_str() == "audio-mic" {
                    mic_raw
                } else {
                    sys_raw
                };
                let meter_percent = if ch.muted {
                    0
                } else {
                    ((u16::from(raw_peak) * u16::from(ch.volume_percent)) / 100) as u8
                };
                let meter_color = if meter_percent > 85 {
                    theme::STATUS_RECORDING
                } else if meter_percent > 65 {
                    theme::STATUS_WARNING
                } else {
                    theme::STATUS_LIVE
                };

                div()
                    .flex()
                    .flex_col()
                    .gap(px(4.0))
                    .p(px(6.0))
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
                                        format!("{}% · {}dB", ch.volume_percent, meter_percent)
                                    }),
                            ),
                    )
                    .child(
                        div()
                            .w_full()
                            .h(px(5.0))
                            .rounded(px(3.0))
                            .bg(rgb(theme::BG_PREVIEW_STAGE))
                            .overflow_hidden()
                            .child(
                                div()
                                    .h_full()
                                    .w(px(f32::from(meter_percent) * 1.8))
                                    .bg(rgb(meter_color)),
                            ),
                    )
                    .child(
                        div()
                            .w_full()
                            .h(px(4.0))
                            .rounded(px(2.0))
                            .bg(rgb(theme::BG_PREVIEW_STAGE))
                            .overflow_hidden()
                            .child(div().h_full().w(px(f32::from(ch.volume_percent) * 1.8)).bg(
                                rgb(if ch.muted {
                                    theme::TEXT_MUTED
                                } else {
                                    theme::ACCENT_BLUE
                                }),
                            )),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(3.0))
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
                            ))
                            .child(action_button(
                                ("audio-dsp", idx),
                                if ch.filter.enabled { "DSP:ON" } else { "DSP" },
                                if ch.filter.enabled {
                                    theme::ACCENT_BLUE_SOFT
                                } else {
                                    theme::BG_PANEL
                                },
                                move |this, cx| {
                                    this.dispatch(
                                        AppCommand::SetAudioFilter {
                                            channel_id: filter_id.clone(),
                                            filter: next_filter,
                                        },
                                        "Toggled audio filter",
                                        cx,
                                    );
                                },
                                cx,
                            )),
                    )
            });

        panel_shell("Audio Mixer", Some(header_actions)).child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .p(px(6.0))
                .gap(px(5.0))
                .children(channels),
        )
    }

    fn render_controls_panel(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let is_recording = self.state.recording_state == RecordingState::Recording;
        let is_streaming = self.state.streaming_state == StreamingState::Live;
        let vcam_active = self.vcam_sink.state() == VirtualCameraState::Active;
        let container_label = match self.recording_container {
            OutputContainer::Mkv => "MKV",
            OutputContainer::Mp4 => "MP4",
        };

        let header_actions = div()
            .flex()
            .gap(px(3.0))
            .child(action_button(
                "ctrl-format",
                container_label,
                theme::BG_PANEL,
                |this, cx| this.toggle_container(cx),
                cx,
            ))
            .child(action_button(
                "ctrl-bitrate",
                &format!("{}k", self.stream_config.bitrate_kbps),
                theme::BG_PANEL,
                |this, cx| {
                    this.stream_config.bitrate_kbps = if this.stream_config.bitrate_kbps >= 9_000 {
                        2_500
                    } else {
                        this.stream_config.bitrate_kbps + 1_500
                    };
                    this.status_message =
                        format!("Stream bitrate: {} kbps", this.stream_config.bitrate_kbps);
                    cx.notify();
                },
                cx,
            ))
            .into_any_element();

        panel_shell("Controls", Some(header_actions)).child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .p(px(6.0))
                .gap(px(5.0))
                .child(control_button(
                    "ctrl-record",
                    if is_recording {
                        "Stop Recording"
                    } else {
                        "Start Recording"
                    },
                    is_recording,
                    theme::STATUS_RECORDING,
                    |this, cx| this.toggle_recording(cx),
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
                    |this, cx| this.toggle_streaming(cx),
                    cx,
                ))
                .child(
                    div()
                        .flex()
                        .gap(px(4.0))
                        .child(action_button(
                            "ctrl-replay-arm",
                            if self.replay_active {
                                "Replay: ON"
                            } else {
                                "Replay: OFF"
                            },
                            if self.replay_active {
                                theme::ACCENT_BLUE_SOFT
                            } else {
                                theme::BG_ELEVATED
                            },
                            |this, cx| this.toggle_replay_buffer(cx),
                            cx,
                        ))
                        .child(action_button(
                            "ctrl-replay-save",
                            "Save Replay",
                            theme::BG_ELEVATED,
                            |this, cx| this.save_replay_now(cx),
                            cx,
                        ))
                        .child(action_button(
                            "ctrl-vcam",
                            if vcam_active { "VCam: ON" } else { "VCam" },
                            if vcam_active {
                                theme::STATUS_LIVE
                            } else {
                                theme::BG_ELEVATED
                            },
                            |this, cx| this.toggle_virtual_camera(cx),
                            cx,
                        )),
                ),
        )
    }

    fn render_status_bar(&self) -> impl IntoElement {
        let rec_label = match self.state.recording_state {
            RecordingState::Recording => "REC: ON",
            RecordingState::Stopped => "REC: OFF",
            RecordingState::Starting | RecordingState::Stopping => "REC: ...",
        };
        let live_label = if let Some(ref streamer) = self.streamer {
            let stats = streamer.stats();
            format!(
                "LIVE: {} ({}s · {} sent · {} drop · {} reconn)",
                if stats.connected { "ON" } else { "RECONN" },
                stats.uptime_ms / 1000,
                stats.frames_sent,
                stats.frames_dropped,
                stats.reconnects
            )
        } else {
            "LIVE: OFF".to_owned()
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
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut root = div()
            .id("studio-root")
            .flex()
            .flex_col()
            .size_full()
            .bg(rgb(theme::BG_APP))
            .text_color(rgb(theme::TEXT_PRIMARY))
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, _window, cx| {
                this.handle_key_down(event, cx);
            }))
            .child(self.render_toolbar(cx))
            .child(self.render_target_bar(cx));

        if self.show_onboarding {
            root = root.child(self.render_onboarding_banner());
        }

        root.child(self.render_preview_canvas(window))
            .child(
                div()
                    .flex()
                    .w_full()
                    .h(px(235.0))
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
    let bounds = gpui::Bounds::centered(None, gpui::size(px(1220.0), px(790.0)), cx);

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
