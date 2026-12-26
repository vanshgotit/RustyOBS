//! OBS Studio-faithful GPUI interface for rustyOBS (Phases 1–10).
//!
//! Layout matches OBS Studio's Yami dark theme:
//! - Left sidebar: Scenes dock (top) + Sources dock (bottom) with bottom toolbars
//! - Main right area: Preview Canvas + Source Context Bar + 3-dock bottom row
//!   (Audio Mixer, Scene Transitions, Controls)
//! - Bottom status bar: Recording/Streaming timers, encoder, and FPS

mod panels;
mod theme;

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use gpui::prelude::FluentBuilder;
use gpui::{
    AnyElement, App, AppContext, Context, InteractiveElement, IntoElement, KeyDownEvent,
    KeyUpEvent, MouseButton, MouseDownEvent, MouseMoveEvent, ObjectFit, ParentElement,
    PathPromptOptions, RenderImage, ScrollDelta, ScrollEvent, StatefulInteractiveElement, Styled,
    StyledImage, Window, div, img, px, rgb,
};
use rustyobs_core::audio::{
    AudioCaptureEvent, AudioDeviceInfo, AudioFilterConfig, AudioFilterProcessor, CpalAudioEngine,
};
use rustyobs_core::capture::{
    CaptureConfig, CaptureManager, CapturePipelineEvent, CaptureTarget, DisplayInfo,
    SyphonCaptureBackend, SyphonServerInfo, VirtualCameraSink, VirtualCameraState,
    WebcamCaptureBackend, WebcamDeviceInfo, WindowInfo, XcapCaptureBackend, list_webcam_devices,
};
use rustyobs_core::config::ProfileManager;
use rustyobs_core::core::{HotkeyAction, HotkeyMap};
use rustyobs_core::encoder::{
    AvailableEncoders, FfmpegRecorder, OutputContainer, RecordingConfig, ReplayBuffer,
    default_recordings_dir, recover_incomplete_recordings,
};
use rustyobs_core::plugins::PluginHost;
use rustyobs_core::renderer::{PreviewRenderer, fit_aspect_ratio};
use rustyobs_core::scenes::GameCaptureBackend;
use rustyobs_core::streaming::{FfmpegStreamer, SecretKey, StreamConfig};
use rustyobs_core::video::{CapturedFrame, VideoFilterConfig};
use rustyobs_core::{
    AppCommand, AppState, BlendMode, CaptureState, RecordingState, SceneCollection, SceneId,
    SceneTransition, SourceCrop, SourceId, SourceKind, SourceTransform, StreamingState,
    default_config_path, default_scenes_path, platform,
};
use smallvec::smallvec;
use sysinfo::{Disks, System};

use self::panels::{action_button, control_button, dock_shell};

const RENAME_PRESETS: [&str; 4] = ["Main Scene", "Screen Share", "Coding", "Presentation"];
const PREVIEW_POLL_INTERVAL: Duration = Duration::from_millis(16);
const AUDIO_METER_POLL_INTERVAL: Duration = Duration::from_millis(33);
const TARGET_AUDIO_SAMPLE_RATE: u32 = 48_000;

enum TransformOp {
    Move(f32, f32),
    Resize(f32),
    Rotate(f32),
    Center,
    CropStep(f32),
    ResetCrop,
    ToggleAspect,
    FlipHorizontal,
    FlipVertical,
    Reset,
}

const TOAST_DURATION: Duration = Duration::from_secs(6);

struct ToastNotification {
    title: String,
    detail: String,
    is_error: bool,
    expires_at: Instant,
}

#[derive(Debug, Clone)]
struct PreviewDrag {
    scene_id: SceneId,
    start_x: f32,
    start_y: f32,
    start_transforms: Vec<(SourceId, SourceTransform)>,
    canvas_width: f32,
    canvas_height: f32,
    resize: bool,
    scenes_before: SceneCollection,
}

#[derive(Debug, Clone, Copy, Default)]
struct SnapGuides {
    x: Option<f32>,
    y: Option<f32>,
}

#[derive(Debug, Clone, Copy, Default)]
struct SystemMetrics {
    cpu_percent: f32,
    memory_used_bytes: u64,
    memory_total_bytes: u64,
    disk_available_bytes: u64,
    disk_total_bytes: u64,
}

#[derive(Clone)]
struct MultiviewTile {
    name: String,
    active: bool,
    image: Arc<RenderImage>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SettingsPage {
    General,
    Appearance,
    Stream,
    Output,
    Audio,
    Video,
    Hotkeys,
    Accessibility,
    Advanced,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum BottomDock {
    Audio,
    Transitions,
    Controls,
}

/// Root GPUI view styled after OBS Studio.
pub(crate) struct StudioView {
    state: AppState,
    profiles: ProfileManager,
    hotkeys: HotkeyMap,
    plugins: PluginHost,
    capture_backend: XcapCaptureBackend,
    webcam_backends: HashMap<String, WebcamCaptureBackend>,
    syphon_backend: SyphonCaptureBackend,
    audio_engine: CpalAudioEngine,
    mic_filter_processor: AudioFilterProcessor,
    system_filter_processor: AudioFilterProcessor,
    push_to_talk_enabled: bool,
    push_to_talk_pressed: bool,
    recorder: Option<FfmpegRecorder>,
    recording_dimensions: (u32, u32),
    recording_started_at: Option<Instant>,
    recording_paused_at: Option<Instant>,
    recording_paused_accumulated: Duration,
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
    syphon_servers: Vec<SyphonServerInfo>,
    audio_devices: Vec<AudioDeviceInfo>,
    selected_mic_idx: usize,
    selected_target: Option<CaptureTarget>,
    latest_screen_frame: Option<Arc<CapturedFrame>>,
    latest_webcam_frame: Option<Arc<CapturedFrame>>,
    latest_webcam_frames: HashMap<String, Arc<CapturedFrame>>,
    latest_syphon_frames: HashMap<String, Arc<CapturedFrame>>,
    preview_image: Option<Arc<RenderImage>>,
    composed_preview_image: Option<Arc<RenderImage>>,
    webcam_preview_image: Option<Arc<RenderImage>>,
    webcam_preview_images: HashMap<String, Arc<RenderImage>>,
    syphon_preview_images: HashMap<String, Arc<RenderImage>>,
    preview_polling: bool,
    slideshow_polling: bool,
    slideshow_epoch: Instant,
    audio_polling: bool,
    stats_polling: bool,
    system_metrics: SystemMetrics,
    projector_feed: Arc<Mutex<Option<Arc<RenderImage>>>>,
    multiview_feed: Arc<Mutex<Vec<MultiviewTile>>>,
    multiview_enabled: bool,
    last_multiview_update: Instant,
    transition_started_at: Option<Instant>,
    selected_source_id: Option<SourceId>,
    selected_source_ids: HashSet<SourceId>,
    scene_counter: u32,
    source_counter: u32,
    rename_cursor: usize,
    show_properties: bool,
    show_settings: bool,
    show_add_source_menu: bool,
    show_settings_dialog: bool,
    show_filters_dialog: bool,
    filters_menu_open: bool,
    settings_page: SettingsPage,
    show_stats: bool,
    studio_mode: bool,
    scene_grid_mode: bool,
    theme_variant: theme::ThemeVariant,
    bottom_dock_order: [BottomDock; 3],
    copied_transform: Option<SourceTransform>,
    preview_drag: Option<PreviewDrag>,
    preview_zoom: f32,
    preview_pan: (f32, f32),
    snap_guides: SnapGuides,
    transition_manual_progress: Option<f32>,
    tbar_drag: Option<(f32, f32)>,
    undo_stack: Vec<SceneCollection>,
    redo_stack: Vec<SceneCollection>,
    status_message: String,
    toast: Option<ToastNotification>,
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
        let selected_source_id = state
            .scenes
            .active_scene()
            .and_then(|scene| scene.sources.first().map(|source| source.id.clone()));
        let selected_source_ids = selected_source_id.iter().cloned().collect::<HashSet<_>>();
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
            webcam_backends: HashMap::new(),
            syphon_backend: SyphonCaptureBackend::default(),
            audio_engine,
            mic_filter_processor: AudioFilterProcessor::default(),
            system_filter_processor: AudioFilterProcessor::default(),
            push_to_talk_enabled: false,
            push_to_talk_pressed: false,
            recorder: None,
            recording_dimensions: (1920, 1080),
            recording_started_at: None,
            recording_paused_at: None,
            recording_paused_accumulated: Duration::ZERO,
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
            syphon_servers: Vec::new(),
            audio_devices,
            selected_mic_idx: 0,
            selected_target,
            latest_screen_frame: None,
            latest_webcam_frame: None,
            latest_webcam_frames: HashMap::new(),
            latest_syphon_frames: HashMap::new(),
            preview_image: None,
            composed_preview_image: None,
            webcam_preview_image: None,
            webcam_preview_images: HashMap::new(),
            syphon_preview_images: HashMap::new(),
            preview_polling: false,
            slideshow_polling: false,
            slideshow_epoch: Instant::now(),
            audio_polling: false,
            stats_polling: false,
            system_metrics: SystemMetrics::default(),
            projector_feed: Arc::new(Mutex::new(None)),
            multiview_feed: Arc::new(Mutex::new(Vec::new())),
            multiview_enabled: false,
            last_multiview_update: Instant::now(),
            transition_started_at: None,
            selected_source_id,
            selected_source_ids,
            scene_counter: 2,
            source_counter: 1,
            rename_cursor: 0,
            show_properties: false,
            show_settings: false,
            show_add_source_menu: false,
            show_settings_dialog: false,
            show_filters_dialog: false,
            filters_menu_open: false,
            settings_page: SettingsPage::General,
            show_stats: false,
            studio_mode: false,
            scene_grid_mode: false,
            theme_variant: theme::ThemeVariant::Yami,
            bottom_dock_order: [
                BottomDock::Audio,
                BottomDock::Transitions,
                BottomDock::Controls,
            ],
            copied_transform: None,
            preview_drag: None,
            preview_zoom: 1.0,
            preview_pan: (0.0, 0.0),
            snap_guides: SnapGuides::default(),
            transition_manual_progress: None,
            tbar_drag: None,
            undo_stack: Vec::new(),
            redo_stack: Vec::new(),
            status_message,
            toast: None,
        }
    }

    /// Reconnects enabled capture sources from the active saved scene on launch.
    fn restore_capture_sources(&mut self, cx: &mut Context<Self>) {
        let (
            needs_display,
            live_target,
            webcam_ids,
            audio_id,
            system_audio,
            has_slideshow,
            syphon_sources,
        ) =
            self.state
                .scenes
                .active_scene()
                .map(|scene| {
                    let live_target = scene.sources.iter().find_map(|source| {
                        if source.enabled {
                            if let SourceKind::GameCapture { window_id, backend } = source.kind {
                                return Some(CaptureTarget::GameWindow { window_id, backend });
                            }
                        }
                        None
                    });
                    let needs_display = live_target.is_some()
                        || scene.sources.iter().any(|source| {
                            source.enabled && matches!(source.kind, SourceKind::LiveCapture)
                        });
                    let webcam_ids = scene
                        .sources
                        .iter()
                        .filter_map(|source| {
                            if !source.enabled {
                                return None;
                            }
                            match &source.kind {
                                SourceKind::Webcam { device_id }
                                | SourceKind::CaptureCardDevice { device_id } => {
                                    Some(device_id.clone())
                                }
                                _ => None,
                            }
                        })
                        .collect::<Vec<_>>();
                    let audio_id = scene.sources.iter().find_map(|source| {
                        if !source.enabled {
                            return None;
                        }
                        if let SourceKind::AudioInput { ref device_id } = source.kind {
                            Some(device_id.clone())
                        } else {
                            None
                        }
                    });
                    let system_audio = scene.sources.iter().any(|source| {
                        source.enabled && matches!(source.kind, SourceKind::SystemAudio)
                    });
                    let has_slideshow = scene.sources.iter().any(|source| {
                        source.enabled && matches!(source.kind, SourceKind::ImageSlideShow { .. })
                    });
                    let syphon_sources = scene
                        .sources
                        .iter()
                        .filter_map(|source| {
                            if !source.enabled {
                                return None;
                            }
                            if let SourceKind::SyphonClient {
                                ref server_uuid,
                                ref server_name,
                            } = source.kind
                            {
                                Some((server_uuid.clone(), server_name.clone()))
                            } else {
                                None
                            }
                        })
                        .collect::<Vec<_>>();
                    (
                        needs_display,
                        live_target,
                        webcam_ids,
                        audio_id,
                        system_audio,
                        has_slideshow,
                        syphon_sources,
                    )
                })
                .unwrap_or((false, None, Vec::new(), None, false, false, Vec::new()));

        if let Some(target) = live_target {
            self.selected_target = Some(target);
        }
        if needs_display {
            self.start_capture_session(cx);
        }
        for device_id in webcam_ids {
            if self.webcams.iter().any(|device| device.id == device_id) {
                self.start_webcam_if_needed(&device_id, cx);
            } else {
                self.status_message = format!("Saved webcam source is unavailable: {device_id}");
            }
        }
        if let Some(device_id) = audio_id {
            let result = self
                .audio_engine
                .start_mic(Some(&device_id), TARGET_AUDIO_SAMPLE_RATE);
            if let Err(err) = result {
                self.status_message = format!("Could not start saved audio input: {err}");
            } else {
                self.spawn_audio_meter_loop(cx);
            }
        }
        if system_audio {
            if let Err(err) = self
                .audio_engine
                .start_system_audio(None, TARGET_AUDIO_SAMPLE_RATE)
            {
                self.status_message = format!("Could not start saved desktop audio: {err}");
            } else {
                self.spawn_audio_meter_loop(cx);
            }
        }
        if has_slideshow {
            self.spawn_slideshow_loop(cx);
        }
        for (server_uuid, server_name) in syphon_sources {
            self.connect_syphon_source(&server_uuid, &server_name, cx);
        }
    }

