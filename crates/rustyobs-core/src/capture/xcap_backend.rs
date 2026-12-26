//! Cross-platform screen and window capture backend powered by `xcap`.
//!
//! Uses:
//! - ScreenCaptureKit on macOS
//! - Windows Graphics Capture / DXGI on Windows
//! - PipeWire / XDG Desktop Portal (Wayland) and X11 on Linux

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use crossbeam_channel::{Receiver, Sender, TrySendError, bounded};

use crate::capture::manager::CaptureManager;
use crate::capture::types::{
    CaptureConfig, CapturePipelineEvent, CaptureTarget, DisplayInfo, WindowInfo,
};
use crate::error::{Result, RustyObsError};
use crate::platform;
use crate::scenes::GameCaptureBackend;
use crate::video::{CaptureMetrics, CapturedFrame, PixelFormat};

/// Bounded latest-frame capture backend for macOS, Windows, and Linux.
#[derive(Debug)]
pub struct XcapCaptureBackend {
    frame_rx: Receiver<CapturedFrame>,
    frame_tx: Sender<CapturedFrame>,
    event_rx: Receiver<CapturePipelineEvent>,
    event_tx: Sender<CapturePipelineEvent>,
    stop_flag: Arc<AtomicBool>,
    worker: Option<JoinHandle<()>>,
    counters: Arc<SharedCounters>,
}

#[derive(Debug, Default)]
struct SharedCounters {
    frames_received: AtomicU64,
    frames_dropped: AtomicU64,
    resolution_changes: AtomicU64,
    last_width: AtomicU64,
    last_height: AtomicU64,
}

impl Default for XcapCaptureBackend {
    fn default() -> Self {
        Self::new()
    }
}

impl XcapCaptureBackend {
    /// Creates a new idle capture backend with bounded latest-frame channels.
    #[must_use]
    pub fn new() -> Self {
        // Capacity 1 ensures zero queue buildup: stale frames are replaced by newer ones.
        let (frame_tx, frame_rx) = bounded(1);
        let (event_tx, event_rx) = bounded(32);
        Self {
            frame_rx,
            frame_tx,
            event_rx,
            event_tx,
            stop_flag: Arc::new(AtomicBool::new(false)),
            worker: None,
            counters: Arc::new(SharedCounters::default()),
        }
    }

    /// Non-blocking poll for the latest captured frame.
    #[must_use]
    pub fn try_recv_frame(&self) -> Option<CapturedFrame> {
        self.frame_rx.try_recv().ok()
    }

    /// Non-blocking poll for pipeline lifecycle events (resolution changes, errors).
    #[must_use]
    pub fn try_recv_event(&self) -> Option<CapturePipelineEvent> {
        self.event_rx.try_recv().ok()
    }

    /// Returns a snapshot of capture pipeline telemetry.
    #[must_use]
    pub fn metrics(&self) -> CaptureMetrics {
        CaptureMetrics {
            frames_received: self.counters.frames_received.load(Ordering::Relaxed),
            frames_dropped: self.counters.frames_dropped.load(Ordering::Relaxed),
            resolution_changes: self.counters.resolution_changes.load(Ordering::Relaxed),
            last_width: self.counters.last_width.load(Ordering::Relaxed) as u32,
            last_height: self.counters.last_height.load(Ordering::Relaxed) as u32,
        }
    }

    fn reset_counters(&self) {
        self.counters.frames_received.store(0, Ordering::Relaxed);
        self.counters.frames_dropped.store(0, Ordering::Relaxed);
        self.counters.resolution_changes.store(0, Ordering::Relaxed);
        self.counters.last_width.store(0, Ordering::Relaxed);
        self.counters.last_height.store(0, Ordering::Relaxed);
    }

    fn spawn_capture_worker(&mut self, config: CaptureConfig) -> Result<()> {
        let stop_flag = Arc::clone(&self.stop_flag);
        let frame_tx = self.frame_tx.clone();
        let frame_rx = self.frame_rx.clone();
        let event_tx = self.event_tx.clone();
        let counters = Arc::clone(&self.counters);
        let (init_tx, init_rx) = bounded::<Result<()>>(1);

        let thread_name = match config.target {
            CaptureTarget::Display { .. } => "rustyobs-display-capture",
            CaptureTarget::Window { .. } => "rustyobs-window-capture",
            CaptureTarget::GameWindow { .. } => "rustyobs-game-capture",
        };

        let handle = thread::Builder::new()
            .name(thread_name.to_owned())
            .spawn(move || match config.target {
                CaptureTarget::Display { display_id } => {
                    run_display_worker(
                        display_id, &config, &init_tx, &stop_flag, &frame_tx, &frame_rx, &event_tx,
                        &counters,
                    );
                }
                CaptureTarget::Window { window_id } => {
                    run_window_worker(
                        window_id,
                        config.target_fps,
                        &init_tx,
                        &stop_flag,
                        &frame_tx,
                        &frame_rx,
                        &event_tx,
                        &counters,
                    );
                }
                CaptureTarget::GameWindow { window_id, backend } => match backend {
                    GameCaptureBackend::Wgc => {
                        run_window_worker(
                            window_id,
                            config.target_fps,
                            &init_tx,
                            &stop_flag,
                            &frame_tx,
                            &frame_rx,
                            &event_tx,
                            &counters,
                        );
                    }
                    GameCaptureBackend::Dxgi => {
                        run_dxgi_game_window_worker(
                            window_id, &config, &init_tx, &stop_flag, &frame_tx, &frame_rx,
                            &event_tx, &counters,
                        );
                    }
                },
            })
            .map_err(|err| {
                RustyObsError::CaptureFailed(format!("failed to spawn capture thread: {err}"))
            })?;

        match init_rx.recv() {
            Ok(Ok(())) => {
                self.worker = Some(handle);
                Ok(())
            }
            Ok(Err(err)) => {
                let _ = handle.join();
                Err(err)
            }
            Err(_) => {
                let _ = handle.join();
                Err(RustyObsError::CaptureFailed(
                    "capture worker exited during initialization".to_owned(),
                ))
            }
        }
    }
}

impl CaptureManager for XcapCaptureBackend {
    fn list_displays(&self) -> Result<Vec<DisplayInfo>> {
        let monitors = xcap::Monitor::all().map_err(map_xcap_error)?;
        let mut displays = Vec::with_capacity(monitors.len());

        for monitor in monitors {
            let id = monitor.id().map_err(map_xcap_error)?;
            let name = monitor
                .friendly_name()
                .or_else(|_| monitor.name())
                .unwrap_or_else(|_| format!("Display {id}"));
            let width = monitor.width().unwrap_or(0);
            let height = monitor.height().unwrap_or(0);
            let is_primary = monitor.is_primary().unwrap_or(false);
            let scale_factor_x100 = (monitor.scale_factor().unwrap_or(1.0) * 100.0).round() as u32;
            let refresh_hz = monitor.frequency().unwrap_or(60.0).round() as u32;

            displays.push(DisplayInfo {
                id,
                name,
                width,
                height,
                is_primary,
                scale_factor_x100,
                refresh_hz,
            });
        }

        Ok(displays)
    }

    fn list_windows(&self) -> Result<Vec<WindowInfo>> {
        let windows = xcap::Window::all().map_err(map_xcap_error)?;
        let mut result = Vec::with_capacity(windows.len());

        for window in windows {
            let Ok(id) = window.id() else {
                continue;
            };
            let title = window.title().unwrap_or_default();
            let app_name = window.app_name().unwrap_or_default();
            let width = window.width().unwrap_or(0);
            let height = window.height().unwrap_or(0);

            if title.trim().is_empty() || width == 0 || height == 0 {
                continue;
            }
            if window.is_minimized().unwrap_or(false) {
                continue;
            }

            result.push(WindowInfo {
                id,
                title,
                app_name,
                width,
                height,
            });
        }

        Ok(result)
    }

    fn start(&mut self, config: CaptureConfig) -> Result<()> {
        config.validate()?;
        self.stop()?;

        // Drain any stale frames/events from a previous run.
        while self.frame_rx.try_recv().is_ok() {}
        while self.event_rx.try_recv().is_ok() {}

        self.reset_counters();
        self.stop_flag.store(false, Ordering::Release);

        self.spawn_capture_worker(config)
    }

    fn stop(&mut self) -> Result<()> {
        self.stop_flag.store(true, Ordering::Release);

        if let Some(handle) = self.worker.take()
            && handle.join().is_err()
        {
            tracing::warn!("capture worker thread panicked on join");
        }

        Ok(())
    }
}