    fn show_toast(
        &mut self,
        title: impl Into<String>,
        detail: impl Into<String>,
        is_error: bool,
        cx: &mut Context<Self>,
    ) {
        let expires_at = Instant::now() + TOAST_DURATION;
        self.toast = Some(ToastNotification {
            title: title.into(),
            detail: detail.into(),
            is_error,
            expires_at,
        });
        cx.notify();

        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(TOAST_DURATION).await;
            let _ = this.update(cx, |view, cx| {
                if view
                    .toast
                    .as_ref()
                    .is_some_and(|t| t.expires_at <= Instant::now())
                {
                    view.toast = None;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn spawn_slideshow_loop(&mut self, cx: &mut Context<Self>) {
        if self.slideshow_polling {
            return;
        }
        self.slideshow_polling = true;
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(250))
                    .await;
                let keep_running = this.update(cx, |view, cx| {
                    let active = view.state.scenes.active_scene().is_some_and(|scene| {
                        scene.sources.iter().any(|source| {
                            source.enabled
                                && matches!(source.kind, SourceKind::ImageSlideShow { .. })
                        })
                    });
                    if !active {
                        view.slideshow_polling = false;
                        return false;
                    }
                    cx.notify();
                    true
                });
                if !matches!(keep_running, Ok(true)) {
                    break;
                }
            }
        })
        .detach();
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
            "{} display(s) · {} window(s) · {} cam(s) · {} audio input(s)",
            self.displays.len(),
            self.windows.len(),
            self.webcams.len(),
            self.audio_devices.len()
        );
        cx.notify();
    }

    fn refresh_syphon_servers(&mut self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            let servers = cx
                .background_executor()
                .spawn(async { SyphonCaptureBackend::list_servers() })
                .await;
            let _ = this.update(cx, |view, cx| {
                view.syphon_servers = servers;
                view.status_message = if view.syphon_servers.is_empty() {
                    "No Syphon servers found".to_owned()
                } else {
                    format!("Found {} Syphon server(s)", view.syphon_servers.len())
                };
                cx.notify();
            });
        })
        .detach();
    }

    fn connect_syphon_source(
        &mut self,
        server_uuid: &str,
        server_name: &str,
        cx: &mut Context<Self>,
    ) {
        match self.syphon_backend.connect(server_uuid, server_name) {
            Ok(_) => {
                self.show_toast("Syphon connected", server_name, false, cx);
                self.status_message = format!("Receiving Syphon: {server_name}");
                self.spawn_preview_loop(cx);
            }
            Err(err) => self.show_toast("Syphon connection failed", err.to_string(), true, cx),
        }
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
                        if !view.push_to_talk_enabled || view.push_to_talk_pressed {
                            view.mic_filter_processor.process_in_place(
                                &mic_filter,
                                &mut buf.samples,
                                buf.sample_rate_hz,
                                buf.channels,
                            );
                            view.fan_out_audio(buf);
                        }
                    }
                    while let Some(mut buf) = view.audio_engine.try_recv_system_buffer() {
                        view.system_filter_processor.process_in_place(
                            &sys_filter,
                            &mut buf.samples,
                            buf.sample_rate_hz,
                            buf.channels,
                        );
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

    fn spawn_system_stats_loop(&mut self, cx: &mut Context<Self>) {
        if self.stats_polling {
            return;
        }
        self.stats_polling = true;

        cx.spawn(async move |this, cx| {
            let mut system = System::new();
            let mut disks = Disks::new_with_refreshed_list();
            loop {
                cx.background_executor().timer(Duration::from_secs(1)).await;
                system.refresh_cpu();
                system.refresh_memory();
                disks.refresh_list();

                let keep_running = this.update(cx, |view, cx| {
                    if !view.show_stats {
                        view.stats_polling = false;
                        return false;
                    }

                    let recording_path = &view.state.config.recording_dir;
                    let disk = disks
                        .iter()
                        .filter(|disk| recording_path.starts_with(disk.mount_point()))
                        .max_by_key(|disk| disk.mount_point().as_os_str().len())
                        .or_else(|| disks.first());

                    view.system_metrics = SystemMetrics {
                        cpu_percent: system.global_cpu_info().cpu_usage(),
                        memory_used_bytes: system.used_memory(),
                        memory_total_bytes: system.total_memory(),
                        disk_available_bytes: disk.map_or(0, |disk| disk.available_space()),
                        disk_total_bytes: disk.map_or(0, |disk| disk.total_space()),
                    };
                    cx.notify();
                    true
                });

                if !matches!(keep_running, Ok(true)) {
                    break;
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
            show_cursor: self.state.config.show_cursor,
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

    fn start_webcam_if_needed(&mut self, device_id: &str, cx: &mut Context<Self>) {
        if !self
            .webcam_backends
            .get(device_id)
            .is_some_and(WebcamCaptureBackend::is_active)
        {
            let mut backend = WebcamCaptureBackend::new();
            match backend.start(device_id) {
                Ok(()) => {
                    self.webcam_backends.insert(device_id.to_owned(), backend);
                    self.spawn_preview_loop(cx);
                }
                Err(err) => {
                    tracing::warn!(error = %err, "failed to start webcam capture");
                    self.status_message = err.to_string();
                }
            }
        }
    }

    fn stop_capture_session(&mut self, cx: &mut Context<Self>) {
        if let Err(err) = self.capture_backend.stop() {
            tracing::warn!(error = %err, "error stopping capture backend");
        }
        self.latest_screen_frame = None;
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
                    let screen_active = view.state.capture_state == CaptureState::Active;
                    let webcam_active = view
                        .webcam_backends
                        .values()
                        .any(WebcamCaptureBackend::is_active);
                    let syphon_active = view.syphon_backend.is_active();
                    if !screen_active && !webcam_active && !syphon_active {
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
                                if !view
                                    .webcam_backends
                                    .values()
                                    .any(WebcamCaptureBackend::is_active)
                                {
                                    view.preview_polling = false;
                                    return false;
                                }
                            }
                            CapturePipelineEvent::Stopped => {
                                view.stop_capture_session(cx);
                                if !view
                                    .webcam_backends
                                    .values()
                                    .any(WebcamCaptureBackend::is_active)
                                {
                                    view.preview_polling = false;
                                    return false;
                                }
                            }
                        }
                    }

                    let mut webcam_frames = Vec::new();
                    for (device_id, backend) in &view.webcam_backends {
                        while let Some(err_msg) = backend.try_recv_error() {
                            view.status_message = format!("{device_id}: {err_msg}");
                            should_notify = true;
                        }
                        if let Some(frame) = backend.try_recv_frame() {
                            webcam_frames.push((device_id.clone(), frame));
                        }
                    }

                    let mut frame_updated = false;
                    if let Some(raw_frame) = view.capture_backend.try_recv_frame() {
                        let width = raw_frame.width;
                        let height = raw_frame.height;
                        let shared = raw_frame.into_shared();
                        let bgra = shared.to_bgra_bytes();
                        view.latest_screen_frame = Some(shared);
                        if let Some(rgba) = image::RgbaImage::from_raw(width, height, bgra) {
                            let render_img =
                                Arc::new(RenderImage::new(smallvec![image::Frame::new(rgba)]));
                            if let Some(prev) = view.preview_image.replace(render_img) {
                                cx.drop_image(prev, None);
                            }
                            should_notify = true;
                            frame_updated = true;
                        }
                    }

                    for (device_id, cam_frame) in webcam_frames {
                        let width = cam_frame.width;
                        let height = cam_frame.height;
                        let shared = cam_frame.into_shared();
                        let bgra = shared.to_bgra_bytes();
                        view.latest_webcam_frames
                            .insert(device_id.clone(), Arc::clone(&shared));
                        view.latest_webcam_frame = Some(Arc::clone(&shared));
                        if let Some(rgba) = image::RgbaImage::from_raw(width, height, bgra) {
                            let render_img =
                                Arc::new(RenderImage::new(smallvec![image::Frame::new(rgba)]));
                            if let Some(prev) = view
                                .webcam_preview_images
                                .insert(device_id, Arc::clone(&render_img))
                            {
                                cx.drop_image(prev, None);
                            }
                            view.webcam_preview_image = Some(render_img);
                            should_notify = true;
                            frame_updated = true;
                        }
                    }

                    for (server_uuid, syphon_frame) in view.syphon_backend.try_recv_frames() {
                        let width = syphon_frame.width;
                        let height = syphon_frame.height;
                        let bgra = syphon_frame.to_bgra_bytes();
                        view.latest_syphon_frames
                            .insert(server_uuid.clone(), syphon_frame);
                        if let Some(rgba) = image::RgbaImage::from_raw(width, height, bgra) {
                            let render_img =
                                Arc::new(RenderImage::new(smallvec![image::Frame::new(rgba)]));
                            if let Some(previous) =
                                view.syphon_preview_images.insert(server_uuid, render_img)
                            {
                                cx.drop_image(previous, None);
                            }
                            should_notify = true;
                            frame_updated = true;
                        }
                    }

                    // Composite the active scene into recording/streaming/replay/vcam outputs.
                    let scene_needs_composite_preview =
                        view.state.scenes.active_scene().is_some_and(|scene| {
                            scene.filters.iter().any(|filter| filter.enabled)
                                || scene.sources.iter().any(|source| {
                                    matches!(source.kind, SourceKind::NestedScene { .. })
                                        || matches!(source.kind, SourceKind::ImageFile { .. })
                                        || matches!(source.kind, SourceKind::SyphonClient { .. })
                                        || source.transform.flip_horizontal
                                        || source.transform.flip_vertical
                                        || source.blend_mode != BlendMode::Normal
                                })
                        });
                    let needs_output = view.recorder.is_some()
                        || view.streamer.is_some()
                        || view.replay_active
                        || view.vcam_sink.state() == VirtualCameraState::Active;
                    if (frame_updated || needs_output)
                        && let Some(scene_id) = view.state.scenes.active_scene_id().cloned()
                    {
                        let (out_w, out_h) = view.recording_dimensions;
                        if let Some(composed) =
                            PreviewRenderer::compose_collection_output_frame_with_sources(
                                &view.state.scenes,
                                &scene_id,
                                out_w,
                                out_h,
                                view.latest_screen_frame.as_ref(),
                                view.latest_webcam_frame.as_ref(),
                                &view.latest_webcam_frames,
                                &view.latest_syphon_frames,
                            )
                        {
                            if scene_needs_composite_preview
                                && let Some(rgba) = image::RgbaImage::from_raw(
                                    composed.width,
                                    composed.height,
                                    composed.to_bgra_bytes(),
                                )
                            {
                                let render_img =
                                    Arc::new(RenderImage::new(smallvec![image::Frame::new(rgba),]));
                                if let Some(prev) = view.composed_preview_image.replace(render_img)
                                {
                                    cx.drop_image(prev, None);
                                }
                                should_notify = true;
                            }
                            if let Some(ref mut recorder) = view.recorder {
                                recorder.push_shared_video_frame(Arc::clone(&composed));
                            }
                            if let Some(ref streamer) = view.streamer {
                                streamer.push_shared_video_frame(Arc::clone(&composed));
                            }
                            if view.replay_active {
                                view.replay_buffer.push_frame(Arc::clone(&composed));
                            }
                            if view.vcam_sink.state() == VirtualCameraState::Active {
                                view.vcam_sink.publish_frame(composed);
                            }
                        }
                    }

                    if should_notify {
                        cx.notify();
                    }
                    if let Ok(mut feed) = view.projector_feed.lock() {
                        *feed = view
                            .composed_preview_image
                            .as_ref()
                            .or(view.preview_image.as_ref())
                            .cloned();
                    }
                    if view.multiview_enabled
                        && view.last_multiview_update.elapsed() >= Duration::from_millis(500)
                    {
                        view.last_multiview_update = Instant::now();
                        let active_id = view.state.scenes.active_scene_id().cloned();
                        let mut tiles = Vec::new();
                        for scene in view.state.scenes.scenes().iter().take(12) {
                            let Some(frame) =
                                PreviewRenderer::compose_collection_output_frame_with_sources(
                                    &view.state.scenes,
                                    &scene.id,
                                    320,
                                    180,
                                    view.latest_screen_frame.as_ref(),
                                    view.latest_webcam_frame.as_ref(),
                                    &view.latest_webcam_frames,
                                    &view.latest_syphon_frames,
                                )
                            else {
                                continue;
                            };
                            if let Some(rgba) = image::RgbaImage::from_raw(
                                frame.width,
                                frame.height,
                                frame.to_bgra_bytes(),
                            ) {
                                tiles.push(MultiviewTile {
                                    name: scene.name.clone(),
                                    active: active_id.as_ref() == Some(&scene.id),
                                    image: Arc::new(RenderImage::new(smallvec![
                                        image::Frame::new(rgba,)
                                    ])),
                                });
                            }
                        }
                        if let Ok(mut feed) = view.multiview_feed.lock() {
                            *feed = tiles;
                        }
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
        let scenes_before = self.state.scenes.clone();
        match self.state.apply_with_plugins(command, &mut self.plugins) {
            Ok(_) => {
                if self.state.scenes != scenes_before {
                    self.undo_stack.push(scenes_before);
                    self.undo_stack.truncate(100);
                    self.redo_stack.clear();
                }
                self.sync_selected_source();
                if is_scene_switch {
                    self.transition_started_at = Some(Instant::now());
                    if let Some(prev) = self.composed_preview_image.take() {
                        cx.drop_image(prev, None);
                    }
                }
                self.persist_workspace();
                self.status_message = label.to_owned();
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
            self.selected_source_ids.clear();
            return;
        };
        self.selected_source_ids
            .retain(|id| active.sources.iter().any(|source| &source.id == id));
        let still_exists = self
            .selected_source_id
            .as_ref()
            .is_some_and(|id| active.sources.iter().any(|s| &s.id == id));
        if !still_exists {
            self.selected_source_id = active.sources.first().map(|s| s.id.clone());
        }
        if self.selected_source_ids.is_empty()
            && let Some(id) = self.selected_source_id.as_ref()
        {
            self.selected_source_ids.insert(id.clone());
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

    fn selected_source_locked(&self) -> bool {
        self.state
            .scenes
            .active_scene()
            .and_then(|scene| {
                self.selected_source_id
                    .as_ref()
                    .and_then(|id| scene.sources.iter().find(|source| &source.id == id))
            })
            .is_some_and(|source| source.locked)
    }

    fn begin_preview_drag(
        &mut self,
        scene_id: SceneId,
        source_id: SourceId,
        event: &MouseDownEvent,
        canvas_size: (f32, f32),
        resize: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(scene) = self.state.scenes.get(&scene_id) else {
            return;
        };
        let mut selected: Vec<_> = self.selected_source_ids.iter().cloned().collect();
        if !selected.contains(&source_id) {
            selected = vec![source_id.clone()];
            self.selected_source_ids = [source_id].into_iter().collect();
            self.selected_source_id = selected.first().cloned();
        }
        let start_transforms: Vec<_> = selected
            .iter()
            .filter_map(|id| {
                scene
                    .sources
                    .iter()
                    .find(|source| &source.id == id && !source.locked)
                    .map(|source| (id.clone(), source.transform))
            })
            .collect();
        if start_transforms.is_empty() {
            return;
        }
        self.preview_drag = Some(PreviewDrag {
            scene_id,
            start_x: f32::from(event.position.x),
            start_y: f32::from(event.position.y),
            start_transforms,
            canvas_width: canvas_size.0.max(1.0),
            canvas_height: canvas_size.1.max(1.0),
            resize: resize || event.modifiers.shift,
            scenes_before: self.state.scenes.clone(),
        });
        cx.notify();
    }

    fn update_preview_drag(&mut self, event: &MouseMoveEvent, cx: &mut Context<Self>) {
        let Some(drag) = self.preview_drag.clone() else {
            return;
        };
        let mut dx = (f32::from(event.position.x) - drag.start_x) / drag.canvas_width;
        let mut dy = (f32::from(event.position.y) - drag.start_y) / drag.canvas_height;
        self.snap_guides = SnapGuides::default();
        if !drag.resize
            && let Some((_, primary)) = drag.start_transforms.first()
            && let Some(scene) = self.state.scenes.get(&drag.scene_id)
        {
            let mut x_targets = vec![(0.0, 0.0), (0.5, 0.5), (1.0, 1.0)];
            let mut y_targets = x_targets.clone();
            for source in &scene.sources {
                if !drag.start_transforms.iter().any(|(id, _)| id == &source.id) {
                    let t = source.transform;
                    x_targets.extend([(t.x, t.x), (t.x + t.width, t.x + t.width)]);
                    y_targets.extend([(t.y, t.y), (t.y + t.height, t.y + t.height)]);
                }
            }
            let (snap_dx, guide_x) = snap_transform_axis(primary.x + dx, primary.width, &x_targets);
            let (snap_dy, guide_y) =
                snap_transform_axis(primary.y + dy, primary.height, &y_targets);
            dx += snap_dx;
            dy += snap_dy;
            self.snap_guides = SnapGuides {
                x: guide_x,
                y: guide_y,
            };
        }
        for (source_id, mut transform) in drag.start_transforms {
            if drag.resize {
                transform.width += dx;
                transform.height += dy;
            } else {
                transform.x += dx;
                transform.y += dy;
            }
            let _ = self.state.apply_with_plugins(
                AppCommand::UpdateSourceTransform {
                    scene_id: drag.scene_id.clone(),
                    source_id,
                    transform,
                },
                &mut self.plugins,
            );
        }
        cx.notify();
    }

    fn end_preview_drag(&mut self, cx: &mut Context<Self>) {
        if let Some(drag) = self.preview_drag.take() {
            if self.state.scenes != drag.scenes_before {
                self.undo_stack.push(drag.scenes_before);
                self.undo_stack.truncate(100);
                self.redo_stack.clear();
            }
            self.snap_guides = SnapGuides::default();
            self.persist_workspace();
            self.status_message = "Updated preview transform".to_owned();
            cx.notify();
        }
    }

    fn undo_scene_edit(&mut self, cx: &mut Context<Self>) {
        if let Some(previous) = self.undo_stack.pop() {
            self.redo_stack.push(self.state.scenes.clone());
            self.state.scenes = previous;
            self.sync_selected_source();
            self.persist_workspace();
            self.status_message = "Undid scene edit".to_owned();
            cx.notify();
        }
    }

    fn redo_scene_edit(&mut self, cx: &mut Context<Self>) {
        if let Some(next) = self.redo_stack.pop() {
            self.undo_stack.push(self.state.scenes.clone());
            self.state.scenes = next;
            self.sync_selected_source();
            self.persist_workspace();
            self.status_message = "Redid scene edit".to_owned();
            cx.notify();
        }
    }

    fn arm_transition_fader(&mut self, cx: &mut Context<Self>) {
        if let Some((_, active_index, count)) = self.active_scene_index()
            && count > 1
        {
            let target = self.state.scenes.scenes()[(active_index + 1) % count]
                .id
                .clone();
            self.dispatch(
                AppCommand::SelectScene { scene_id: target },
                "T-bar armed",
                cx,
            );
            self.transition_manual_progress = Some(0.0);
            cx.notify();
        }
    }

    fn adjust_transition_fader(&mut self, delta: f32, cx: &mut Context<Self>) {
        if let Some(progress) = self.transition_manual_progress.as_mut() {
            *progress = (*progress + delta).clamp(0.0, 1.0);
            cx.notify();
        }
    }

    fn update_transition_fader_drag(&mut self, pointer_x: f32, cx: &mut Context<Self>) {
        if let Some((start_x, start_progress)) = self.tbar_drag {
            self.transition_manual_progress =
                Some((start_progress + (pointer_x - start_x) / 250.0).clamp(0.0, 1.0));
            cx.notify();
        }
    }

    fn take_transition_fader(&mut self, cx: &mut Context<Self>) {
        self.transition_manual_progress = None;
        self.transition_started_at = None;
        self.persist_workspace();
        self.status_message = "Transition taken".to_owned();
        cx.notify();
    }

    fn render_preview_drag_capture(&self, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .absolute()
            .inset_0()
            .occlude()
            .cursor_move()
            .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _window, cx| {
                this.update_preview_drag(event, cx);
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _, _window, cx| this.end_preview_drag(cx)),
            )
    }

    fn prompt_for_file_source(&mut self, image_source: bool, cx: &mut Context<Self>) {
        let receiver = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(if image_source {
                "Select an image source".into()
            } else {
                "Select a media source".into()
            }),
        });
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(paths))) = receiver.await else {
                return;
            };
            let Some(path) = paths.into_iter().next() else {
                return;
            };
            let _ = this.update(cx, |view, cx| {
                if let Some(scene_id) = view.state.scenes.active_scene_id().cloned() {
                    let name = path
                        .file_stem()
                        .and_then(|name| name.to_str())
                        .unwrap_or(if image_source { "Image" } else { "Media" })
                        .to_owned();
                    let kind = if image_source {
                        SourceKind::ImageFile { path }
                    } else {
                        SourceKind::MediaFile { path }
                    };
                    view.dispatch(
                        AppCommand::AddOverlaySource {
                            scene_id,
                            name,
                            kind,
                            transform: SourceTransform::default(),
                        },
                        if image_source {
                            "Added image source"
                        } else {
                            "Added media source"
                        },
                        cx,
                    );
                }
            });
        })
        .detach();
    }

    fn prompt_for_slideshow(&mut self, cx: &mut Context<Self>) {
        let receiver = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: Some("Select slideshow images in display order".into()),
        });
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(paths))) = receiver.await else {
                return;
            };
            if paths.is_empty() {
                return;
            }
            let _ = this.update(cx, |view, cx| {
                let name = paths
                    .first()
                    .and_then(|path| path.file_stem())
                    .and_then(|name| name.to_str())
                    .unwrap_or("Image Slide Show")
                    .to_owned();
                view.add_overlay_source(
                    name,
                    SourceKind::ImageSlideShow {
                        paths,
                        interval_ms: 5_000,
                    },
                    SourceTransform::default(),
                    cx,
                );
                view.spawn_slideshow_loop(cx);
            });
        })
        .detach();
    }

    fn add_overlay_source(
        &mut self,
        name: impl Into<String>,
        kind: SourceKind,
        transform: SourceTransform,
        cx: &mut Context<Self>,
    ) {
        if let Some(scene_id) = self.state.scenes.active_scene_id().cloned() {
            self.dispatch(
                AppCommand::AddOverlaySource {
                    scene_id,
                    name: name.into(),
                    kind,
                    transform,
                },
                "Added source",
                cx,
            );
        }
        self.show_add_source_menu = false;
        cx.notify();
    }

    fn add_game_capture_source(&mut self, backend: GameCaptureBackend, cx: &mut Context<Self>) {
        #[cfg(target_os = "windows")]
        {
            if let Some(window_id) = self
                .selected_target
                .as_ref()
                .and_then(|target| match target {
                    CaptureTarget::Window { window_id }
                    | CaptureTarget::GameWindow { window_id, .. } => Some(*window_id),
                    CaptureTarget::Display { .. } => None,
                })
                && let Some(window) = self.windows.iter().find(|w| w.id == window_id).cloned()
            {
                let backend_label = match backend {
                    GameCaptureBackend::Wgc => "WGC",
                    GameCaptureBackend::Dxgi => "DXGI",
                };
                self.selected_target = Some(CaptureTarget::GameWindow {
                    window_id: window.id,
                    backend,
                });
                self.add_overlay_source(
                    format!("Game Capture ({backend_label}): {}", window.title),
                    SourceKind::GameCapture {
                        window_id: window.id,
                        backend,
                    },
                    SourceTransform::default(),
                    cx,
                );
                self.start_capture_session(cx);
            } else {
                self.show_settings = true;
                self.show_toast(
                    "Select a game window",
                    "Choose a window from Capture Targets, then add Game Capture.",
                    true,
                    cx,
                );
            }
        }
        #[cfg(not(target_os = "windows"))]
        {
            let _ = backend;
            self.show_toast(
                "Windows only",
                "Game Capture is available in the Windows build.",
                true,
                cx,
            );
        }
        self.show_add_source_menu = false;
        cx.notify();
    }

    fn add_audio_input_source(&mut self, cx: &mut Context<Self>) {
        let Some(device) = self.audio_devices.get(self.selected_mic_idx).cloned() else {
            self.show_toast(
                "No audio input found",
                "Connect a microphone or audio input and refresh devices.",
                true,
                cx,
            );
            self.show_add_source_menu = false;
            return;
        };
        self.add_overlay_source(
            device.name.clone(),
            SourceKind::AudioInput {
                device_id: device.id.clone(),
            },
            SourceTransform::default(),
            cx,
        );
        if let Err(err) = self
            .audio_engine
            .start_mic(Some(&device.id), TARGET_AUDIO_SAMPLE_RATE)
        {
            self.show_toast("Could not start audio input", err.to_string(), true, cx);
        } else {
            self.spawn_audio_meter_loop(cx);
        }
    }

    fn add_system_audio_source(&mut self, cx: &mut Context<Self>) {
        self.add_overlay_source(
            "Desktop Audio",
            SourceKind::SystemAudio,
            SourceTransform::default(),
            cx,
        );
        if let Err(err) = self
            .audio_engine
            .start_system_audio(None, TARGET_AUDIO_SAMPLE_RATE)
        {
            self.show_toast("Could not start desktop audio", err.to_string(), true, cx);
        } else {
            self.spawn_audio_meter_loop(cx);
        }
    }

    fn source_menu_button(
        &self,
        id: &'static str,
        label: &str,
        on_click: impl Fn(&mut StudioView, &mut Context<StudioView>) + 'static,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        div()
            .w_full()
            .child(action_button(id, label, theme::BG_DOCK, on_click, cx))
    }

    fn render_add_source_menu(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let syphon_entries = self
            .syphon_servers
            .iter()
            .enumerate()
            .map(|(index, server)| {
                let server_uuid = server.uuid.clone();
                let server_name = server.display_name().to_owned();
                let label = format!("◉  {} · {}", server.display_name(), server.app_name);
                action_button(
                    ("add-syphon-source", index),
                    &label,
                    theme::BG_DOCK,
                    move |this, cx| {
                        this.add_overlay_source(
                            format!("Syphon: {server_name}"),
                            SourceKind::SyphonClient {
                                server_uuid: server_uuid.clone(),
                                server_name: server_name.clone(),
                            },
                            SourceTransform::default(),
                            cx,
                        );
                        this.connect_syphon_source(&server_uuid, &server_name, cx);
                    },
                    cx,
                )
                .into_any_element()
            })
            .collect::<Vec<_>>();
        div()
            .id("source-add-menu")
            .absolute()
            .left(px(8.0))
            .bottom(px(48.0))
            .w(px(240.0))
            .p(px(6.0))
            .rounded(px(5.0))
            .bg(rgb(theme::BG_DOCK))
            .border_1()
            .border_color(rgb(theme::BORDER_SUBTLE))
            .flex()
            .flex_col()
            .gap(px(3.0))
            .child(
                div()
                    .px(px(7.0))
                    .py(px(4.0))
                    .text_size(px(11.0))
                    .text_color(rgb(theme::TEXT_MUTED))
                    .child("ADD SOURCE"),
            )
            .child(self.source_menu_button(
                "add-display-source",
                "🖥  Display / Window Capture",
                |this, cx| {
                    if let Some(scene_id) = this.state.scenes.active_scene_id().cloned() {
                        let name = format!("Display Capture {}", this.source_counter);
                        this.source_counter += 1;
                        this.dispatch(
                            AppCommand::AddSource { scene_id, name },
                            "Added display capture",
                            cx,
                        );
                        if this.state.capture_state != CaptureState::Active {
                            this.start_capture_session(cx);
                        }
                    }
                    this.show_add_source_menu = false;
                },
                cx,
            ))
            .child(self.source_menu_button(
                "add-macos-screen-source",
                "▣  macOS Screen Capture",
                |this, cx| {
                    if let Some(scene_id) = this.state.scenes.active_scene_id().cloned() {
                        let name = format!("macOS Screen Capture {}", this.source_counter);
                        this.source_counter += 1;
                        this.dispatch(
                            AppCommand::AddSource { scene_id, name },
                            "Added screen capture",
                            cx,
                        );
                        if this.state.capture_state != CaptureState::Active {
                            this.start_capture_session(cx);
                        }
                    }
                    this.show_add_source_menu = false;
                },
                cx,
            ))
            .child(self.source_menu_button(
                "add-camera-source",
                "📷  Video Capture Device",
                |this, cx| {
                    if let Some(device) = this.webcams.first().cloned() {
                        this.add_overlay_source(
                            device.name.clone(),
                            SourceKind::Webcam {
                                device_id: device.id.clone(),
                            },
                            SourceTransform {
                                x: 0.70,
                                y: 0.68,
                                width: 0.26,
                                height: 0.26,
                                preserve_aspect: true,
                                ..SourceTransform::default()
                            },
                            cx,
                        );
                        this.start_webcam_if_needed(&device.id, cx);
                    } else {
                        this.show_add_source_menu = false;
                        this.show_toast(
                            "No video capture device found",
                            "Connect a camera and refresh devices.",
                            true,
                            cx,
                        );
                    }
                },
                cx,
            ))
            .child(self.source_menu_button(
                "add-game-capture-wgc",
                "🎮  Windows Game Capture (WGC)",
                |this, cx| {
                    this.add_game_capture_source(GameCaptureBackend::Wgc, cx);
                },
                cx,
            ))
            .child(self.source_menu_button(
                "add-game-capture-dxgi",
                "🎮  Windows Game Capture (DXGI)",
                |this, cx| {
                    this.add_game_capture_source(GameCaptureBackend::Dxgi, cx);
                },
                cx,
            ))
            .child(self.source_menu_button(
                "add-decklink-source",
                "▣  DeckLink Input",
                |this, cx| {
                    let device = this.webcams.iter().find(|device| device.name.to_ascii_lowercase().contains("decklink")).cloned();
                    if let Some(device) = device {
                        this.add_overlay_source(device.name.clone(), SourceKind::CaptureCardDevice { device_id: device.id.clone() }, SourceTransform::default(), cx);
                        this.start_webcam_if_needed(&device.id, cx);
                    } else {
                        this.show_toast("No DeckLink input available", "FFmpeg must include DeckLink support and the Blackmagic Desktop Video driver must be installed.", true, cx);
                    }
                },
                cx,
            ))
            .child(self.source_menu_button(
                "add-aja-source",
                "▣  AJA Input",
                |this, cx| {
                    let device = this.webcams.iter().find(|device| device.name.to_ascii_lowercase().contains("aja")).cloned();
                    if let Some(device) = device {
                        this.add_overlay_source(device.name.clone(), SourceKind::CaptureCardDevice { device_id: device.id.clone() }, SourceTransform::default(), cx);
                        this.start_webcam_if_needed(&device.id, cx);
                    } else {
                        this.show_toast("No AJA input available", "Install the AJA driver and expose the input through the system video capture interface.", true, cx);
                    }
                },
                cx,
            ))
            .child(self.source_menu_button(
                "add-capture-card-source",
                "▣  Capture Card Device",
                |this, cx| {
                    if let Some(device) = this.webcams.first().cloned() {
                        this.add_overlay_source(
                            format!("{} (Capture Card)", device.name),
                            SourceKind::CaptureCardDevice {
                                device_id: device.id.clone(),
                            },
                            SourceTransform {
                                preserve_aspect: true,
                                ..SourceTransform::default()
                            },
                            cx,
                        );
                        this.start_webcam_if_needed(&device.id, cx);
                    } else {
                        this.show_add_source_menu = false;
                        this.show_toast(
                            "No capture card found",
                            "Connect a capture card and refresh devices.",
                            true,
                            cx,
                        );
                    }
                },
                cx,
            ))
            .child(self.source_menu_button(
                "add-audio-input-source",
                "🎙  Audio Input Capture",
                |this, cx| this.add_audio_input_source(cx),
                cx,
            ))
            .child(self.source_menu_button(
                "add-system-audio-source",
                "🔊  macOS Audio Capture",
                |this, cx| this.add_system_audio_source(cx),
                cx,
            ))
            .child(self.source_menu_button(
                "add-browser-source",
                "◎  Browser",
                |this, cx| {
                    this.add_overlay_source(
                        "Browser Source",
                        SourceKind::Browser {
                            url: "https://example.com".to_owned(),
                            width: 1280,
                            height: 720,
                        },
                        SourceTransform::default(),
                        cx,
                    );
                },
                cx,
            ))
            .child(self.source_menu_button(
                "add-color-source",
                "▣  Colour",
                |this, cx| {
                    this.add_overlay_source(
                        "Color Source",
                        SourceKind::ColorOverlay {
                            color_hex: 0x223047,
                        },
                        SourceTransform::default(),
                        cx,
                    );
                },
                cx,
            ))
            .child(self.source_menu_button(
                "add-text-source",
                "T  Text (FreeType 2)",
                |this, cx| {
                    this.add_overlay_source(
                        "Text",
                        SourceKind::Text {
                            text: "Text".to_owned(),
                            color_hex: 0x1e293b,
                        },
                        SourceTransform {
                            x: 0.1,
                            y: 0.1,
                            width: 0.4,
                            height: 0.15,
                            ..SourceTransform::default()
                        },
                        cx,
                    );
                },
                cx,
            ))
            .child(self.source_menu_button(
                "add-image-source",
                "▧  Image",
                |this, cx| {
                    this.show_add_source_menu = false;
                    this.prompt_for_file_source(true, cx);
                },
                cx,
            ))
            .child(self.source_menu_button(
                "add-image-slideshow-source",
                "▧  Image Slide Show",
                |this, cx| {
                    this.show_add_source_menu = false;
                    this.prompt_for_slideshow(cx);
                },
                cx,
            ))
            .child(self.source_menu_button(
                "add-media-source",
                "▶  Media Source",
                |this, cx| {
                    this.show_add_source_menu = false;
                    this.prompt_for_file_source(false, cx);
                },
                cx,
            ))
            .child(self.source_menu_button(
                "add-nested-scene-source",
                "▱  Scene",
                |this, cx| {
                    let Some(parent_id) = this.state.scenes.active_scene_id().cloned() else {
                        return;
                    };
                    if let Some((id, name)) = this
                        .state
                        .scenes
                        .scenes()
                        .iter()
                        .find(|scene| scene.id != parent_id)
                        .map(|scene| (scene.id.clone(), scene.name.clone()))
                    {
                        this.add_overlay_source(
                            format!("{name} (Scene)"),
                            SourceKind::NestedScene { scene_id: id },
                            SourceTransform::default(),
                            cx,
                        );
                    } else {
                        this.show_add_source_menu = false;
                        this.show_toast(
                            "Create another scene first",
                            "A scene source must reference another scene.",
                            false,
                            cx,
                        );
                    }
                },
                cx,
            ))
            .child(self.source_menu_button(
                "refresh-syphon-servers",
                "↻  Refresh Syphon servers",
                |this, cx| {
                    this.refresh_syphon_servers(cx);
                },
                cx,
            ))
            .children(syphon_entries)
            .child(
                div()
                    .mt(px(4.0))
                    .pt(px(6.0))
                    .border_t_1()
                    .border_color(rgb(theme::BORDER_SUBTLE))
                    .text_size(px(10.0))
                    .text_color(rgb(theme::TEXT_MUTED))
                    .child("SELECTED SOURCE"),
            )
            .child(self.source_menu_button(
                "source-menu-group",
                "Group selected",
                |this, cx| {
                    if let Some(scene_id) = this.state.scenes.active_scene_id().cloned() {
                        let source_ids = this.selected_source_ids.iter().cloned().collect();
                        this.dispatch(
                            AppCommand::GroupSources {
                                scene_id,
                                source_ids,
                            },
                            "Grouped selected sources",
                            cx,
                        );
                    }
                    this.show_add_source_menu = false;
                },
                cx,
            ))
            .child(self.source_menu_button(
                "source-menu-ungroup",
                "Ungroup selected",
                |this, cx| {
                    if let Some(scene_id) = this.state.scenes.active_scene_id().cloned() {
                        let source_ids = this.selected_source_ids.iter().cloned().collect();
                        this.dispatch(
                            AppCommand::UngroupSources {
                                scene_id,
                                source_ids,
                            },
                            "Ungrouped selected sources",
                            cx,
                        );
                    }
                    this.show_add_source_menu = false;
                },
                cx,
            ))
            .child(self.source_menu_button(
                "source-menu-rename",
                "Rename selected",
                |this, cx| {
                    if let Some((scene_id, source_id, _, _)) = this.selected_source_index() {
                        let name = RENAME_PRESETS[this.rename_cursor % RENAME_PRESETS.len()];
                        this.rename_cursor += 1;
                        this.dispatch(
                            AppCommand::RenameSource {
                                scene_id,
                                source_id,
                                name: name.to_owned(),
                            },
                            "Renamed source",
                            cx,
                        );
                    }
                    this.show_add_source_menu = false;
                },
                cx,
            ))
            .child(self.source_menu_button(
                "source-menu-move-top",
                "Move selected to top",
                |this, cx| {
                    if let Some((scene_id, source_id, idx, _)) = this.selected_source_index()
                        && idx > 0
                    {
                        this.dispatch(
                            AppCommand::ReorderSource {
                                scene_id,
                                source_id,
                                new_index: 0,
                            },
                            "Moved source to top",
                            cx,
                        );
                    }
                    this.show_add_source_menu = false;
                },
                cx,
            ))
            .child(self.source_menu_button(
                "source-menu-move-bottom",
                "Move selected to bottom",
                |this, cx| {
                    if let Some((scene_id, source_id, idx, len)) = this.selected_source_index()
                        && idx + 1 < len
                    {
                        this.dispatch(
                            AppCommand::ReorderSource {
                                scene_id,
                                source_id,
                                new_index: len - 1,
                            },
                            "Moved source to bottom",
                            cx,
                        );
                    }
                    this.show_add_source_menu = false;
                },
                cx,
            ))
            .child(self.source_menu_button(
                "source-menu-reset-transform",
                "Reset source transform",
                |this, cx| {
                    this.apply_transform_op(TransformOp::Reset, cx);
                    this.show_add_source_menu = false;
                },
                cx,
            ))
            .child(self.source_menu_button(
                "source-menu-find-missing",
                "Find missing media…",
                |this, cx| {
                    this.show_add_source_menu = false;
                    this.find_missing_source_files(cx);
                },
                cx,
            ))
            .child(self.source_menu_button(
                "source-menu-close",
                "Close",
                |this, cx| {
                    this.show_add_source_menu = false;
                    cx.notify();
                },
                cx,
            ))
    }

    fn find_missing_source_files(&mut self, cx: &mut Context<Self>) {
        let missing = self.state.scenes.missing_source_files();
        if missing.is_empty() {
            self.status_message = "No missing source files".to_owned();
            cx.notify();
            return;
        }
        let receiver = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: true,
            prompt: Some("Choose folders to search for missing source files".into()),
        });
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(roots))) = receiver.await else {
                return;
            };
            let _ = this.update(cx, |view, cx| {
                let mut repaired = 0;
                for missing_file in &missing {
                    if let Some(path) = view.state.scenes.search_for_missing_source_file(
                        &missing_file.scene_id,
                        &missing_file.source_id,
                        &roots,
                    ) {
                        view.dispatch(
                            AppCommand::RelinkSourceFile {
                                scene_id: missing_file.scene_id.clone(),
                                source_id: missing_file.source_id.clone(),
                                path,
                            },
                            "Relinked missing source",
                            cx,
                        );
                        repaired += 1;
                    }
                }
                view.status_message =
                    format!("Relinked {repaired} of {} missing files", missing.len());
                cx.notify();
            });
        })
        .detach();
    }

    fn apply_transform_op(&mut self, op: TransformOp, cx: &mut Context<Self>) {
        let Some(scene) = self.state.scenes.active_scene() else {
            return;
        };
        let Some(source_id) = self.selected_source_id.clone() else {
            return;
        };
        let source_ids: Vec<_> = self
            .selected_source_ids
            .iter()
            .cloned()
            .chain(std::iter::once(source_id.clone()))
            .collect::<HashSet<_>>()
            .into_iter()
            .collect();
        let transforms: Vec<_> = source_ids
            .iter()
            .filter_map(|id| {
                let source = scene.sources.iter().find(|source| &source.id == id)?;
                (!source.locked).then_some((id.clone(), source.transform))
            })
            .collect();
        if transforms.is_empty() {
            self.show_toast(
                "Source is locked",
                "Unlock it from the Sources toolbar to edit its transform.",
                false,
                cx,
            );
            return;
        }
        let scene_id = scene.id.clone();
        let scenes_before = self.state.scenes.clone();
        let mut updated = false;
        for (source_id, mut next) in transforms {
            match op {
                TransformOp::Move(dx, dy) => {
                    next.x += dx;
                    next.y += dy;
                }
                TransformOp::Resize(delta) => {
                    next.width += delta;
                    next.height += delta;
                }
                TransformOp::Rotate(deg) => {
                    next.rotation_deg = (next.rotation_deg + deg).rem_euclid(360.0);
                }
                TransformOp::Center => {
                    next.x = (1.0 - next.width) * 0.5;
                    next.y = (1.0 - next.height) * 0.5;
                }
                TransformOp::CropStep(delta) => {
                    next.crop.left += delta;
                    next.crop.right += delta;
                    next.crop.top += delta;
                    next.crop.bottom += delta;
                }
                TransformOp::ResetCrop => next.crop = SourceCrop::default(),
                TransformOp::ToggleAspect => next.preserve_aspect = !next.preserve_aspect,
                TransformOp::FlipHorizontal => next.flip_horizontal = !next.flip_horizontal,
                TransformOp::FlipVertical => next.flip_vertical = !next.flip_vertical,
                TransformOp::Reset => next = SourceTransform::default(),
            }
            updated |= self
                .state
                .apply_with_plugins(
                    AppCommand::UpdateSourceTransform {
                        scene_id: scene_id.clone(),
                        source_id,
                        transform: next,
                    },
                    &mut self.plugins,
                )
                .is_ok();
        }
        if updated {
            if self.state.scenes != scenes_before {
                self.undo_stack.push(scenes_before);
                self.undo_stack.truncate(100);
                self.redo_stack.clear();
            }
            self.persist_workspace();
            self.status_message = "Updated selected source transforms".to_owned();
        }
        cx.notify();
    }

    fn handle_key_down(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) {
        if self.push_to_talk_enabled && event.keystroke.key.eq_ignore_ascii_case("space") {
            if !self.push_to_talk_pressed {
                self.push_to_talk_pressed = true;
                cx.notify();
            }
            return;
        }
        let mods = event.keystroke.modifiers;
        let cmd_or_ctrl = mods.platform || mods.control;
        if cmd_or_ctrl && event.keystroke.key.eq_ignore_ascii_case("z") {
            if mods.shift {
                self.redo_scene_edit(cx);
            } else {
                self.undo_scene_edit(cx);
            }
            return;
        }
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
                        "Toggled mic mute",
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
                        "Switched scene",
                        cx,
                    );
                }
            }
        }
    }

    fn handle_key_up(&mut self, event: &KeyUpEvent, cx: &mut Context<Self>) {
        if self.push_to_talk_enabled
            && self.push_to_talk_pressed
            && event.keystroke.key.eq_ignore_ascii_case("space")
        {
            self.push_to_talk_pressed = false;
            cx.notify();
        }
    }

    fn toggle_push_to_talk(&mut self, cx: &mut Context<Self>) {
        self.push_to_talk_enabled = !self.push_to_talk_enabled;
        self.push_to_talk_pressed = false;
        self.status_message = if self.push_to_talk_enabled {
            "Push-to-talk enabled: hold Space while the studio is focused".to_owned()
        } else {
            "Push-to-talk disabled".to_owned()
        };
        cx.notify();
    }

    fn cycle_encoder_profile(&mut self, cx: &mut Context<Self>) {
        let next = self.state.config.encoder.next();
        self.state.config.encoder = next;
        self.stream_config.encoder_profile = next;
        let (codec, hw) = self.available_encoders.resolve_codec(next, false);
        self.persist_workspace();
        self.status_message = format!("Encoder: {} ({codec}, hw={hw})", next.label());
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
                "Replay Buffer armed ({}s)",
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
        if matches!(
            self.state.recording_state,
            RecordingState::Recording | RecordingState::Paused
        ) {
            self.recording_started_at = None;
            self.recording_paused_at = None;
            self.recording_paused_accumulated = Duration::ZERO;
            let mut stop_label = "Recording stopped".to_owned();
            if let Some(recorder) = self.recorder.take() {
                match recorder.stop() {
                    Ok(summary) => {
                        let saved_path = summary.output_path.display().to_string();
                        stop_label = format!(
                            "Saved {saved_path} [{} hw={}] ({} frames, {} KB)",
                            summary.codec_used,
                            summary.hardware_accelerated,
                            summary.frames_encoded,
                            summary.bytes_written / 1024
                        );
                        self.show_toast("Recording saved", saved_path, false, cx);
                    }
                    Err(err) => {
                        tracing::error!(error = %err, "recording stop failed");
                        stop_label = err.to_string();
                        self.show_toast("Recording stop failed", stop_label.clone(), true, cx);
                    }
                }
            }
            self.dispatch(AppCommand::StopRecording, &stop_label, cx);
            return;
        }

        if self.state.capture_state != CaptureState::Active
            && !self
                .webcam_backends
                .values()
                .any(WebcamCaptureBackend::is_active)
        {
            self.start_capture_session(cx);
            if self.state.capture_state != CaptureState::Active
                && !self
                    .webcam_backends
                    .values()
                    .any(WebcamCaptureBackend::is_active)
            {
                return;
            }
        }

        let metrics = self.capture_backend.metrics();
        let (width, height) = if metrics.last_width > 0 && metrics.last_height > 0 {
            (metrics.last_width, metrics.last_height)
        } else if let Some(ref screen) = self.latest_screen_frame {
            (screen.width, screen.height)
        } else if let Some(ref cam) = self.latest_webcam_frame {
            (cam.width, cam.height)
        } else {
            (
                self.state.config.canvas_width,
                self.state.config.canvas_height,
            )
        };
        self.recording_dimensions = (width, height);

        let include_audio =
            self.audio_engine.is_mic_active() || self.audio_engine.is_system_active();
        let rec_config = RecordingConfig {
            output_dir: self.state.config.recording_dir.clone(),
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
                self.recording_started_at = Some(Instant::now());
                self.recording_paused_at = None;
                self.recording_paused_accumulated = Duration::ZERO;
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

    fn toggle_recording_pause(&mut self, cx: &mut Context<Self>) {
        match self.state.recording_state {
            RecordingState::Recording => {
                if let Some(ref recorder) = self.recorder {
                    recorder.pause();
                }
                self.recording_paused_at = Some(Instant::now());
                self.dispatch(AppCommand::PauseRecording, "Recording paused", cx);
            }
            RecordingState::Paused => {
                if let Some(ref recorder) = self.recorder {
                    recorder.resume();
                }
                if let Some(paused_at) = self.recording_paused_at.take() {
                    self.recording_paused_accumulated += paused_at.elapsed();
                }
                self.dispatch(AppCommand::ResumeRecording, "Recording resumed", cx);
            }
            _ => {}
        }
    }

    fn save_screenshot(&mut self, cx: &mut Context<Self>) {
        let (out_w, out_h) = self.recording_dimensions;
        let frame = self
            .state
            .scenes
            .active_scene_id()
            .cloned()
            .and_then(|scene_id| {
                PreviewRenderer::compose_collection_output_frame_with_sources(
                    &self.state.scenes,
                    &scene_id,
                    out_w,
                    out_h,
                    self.latest_screen_frame.as_ref(),
                    self.latest_webcam_frame.as_ref(),
                    &self.latest_webcam_frames,
                    &self.latest_syphon_frames,
                )
            })
            .or_else(|| self.latest_screen_frame.clone())
            .or_else(|| self.latest_webcam_frame.clone());

        let Some(frame) = frame else {
            self.show_toast(
                "Screenshot unavailable",
                "Start a capture or add a visible source first.",
                true,
                cx,
            );
            return;
        };

        let dir = &self.state.config.recording_dir;
        if let Err(err) = std::fs::create_dir_all(dir) {
            self.show_toast("Screenshot failed", err.to_string(), true, cx);
            return;
        }

        let epoch_ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis())
            .unwrap_or(0);
        let path = dir.join(format!("rustyobs_screenshot_{epoch_ms}.png"));

        match image::RgbaImage::from_raw(frame.width, frame.height, frame.bytes.clone()) {
            Some(img_buf) => match img_buf.save(&path) {
                Ok(()) => {
                    let saved = path.display().to_string();
                    self.status_message = format!("Screenshot saved: {saved}");
                    self.show_toast("Screenshot saved", saved, false, cx);
                }
                Err(err) => {
                    self.show_toast("Screenshot failed", err.to_string(), true, cx);
                }
            },
            None => {
                self.show_toast(
                    "Screenshot failed",
                    "Invalid frame dimensions for PNG export.",
                    true,
                    cx,
                );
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
            "Recording format: {}",
            self.recording_container.extension().to_uppercase()
        );
        cx.notify();
    }

    /// Left sidebar top dock: Scenes (OBS style)
    fn render_scenes_dock(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let active_id = self.state.scenes.active_scene_id().cloned();

        let rows: Vec<_> = self
            .state
            .scenes
            .scenes()
            .iter()
            .enumerate()
            .map(|(idx, scene)| {
                let is_active = active_id.as_ref() == Some(&scene.id);
                let scene_id = scene.id.clone();

                div()
                    .id(("scene-row", idx))
                    .flex()
                    .items_center()
                    .justify_between()
                    .when(self.scene_grid_mode, |el| el.w(px(110.0)).h(px(44.0)))
                    .px(px(8.0))
                    .py(px(4.0))
                    .rounded(px(3.0))
                    .bg(rgb(if is_active {
                        theme::OBS_BLUE_SELECTED
                    } else {
                        theme::BG_INSET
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
            })
            .collect();

        let footer_toolbar = div()
            .flex()
            .items_center()
            .gap(px(2.0))
            .px(px(6.0))
            .py(px(4.0))
            .bg(rgb(theme::BG_DOCK_HEADER))
            .border_t_1()
            .border_color(rgb(theme::BORDER_SUBTLE))
            .child(action_button(
                "scene-add",
                "+",
                theme::BG_DOCK_HEADER,
                |this, cx| {
                    let name = format!("Scene {}", this.scene_counter);
                    this.scene_counter += 1;
                    this.dispatch(AppCommand::CreateScene { name }, "Created scene", cx);
                },
                cx,
            ))
            .child(action_button(
                "scene-del",
                "🗑",
                theme::BG_DOCK_HEADER,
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
                "scene-dup",
                "⧉",
                theme::BG_DOCK_HEADER,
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
                "scene-up",
                "∧",
                theme::BG_DOCK_HEADER,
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
                "∨",
                theme::BG_DOCK_HEADER,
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
                "✎",
                theme::BG_DOCK_HEADER,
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
                "scene-view-mode",
                if self.scene_grid_mode { "List" } else { "Grid" },
                theme::BG_DOCK_HEADER,
                |this, cx| {
                    this.scene_grid_mode = !this.scene_grid_mode;
                    cx.notify();
                },
                cx,
            ));

        dock_shell("Scenes", None)
            .flex_1()
            .child(
                div()
                    .flex()
                    .when(self.scene_grid_mode, |el| el.flex_row().flex_wrap())
                    .when(!self.scene_grid_mode, |el| el.flex_col())
                    .flex_1()
                    .m(px(4.0))
                    .p(px(4.0))
                    .gap(px(2.0))
                    .rounded(px(3.0))
                    .bg(rgb(theme::BG_INSET))
                    .children(rows),
            )
            .child(footer_toolbar)
    }

    /// Left sidebar bottom dock: Sources (OBS style with eye icon)
    fn render_sources_dock(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let selected_locked = self.selected_source_locked();
        let body = if let Some(scene) = self.state.scenes.active_scene() {
            if scene.sources.is_empty() {
                div()
                    .flex()
                    .flex_1()
                    .justify_center()
                    .items_center()
                    .text_size(px(11.0))
                    .text_color(rgb(theme::TEXT_MUTED))
                    .child("Click + to add a source")
            } else {
                let scene_id = scene.id.clone();
                let selected_id = self.selected_source_id.clone();
                div().flex().flex_col().flex_1().gap(px(2.0)).children(
                    scene.sources.iter().enumerate().map(|(idx, source)| {
                        let is_selected = self.selected_source_ids.contains(&source.id)
                            || selected_id.as_ref() == Some(&source.id);
                        let select_id = source.id.clone();
                        let group_members: Vec<_> = source.group_id.as_ref().map_or_else(
                            || vec![source.id.clone()],
                            |group_id| {
                                scene
                                    .sources
                                    .iter()
                                    .filter(|candidate| {
                                        candidate.group_id.as_ref() == Some(group_id)
                                    })
                                    .map(|candidate| candidate.id.clone())
                                    .collect()
                            },
                        );
                        let toggle_scene_id = scene_id.clone();
                        let toggle_source_id = source.id.clone();
                        let lock_scene_id = scene_id.clone();
                        let lock_source_id = source.id.clone();
                        let next_enabled = !source.enabled;
                        let source_locked = source.locked;
                        let icon = match source.kind {
                            SourceKind::LiveCapture => "🖥",
                            SourceKind::GameCapture { .. } => "🎮",
                            SourceKind::AudioInput { .. } => "🎙",
                            SourceKind::SystemAudio => "🔊",
                            SourceKind::Webcam { .. } => "📷",
                            SourceKind::CaptureCardDevice { .. } => "▣",
                            SourceKind::ColorOverlay { .. } => "▣",
                            SourceKind::NestedScene { .. } => "▱",
                            SourceKind::Text { .. } => "T",
                            SourceKind::ImageFile { .. } => "▧",
                            SourceKind::MediaFile { .. } => "▶",
                            SourceKind::Browser { .. } => "◎",
                            SourceKind::ImageSlideShow { .. } => "▧",
                            SourceKind::SyphonClient { .. } => "◉",
                        };
                        let display_name = if source.group_id.is_some() {
                            format!("▰ {}", source.name)
                        } else {
                            source.name.clone()
                        };

                        div()
                            .id(("source-row", idx))
                            .flex()
                            .items_center()
                            .justify_between()
                            .px(px(8.0))
                            .py(px(4.0))
                            .rounded(px(3.0))
                            .bg(rgb(if is_selected {
                                theme::OBS_BLUE_SELECTED
                            } else {
                                theme::BG_INSET
                            }))
                            .cursor_pointer()
                            .on_click(cx.listener(
                                move |this, event: &gpui::ClickEvent, _window, cx| {
                                    let modifiers = event.modifiers();
                                    if modifiers.control || modifiers.platform {
                                        if !this.selected_source_ids.insert(select_id.clone()) {
                                            this.selected_source_ids.remove(&select_id);
                                        }
                                        this.selected_source_id =
                                            this.selected_source_ids.iter().next().cloned();
                                    } else {
                                        this.selected_source_ids =
                                            group_members.iter().cloned().collect();
                                        this.selected_source_id = Some(select_id.clone());
                                    }
                                    cx.notify();
                                },
                            ))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(6.0))
                                    .child(
                                        div()
                                            .text_size(px(11.0))
                                            .text_color(rgb(theme::TEXT_SECONDARY))
                                            .child(icon),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(12.0))
                                            .text_color(rgb(if source.enabled {
                                                theme::TEXT_PRIMARY
                                            } else {
                                                theme::TEXT_MUTED
                                            }))
                                            .child(display_name),
                                    ),
                            )
                            .child(action_button(
                                ("source-toggle", idx),
                                if source.enabled { "👁" } else { "⊘" },
                                if is_selected {
                                    theme::OBS_BLUE_SELECTED
                                } else {
                                    theme::BG_INSET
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
                            .child(action_button(
                                ("source-lock-row", idx),
                                if source_locked { "🔒" } else { "🔓" },
                                if is_selected {
                                    theme::OBS_BLUE_SELECTED
                                } else {
                                    theme::BG_INSET
                                },
                                move |this, cx| {
                                    this.dispatch(
                                        AppCommand::SetSourceLocked {
                                            scene_id: lock_scene_id.clone(),
                                            source_id: lock_source_id.clone(),
                                            locked: !source_locked,
                                        },
                                        if source_locked {
                                            "Unlocked source"
                                        } else {
                                            "Locked source"
                                        },
                                        cx,
                                    );
                                },
                                cx,
                            ))
                    }),
                )
            }
        } else {
            div()
                .flex()
                .flex_1()
                .justify_center()
                .items_center()
                .text_size(px(11.0))
                .text_color(rgb(theme::TEXT_MUTED))
                .child("No active scene")
        };

        let footer_toolbar = div()
            .flex()
            .items_center()
            .gap(px(3.0))
            .px(px(6.0))
            .py(px(4.0))
            .bg(rgb(theme::BG_DOCK_HEADER))
            .border_t_1()
            .border_color(rgb(theme::BORDER_SUBTLE))
            .child(action_button(
                "source-add",
                "+ Add",
                theme::OBS_BLUE_SELECTED,
                |this, cx| {
                    this.show_add_source_menu = !this.show_add_source_menu;
                    if this.show_add_source_menu {
                        this.refresh_syphon_servers(cx);
                    }
                    cx.notify();
                },
                cx,
            ))
            .child(action_button(
                "source-del",
                "🗑",
                theme::BG_DOCK_HEADER,
                |this, cx| {
                    if let Some(scene_id) = this.state.scenes.active_scene_id().cloned() {
                        let ids: Vec<_> = this.selected_source_ids.iter().cloned().collect();
                        for source_id in ids {
                            this.dispatch(
                                AppCommand::RemoveSource {
                                    scene_id: scene_id.clone(),
                                    source_id,
                                },
                                "Removed selected source",
                                cx,
                            );
                        }
                    }
                },
                cx,
            ))
            .child(action_button(
                "source-duplicate",
                "⧉",
                theme::BG_DOCK_HEADER,
                |this, cx| {
                    if let Some((scene_id, source_id, _, _)) = this.selected_source_index() {
                        this.dispatch(
                            AppCommand::DuplicateSource {
                                scene_id,
                                source_id,
                            },
                            "Duplicated source",
                            cx,
                        );
                    }
                },
                cx,
            ))
            .child(action_button(
                "source-lock",
                if selected_locked { "🔓" } else { "🔒" },
                theme::BG_DOCK_HEADER,
                |this, cx| {
                    if let Some((scene_id, source_id, _, _)) = this.selected_source_index() {
                        let locked = !this.selected_source_locked();
                        this.dispatch(
                            AppCommand::SetSourceLocked {
                                scene_id,
                                source_id,
                                locked,
                            },
                            if locked {
                                "Locked source"
                            } else {
                                "Unlocked source"
                            },
                            cx,
                        );
                    }
                },
                cx,
            ))
            .child(action_button(
                "source-up",
                "↑",
                theme::BG_DOCK_HEADER,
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
                theme::BG_DOCK_HEADER,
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
            .child(action_button(
                "source-props",
                "⚙",
                theme::BG_DOCK_HEADER,
                |this, cx| {
                    this.show_properties = !this.show_properties;
                    cx.notify();
                },
                cx,
            ));

        dock_shell("Sources", None)
            .flex_1()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .m(px(4.0))
                    .p(px(4.0))
                    .rounded(px(3.0))
                    .bg(rgb(theme::BG_INSET))
                    .child(body),
            )
            .child(footer_toolbar)
    }

    /// Center-right main preview canvas + OBS-style zoom/scale bar
    fn render_preview_stage(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        let active_scene = self.state.scenes.active_scene();
        let viewport = window.viewport_size();
        let avail_w = (f32::from(viewport.width) - 310.0).max(320.0);
        let extra_bars = if self.show_properties { 36.0 } else { 0.0 }
            + if self.show_settings { 38.0 } else { 0.0 };
        let avail_h = (f32::from(viewport.height) - 365.0 - extra_bars).max(180.0);

        let viewport_rect = fit_aspect_ratio(
            self.state.config.canvas_width as f32,
            self.state.config.canvas_height as f32,
            0.0,
            0.0,
            avail_w,
            avail_h,
        );
        let stage_rect = fit_aspect_ratio(
            self.state.config.canvas_width as f32,
            self.state.config.canvas_height as f32,
            0.0,
            0.0,
            viewport_rect.width * self.preview_zoom,
            viewport_rect.height * self.preview_zoom,
        );

        let transition = self.state.scenes.transition.clone();
        let transition_has_overlay = matches!(
            transition.kind,
            rustyobs_core::TransitionKind::FadeToColor
                | rustyobs_core::TransitionKind::LumaWipe
                | rustyobs_core::TransitionKind::Stinger
        );
        let progress = match self.transition_started_at {
            Some(started) if transition.duration_ms > 0 => {
                (started.elapsed().as_millis() as f32 / transition.duration_ms as f32).min(1.0)
            }
            _ => 1.0,
        };
        let progress = self.transition_manual_progress.unwrap_or(progress);

        let layers = active_scene
            .map(|scene| {
                PreviewRenderer::compose_transition_settings(
                    scene,
                    stage_rect.width,
                    stage_rect.height,
                    &transition,
                    progress,
                )
            })
            .unwrap_or_default()
            .into_iter()
            .filter(|layer| {
                !matches!(
                    layer.kind,
                    SourceKind::AudioInput { .. } | SourceKind::SystemAudio
                )
            })
            .collect::<Vec<_>>();

        let composite_required = !transition_has_overlay
            && active_scene.is_some_and(|scene| {
                scene.filters.iter().any(|filter| filter.enabled)
                    || scene.sources.iter().any(|source| {
                        matches!(
                            source.kind,
                            SourceKind::NestedScene { .. }
                                | SourceKind::ImageFile { .. }
                                | SourceKind::ImageSlideShow { .. }
                        ) || source.transform.flip_horizontal
                            || source.transform.flip_vertical
                            || source.blend_mode != BlendMode::Normal
                    })
            });
        let composite_preview = self.composed_preview_image.as_ref().filter(|_| {
            !transition_has_overlay
                && active_scene.is_some_and(|scene| {
                    scene.filters.iter().any(|filter| filter.enabled)
                        || scene.sources.iter().any(|source| {
                            matches!(source.kind, SourceKind::NestedScene { .. })
                                || matches!(
                                    source.kind,
                                    SourceKind::ImageFile { .. }
                                        | SourceKind::ImageSlideShow { .. }
                                )
                                || source.transform.flip_horizontal
                                || source.transform.flip_vertical
                                || source.blend_mode != BlendMode::Normal
                        })
                })
        });
        let fallback_preview = if composite_required && composite_preview.is_none() {
            active_scene
                .and_then(|scene| {
                    PreviewRenderer::compose_collection_output_frame_with_sources(
                        &self.state.scenes,
                        &scene.id,
                        stage_rect.width.max(1.0) as u32,
                        stage_rect.height.max(1.0) as u32,
                        self.latest_screen_frame.as_ref(),
                        self.latest_webcam_frame.as_ref(),
                        &self.latest_webcam_frames,
                        &self.latest_syphon_frames,
                    )
                })
                .and_then(|frame| {
                    image::RgbaImage::from_raw(frame.width, frame.height, frame.to_bgra_bytes())
                })
                .map(|rgba| Arc::new(RenderImage::new(smallvec![image::Frame::new(rgba)])))
        } else {
            None
        };
        let composite_preview = composite_preview.or(fallback_preview.as_ref());
        let compositor_stage = if let Some(preview) = composite_preview {
            let mut stage = div()
                .relative()
                .w(px(stage_rect.width))
                .h(px(stage_rect.height))
                .bg(rgb(theme::BG_PREVIEW_CANVAS))
                .border_1()
                .border_color(rgb(theme::BORDER_SUBTLE))
                .overflow_hidden()
                .child(
                    img(Arc::clone(preview))
                        .size_full()
                        .object_fit(ObjectFit::Fill),
                );
            let scene_id = active_scene.map(|scene| scene.id.clone());
            for layer in &layers {
                let source_id = layer.source_id.clone();
                let handle_source_id = source_id.clone();
                let drag_scene_id = scene_id.clone();
                let selected = self.selected_source_ids.contains(&source_id)
                    || self.selected_source_id.as_ref() == Some(&source_id);
                let hitbox = div()
                    .absolute()
                    .left(px(layer.bounds.x))
                    .top(px(layer.bounds.y))
                    .w(px(layer.bounds.width))
                    .h(px(layer.bounds.height))
                    .border_1()
                    .border_color(rgb(if selected {
                        theme::BORDER_ACTIVE
                    } else {
                        theme::BG_PREVIEW_CANVAS
                    }))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, event: &MouseDownEvent, _window, cx| {
                            if let Some(scene_id) = drag_scene_id.clone() {
                                this.begin_preview_drag(
                                    scene_id,
                                    source_id.clone(),
                                    event,
                                    (stage_rect.width, stage_rect.height),
                                    false,
                                    cx,
                                );
                            }
                        }),
                    );
                let hitbox = if selected {
                    let handle_scene_id = scene_id.clone();
                    hitbox.child(
                        div()
                            .absolute()
                            .right(px(0.0))
                            .bottom(px(0.0))
                            .w(px(12.0))
                            .h(px(12.0))
                            .bg(rgb(theme::BORDER_ACTIVE))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |this, event: &MouseDownEvent, _window, cx| {
                                    if let Some(scene_id) = handle_scene_id.clone() {
                                        this.begin_preview_drag(
                                            scene_id,
                                            handle_source_id.clone(),
                                            event,
                                            (stage_rect.width, stage_rect.height),
                                            true,
                                            cx,
                                        );
                                    }
                                    cx.stop_propagation();
                                }),
                            ),
                    )
                } else {
                    hitbox
                };
                stage = stage.child(hitbox);
            }
            if self.preview_drag.is_some() {
                stage = stage.child(self.render_preview_drag_capture(cx));
            }
            stage
        } else if layers.is_empty() {
            div()
                .flex()
                .w(px(stage_rect.width))
                .h(px(stage_rect.height))
                .bg(rgb(theme::BG_PREVIEW_CANVAS))
                .border_1()
                .border_color(rgb(theme::BORDER_ACTIVE))
                .justify_center()
                .items_center()
                .text_size(px(12.0))
                .text_color(rgb(theme::TEXT_MUTED))
                .child("Add a source in the Sources dock or click Start Capture below.")
        } else {
            let selected_id = self.selected_source_id.as_ref();
            let scene_id = active_scene.map(|scene| scene.id.clone());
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
                let drag_scene_id = scene_id.clone();
                let drag_source_id = layer.source_id.clone();
                let handle_source_id = drag_source_id.clone();
                let mut layer_box = div()
                    .absolute()
                    .left(px(layer.bounds.x))
                    .top(px(layer.bounds.y))
                    .w(px(layer.bounds.width))
                    .h(px(layer.bounds.height))
                    .opacity(layer.opacity)
                    .border_1()
                    .border_color(rgb(if is_selected {
                        theme::BORDER_ACTIVE
                    } else {
                        theme::BORDER_SUBTLE
                    }))
                    .overflow_hidden()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, event: &MouseDownEvent, _window, cx| {
                            if let Some(scene_id) = drag_scene_id.clone() {
                                this.begin_preview_drag(
                                    scene_id,
                                    drag_source_id.clone(),
                                    event,
                                    (stage_rect.width, stage_rect.height),
                                    false,
                                    cx,
                                );
                            }
                        }),
                    );

                if is_selected {
                    let handle_scene_id = scene_id.clone();
                    layer_box = layer_box.child(
                        div()
                            .absolute()
                            .right(px(0.0))
                            .bottom(px(0.0))
                            .w(px(12.0))
                            .h(px(12.0))
                            .bg(rgb(theme::BORDER_ACTIVE))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |this, event: &MouseDownEvent, _window, cx| {
                                    if let Some(scene_id) = handle_scene_id.clone() {
                                        this.begin_preview_drag(
                                            scene_id,
                                            handle_source_id.clone(),
                                            event,
                                            (stage_rect.width, stage_rect.height),
                                            true,
                                            cx,
                                        );
                                    }
                                    cx.stop_propagation();
                                }),
                            ),
                    );
                }

                match layer.kind {
                    SourceKind::AudioInput { .. } | SourceKind::SystemAudio => {}
                    SourceKind::LiveCapture | SourceKind::GameCapture { .. } => {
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
                                .bg(rgb(theme::BG_INSET))
                                .text_size(px(12.0))
                                .text_color(rgb(theme::TEXT_SECONDARY))
                                .child(format!("{} (Preview Idle)", layer.name));
                        }
                    }
                    SourceKind::Webcam { device_id }
                    | SourceKind::CaptureCardDevice { device_id } => {
                        if let Some(cam_preview) = self.webcam_preview_images.get(&device_id) {
                            let fit = if layer.preserve_aspect {
                                ObjectFit::Contain
                            } else {
                                ObjectFit::Fill
                            };
                            layer_box = layer_box
                                .child(img(Arc::clone(cam_preview)).size_full().object_fit(fit));
                        } else {
                            layer_box = layer_box
                                .flex()
                                .justify_center()
                                .items_center()
                                .bg(rgb(theme::BG_DOCK))
                                .text_size(px(12.0))
                                .text_color(rgb(theme::TEXT_PRIMARY))
                                .child(format!("Webcam: {} ({})", layer.name, device_id));
                        }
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
                    SourceKind::NestedScene { scene_id } => {
                        layer_box = layer_box
                            .flex()
                            .justify_center()
                            .items_center()
                            .bg(rgb(theme::BG_DOCK))
                            .text_size(px(12.0))
                            .text_color(rgb(theme::TEXT_SECONDARY))
                            .child(format!("Nested scene: {scene_id}"));
                    }
                    SourceKind::Text { text, color_hex } => {
                        layer_box = layer_box
                            .flex()
                            .justify_center()
                            .items_center()
                            .bg(rgb(color_hex))
                            .text_size(px(16.0))
                            .text_color(rgb(theme::TEXT_PRIMARY))
                            .child(text);
                    }
                    SourceKind::ImageFile { path } => {
                        if let Some(render_image) = load_render_image(&path) {
                            layer_box = layer_box.child(
                                img(render_image).size_full().object_fit(ObjectFit::Contain),
                            );
                        } else {
                            layer_box = layer_box
                                .flex()
                                .justify_center()
                                .items_center()
                                .bg(rgb(theme::BG_DOCK))
                                .text_size(px(12.0))
                                .text_color(rgb(theme::TEXT_SECONDARY))
                                .child(format!("Missing image: {}", path.display()));
                        }
                    }
                    SourceKind::ImageSlideShow { paths, interval_ms } => {
                        if !paths.is_empty() {
                            let interval = interval_ms.max(1);
                            let slide = ((self.slideshow_epoch.elapsed().as_millis() as u64
                                / interval) as usize)
                                % paths.len();
                            if let Some(path) = paths.get(slide) {
                                if let Some(render_image) = load_render_image(path) {
                                    layer_box = layer_box.child(
                                        img(render_image)
                                            .size_full()
                                            .object_fit(ObjectFit::Contain),
                                    );
                                } else {
                                    layer_box = layer_box
                                        .flex()
                                        .justify_center()
                                        .items_center()
                                        .bg(rgb(theme::BG_DOCK))
                                        .text_size(px(12.0))
                                        .text_color(rgb(theme::TEXT_SECONDARY))
                                        .child(format!("Missing slide: {}", path.display()));
                                }
                            }
                        }
                    }
                    SourceKind::MediaFile { path } => {
                        layer_box = layer_box
                            .flex()
                            .justify_center()
                            .items_center()
                            .bg(rgb(theme::BG_DOCK))
                            .text_size(px(12.0))
                            .text_color(rgb(theme::TEXT_SECONDARY))
                            .child(format!("Media: {}", path.display()));
                    }
                    SourceKind::Browser { url, .. } => {
                        layer_box = layer_box
                            .flex()
                            .justify_center()
                            .items_center()
                            .bg(rgb(theme::BG_DOCK))
                            .text_size(px(12.0))
                            .text_color(rgb(theme::TEXT_SECONDARY))
                            .child(format!("Browser: {url}"));
                    }
                    SourceKind::SyphonClient {
                        server_uuid,
                        server_name,
                    } => {
                        if let Some(frame) = self.syphon_preview_images.get(&server_uuid) {
                            layer_box = layer_box.child(
                                img(Arc::clone(frame))
                                    .size_full()
                                    .object_fit(ObjectFit::Contain),
                            );
                        } else {
                            layer_box = layer_box
                                .flex()
                                .justify_center()
                                .items_center()
                                .bg(rgb(theme::BG_DOCK))
                                .text_size(px(12.0))
                                .text_color(rgb(theme::TEXT_SECONDARY))
                                .child(format!("Waiting for Syphon: {server_name}"));
                        }
                    }
                }

                stage = stage.child(layer_box);
            }
            if self.preview_drag.is_some() {
                stage = stage.child(self.render_preview_drag_capture(cx));
            }
            stage
        };

        let zoom_pct = (self.preview_zoom * 100.0).round() as u32;

        let stage_view = if self.studio_mode {
            let half_w = ((stage_rect.width - 60.0) * 0.5).max(180.0);
            let half_h = (half_w * 9.0 / 16.0).min(stage_rect.height);
            div()
                .flex()
                .items_center()
                .justify_center()
                .gap(px(10.0))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .items_center()
                        .gap(px(4.0))
                        .child(
                            div()
                                .text_size(px(11.0))
                                .text_color(rgb(theme::TEXT_SECONDARY))
                                .child("Preview"),
                        )
                        .child(
                            div()
                                .w(px(half_w))
                                .h(px(half_h))
                                .bg(rgb(theme::BG_PREVIEW_CANVAS))
                                .border_1()
                                .border_color(rgb(theme::BORDER_ACTIVE))
                                .overflow_hidden()
                                .child(if let Some(ref preview) = self.preview_image {
                                    img(Arc::clone(preview))
                                        .size_full()
                                        .object_fit(ObjectFit::Contain)
                                        .into_any_element()
                                } else {
                                    div()
                                        .flex()
                                        .size_full()
                                        .justify_center()
                                        .items_center()
                                        .text_size(px(11.0))
                                        .text_color(rgb(theme::TEXT_MUTED))
                                        .child("Preview")
                                        .into_any_element()
                                }),
                        ),
                )
                .child(
                    div()
                        .px(px(8.0))
                        .py(px(6.0))
                        .rounded(px(4.0))
                        .bg(rgb(theme::BG_BUTTON))
                        .text_size(px(11.0))
                        .text_color(rgb(theme::TEXT_PRIMARY))
                        .child("Transition →"),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .items_center()
                        .gap(px(4.0))
                        .child(
                            div()
                                .text_size(px(11.0))
                                .text_color(rgb(theme::TEXT_SECONDARY))
                                .child("Program"),
                        )
                        .child(
                            div()
                                .w(px(half_w))
                                .h(px(half_h))
                                .bg(rgb(theme::BG_PREVIEW_CANVAS))
                                .border_1()
                                .border_color(rgb(theme::STATUS_RECORDING))
                                .overflow_hidden()
                                .child(if let Some(ref preview) = self.preview_image {
                                    img(Arc::clone(preview))
                                        .size_full()
                                        .object_fit(ObjectFit::Contain)
                                        .into_any_element()
                                } else {
                                    div()
                                        .flex()
                                        .size_full()
                                        .justify_center()
                                        .items_center()
                                        .text_size(px(11.0))
                                        .text_color(rgb(theme::TEXT_MUTED))
                                        .child("Program")
                                        .into_any_element()
                                }),
                        ),
                )
                .into_any_element()
        } else {
            compositor_stage.into_any_element()
        };

        let mut preview_viewport = div()
            .relative()
            .w(px(viewport_rect.width))
            .h(px(viewport_rect.height))
            .overflow_hidden()
            .on_scroll(cx.listener(|this, event: &ScrollEvent, _window, cx| {
                let (dx, dy) = match event.delta {
                    ScrollDelta::Pixels(point) => (f32::from(point.x), f32::from(point.y)),
                    ScrollDelta::Lines(point) => (point.x * 24.0, point.y * 24.0),
                };
                if event.modifiers.control || event.modifiers.platform {
                    this.preview_zoom = (this.preview_zoom - dy * 0.002).clamp(0.5, 3.0);
                } else {
                    this.preview_pan.0 -= dx;
                    this.preview_pan.1 -= dy;
                }
                cx.notify();
            }))
            .child(
                div()
                    .absolute()
                    .left(px(self.preview_pan.0))
                    .top(px(self.preview_pan.1))
                    .w(px(stage_rect.width))
                    .h(px(stage_rect.height))
                    .child(stage_view),
            );
        if let Some(x) = self.snap_guides.x {
            preview_viewport = preview_viewport.child(
                div()
                    .absolute()
                    .left(px(self.preview_pan.0 + stage_rect.width * x))
                    .top(px(0.0))
                    .w(px(1.0))
                    .h(px(viewport_rect.height))
                    .bg(rgb(theme::OBS_BLUE_SELECTED)),
            );
        }
        if let Some(y) = self.snap_guides.y {
            preview_viewport = preview_viewport.child(
                div()
                    .absolute()
                    .left(px(0.0))
                    .top(px(self.preview_pan.1 + stage_rect.height * y))
                    .w(px(viewport_rect.width))
                    .h(px(1.0))
                    .bg(rgb(theme::OBS_BLUE_SELECTED)),
            );
        }

        div()
            .flex()
            .flex_1()
            .flex_col()
            .w_full()
            .bg(rgb(theme::BG_PREVIEW_STAGE))
            .justify_center()
            .items_center()
            .gap(px(4.0))
            .pt(px(8.0))
            .pb(px(4.0))
            .child(preview_viewport)
            .child(
                div()
                    .flex()
                    .w(px(stage_rect.width))
                    .items_center()
                    .justify_between()
                    .text_size(px(11.0))
                    .text_color(rgb(theme::TEXT_SECONDARY))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(4.0))
                            .child(action_button(
                                "preview-zoom-out",
                                "-",
                                theme::BG_DOCK_HEADER,
                                |this, cx| {
                                    this.preview_zoom = (this.preview_zoom - 0.1).max(0.25);
                                    cx.notify();
                                },
                                cx,
                            ))
                            .child(div().px(px(4.0)).child(format!("{zoom_pct}%")))
                            .child(action_button(
                                "preview-zoom-in",
                                "+",
                                theme::BG_DOCK_HEADER,
                                |this, cx| {
                                    this.preview_zoom = (this.preview_zoom + 0.1).min(4.0);
                                    cx.notify();
                                },
                                cx,
                            ))
                            .child(div().px(px(6.0)).child(format!(
                                "Scaled ({}x{})  ▾",
                                self.state.config.canvas_width, self.state.config.canvas_height
                            ))),
                    ),
            )
    }

    /// OBS-style context bar directly under the preview stage
    fn render_context_bar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let selected_label = self
            .state
            .scenes
            .active_scene()
            .and_then(|scene| {
                self.selected_source_id
                    .as_ref()
                    .and_then(|id| scene.sources.iter().find(|s| &s.id == id))
            })
            .map_or("No source selected".to_owned(), |s| s.name.clone());

        div()
            .flex()
            .items_center()
            .justify_between()
            .w_full()
            .px(px(10.0))
            .py(px(5.0))
            .bg(rgb(theme::BG_DOCK))
            .border_t_1()
            .border_b_1()
            .border_color(rgb(theme::BORDER_SUBTLE))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.0))
                    .child(
                        div()
                            .text_size(px(12.0))
                            .text_color(rgb(theme::TEXT_SECONDARY))
                            .child(selected_label),
                    )
                    .child(action_button(
                        "ctx-properties",
                        "⚙ Properties",
                        if self.show_properties {
                            theme::OBS_BLUE_SELECTED
                        } else {
                            theme::BG_BUTTON
                        },
                        |this, cx| {
                            this.show_properties = !this.show_properties;
                            cx.notify();
                        },
                        cx,
                    ))
                    .child(action_button(
                        "ctx-filters",
                        "▤ Filters",
                        if self.show_filters_dialog {
                            theme::OBS_BLUE_SELECTED
                        } else {
                            theme::BG_BUTTON
                        },
                        |this, cx| {
                            this.show_filters_dialog = !this.show_filters_dialog;
                            this.filters_menu_open = false;
                            cx.notify();
                        },
                        cx,
                    ))
                    .child(action_button(
                        "ctx-screenshot",
                        "📷 Screenshot",
                        theme::BG_BUTTON,
                        |this, cx| this.save_screenshot(cx),
                        cx,
                    ))
                    .child(action_button(
                        "ctx-targets",
                        "Targets",
                        if self.show_settings {
                            theme::OBS_BLUE_SELECTED
                        } else {
                            theme::BG_BUTTON
                        },
                        |this, cx| {
                            this.show_settings = !this.show_settings;
                            cx.notify();
                        },
                        cx,
                    )),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .child(action_button(
                        "ctx-refresh",
                        "↻ Refresh",
                        theme::BG_BUTTON,
                        |this, cx| this.refresh_targets(cx),
                        cx,
                    ))
                    .child(action_button(
                        "ctx-undo",
                        "↶ Undo",
                        theme::BG_BUTTON,
                        |this, cx| this.undo_scene_edit(cx),
                        cx,
                    ))
                    .child(action_button(
                        "ctx-redo",
                        "↷ Redo",
                        theme::BG_BUTTON,
                        |this, cx| this.redo_scene_edit(cx),
                        cx,
                    ))
                    .child(action_button(
                        "ctx-zoom-out",
                        "−",
                        theme::BG_BUTTON,
                        |this, cx| {
                            this.preview_zoom = (this.preview_zoom - 0.1).max(0.5);
                            cx.notify();
                        },
                        cx,
                    ))
                    .child(
                        div()
                            .text_size(px(11.0))
                            .text_color(rgb(theme::TEXT_SECONDARY))
                            .child(format!("{}%", (self.preview_zoom * 100.0).round() as u32)),
                    )
                    .child(action_button(
                        "ctx-zoom-in",
                        "+",
                        theme::BG_BUTTON,
                        |this, cx| {
                            this.preview_zoom = (this.preview_zoom + 0.1).min(3.0);
                            cx.notify();
                        },
                        cx,
                    ))
                    .child(action_button(
                        "ctx-pan-left",
                        "←",
                        theme::BG_BUTTON,
                        |this, cx| {
                            this.preview_pan.0 += 24.0;
                            cx.notify();
                        },
                        cx,
                    ))
                    .child(action_button(
                        "ctx-pan-right",
                        "→",
                        theme::BG_BUTTON,
                        |this, cx| {
                            this.preview_pan.0 -= 24.0;
                            cx.notify();
                        },
                        cx,
                    ))
                    .child(action_button(
                        "ctx-view-reset",
                        "Reset View",
                        theme::BG_BUTTON,
                        |this, cx| {
                            this.preview_zoom = 1.0;
                            this.preview_pan = (0.0, 0.0);
                            cx.notify();
                        },
                        cx,
                    )),
            )
    }

    fn render_properties_drawer(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let blend_mode = self
            .state
            .scenes
            .active_scene()
            .and_then(|scene| {
                self.selected_source_id
                    .as_ref()
                    .and_then(|id| scene.sources.iter().find(|source| &source.id == id))
            })
            .map_or(BlendMode::Normal, |source| source.blend_mode);
        div()
            .flex()
            .items_center()
            .flex_wrap()
            .gap(px(4.0))
            .w_full()
            .px(px(10.0))
            .py(px(5.0))
            .bg(rgb(theme::BG_DOCK_HEADER))
            .border_b_1()
            .border_color(rgb(theme::BORDER_SUBTLE))
            .child(
                div()
                    .text_size(px(11.0))
                    .text_color(rgb(theme::TEXT_MUTED))
                    .child("Transform:"),
            )
            .child(action_button(
                "xf-left",
                "←",
                theme::BG_BUTTON,
                |this, cx| this.apply_transform_op(TransformOp::Move(-0.05, 0.0), cx),
                cx,
            ))
            .child(action_button(
                "xf-right",
                "→",
                theme::BG_BUTTON,
                |this, cx| this.apply_transform_op(TransformOp::Move(0.05, 0.0), cx),
                cx,
            ))
            .child(action_button(
                "xf-up",
                "↑",
                theme::BG_BUTTON,
                |this, cx| this.apply_transform_op(TransformOp::Move(0.0, -0.05), cx),
                cx,
            ))
            .child(action_button(
                "xf-down",
                "↓",
                theme::BG_BUTTON,
                |this, cx| this.apply_transform_op(TransformOp::Move(0.0, 0.05), cx),
                cx,
            ))
            .child(action_button(
                "xf-shrink",
                "-Size",
                theme::BG_BUTTON,
                |this, cx| this.apply_transform_op(TransformOp::Resize(-0.1), cx),
                cx,
            ))
            .child(action_button(
                "xf-grow",
                "+Size",
                theme::BG_BUTTON,
                |this, cx| this.apply_transform_op(TransformOp::Resize(0.1), cx),
                cx,
            ))
            .child(action_button(
                "xf-crop",
                "Crop+",
                theme::BG_BUTTON,
                |this, cx| this.apply_transform_op(TransformOp::CropStep(0.05), cx),
                cx,
            ))
            .child(action_button(
                "xf-uncrop",
                "Uncrop",
                theme::BG_BUTTON,
                |this, cx| this.apply_transform_op(TransformOp::ResetCrop, cx),
                cx,
            ))
            .child(action_button(
                "xf-aspect",
                "Aspect",
                theme::BG_BUTTON,
                |this, cx| this.apply_transform_op(TransformOp::ToggleAspect, cx),
                cx,
            ))
            .child(action_button(
                "xf-rotate",
                "Rot +15°",
                theme::BG_BUTTON,
                |this, cx| this.apply_transform_op(TransformOp::Rotate(15.0), cx),
                cx,
            ))
            .child(action_button(
                "xf-flip-horizontal",
                "Flip H",
                theme::BG_BUTTON,
                |this, cx| this.apply_transform_op(TransformOp::FlipHorizontal, cx),
                cx,
            ))
            .child(action_button(
                "xf-flip-vertical",
                "Flip V",
                theme::BG_BUTTON,
                |this, cx| this.apply_transform_op(TransformOp::FlipVertical, cx),
                cx,
            ))
            .child(action_button(
                "xf-blend-mode",
                &format!("Blend: {blend_mode:?}"),
                theme::BG_BUTTON,
                |this, cx| {
                    if let Some(scene_id) = this.state.scenes.active_scene_id().cloned()
                        && let Some(source_id) = this.selected_source_id.clone()
                    {
                        let next = this
                            .state
                            .scenes
                            .active_scene()
                            .and_then(|scene| scene.sources.iter().find(|s| s.id == source_id))
                            .map_or(BlendMode::Normal, |source| source.blend_mode.next());
                        this.dispatch(
                            AppCommand::SetSourceBlendMode {
                                scene_id,
                                source_id,
                                blend_mode: next,
                            },
                            "Changed source blend mode",
                            cx,
                        );
                    }
                },
                cx,
            ))
            .child(action_button(
                "xf-center",
                "Center",
                theme::BG_BUTTON,
                |this, cx| this.apply_transform_op(TransformOp::Center, cx),
                cx,
            ))
            .child(action_button(
                "xf-copy",
                "Copy",
                theme::BG_BUTTON,
                |this, cx| {
                    if let Some(scene) = this.state.scenes.active_scene()
                        && let Some(src_id) = this.selected_source_id.as_ref()
                        && let Some(src) = scene.sources.iter().find(|s| &s.id == src_id)
                    {
                        this.copied_transform = Some(src.transform);
                        this.status_message = "Copied source transform".to_owned();
                        cx.notify();
                    }
                },
                cx,
            ))
            .child(action_button(
                "xf-paste",
                "Paste",
                theme::BG_BUTTON,
                |this, cx| {
                    if let Some(transform) = this.copied_transform
                        && let Some(scene) = this.state.scenes.active_scene()
                        && let Some(source_id) = this.selected_source_id.clone()
                    {
                        this.dispatch(
                            AppCommand::UpdateSourceTransform {
                                scene_id: scene.id.clone(),
                                source_id,
                                transform,
                            },
                            "Pasted source transform",
                            cx,
                        );
                    }
                },
                cx,
            ))
            .child(action_button(
                "xf-reset",
                "Reset",
                theme::BG_BUTTON,
                |this, cx| this.apply_transform_op(TransformOp::Reset, cx),
                cx,
            ))
    }

    fn render_targets_drawer(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let mut chips: Vec<AnyElement> =
            Vec::with_capacity(self.displays.len() + self.windows.len());

        for (idx, d) in self.displays.iter().enumerate() {
            let target = CaptureTarget::Display { display_id: d.id };
            let is_selected = self.selected_target.as_ref() == Some(&target);
            let label = format!("Display: {} ({}x{})", d.name, d.width, d.height);
            chips.push(
                action_button(
                    ("target-display", idx),
                    &label,
                    if is_selected {
                        theme::OBS_BLUE_SELECTED
                    } else {
                        theme::BG_BUTTON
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

        for (idx, w) in self.windows.iter().enumerate() {
            let target = CaptureTarget::Window { window_id: w.id };
            let is_selected = matches!(
                self.selected_target,
                Some(CaptureTarget::Window { window_id })
                    | Some(CaptureTarget::GameWindow { window_id, .. })
                    if window_id == w.id
            );
            let short_title: String = w.title.chars().take(22).collect();
            let short_app: String = w.app_name.chars().take(12).collect();
            let label = format!(
                "{} · {short_title}",
                if short_app.is_empty() {
                    "Window"
                } else {
                    &short_app
                }
            );
            chips.push(
                action_button(
                    ("target-window", idx),
                    &label,
                    if is_selected {
                        theme::OBS_BLUE_SELECTED
                    } else {
                        theme::BG_BUTTON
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

        let (codec_name, hw) = self
            .available_encoders
            .resolve_codec(self.state.config.encoder, false);

        div()
            .flex()
            .items_center()
            .flex_wrap()
            .gap(px(5.0))
            .w_full()
            .px(px(10.0))
            .py(px(5.0))
            .bg(rgb(theme::BG_DOCK_HEADER))
            .border_b_1()
            .border_color(rgb(theme::BORDER_SUBTLE))
            .children(chips)
            .child(action_button(
                "drawer-profile",
                &format!("Profile: {}", self.profiles.active_name()),
                theme::BG_BUTTON,
                |this, cx| this.cycle_profile(cx),
                cx,
            ))
            .child(action_button(
                "drawer-encoder",
                &format!("Encoder: {codec_name} (hw={hw})"),
                theme::BG_BUTTON,
                |this, cx| this.cycle_encoder_profile(cx),
                cx,
            ))
            .child(action_button(
                "drawer-bitrate",
                &format!("RTMP: {}k", self.stream_config.bitrate_kbps),
                theme::BG_BUTTON,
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
            .child(action_button(
                "drawer-replay",
                if self.replay_active {
                    "Replay Buffer: ON"
                } else {
                    "Replay Buffer: OFF"
                },
                if self.replay_active {
                    theme::OBS_BLUE_SELECTED
                } else {
                    theme::BG_BUTTON
                },
                |this, cx| this.toggle_replay_buffer(cx),
                cx,
            ))
            .child(action_button(
                "drawer-cursor",
                if self.state.config.show_cursor {
                    "Cursor: ON"
                } else {
                    "Cursor: OFF"
                },
                if self.state.config.show_cursor {
                    theme::OBS_BLUE_SELECTED
                } else {
                    theme::BG_BUTTON
                },
                |this, cx| {
                    this.state.config.show_cursor = !this.state.config.show_cursor;
                    this.persist_workspace();
                    this.status_message = format!(
                        "Capture cursor: {}",
                        if this.state.config.show_cursor {
                            "shown"
                        } else {
                            "hidden"
                        }
                    );
                    if this.state.capture_state == CaptureState::Active {
                        this.start_capture_session(cx);
                    } else {
                        cx.notify();
                    }
                },
                cx,
            ))
            .child(action_button(
                "drawer-theme",
                &format!("Theme: {}", self.theme_variant.label()),
                theme::BG_BUTTON,
                |this, cx| {
                    this.theme_variant = this.theme_variant.next();
                    this.status_message = format!("Theme: {}", this.theme_variant.label());
                    cx.notify();
                },
                cx,
            ))
            .child(action_button(
                "drawer-base-resolution",
                &format!(
                    "Base: {}x{}",
                    self.state.config.canvas_width, self.state.config.canvas_height
                ),
                theme::BG_BUTTON,
                |this, cx| {
                    let next = if (
                        this.state.config.canvas_width,
                        this.state.config.canvas_height,
                    ) == (1920, 1080)
                    {
                        (1280, 720)
                    } else if (
                        this.state.config.canvas_width,
                        this.state.config.canvas_height,
                    ) == (1280, 720)
                    {
                        (1080, 1920)
                    } else {
                        (1920, 1080)
                    };
                    this.state.config.canvas_width = next.0;
                    this.state.config.canvas_height = next.1;
                    this.recording_dimensions = next;
                    this.stream_config.width = next.0;
                    this.stream_config.height = next.1;
                    this.persist_workspace();
                    this.status_message = format!("Base resolution: {}x{}", next.0, next.1);
                    cx.notify();
                },
                cx,
            ))
            .child(action_button(
                "drawer-scene-filter",
                if self
                    .state
                    .scenes
                    .active_scene()
                    .is_some_and(|scene| scene.filters.iter().any(|filter| filter.enabled))
                {
                    "Scene Filter: ON"
                } else {
                    "Scene Filter: OFF"
                },
                theme::BG_BUTTON,
                |this, cx| this.toggle_scene_color_filter(cx),
                cx,
            ))
            .child(action_button(
                "drawer-rec-dir",
                &format!(
                    "Save Dir: {}",
                    self.state
                        .config
                        .recording_dir
                        .file_name()
                        .and_then(|n| n.to_str())
                        .unwrap_or("rustyOBS")
                ),
                theme::BG_BUTTON,
                |this, cx| {
                    let default_dir = default_recordings_dir();
                    let desktop = default_dir
                        .parent()
                        .and_then(|p| p.parent())
                        .map(|h| h.join("Desktop"))
                        .unwrap_or_else(|| default_dir.clone());
                    this.state.config.recording_dir =
                        if this.state.config.recording_dir == default_dir {
                            desktop
                        } else {
                            default_dir
                        };
                    this.persist_workspace();
                    this.show_toast(
                        "Recording folder updated",
                        this.state.config.recording_dir.display().to_string(),
                        false,
                        cx,
                    );
                },
                cx,
            ))
            .child(action_button(
                "drawer-dup-profile",
                "+ Dup Profile",
                theme::BG_BUTTON,
                |this, cx| {
                    let src = this.profiles.active_name().to_owned();
                    let next_name = format!("{src} ({})", this.profiles.profiles().len() + 1);
                    match this.profiles.duplicate_profile(&src, &next_name) {
                        Ok(()) => {
                            let _ = this.profiles.select_profile(&next_name);
                            this.status_message = format!("Duplicated profile -> {next_name}");
                        }
                        Err(err) => this.status_message = err.to_string(),
                    }
                    cx.notify();
                },
                cx,
            ))
    }

    fn move_bottom_dock(&mut self, dock: BottomDock, delta: isize, cx: &mut Context<Self>) {
        let Some(index) = self.bottom_dock_order.iter().position(|item| *item == dock) else {
            return;
        };
        let next = index as isize + delta;
        if (0..self.bottom_dock_order.len() as isize).contains(&next) {
            self.bottom_dock_order.swap(index, next as usize);
            cx.notify();
        }
    }

    fn open_projector(&self, cx: &mut Context<Self>) {
        let feed = Arc::clone(&self.projector_feed);
        let bounds = gpui::Bounds::centered(None, gpui::size(px(1280.0), px(720.0)), cx);
        let task = cx.open_window(
            gpui::WindowOptions {
                window_bounds: Some(gpui::WindowBounds::Windowed(bounds)),
                titlebar: Some(gpui::TitlebarOptions {
                    title: Some("RustyOBS Projector".into()),
                    ..Default::default()
                }),
                ..Default::default()
            },
            move |_, cx| cx.new(|_| ProjectorView::new(feed)),
        );
        cx.spawn(async move |_this, _cx| {
            if let Err(err) = task.await {
                tracing::warn!(error = %err, "projector window closed with an error");
            }
        })
        .detach();
    }

    fn open_multiview(&mut self, cx: &mut Context<Self>) {
        self.multiview_enabled = true;
        let feed = Arc::clone(&self.multiview_feed);
        let bounds = gpui::Bounds::centered(None, gpui::size(px(1100.0), px(760.0)), cx);
        let task = cx.open_window(
            gpui::WindowOptions {
                window_bounds: Some(gpui::WindowBounds::Windowed(bounds)),
                titlebar: Some(gpui::TitlebarOptions {
                    title: Some("RustyOBS Multiview".into()),
                    ..Default::default()
                }),
                ..Default::default()
            },
            move |_, cx| cx.new(|_| MultiviewView::new(feed)),
        );
        cx.spawn(async move |_this, _cx| {
            if let Err(err) = task.await {
                tracing::warn!(error = %err, "multiview window closed with an error");
            }
        })
        .detach();
        cx.notify();
    }

    fn bottom_dock_actions(&self, dock: BottomDock, cx: &mut Context<Self>) -> gpui::AnyElement {
        let id = match dock {
            BottomDock::Audio => "audio",
            BottomDock::Transitions => "transitions",
            BottomDock::Controls => "controls",
        };
        div()
            .flex()
            .gap(px(3.0))
            .child(action_button(
                format!("dock-{id}-left"),
                "←",
                theme::BG_BUTTON,
                move |this, cx| this.move_bottom_dock(dock, -1, cx),
                cx,
            ))
            .child(action_button(
                format!("dock-{id}-right"),
                "→",
                theme::BG_BUTTON,
                move |this, cx| this.move_bottom_dock(dock, 1, cx),
                cx,
            ))
            .into_any_element()
    }

    /// Bottom dock 1: Audio Mixer (OBS style with blue slider + tri-color dB meter)
    fn render_audio_mixer_dock(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let mic_active = self.audio_engine.is_mic_active();
        let sys_active = self.audio_engine.is_system_active();
        let mic_label = self
            .audio_devices
            .get(self.selected_mic_idx)
            .map_or("Mic", |d| d.name.as_str())
            .chars()
            .take(10)
            .collect::<String>();

        let mic_raw = self.audio_engine.mic_peak_raw();
        let sys_raw = self.audio_engine.system_peak_raw();

        let channels: Vec<_> = self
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
                let eq_id = ch.id.clone();
                let mut eq_low_down = ch.filter;
                eq_low_down.eq_enabled = true;
                eq_low_down.eq_low_db = (eq_low_down.eq_low_db - 3.0).max(-18.0);
                let mut eq_low_up = ch.filter;
                eq_low_up.eq_enabled = true;
                eq_low_up.eq_low_db = (eq_low_up.eq_low_db + 3.0).min(18.0);
                let mut eq_mid_down = ch.filter;
                eq_mid_down.eq_enabled = true;
                eq_mid_down.eq_mid_db = (eq_mid_down.eq_mid_db - 3.0).max(-18.0);
                let mut eq_mid_up = ch.filter;
                eq_mid_up.eq_enabled = true;
                eq_mid_up.eq_mid_db = (eq_mid_up.eq_mid_db + 3.0).min(18.0);
                let mut eq_high_down = ch.filter;
                eq_high_down.eq_enabled = true;
                eq_high_down.eq_high_db = (eq_high_down.eq_high_db - 3.0).max(-18.0);
                let mut eq_high_up = ch.filter;
                eq_high_up.eq_enabled = true;
                eq_high_up.eq_high_db = (eq_high_up.eq_high_db + 3.0).min(18.0);
                let eq_low_up_id = ch.id.clone();
                let eq_mid_down_id = ch.id.clone();
                let eq_mid_up_id = ch.id.clone();
                let eq_high_down_id = ch.id.clone();
                let eq_high_up_id = ch.id.clone();
                let eq_low_label = format!("L {}", ch.filter.eq_low_db as i32);
                let eq_mid_label = format!("M {}", ch.filter.eq_mid_db as i32);
                let eq_high_label = format!("H {}", ch.filter.eq_high_db as i32);
                let current_vol = ch.volume_percent;
                let next_muted = !ch.muted;
                let next_filter = AudioFilterConfig {
                    enabled: !ch.filter.enabled,
                    ..ch.filter
                };

                let is_mic = ch.id.as_str() == "audio-mic";
                let is_live = if is_mic { mic_active } else { sys_active };
                let raw_peak = if is_mic { mic_raw } else { sys_raw };
                let meter_percent = if ch.muted {
                    0
                } else {
                    ((u16::from(raw_peak) * u16::from(ch.volume_percent)) / 100) as u8
                };

                // Convert 0..=100% into approximate OBS-style dB readout.
                let db_text = if ch.muted || ch.volume_percent == 0 {
                    "-inf dB".to_owned()
                } else if ch.volume_percent == 100 {
                    "0.0 dB".to_owned()
                } else {
                    let db = 20.0 * (f32::from(ch.volume_percent) / 100.0).log10();
                    format!("{db:.1} dB")
                };

                let total_w = 240.0_f32;
                let vol_w = (f32::from(ch.volume_percent) / 100.0) * total_w;
                let green_w = ((f32::from(meter_percent.min(70)) / 100.0) * total_w).max(0.0);
                let yellow_w = ((f32::from(meter_percent.saturating_sub(70).min(18)) / 100.0)
                    * total_w)
                    .max(0.0);
                let red_w =
                    ((f32::from(meter_percent.saturating_sub(88)) / 100.0) * total_w).max(0.0);

                div()
                    .flex()
                    .flex_col()
                    .gap(px(4.0))
                    .pb(px(6.0))
                    .border_b_1()
                    .border_color(rgb(theme::BORDER_SUBTLE))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(6.0))
                                    .child(
                                        div()
                                            .text_size(px(12.0))
                                            .text_color(rgb(theme::TEXT_PRIMARY))
                                            .child(ch.name.clone()),
                                    )
                                    .child(
                                        div()
                                            .px(px(5.0))
                                            .py(px(1.0))
                                            .rounded(px(3.0))
                                            .bg(rgb(if is_live {
                                                theme::OBS_BLUE
                                            } else {
                                                theme::BG_BUTTON
                                            }))
                                            .text_size(px(10.0))
                                            .text_color(rgb(theme::TEXT_PRIMARY))
                                            .child(if is_live { "Active" } else { "Global" }),
                                    ),
                            )
                            .child(
                                div()
                                    .text_size(px(11.0))
                                    .text_color(rgb(theme::TEXT_SECONDARY))
                                    .child(db_text),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .child(action_button(
                                ("audio-mute", idx),
                                if ch.muted { "🔇" } else { "🔊" },
                                if ch.muted {
                                    theme::STATUS_MUTED_RED
                                } else {
                                    theme::BG_DOCK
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
                            .child(
                                div()
                                    .relative()
                                    .flex()
                                    .items_center()
                                    .w(px(total_w))
                                    .h(px(6.0))
                                    .rounded(px(3.0))
                                    .bg(rgb(theme::BG_INSET))
                                    .child(div().h_full().w(px(vol_w)).rounded(px(3.0)).bg(rgb(
                                        if ch.muted {
                                            theme::TEXT_MUTED
                                        } else {
                                            theme::OBS_SLIDER_TRACK
                                        },
                                    )))
                                    .child(
                                        div()
                                            .absolute()
                                            .left(px((vol_w - 6.0).clamp(0.0, total_w - 12.0)))
                                            .w(px(12.0))
                                            .h(px(10.0))
                                            .rounded(px(4.0))
                                            .bg(rgb(theme::TEXT_PRIMARY)),
                                    ),
                            )
                            .child(action_button(
                                ("audio-dec", idx),
                                "-",
                                theme::BG_BUTTON,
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
                                "+",
                                theme::BG_BUTTON,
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
                                ("audio-dsp", idx),
                                if ch.filter.enabled { "DSP" } else { "·" },
                                if ch.filter.enabled {
                                    theme::OBS_BLUE_SELECTED
                                } else {
                                    theme::BG_BUTTON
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
                    .child(
                        div()
                            .flex()
                            .w(px(total_w))
                            .h(px(6.0))
                            .ml(px(30.0))
                            .bg(rgb(theme::BG_INSET))
                            .overflow_hidden()
                            .child(div().h_full().w(px(green_w)).bg(rgb(theme::METER_GREEN)))
                            .child(div().h_full().w(px(yellow_w)).bg(rgb(theme::METER_YELLOW)))
                            .child(div().h_full().w(px(red_w)).bg(rgb(theme::METER_RED))),
                    )
                    .child(
                        div()
                            .ml(px(30.0))
                            .text_size(px(9.0))
                            .text_color(rgb(theme::TEXT_MUTED))
                            .child(
                                "-60   -54   -48   -42   -36   -30   -24   -18   -12    -6     0",
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(3.0))
                            .ml(px(30.0))
                            .child(
                                div()
                                    .text_size(px(9.0))
                                    .text_color(rgb(theme::TEXT_MUTED))
                                    .child("EQ dB"),
                            )
                            .child(action_button(
                                ("eq-low-down", idx),
                                &eq_low_label,
                                theme::BG_BUTTON,
                                move |this, cx| {
                                    this.dispatch(
                                        AppCommand::SetAudioFilter {
                                            channel_id: eq_id.clone(),
                                            filter: eq_low_down,
                                        },
                                        "Adjusted low EQ",
                                        cx,
                                    );
                                },
                                cx,
                            ))
                            .child(action_button(
                                ("eq-low-up", idx),
                                "+",
                                theme::BG_BUTTON,
                                move |this, cx| {
                                    this.dispatch(
                                        AppCommand::SetAudioFilter {
                                            channel_id: eq_low_up_id.clone(),
                                            filter: eq_low_up,
                                        },
                                        "Adjusted low EQ",
                                        cx,
                                    );
                                },
                                cx,
                            ))
                            .child(action_button(
                                ("eq-mid-down", idx),
                                &eq_mid_label,
                                theme::BG_BUTTON,
                                move |this, cx| {
                                    this.dispatch(
                                        AppCommand::SetAudioFilter {
                                            channel_id: eq_mid_down_id.clone(),
                                            filter: eq_mid_down,
                                        },
                                        "Adjusted mid EQ",
                                        cx,
                                    );
                                },
                                cx,
                            ))
                            .child(action_button(
                                ("eq-mid-up", idx),
                                "+",
                                theme::BG_BUTTON,
                                move |this, cx| {
                                    this.dispatch(
                                        AppCommand::SetAudioFilter {
                                            channel_id: eq_mid_up_id.clone(),
                                            filter: eq_mid_up,
                                        },
                                        "Adjusted mid EQ",
                                        cx,
                                    );
                                },
                                cx,
                            ))
                            .child(action_button(
                                ("eq-high-down", idx),
                                &eq_high_label,
                                theme::BG_BUTTON,
                                move |this, cx| {
                                    this.dispatch(
                                        AppCommand::SetAudioFilter {
                                            channel_id: eq_high_down_id.clone(),
                                            filter: eq_high_down,
                                        },
                                        "Adjusted high EQ",
                                        cx,
                                    );
                                },
                                cx,
                            ))
                            .child(action_button(
                                ("eq-high-up", idx),
                                "+",
                                theme::BG_BUTTON,
                                move |this, cx| {
                                    this.dispatch(
                                        AppCommand::SetAudioFilter {
                                            channel_id: eq_high_up_id.clone(),
                                            filter: eq_high_up,
                                        },
                                        "Adjusted high EQ",
                                        cx,
                                    );
                                },
                                cx,
                            )),
                    )
            })
            .collect();

        let footer = div()
            .flex()
            .items_center()
            .justify_between()
            .px(px(8.0))
            .py(px(4.0))
            .bg(rgb(theme::BG_DOCK_HEADER))
            .border_t_1()
            .border_color(rgb(theme::BORDER_SUBTLE))
            .child(
                div()
                    .text_size(px(11.0))
                    .text_color(rgb(theme::TEXT_MUTED))
                    .child("0 hidden"),
            )
            .child(
                div()
                    .flex()
                    .gap(px(4.0))
                    .child(action_button(
                        "audio-dev-cycle",
                        &mic_label,
                        theme::BG_BUTTON,
                        |this, cx| this.cycle_mic_device(cx),
                        cx,
                    ))
                    .child(action_button(
                        "audio-mic-toggle",
                        if mic_active { "Mic: ON" } else { "Mic: OFF" },
                        if mic_active {
                            theme::STATUS_LIVE
                        } else {
                            theme::BG_BUTTON
                        },
                        |this, cx| this.toggle_mic_capture(cx),
                        cx,
                    ))
                    .child(action_button(
                        "audio-sys-toggle",
                        if sys_active { "Sys: ON" } else { "Sys: OFF" },
                        if sys_active {
                            theme::STATUS_LIVE
                        } else {
                            theme::BG_BUTTON
                        },
                        |this, cx| this.toggle_system_audio(cx),
                        cx,
                    ))
                    .child(action_button(
                        "audio-ptt-toggle",
                        if self.push_to_talk_enabled {
                            if self.push_to_talk_pressed {
                                "PTT: TALK"
                            } else {
                                "PTT: HOLD SPACE"
                            }
                        } else {
                            "PTT: OFF"
                        },
                        if self.push_to_talk_enabled {
                            theme::OBS_BLUE_SELECTED
                        } else {
                            theme::BG_BUTTON
                        },
                        |this, cx| this.toggle_push_to_talk(cx),
                        cx,
                    )),
            );

        dock_shell(
            "Audio Mixer",
            Some(self.bottom_dock_actions(BottomDock::Audio, cx)),
        )
        .flex_1()
        .h_full()
        .child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .px(px(10.0))
                .py(px(6.0))
                .gap(px(6.0))
                .children(channels),
        )
        .child(footer)
    }

    /// Bottom dock 2: Scene Transitions (OBS style)
    fn render_transitions_dock(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let transition = self.state.scenes.transition.clone();

        dock_shell(
            "Scene Transitions",
            Some(self.bottom_dock_actions(BottomDock::Transitions, cx)),
        )
        .w(px(270.0))
        .h_full()
        .child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .p(px(10.0))
                .gap(px(8.0))
                .child(
                    div()
                        .id("transition-select")
                        .flex()
                        .items_center()
                        .justify_between()
                        .w_full()
                        .px(px(10.0))
                        .py(px(6.0))
                        .rounded(px(4.0))
                        .bg(rgb(theme::BG_BUTTON))
                        .border_1()
                        .border_color(rgb(theme::BORDER_SUBTLE))
                        .cursor_pointer()
                        .on_click(cx.listener(|this, _ev, _w, cx| {
                            let next = SceneTransition {
                                kind: this.state.scenes.transition.kind.next(),
                                duration_ms: this.state.scenes.transition.duration_ms,
                                ..this.state.scenes.transition.clone()
                            };
                            this.dispatch(
                                AppCommand::SetTransition { transition: next },
                                "Updated transition",
                                cx,
                            );
                        }))
                        .child(
                            div()
                                .text_size(px(12.0))
                                .text_color(rgb(theme::TEXT_PRIMARY))
                                .child(transition.kind.label()),
                        )
                        .child(
                            div()
                                .text_size(px(11.0))
                                .text_color(rgb(theme::TEXT_SECONDARY))
                                .child("▾"),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(8.0))
                        .child(
                            div()
                                .text_size(px(12.0))
                                .text_color(rgb(theme::TEXT_SECONDARY))
                                .child("Duration"),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(4.0))
                                .child(
                                    div()
                                        .px(px(10.0))
                                        .py(px(4.0))
                                        .rounded(px(4.0))
                                        .bg(rgb(theme::BG_INSET))
                                        .border_1()
                                        .border_color(rgb(theme::BORDER_SUBTLE))
                                        .text_size(px(12.0))
                                        .text_color(rgb(theme::TEXT_PRIMARY))
                                        .child(format!("{} ms", transition.duration_ms)),
                                )
                                .child(action_button(
                                    "trans-dur-dec",
                                    "∨",
                                    theme::BG_BUTTON,
                                    |this, cx| {
                                        let next = SceneTransition {
                                            kind: this.state.scenes.transition.kind,
                                            duration_ms: this
                                                .state
                                                .scenes
                                                .transition
                                                .duration_ms
                                                .saturating_sub(50)
                                                .max(50),
                                            ..this.state.scenes.transition.clone()
                                        };
                                        this.dispatch(
                                            AppCommand::SetTransition { transition: next },
                                            "Updated transition duration",
                                            cx,
                                        );
                                    },
                                    cx,
                                ))
                                .child(action_button(
                                    "trans-dur-inc",
                                    "∧",
                                    theme::BG_BUTTON,
                                    |this, cx| {
                                        let next = SceneTransition {
                                            kind: this.state.scenes.transition.kind,
                                            duration_ms: (this.state.scenes.transition.duration_ms
                                                + 50)
                                                .min(2000),
                                            ..this.state.scenes.transition.clone()
                                        };
                                        this.dispatch(
                                            AppCommand::SetTransition { transition: next },
                                            "Updated transition duration",
                                            cx,
                                        );
                                    },
                                    cx,
                                )),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(5.0))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .justify_between()
                                .child(
                                    div()
                                        .text_size(px(12.0))
                                        .text_color(rgb(theme::TEXT_SECONDARY))
                                        .child("T-Bar"),
                                )
                                .child(
                                    div()
                                        .text_size(px(11.0))
                                        .text_color(rgb(theme::TEXT_PRIMARY))
                                        .child(format!(
                                            "{}%",
                                            (self.transition_manual_progress.unwrap_or(0.0) * 100.0)
                                                .round()
                                                as u32
                                        )),
                                ),
                        )
                        .child(
                            div()
                                .h(px(8.0))
                                .w_full()
                                .rounded(px(4.0))
                                .bg(rgb(theme::BG_INSET))
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(|this, event: &MouseDownEvent, _window, cx| {
                                        let progress =
                                            this.transition_manual_progress.unwrap_or(0.0);
                                        this.tbar_drag =
                                            Some((f32::from(event.position.x), progress));
                                        cx.notify();
                                    }),
                                )
                                .child(
                                    div()
                                        .h(px(8.0))
                                        .w(px(
                                            250.0 * self.transition_manual_progress.unwrap_or(0.0)
                                        ))
                                        .rounded(px(4.0))
                                        .bg(rgb(theme::OBS_BLUE_SELECTED)),
                                ),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .justify_between()
                                .gap(px(4.0))
                                .child(action_button(
                                    "tbar-arm",
                                    "Arm Next",
                                    theme::BG_BUTTON,
                                    |this, cx| this.arm_transition_fader(cx),
                                    cx,
                                ))
                                .child(action_button(
                                    "tbar-back",
                                    "−",
                                    theme::BG_BUTTON,
                                    |this, cx| this.adjust_transition_fader(-0.1, cx),
                                    cx,
                                ))
                                .child(action_button(
                                    "tbar-forward",
                                    "+",
                                    theme::BG_BUTTON,
                                    |this, cx| this.adjust_transition_fader(0.1, cx),
                                    cx,
                                ))
                                .child(action_button(
                                    "tbar-take",
                                    "Take",
                                    theme::OBS_BLUE_SELECTED,
                                    |this, cx| this.take_transition_fader(cx),
                                    cx,
                                )),
                        ),
                )
                .child(action_button(
                    "trans-scene-override",
                    &match self
                        .state
                        .scenes
                        .active_scene()
                        .and_then(|s| s.transition_override.clone())
                    {
                        Some(ov) => format!("Scene Override: {}", ov.kind.label()),
                        None => "Scene Override: Global".to_owned(),
                    },
                    if self
                        .state
                        .scenes
                        .active_scene()
                        .and_then(|s| s.transition_override.clone())
                        .is_some()
                    {
                        theme::OBS_BLUE_SELECTED
                    } else {
                        theme::BG_BUTTON
                    },
                    |this, cx| {
                        if let Some(scene) = this.state.scenes.active_scene() {
                            let scene_id = scene.id.clone();
                            let next_ov = match scene.transition_override.clone() {
                                None => Some(this.state.scenes.transition.clone()),
                                Some(ov) => {
                                    let next_kind = ov.kind.next();
                                    if next_kind == rustyobs_core::TransitionKind::Cut {
                                        None
                                    } else {
                                        Some(SceneTransition {
                                            kind: next_kind,
                                            duration_ms: ov.duration_ms,
                                            ..ov
                                        })
                                    }
                                }
                            };
                            this.dispatch(
                                AppCommand::SetSceneTransitionOverride {
                                    scene_id,
                                    transition: next_ov,
                                },
                                "Updated scene transition override",
                                cx,
                            );
                        }
                    },
                    cx,
                )),
        )
    }

    fn toggle_scene_color_filter(&mut self, cx: &mut Context<Self>) {
        if let Some(scene_id) = self.state.scenes.active_scene_id().cloned() {
            let enabled = self
                .state
                .scenes
                .active_scene()
                .is_some_and(|scene| scene.filters.iter().any(|filter| filter.enabled));
            let filters = if enabled {
                Vec::new()
            } else {
                vec![VideoFilterConfig {
                    enabled: true,
                    brightness: 0.04,
                    contrast: 1.08,
                    ..VideoFilterConfig::default()
                }]
            };
            self.dispatch(
                AppCommand::SetSceneFilters { scene_id, filters },
                if enabled {
                    "Disabled scene filter"
                } else {
                    "Enabled scene filter"
                },
                cx,
            );
        }
    }

    /// Bottom dock 3: Controls (OBS style 5 stacked rows matching ss/)
    fn render_controls_dock(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let is_recording = matches!(
            self.state.recording_state,
            RecordingState::Recording | RecordingState::Paused
        );
        let is_paused = self.state.recording_state == RecordingState::Paused;
        let is_streaming = self.state.streaming_state == StreamingState::Live;
        let vcam_active = self.vcam_sink.state() == VirtualCameraState::Active;

        dock_shell(
            "Controls",
            Some(self.bottom_dock_actions(BottomDock::Controls, cx)),
        )
        .w(px(230.0))
        .h_full()
        .child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .p(px(8.0))
                .gap(px(6.0))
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
                        .items_center()
                        .gap(px(4.0))
                        .child(div().flex_1().child(control_button(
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
                        )))
                        .when(is_recording, |el| {
                            el.child(action_button(
                                "ctrl-record-pause",
                                if is_paused { "▶" } else { "⏸" },
                                if is_paused {
                                    theme::OBS_BLUE_SELECTED
                                } else {
                                    theme::BG_BUTTON
                                },
                                |this, cx| this.toggle_recording_pause(cx),
                                cx,
                            ))
                        }),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(4.0))
                        .child(div().flex_1().child(control_button(
                            "ctrl-vcam",
                            if vcam_active {
                                "Stop Virtual Camera"
                            } else {
                                "Start Virtual Camera"
                            },
                            vcam_active,
                            theme::OBS_BLUE,
                            |this, cx| this.toggle_virtual_camera(cx),
                            cx,
                        )))
                        .child(action_button(
                            "ctrl-vcam-settings",
                            "⚙",
                            theme::BG_BUTTON,
                            |this, cx| {
                                this.settings_page = SettingsPage::Output;
                                this.show_settings_dialog = true;
                                cx.notify();
                            },
                            cx,
                        )),
                )
                .child(control_button(
                    "ctrl-studio-mode",
                    "Studio Mode",
                    self.studio_mode,
                    theme::OBS_BLUE_SELECTED,
                    |this, cx| {
                        this.studio_mode = !this.studio_mode;
                        cx.notify();
                    },
                    cx,
                ))
                .child(control_button(
                    "ctrl-settings",
                    "Settings",
                    self.show_settings_dialog,
                    theme::OBS_BLUE_SELECTED,
                    |this, cx| {
                        this.show_settings_dialog = !this.show_settings_dialog;
                        cx.notify();
                    },
                    cx,
                )),
        )
    }

    /// OBS bottom status bar
    fn render_status_bar(&self) -> impl IntoElement {
        let rec_secs = self.recording_started_at.map_or(0, |t| {
            let active_elapsed = if let Some(paused_at) = self.recording_paused_at {
                paused_at.saturating_duration_since(t)
            } else {
                t.elapsed()
            };
            active_elapsed
                .saturating_sub(self.recording_paused_accumulated)
                .as_secs()
        });
        let rec_time = format_hms(rec_secs);

        let (live_secs, live_active) = if let Some(ref streamer) = self.streamer {
            let stats = streamer.stats();
            (stats.uptime_ms / 1000, stats.connected)
        } else {
            (0, false)
        };
        let live_time = format_hms(live_secs);
        let (codec_name, _) = self
            .available_encoders
            .resolve_codec(self.state.config.encoder, false);

        div()
            .flex()
            .items_center()
            .justify_between()
            .w_full()
            .px(px(12.0))
            .py(px(4.0))
            .bg(rgb(theme::BG_DOCK))
            .border_t_1()
            .border_color(rgb(theme::BORDER_SUBTLE))
            .text_size(px(11.0))
            .child(
                div().flex().items_center().gap(px(10.0)).child(
                    div()
                        .text_color(rgb(theme::TEXT_MUTED))
                        .child(self.status_message.clone()),
                ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(14.0))
                    .child(
                        div()
                            .text_color(rgb(if live_active {
                                theme::STATUS_LIVE
                            } else {
                                theme::TEXT_SECONDARY
                            }))
                            .child(format!("LIVE: {live_time}")),
                    )
                    .child(
                        div()
                            .text_color(rgb(
                                if self.state.recording_state == RecordingState::Recording {
                                    theme::STATUS_RECORDING
                                } else if self.state.recording_state == RecordingState::Paused {
                                    theme::METER_YELLOW
                                } else {
                                    theme::TEXT_SECONDARY
                                },
                            ))
                            .child(if self.state.recording_state == RecordingState::Paused {
                                format!("REC (PAUSED): {rec_time}")
                            } else {
                                format!("REC: {rec_time}")
                            }),
                    )
                    .child(div().text_color(rgb(theme::TEXT_SECONDARY)).child(format!(
                        "{codec_name} · {}",
                        platform::active_platform_name()
                    )))
                    .child(div().text_color(rgb(theme::TEXT_PRIMARY)).child(format!(
                        "{:.2} / {} FPS",
                        self.state.config.fps as f32, self.state.config.fps
                    ))),
            )
    }
}

fn snap_transform_axis(position: f32, size: f32, targets: &[(f32, f32)]) -> (f32, Option<f32>) {
    let anchors = [position, position + size * 0.5, position + size];
    let mut closest: Option<(f32, f32)> = None;
    for anchor in anchors {
        for &(target, guide) in targets {
            let correction = target - anchor;
            if correction.abs() <= 0.012
                && closest.is_none_or(|(best, _)| correction.abs() < best.abs())
            {
                closest = Some((correction, guide));
            }
        }
    }
    closest.map_or((0.0, None), |(correction, guide)| (correction, Some(guide)))
}

fn load_render_image(path: &std::path::Path) -> Option<Arc<RenderImage>> {
    let rgba = image::open(path).ok()?.into_rgba8();
    Some(Arc::new(RenderImage::new(smallvec![image::Frame::new(
        rgba
    )])))
}

struct MultiviewView {
    feed: Arc<Mutex<Vec<MultiviewTile>>>,
    polling: bool,
}

impl MultiviewView {
    fn new(feed: Arc<Mutex<Vec<MultiviewTile>>>) -> Self {
        Self {
            feed,
            polling: false,
        }
    }
}

impl gpui::Render for MultiviewView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !self.polling {
            self.polling = true;
            cx.spawn(async move |this, cx| {
                loop {
                    cx.background_executor()
                        .timer(Duration::from_millis(500))
                        .await;
                    if this.update(cx, |_, cx| cx.notify()).is_err() {
                        break;
                    }
                }
            })
            .detach();
        }

        let tiles = self
            .feed
            .lock()
            .map(|tiles| tiles.clone())
            .unwrap_or_default();
        let is_empty = tiles.is_empty();
        let cards = tiles.into_iter().map(|tile| {
            div()
                .flex()
                .flex_col()
                .w(px(340.0))
                .p(px(6.0))
                .gap(px(4.0))
                .bg(rgb(theme::BG_DOCK))
                .border_2()
                .border_color(rgb(if tile.active {
                    theme::STATUS_LIVE
                } else {
                    theme::BORDER_SUBTLE
                }))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .text_size(px(12.0))
                        .text_color(rgb(theme::TEXT_PRIMARY))
                        .child(tile.name)
                        .child(if tile.active { "PROGRAM" } else { "" }),
                )
                .child(
                    img(tile.image)
                        .w_full()
                        .h(px(180.0))
                        .object_fit(ObjectFit::Contain),
                )
        });

        div()
            .size_full()
            .p(px(12.0))
            .gap(px(8.0))
            .flex()
            .flex_wrap()
            .bg(rgb(theme::BG_APP))
            .children(cards)
            .when(is_empty, |el| {
                el.child(
                    div()
                        .text_size(px(14.0))
                        .text_color(rgb(theme::TEXT_MUTED))
                        .child("Start capture to populate scene previews."),
                )
            })
    }
}

struct ProjectorView {
    feed: Arc<Mutex<Option<Arc<RenderImage>>>>,
    polling: bool,
}

impl ProjectorView {
    fn new(feed: Arc<Mutex<Option<Arc<RenderImage>>>>) -> Self {
        Self {
            feed,
            polling: false,
        }
    }
}

impl gpui::Render for ProjectorView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !self.polling {
            self.polling = true;
            cx.spawn(async move |this, cx| {
                loop {
                    cx.background_executor()
                        .timer(Duration::from_millis(33))
                        .await;
                    if this.update(cx, |_, cx| cx.notify()).is_err() {
                        break;
                    }
                }
            })
            .detach();
        }

        let image = self.feed.lock().ok().and_then(|feed| feed.clone());
        div()
            .size_full()
            .bg(rgb(theme::BG_PREVIEW_CANVAS))
            .child(if let Some(image) = image {
                img(image)
                    .size_full()
                    .object_fit(ObjectFit::Contain)
                    .into_any_element()
            } else {
                div()
                    .flex()
                    .size_full()
                    .justify_center()
                    .items_center()
                    .text_size(px(16.0))
                    .text_color(rgb(theme::TEXT_MUTED))
                    .child("Waiting for preview frames")
                    .into_any_element()
            })
    }
}