impl Drop for XcapCaptureBackend {
    fn drop(&mut self) {
        let _ = self.stop();
    }
}

fn create_monitor_recorder(
    monitor: &xcap::Monitor,
    config: &CaptureConfig,
) -> Result<(xcap::VideoRecorder, xcap::FrameReceiver)> {
    #[cfg(any(target_os = "macos", target_os = "windows"))]
    {
        let opts = xcap::VideoRecorderOptions::default()
            .fps(config.target_fps)
            .captures_cursor(config.show_cursor)
            .excludes_own_windows(true)
            .channel_capacity(1);

        #[cfg(target_os = "macos")]
        // Logical output lets ScreenCaptureKit downscale Retina displays in the compositor.
        let opts = opts.output_size(xcap::OutputSize::Logical);

        monitor
            .video_recorder_with_options(opts)
            .map_err(map_xcap_error)
    }

    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        let _ = config;
        monitor.video_recorder().map_err(map_xcap_error)
    }
}

#[allow(clippy::too_many_arguments)]
fn run_display_worker(
    display_id: u32,
    config: &CaptureConfig,
    init_tx: &Sender<Result<()>>,
    stop_flag: &AtomicBool,
    frame_tx: &Sender<CapturedFrame>,
    frame_rx: &Receiver<CapturedFrame>,
    event_tx: &Sender<CapturePipelineEvent>,
    counters: &SharedCounters,
) {
    let monitors = match xcap::Monitor::all() {
        Ok(m) => m,
        Err(err) => {
            let _ = init_tx.send(Err(map_xcap_error(err)));
            return;
        }
    };

    let Some(monitor) = monitors
        .into_iter()
        .find(|m| m.id().ok() == Some(display_id))
    else {
        let _ = init_tx.send(Err(RustyObsError::DeviceUnavailable(format!(
            "display {display_id} not found"
        ))));
        return;
    };

    let (recorder, receiver) = match create_monitor_recorder(&monitor, config) {
        Ok(pair) => pair,
        Err(err) => {
            let _ = init_tx.send(Err(err));
            return;
        }
    };

    if let Err(err) = recorder.start() {
        let _ = init_tx.send(Err(map_xcap_error(err)));
        return;
    }

    let _ = init_tx.send(Ok(()));

    while !stop_flag.load(Ordering::Acquire) {
        match receiver.recv_timeout(Duration::from_millis(50)) {
            Ok(raw_frame) => {
                if raw_frame.width == 0 || raw_frame.height == 0 || raw_frame.raw.is_empty() {
                    continue;
                }
                let timestamp_ns = raw_frame.timestamp.as_nanos() as u64;
                let frame = CapturedFrame {
                    width: raw_frame.width,
                    height: raw_frame.height,
                    timestamp_ns,
                    format: PixelFormat::Rgba8,
                    bytes: raw_frame.raw,
                };
                publish_frame(frame, frame_tx, frame_rx, event_tx, counters);
            }
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {
                if !stop_flag.load(Ordering::Acquire) {
                    let _ = event_tx.try_send(CapturePipelineEvent::Error(
                        "display capture stream disconnected".to_owned(),
                    ));
                }
                break;
            }
        }
    }

    if let Err(err) = recorder.stop() {
        tracing::warn!(error = %err, "error stopping video recorder");
    }
    let _ = event_tx.try_send(CapturePipelineEvent::Stopped);
}

#[allow(clippy::too_many_arguments)]
fn run_dxgi_game_window_worker(
    window_id: u32,
    config: &CaptureConfig,
    init_tx: &Sender<Result<()>>,
    stop_flag: &AtomicBool,
    frame_tx: &Sender<CapturedFrame>,
    frame_rx: &Receiver<CapturedFrame>,
    event_tx: &Sender<CapturePipelineEvent>,
    counters: &SharedCounters,
) {
    let windows = match xcap::Window::all() {
        Ok(w) => w,
        Err(err) => {
            let _ = init_tx.send(Err(map_xcap_error(err)));
            return;
        }
    };

    let Some(window) = windows.into_iter().find(|w| w.id().ok() == Some(window_id)) else {
        let _ = init_tx.send(Err(RustyObsError::DeviceUnavailable(format!(
            "window {window_id} not found"
        ))));
        return;
    };

    let display_id = match window.current_monitor().and_then(|m| m.id()) {
        Ok(id) => id,
        Err(err) => {
            let _ = init_tx.send(Err(map_xcap_error(err)));
            return;
        }
    };

    run_display_worker(
        display_id, config, init_tx, stop_flag, frame_tx, frame_rx, event_tx, counters,
    );
}