fn format_hms(total_secs: u64) -> String {
    let hrs = total_secs / 3600;
    let mins = (total_secs % 3600) / 60;
    let secs = total_secs % 60;
    format!("{hrs:02}:{mins:02}:{secs:02}")
}

fn format_bytes(bytes: u64) -> String {
    const GIB: u64 = 1024 * 1024 * 1024;
    const MIB: u64 = 1024 * 1024;
    if bytes >= GIB {
        format!("{:.1} GiB", bytes as f64 / GIB as f64)
    } else {
        format!("{:.0} MiB", bytes as f64 / MIB as f64)
    }
}

impl gpui::Render for StudioView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut right_col = div()
            .flex()
            .flex_col()
            .flex_1()
            .h_full()
            .child(self.render_preview_stage(window, cx))
            .child(self.render_context_bar(cx));

        if self.show_properties {
            right_col = right_col.child(self.render_properties_drawer(cx));
        }
        if self.show_settings {
            right_col = right_col.child(self.render_targets_drawer(cx));
        }

        let bottom_docks = self
            .bottom_dock_order
            .iter()
            .map(|dock| match dock {
                BottomDock::Audio => self.render_audio_mixer_dock(cx).into_any_element(),
                BottomDock::Transitions => self.render_transitions_dock(cx).into_any_element(),
                BottomDock::Controls => self.render_controls_dock(cx).into_any_element(),
            })
            .collect::<Vec<_>>();

        let right_col = right_col.child(
            div()
                .flex()
                .w_full()
                .h(px(236.0))
                .p(px(6.0))
                .gap(px(6.0))
                .bg(rgb(theme::BG_APP))
                .children(bottom_docks),
        );

        let left_sidebar = div()
            .flex()
            .flex_col()
            .w(px(250.0))
            .h_full()
            .p(px(6.0))
            .pr(px(0.0))
            .gap(px(6.0))
            .bg(rgb(theme::BG_APP))
            .child(self.render_scenes_dock(cx))
            .child(self.render_sources_dock(cx));

        let mut root = div()
            .id("studio-root")
            .relative()
            .flex()
            .flex_col()
            .size_full()
            .bg(rgb(self.theme_variant.bg_app()))
            .text_color(rgb(theme::TEXT_PRIMARY))
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, _window, cx| {
                this.handle_key_down(event, cx);
            }))
            .on_key_up(cx.listener(|this, event: &KeyUpEvent, _window, cx| {
                this.handle_key_up(event, cx);
            }))
            .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _window, cx| {
                this.update_transition_fader_drag(f32::from(event.position.x), cx);
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _event, _window, cx| {
                    if this.tbar_drag.take().is_some() {
                        cx.notify();
                    }
                }),
            )
            .child(
                div()
                    .flex()
                    .flex_1()
                    .w_full()
                    .min_h(px(0.0))
                    .child(left_sidebar)
                    .child(right_col),
            )
            .child(self.render_status_bar());

        if let Some(ref toast) = self.toast {
            let accent = if toast.is_error {
                theme::STATUS_RECORDING
            } else {
                theme::OBS_BLUE_SELECTED
            };
            root = root.child(
                div()
                    .id("toast-notification")
                    .absolute()
                    .bottom(px(34.0))
                    .right(px(14.0))
                    .max_w(px(460.0))
                    .px(px(12.0))
                    .py(px(8.0))
                    .rounded(px(6.0))
                    .bg(rgb(theme::BG_DOCK))
                    .border_1()
                    .border_color(rgb(accent))
                    .flex()
                    .items_start()
                    .justify_between()
                    .gap(px(10.0))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(2.0))
                            .child(
                                div()
                                    .text_size(px(12.0))
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(rgb(theme::TEXT_PRIMARY))
                                    .child(toast.title.clone()),
                            )
                            .child(
                                div()
                                    .text_size(px(11.0))
                                    .text_color(rgb(theme::TEXT_MUTED))
                                    .child(toast.detail.clone()),
                            ),
                    )
                    .child(action_button(
                        "toast-dismiss",
                        "✕",
                        theme::BG_DOCK,
                        |this, cx| {
                            this.toast = None;
                            cx.notify();
                        },
                        cx,
                    )),
            );
        }

        if self.show_stats {
            let capture = self.capture_backend.metrics();
            let stream = self.streamer.as_ref().map(|streamer| streamer.stats());
            let recording_secs = self
                .recording_started_at
                .map_or(0, |started| started.elapsed().as_secs());
            root = root.child(
                div()
                    .absolute()
                    .top(px(42.0))
                    .right(px(16.0))
                    .w(px(290.0))
                    .p(px(12.0))
                    .rounded(px(6.0))
                    .bg(rgb(theme::BG_DOCK))
                    .border_1()
                    .border_color(rgb(theme::BORDER_ACTIVE))
                    .flex()
                    .flex_col()
                    .gap(px(5.0))
                    .child(div().text_size(px(14.0)).child("Performance Stats"))
                    .child(div().text_size(px(11.0)).child(format!(
                        "Capture: {} frames · {} dropped · {}x{}",
                        capture.frames_received,
                        capture.frames_dropped,
                        capture.last_width,
                        capture.last_height
                    )))
                    .child(div().text_size(px(11.0)).child(format!(
                        "Recording: {} · {}s",
                        if self.state.recording_state == RecordingState::Recording {
                            "active"
                        } else {
                            "idle"
                        },
                        recording_secs
                    )))
                    .child(
                        div()
                            .text_size(px(11.0))
                            .child(format!("CPU: {:.0}%", self.system_metrics.cpu_percent)),
                    )
                    .child(div().text_size(px(11.0)).child(format!(
                        "Memory: {} / {}",
                        format_bytes(self.system_metrics.memory_used_bytes),
                        format_bytes(self.system_metrics.memory_total_bytes)
                    )))
                    .child(div().text_size(px(11.0)).child(format!(
                        "Recording volume free: {} / {}",
                        format_bytes(self.system_metrics.disk_available_bytes),
                        format_bytes(self.system_metrics.disk_total_bytes)
                    )))
                    .child(div().text_size(px(11.0)).child(match stream {
                        Some(stats) => format!(
                            "Stream: {} sent · {} dropped · {} ms",
                            stats.frames_sent, stats.frames_dropped, stats.uptime_ms
                        ),
                        None => "Stream: idle".to_owned(),
                    }))
                    .child(action_button(
                        "stats-close",
                        "Close",
                        theme::BG_BUTTON,
                        |this, cx| {
                            this.show_stats = false;
                            cx.notify();
                        },
                        cx,
                    )),
            );
        }

        if self.show_add_source_menu {
            root = root.child(self.render_add_source_menu(cx));
        }

        if self.show_settings_dialog {
            let resolution = format!(
                "{} × {}",
                self.state.config.canvas_width, self.state.config.canvas_height
            );
            let fps = self.state.config.fps;
            root = root.child(
                div()
                    .absolute()
                    .inset_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .bg(rgb(0x09090b))
                    .child(
                        div()
                            .w(px(720.0))
                            .h(px(500.0))
                            .rounded(px(5.0))
                            .bg(rgb(theme::BG_DOCK))
                            .border_1()
                            .border_color(rgb(theme::BORDER_SUBTLE))
                            .flex()
                            .flex_col()
                            .overflow_hidden()
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .h(px(38.0))
                                    .px(px(14.0))
                                    .bg(rgb(theme::BG_DOCK_HEADER))
                                    .border_b_1()
                                    .border_color(rgb(theme::BORDER_SUBTLE))
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap(px(9.0))
                                            .child(
                                                div()
                                                    .w(px(9.0))
                                                    .h(px(9.0))
                                                    .rounded(px(5.0))
                                                    .bg(rgb(theme::OBS_BLUE)),
                                            )
                                            .child(
                                                div()
                                                    .text_size(px(13.0))
                                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                                    .child("Settings"),
                                            ),
                                    )
                                    .child(action_button(
                                        "settings-window-close",
                                        "✕",
                                        theme::BG_DOCK_HEADER,
                                        |this, cx| {
                                            this.show_settings_dialog = false;
                                            cx.notify();
                                        },
                                        cx,
                                    )),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_1()
                                    .min_h(px(360.0))
                                    .child(
                                        div()
                                            .flex()
                                            .flex_col()
                                            .w(px(185.0))
                                            .p(px(10.0))
                                            .gap(px(4.0))
                                            .bg(rgb(theme::BG_INSET))
                                            .border_r_1()
                                            .border_color(rgb(theme::BORDER_SUBTLE))
                                            .children([
                                                (SettingsPage::General, "⚙  General"),
                                                (SettingsPage::Appearance, "🎨  Appearance"),
                                                (SettingsPage::Stream, "📡  Stream"),
                                                (SettingsPage::Output, "🎬  Output"),
                                                (SettingsPage::Audio, "🔊  Audio"),
                                                (SettingsPage::Video, "🖥  Video"),
                                                (SettingsPage::Hotkeys, "⌨  Hotkeys"),
                                                (SettingsPage::Accessibility, "♿  Accessibility"),
                                                (SettingsPage::Advanced, "🔧  Advanced"),
                                            ]
                                            .into_iter()
                                            .map(|(page, label)| {
                                                let active = self.settings_page == page;
                                                action_button(
                                                    format!("settings-nav-{label}"),
                                                    label,
                                                    if active {
                                                        theme::OBS_BLUE_SELECTED
                                                    } else {
                                                        theme::BG_INSET
                                                    },
                                                    move |this, cx| {
                                                        this.settings_page = page;
                                                        cx.notify();
                                                    },
                                                    cx,
                                                )
                                                .into_any_element()
                                            })),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .flex_1()
                                            .flex_col()
                                            .p(px(16.0))
                                            .gap(px(12.0))
                                            .when(self.settings_page == SettingsPage::General, |el| {
                                                el.child(
                                                    div()
                                                        .p(px(12.0))
                                                        .rounded(px(6.0))
                                                        .bg(rgb(theme::BG_DOCK_HEADER))
                                                        .border_1()
                                                        .border_color(rgb(theme::BORDER_SUBTLE))
                                                        .flex()
                                                        .flex_col()
                                                        .gap(px(6.0))
                                                        .child(div().text_size(px(12.0)).font_weight(gpui::FontWeight::SEMIBOLD).child("General"))
                                                        .child(div().text_size(px(11.0)).text_color(rgb(theme::TEXT_SECONDARY)).child("Language: English (UK)"))
                                                        .child(action_button(
                                                            "settings-general-stats",
                                                            if self.show_stats { "✓ Open stats dialogue on startup" } else { "☐ Open stats dialogue on startup" },
                                                            theme::BG_BUTTON,
                                                            |this, cx| {
                                                                this.show_stats = !this.show_stats;
                                                                if this.show_stats {
                                                                    this.spawn_system_stats_loop(cx);
                                                                }
                                                                cx.notify();
                                                            },
                                                            cx,
                                                        )),
                                                )
                                                .child(
                                                    div()
                                                        .p(px(12.0))
                                                        .rounded(px(6.0))
                                                        .bg(rgb(theme::BG_DOCK_HEADER))
                                                        .border_1()
                                                        .border_color(rgb(theme::BORDER_SUBTLE))
                                                        .flex()
                                                        .flex_col()
                                                        .gap(px(6.0))
                                                        .child(div().text_size(px(12.0)).font_weight(gpui::FontWeight::SEMIBOLD).child("Output & Windows"))
                                                        .child(div().flex().gap(px(6.0))
                                                            .child(action_button("settings-projector", "Open Projector", theme::BG_BUTTON, |this, cx| this.open_projector(cx), cx))
                                                            .child(action_button("settings-multiview", "Open Multiview", theme::BG_BUTTON, |this, cx| this.open_multiview(cx), cx))
                                                        ),
                                                )
                                                .child(
                                                    div()
                                                        .p(px(12.0))
                                                        .rounded(px(6.0))
                                                        .bg(rgb(theme::BG_DOCK_HEADER))
                                                        .border_1()
                                                        .border_color(rgb(theme::BORDER_SUBTLE))
                                                        .flex()
                                                        .flex_col()
                                                        .gap(px(6.0))
                                                        .child(div().text_size(px(12.0)).font_weight(gpui::FontWeight::SEMIBOLD).child("Source Alignment Snapping"))
                                                        .child(div().text_size(px(11.0)).text_color(rgb(theme::TEXT_SECONDARY)).child("✓ Enable · Snap Sensitivity: 10.0 · ✓ Snap Sources to edge of screen")),
                                                )
                                            })
                                            .when(self.settings_page == SettingsPage::Appearance, |el| {
                                                el.child(div().text_size(px(12.0)).font_weight(gpui::FontWeight::SEMIBOLD).child("Theme"))
                                                    .child(action_button(
                                                        "settings-theme",
                                                        &format!("Theme: {}", self.theme_variant.label()),
                                                        theme::BG_BUTTON,
                                                        |this, cx| {
                                                            this.theme_variant = this.theme_variant.next();
                                                            cx.notify();
                                                        },
                                                        cx,
                                                    ))
                                                    .child(div().text_size(px(11.0)).text_color(rgb(theme::TEXT_MUTED)).child("Theme changes apply immediately."))
                                            })
                                            .when(self.settings_page == SettingsPage::Stream, |el| {
                                                el.child(div().text_size(px(12.0)).font_weight(gpui::FontWeight::SEMIBOLD).child("Stream"))
                                                    .child(div().text_size(px(11.0)).text_color(rgb(theme::TEXT_SECONDARY)).child(format!("RTMP Target Bitrate: {} kbps", self.stream_config.bitrate_kbps)))
                                                    .child(action_button(
                                                        "settings-stream-bitrate",
                                                        "Cycle Stream Bitrate",
                                                        theme::BG_BUTTON,
                                                        |this, cx| {
                                                            this.stream_config.bitrate_kbps = if this.stream_config.bitrate_kbps >= 9_000 { 2_500 } else { this.stream_config.bitrate_kbps + 1_500 };
                                                            cx.notify();
                                                        },
                                                        cx,
                                                    ))
                                            })
                                            .when(self.settings_page == SettingsPage::Hotkeys, |el| {
                                                el.child(div().text_size(px(12.0)).font_weight(gpui::FontWeight::SEMIBOLD).child("Hotkeys"))
                                                    .child(div().text_size(px(11.0)).text_color(rgb(theme::TEXT_SECONDARY)).child("Cmd/Ctrl+R: Start/Stop Recording"))
                                                    .child(div().text_size(px(11.0)).text_color(rgb(theme::TEXT_SECONDARY)).child("Cmd/Ctrl+L: Start/Stop Streaming"))
                                                    .child(div().text_size(px(11.0)).text_color(rgb(theme::TEXT_SECONDARY)).child("Cmd/Ctrl+B: Save Replay Buffer"))
                                            })
                                            .when(self.settings_page == SettingsPage::Accessibility, |el| {
                                                el.child(div().text_size(px(12.0)).font_weight(gpui::FontWeight::SEMIBOLD).child("Accessibility"))
                                                    .child(div().text_size(px(11.0)).text_color(rgb(theme::TEXT_SECONDARY)).child("Status indicators and keyboard navigation are enabled."))
                                            })
                            .when(self.settings_page == SettingsPage::Video, |el| {
                                el.child(
                                    div()
                                        .text_size(px(12.0))
                                        .child(format!("Base canvas: {resolution}")),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .gap(px(6.0))
                                        .child(action_button(
                                            "settings-720p",
                                            "1280 × 720",
                                            theme::BG_BUTTON,
                                            |this, cx| {
                                                this.state.config.canvas_width = 1280;
                                                this.state.config.canvas_height = 720;
                                                this.persist_workspace();
                                                cx.notify();
                                            },
                                            cx,
                                        ))
                                        .child(action_button(
                                            "settings-1080p",
                                            "1920 × 1080",
                                            theme::BG_BUTTON,
                                            |this, cx| {
                                                this.state.config.canvas_width = 1920;
                                                this.state.config.canvas_height = 1080;
                                                this.persist_workspace();
                                                cx.notify();
                                            },
                                            cx,
                                        ))
                                        .child(action_button(
                                            "settings-1440p",
                                            "2560 × 1440",
                                            theme::BG_BUTTON,
                                            |this, cx| {
                                                this.state.config.canvas_width = 2560;
                                                this.state.config.canvas_height = 1440;
                                                this.persist_workspace();
                                                cx.notify();
                                            },
                                            cx,
                                        )),
                                )
                                .child(
                                    div()
                                        .text_size(px(12.0))
                                        .child(format!("Frame rate: {fps} fps")),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .gap(px(6.0))
                                        .child(action_button(
                                            "settings-fps-down",
                                            "−",
                                            theme::BG_BUTTON,
                                            |this, cx| {
                                                this.state.config.fps =
                                                    this.state.config.fps.saturating_sub(1).max(1);
                                                this.persist_workspace();
                                                cx.notify();
                                            },
                                            cx,
                                        ))
                                        .child(action_button(
                                            "settings-fps-up",
                                            "+",
                                            theme::BG_BUTTON,
                                            |this, cx| {
                                                this.state.config.fps =
                                                    (this.state.config.fps + 1).min(240);
                                                this.persist_workspace();
                                                cx.notify();
                                            },
                                            cx,
                                        )),
                                )
                                .child(action_button(
                                    "settings-cursor",
                                    if self.state.config.show_cursor {
                                        "Cursor: shown"
                                    } else {
                                        "Cursor: hidden"
                                    },
                                    theme::BG_BUTTON,
                                    |this, cx| {
                                        this.state.config.show_cursor =
                                            !this.state.config.show_cursor;
                                        this.persist_workspace();
                                        cx.notify();
                                    },
                                    cx,
                                ))
                            })
                            .when(self.settings_page == SettingsPage::Audio, |el| {
                                el.child(
                                    div().text_size(px(12.0)).child("Audio devices and capture"),
                                )
                                .child(action_button(
                                    "settings-audio-cycle-mic",
                                    &format!(
                                        "Microphone: {}",
                                        self.audio_devices
                                            .get(self.selected_mic_idx)
                                            .map_or("Unavailable", |device| device.name.as_str())
                                    ),
                                    theme::BG_BUTTON,
                                    |this, cx| this.cycle_mic_device(cx),
                                    cx,
                                ))
                                .child(action_button(
                                    "settings-audio-ptt",
                                    if self.push_to_talk_enabled {
                                        "Push-to-talk: Space"
                                    } else {
                                        "Push-to-talk: disabled"
                                    },
                                    theme::BG_BUTTON,
                                    |this, cx| this.toggle_push_to_talk(cx),
                                    cx,
                                ))
                                .child(
                                    div().text_size(px(11.0)).child(
                                        "Hold Space while the studio window is focused to talk.",
                                    ),
                                )
                            })
                            .when(self.settings_page == SettingsPage::Output, |el| {
                                el.child(div().text_size(px(12.0)).child("Recording output"))
                                    .child(action_button(
                                        "settings-output-container",
                                        &format!(
                                            "Container: {}",
                                            self.state.config.container.extension().to_uppercase()
                                        ),
                                        theme::BG_BUTTON,
                                        |this, cx| this.toggle_container(cx),
                                        cx,
                                    ))
                                    .child(action_button(
                                        "settings-output-directory",
                                        &format!(
                                            "Folder: {}",
                                            self.state.config.recording_dir.display()
                                        ),
                                        theme::BG_BUTTON,
                                        |_this, cx| {
                                            let receiver = cx.prompt_for_paths(PathPromptOptions {
                                                files: false,
                                                directories: true,
                                                multiple: false,
                                                prompt: Some("Select recording folder".into()),
                                            });
                                            cx.spawn(async move |this, cx| {
                                                if let Ok(Ok(Some(paths))) = receiver.await {
                                                    let _ = this.update(cx, |view, cx| {
                                                        if let Some(path) = paths.first() {
                                                            view.state.config.recording_dir =
                                                                path.clone();
                                                            view.persist_workspace();
                                                            view.status_message = format!(
                                                                "Recording folder: {}",
                                                                path.display()
                                                            );
                                                            cx.notify();
                                                        }
                                                    });
                                                }
                                            })
                                            .detach();
                                        },
                                        cx,
                                    ))
                            })
                            .when(self.settings_page == SettingsPage::Advanced, |el| {
                                el.child(
                                    div().text_size(px(12.0)).child("Encoder and replay buffer"),
                                )
                                .child(action_button(
                                    "settings-advanced-encoder",
                                    &format!("Encoder: {}", self.state.config.encoder.label()),
                                    theme::BG_BUTTON,
                                    |this, cx| this.cycle_encoder_profile(cx),
                                    cx,
                                ))
                                .child(action_button(
                                    "settings-replay-duration",
                                    &format!(
                                        "Replay buffer: {} seconds",
                                        self.state.config.replay_buffer_seconds
                                    ),
                                    theme::BG_BUTTON,
                                    |this, cx| {
                                        this.state.config.replay_buffer_seconds =
                                            if this.state.config.replay_buffer_seconds >= 60 {
                                                15
                                            } else {
                                                this.state.config.replay_buffer_seconds + 15
                                            };
                                        this.replay_buffer = ReplayBuffer::new(
                                            this.state.config.replay_buffer_seconds,
                                        );
                                        this.persist_workspace();
                                        cx.notify();
                                    },
                                    cx,
                                ))
                                .child(
                                        div()
                                            .text_size(px(11.0))
                                            .child("Replay duration cycles from 15 to 60 seconds."),
                                    )
                                }),
                                ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .px(px(14.0))
                                    .py(px(10.0))
                                    .border_t_1()
                                    .border_color(rgb(theme::BORDER_SUBTLE))
                                    .child(action_button(
                                        "settings-apply",
                                        "Apply",
                                        theme::BG_BUTTON,
                                        |this, cx| {
                                            this.persist_workspace();
                                            this.status_message = "Settings applied".to_owned();
                                            cx.notify();
                                        },
                                        cx,
                                    ))
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap(px(6.0))
                                            .child(action_button(
                                                "settings-cancel",
                                                "Cancel",
                                                theme::BG_BUTTON,
                                                |this, cx| {
                                                    this.show_settings_dialog = false;
                                                    cx.notify();
                                                },
                                                cx,
                                            ))
                                            .child(action_button(
                                                "settings-ok",
                                                "OK",
                                                theme::OBS_BLUE_SELECTED,
                                                |this, cx| {
                                                    this.persist_workspace();
                                                    this.show_settings_dialog = false;
                                                    cx.notify();
                                                },
                                                cx,
                                            )),
                                    ),
                            ),
                    ),
            );
        }

        if self.show_filters_dialog {
            let target_name = self
                .state
                .scenes
                .active_scene()
                .map_or("Scene".to_owned(), |s| s.name.clone());
            let active_filters = self
                .state
                .scenes
                .active_scene()
                .map(|s| s.filters.clone())
                .unwrap_or_default();

            root = root.child(
                div()
                    .id("filters-modal-backdrop")
                    .absolute()
                    .inset_0()
                    .bg(gpui::rgba(0x00000099))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(
                        div()
                            .id("filters-modal-card")
                            .w(px(740.0))
                            .rounded(px(8.0))
                            .bg(rgb(theme::BG_DOCK))
                            .border_1()
                            .border_color(rgb(theme::BORDER_SUBTLE))
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .px(px(14.0))
                                    .py(px(10.0))
                                    .bg(rgb(theme::BG_DOCK_HEADER))
                                    .border_b_1()
                                    .border_color(rgb(theme::BORDER_SUBTLE))
                                    .child(
                                        div()
                                            .text_size(px(13.0))
                                            .font_weight(gpui::FontWeight::SEMIBOLD)
                                            .child(format!("Filters for '{target_name}'")),
                                    )
                                    .child(action_button(
                                        "filters-window-close",
                                        "✕",
                                        theme::BG_DOCK_HEADER,
                                        |this, cx| {
                                            this.show_filters_dialog = false;
                                            this.filters_menu_open = false;
                                            cx.notify();
                                        },
                                        cx,
                                    )),
                            )
                            .child(
                                div()
                                    .flex()
                                    .h(px(360.0))
                                    .child(
                                        div()
                                            .relative()
                                            .flex()
                                            .flex_col()
                                            .w(px(230.0))
                                            .p(px(10.0))
                                            .gap(px(6.0))
                                            .border_r_1()
                                            .border_color(rgb(theme::BORDER_SUBTLE))
                                            .child(div().text_size(px(12.0)).font_weight(gpui::FontWeight::SEMIBOLD).child("Effect Filters"))
                                            .child(
                                                div()
                                                    .flex_1()
                                                    .rounded(px(4.0))
                                                    .bg(rgb(theme::BG_INSET))
                                                    .p(px(6.0))
                                                    .flex()
                                                    .flex_col()
                                                    .gap(px(4.0))
                                                    .children(active_filters.iter().enumerate().map(|(idx, f)| {
                                                        action_button(
                                                            ("filter-item", idx),
                                                            if f.enabled { "●  Colour Correction" } else { "○  Colour Correction (Off)" },
                                                            if f.enabled { theme::OBS_BLUE_SELECTED } else { theme::BG_BUTTON },
                                                            |this, cx| {
                                                                this.toggle_scene_color_filter(cx);
                                                            },
                                                            cx,
                                                        )
                                                        .into_any_element()
                                                    })),
                                            )
                                            .when(self.filters_menu_open, |el| {
                                                el.child(
                                                    div()
                                                        .absolute()
                                                        .left(px(10.0))
                                                        .bottom(px(38.0))
                                                        .w(px(205.0))
                                                        .p(px(4.0))
                                                        .rounded(px(4.0))
                                                        .bg(rgb(theme::BG_DOCK))
                                                        .border_1()
                                                        .border_color(rgb(theme::BORDER_SUBTLE))
                                                        .flex()
                                                        .flex_col()
                                                        .gap(px(2.0))
                                                        .children([
                                                            "Colour Correction",
                                                            "Crop/Pad",
                                                            "Scaling/Aspect Ratio",
                                                            "Sharpen",
                                                            "Scroll",
                                                        ].into_iter().map(|label| {
                                                            action_button(
                                                                format!("filter-add-{label}"),
                                                                label,
                                                                theme::BG_DOCK,
                                                                move |this, cx| {
                                                                    this.toggle_scene_color_filter(cx);
                                                                    this.filters_menu_open = false;
                                                                    cx.notify();
                                                                },
                                                                cx,
                                                            )
                                                            .into_any_element()
                                                        })),
                                                )
                                            })
                                            .child(
                                                div()
                                                    .flex()
                                                    .items_center()
                                                    .gap(px(4.0))
                                                    .child(action_button("filter-add-btn", "+", theme::BG_BUTTON, |this, cx| {
                                                        this.filters_menu_open = !this.filters_menu_open;
                                                        cx.notify();
                                                    }, cx))
                                                    .child(action_button("filter-del-btn", "🗑", theme::BG_BUTTON, |this, cx| {
                                                        this.toggle_scene_color_filter(cx);
                                                    }, cx)),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .flex_1()
                                            .p(px(14.0))
                                            .bg(rgb(theme::BG_PREVIEW_STAGE))
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .child(if let Some(ref preview) = self.preview_image {
                                                img(Arc::clone(preview)).size_full().object_fit(ObjectFit::Contain).into_any_element()
                                            } else {
                                                div().text_size(px(12.0)).text_color(rgb(theme::TEXT_MUTED)).child("No active preview").into_any_element()
                                            }),
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .px(px(14.0))
                                    .py(px(10.0))
                                    .border_t_1()
                                    .border_color(rgb(theme::BORDER_SUBTLE))
                                    .child(action_button("filters-defaults", "Defaults", theme::BG_BUTTON, |this, cx| {
                                        this.status_message = "Filters reset to defaults".to_owned();
                                        cx.notify();
                                    }, cx))
                                    .child(action_button("filters-close", "Close", theme::OBS_BLUE_SELECTED, |this, cx| {
                                        this.show_filters_dialog = false;
                                        this.filters_menu_open = false;
                                        cx.notify();
                                    }, cx)),
                            ),
                    ),
            );
        }

        root
    }
}

/// Opens the main Studio application window asynchronously.
///
/// Logs any window creation failure and quits the application cleanly instead of
/// silently dropping the error.
pub(crate) fn open_main_window(cx: &mut App, state: AppState) {
    let bounds = gpui::Bounds::centered(None, gpui::size(px(1260.0), px(800.0)), cx);

    let task = cx.open_window(
        gpui::WindowOptions {
            window_bounds: Some(gpui::WindowBounds::Windowed(bounds)),
            titlebar: Some(gpui::TitlebarOptions {
                title: Some("RustyOBS".into()),
                ..Default::default()
            }),
            ..Default::default()
        },
        move |_, cx| {
            cx.new(|cx| {
                let mut view = StudioView::new(state);
                view.restore_capture_sources(cx);
                view
            })
        },
    );

    cx.spawn(async move |cx| {
        if let Err(err) = task.await {
            tracing::error!(error = %err, "failed to open main window");
            cx.update(|cx| cx.quit());
        }
    })
    .detach();
}