#[allow(clippy::too_many_arguments)]
fn run_window_worker(
    window_id: u32,
    target_fps: u32,
    init_tx: &Sender<Result<()>>,
    stop_flag: &AtomicBool,
    frame_tx: &Sender<CapturedFrame>,
    frame_rx: &Receiver<CapturedFrame>,
    event_tx: &Sender<CapturePipelineEvent>,
    counters: &SharedCounters,
) {
    let windows = match xcap::Window::all() {
        Ok(w) => w,
        Err(err) => {
            let _ = init_tx.send(Err(map_xcap_error(err)));
            return;
        }
    };

    let Some(window) = windows.into_iter().find(|w| w.id().ok() == Some(window_id)) else {
        let _ = init_tx.send(Err(RustyObsError::DeviceUnavailable(format!(
            "window {window_id} not found"
        ))));
        return;
    };

    let _ = init_tx.send(Ok(()));

    let start = Instant::now();
    let frame_interval = Duration::from_nanos(1_000_000_000_u64 / u64::from(target_fps.max(1)));

    while !stop_flag.load(Ordering::Acquire) {
        let tick_start = Instant::now();
        match window.capture_image() {
            Ok(img) => {
                let width = img.width();
                let height = img.height();
                if width > 0 && height > 0 {
                    let frame = CapturedFrame {
                        width,
                        height,
                        timestamp_ns: start.elapsed().as_nanos() as u64,
                        format: PixelFormat::Rgba8,
                        bytes: img.into_raw(),
                    };
                    publish_frame(frame, frame_tx, frame_rx, event_tx, counters);
                }
            }
            Err(err) => {
                let mapped = map_xcap_error(err);
                let event = match mapped {
                    RustyObsError::PermissionDenied(msg) => {
                        CapturePipelineEvent::PermissionDenied(msg)
                    }
                    other => CapturePipelineEvent::Error(other.to_string()),
                };
                let _ = event_tx.try_send(event);
                break;
            }
        }

        let elapsed = tick_start.elapsed();
        if let Some(remaining) = frame_interval.checked_sub(elapsed) {
            thread::sleep(remaining);
        }
    }
    let _ = event_tx.try_send(CapturePipelineEvent::Stopped);
}

fn publish_frame(
    frame: CapturedFrame,
    frame_tx: &Sender<CapturedFrame>,
    frame_rx: &Receiver<CapturedFrame>,
    event_tx: &Sender<CapturePipelineEvent>,
    counters: &SharedCounters,
) {
    counters.frames_received.fetch_add(1, Ordering::Relaxed);

    let prev_w = counters
        .last_width
        .swap(u64::from(frame.width), Ordering::Relaxed) as u32;
    let prev_h = counters
        .last_height
        .swap(u64::from(frame.height), Ordering::Relaxed) as u32;

    if (prev_w != 0 && prev_h != 0) && (prev_w != frame.width || prev_h != frame.height) {
        counters.resolution_changes.fetch_add(1, Ordering::Relaxed);
        let _ = event_tx.try_send(CapturePipelineEvent::ResolutionChanged {
            width: frame.width,
            height: frame.height,
        });
    }

    // Latest-frame-wins bounded queue: if UI hasn't consumed the previous frame, replace it.
    if let Err(TrySendError::Full(latest)) = frame_tx.try_send(frame) {
        if frame_rx.try_recv().is_ok() {
            counters.frames_dropped.fetch_add(1, Ordering::Relaxed);
        }
        if frame_tx.try_send(latest).is_err() {
            counters.frames_dropped.fetch_add(1, Ordering::Relaxed);
        }
    }
}

fn map_xcap_error(err: xcap::XCapError) -> RustyObsError {
    let msg = err.to_string();
    let lower = msg.to_ascii_lowercase();
    if lower.contains("permission")
        || lower.contains("denied")
        || lower.contains("not authorized")
        || lower.contains("access")
    {
        RustyObsError::PermissionDenied(format!(
            "{msg}. {}",
            platform::screen_permission_guidance()
        ))
    } else {
        RustyObsError::CaptureFailed(msg)
    }
}
