//! Cross-platform webcam discovery and live frame capture (Phase 9).

use std::io::Read;
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::{self, JoinHandle};

use crossbeam_channel::{Receiver, Sender, TrySendError, bounded};
use serde::{Deserialize, Serialize};

use crate::encoder::find_ffmpeg_binary;
use crate::error::{Result, RustyObsError};
use crate::video::{CapturedFrame, PixelFormat};

const WEBCAM_WIDTH: u32 = 640;
const WEBCAM_HEIGHT: u32 = 480;
const WEBCAM_FPS: u32 = 30;

/// Metadata describing an attached webcam / video capture device.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WebcamDeviceInfo {
    pub id: String,
    pub name: String,
    pub backend: &'static str,
}

/// Live webcam frame capture backend powered by FFmpeg platform input devices.
#[derive(Debug)]
pub struct WebcamCaptureBackend {
    frame_rx: Receiver<CapturedFrame>,
    frame_tx: Sender<CapturedFrame>,
    error_rx: Receiver<String>,
    error_tx: Sender<String>,
    stop_flag: Arc<AtomicBool>,
    running_flag: Arc<AtomicBool>,
    worker: Option<JoinHandle<()>>,
}

impl Default for WebcamCaptureBackend {
    fn default() -> Self {
        Self::new()
    }
}

impl WebcamCaptureBackend {
    /// Creates a new idle webcam capture backend with a bounded latest-frame queue.
    #[must_use]
    pub fn new() -> Self {
        let (frame_tx, frame_rx) = bounded(1);
        let (error_tx, error_rx) = bounded(8);
        Self {
            frame_rx,
            frame_tx,
            error_rx,
            error_tx,
            stop_flag: Arc::new(AtomicBool::new(false)),
            running_flag: Arc::new(AtomicBool::new(false)),
            worker: None,
        }
    }

    /// Returns `true` if the webcam worker is currently running.
    #[inline]
    #[must_use]
    pub fn is_active(&self) -> bool {
        self.running_flag.load(Ordering::Acquire)
    }

    /// Non-blocking poll for the latest captured webcam frame.
    #[must_use]
    pub fn try_recv_frame(&self) -> Option<CapturedFrame> {
        self.frame_rx.try_recv().ok()
    }

    /// Non-blocking poll for webcam capture errors.
    #[must_use]
    pub fn try_recv_error(&self) -> Option<String> {
        self.error_rx.try_recv().ok()
    }

    /// Starts capturing frames from `device_id` scaled to `640x480 @ 30fps` RGBA.
    pub fn start(&mut self, device_id: &str) -> Result<()> {
        self.stop();
        while self.frame_rx.try_recv().is_ok() {}
        while self.error_rx.try_recv().is_ok() {}

        let ffmpeg = find_ffmpeg_binary()?;
        let mut child = spawn_webcam_ffmpeg(&ffmpeg, device_id)?;
        let stdout = child.stdout.take().ok_or_else(|| {
            RustyObsError::CaptureFailed("webcam ffmpeg stdout unavailable".to_owned())
        })?;

        self.stop_flag.store(false, Ordering::Release);
        self.running_flag.store(true, Ordering::Release);
        let stop_flag = Arc::clone(&self.stop_flag);
        let running_flag = Arc::clone(&self.running_flag);
        let frame_tx = self.frame_tx.clone();
        let frame_rx = self.frame_rx.clone();
        let error_tx = self.error_tx.clone();

        let handle = thread::Builder::new()
            .name("rustyobs-webcam-capture".to_owned())
            .spawn(move || {
                run_webcam_loop(
                    child,
                    stdout,
                    &stop_flag,
                    &running_flag,
                    &frame_tx,
                    &frame_rx,
                    &error_tx,
                );
            })
            .map_err(|err| {
                self.running_flag.store(false, Ordering::Release);
                RustyObsError::CaptureFailed(format!("failed to spawn webcam thread: {err}"))
            })?;

        self.worker = Some(handle);
        Ok(())
    }

    /// Stops webcam capture cleanly.
    pub fn stop(&mut self) {
        self.stop_flag.store(true, Ordering::Release);
        self.running_flag.store(false, Ordering::Release);
        if let Some(handle) = self.worker.take()
            && handle.join().is_err()
        {
            tracing::warn!("webcam capture thread panicked on join");
        }
    }
}

impl Drop for WebcamCaptureBackend {
    fn drop(&mut self) {
        self.stop();
    }
}

fn spawn_webcam_ffmpeg(ffmpeg: &std::path::Path, device_id: &str) -> Result<Child> {
    let mut cmd = Command::new(ffmpeg);
    cmd.arg("-hide_banner").arg("-loglevel").arg("error");

    #[cfg(target_os = "macos")]
    {
        cmd.arg("-f")
            .arg("avfoundation")
            .arg("-pixel_format")
            .arg("uyvy422")
            .arg("-framerate")
            .arg(WEBCAM_FPS.to_string())
            .arg("-i")
            .arg(format!("{device_id}:none"));
    }

    #[cfg(target_os = "windows")]
    {
        cmd.arg("-f")
            .arg("dshow")
            .arg("-framerate")
            .arg(WEBCAM_FPS.to_string())
            .arg("-i")
            .arg(format!("video={device_id}"));
    }

    #[cfg(all(not(target_os = "macos"), not(target_os = "windows")))]
    {
        cmd.arg("-f")
            .arg("v4l2")
            .arg("-framerate")
            .arg(WEBCAM_FPS.to_string())
            .arg("-i")
            .arg(device_id);
    }

    cmd.arg("-vf")
        .arg(format!(
            "scale={WEBCAM_WIDTH}:{WEBCAM_HEIGHT}:force_original_aspect_ratio=decrease,pad={WEBCAM_WIDTH}:{WEBCAM_HEIGHT}:(ow-iw)/2:(oh-ih)/2"
        ))
        .arg("-f")
        .arg("rawvideo")
        .arg("-pix_fmt")
        .arg("rgba")
        .arg("pipe:1")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    cmd.spawn().map_err(|err| {
        RustyObsError::CaptureFailed(format!("failed to start webcam ffmpeg: {err}"))
    })
}

fn run_webcam_loop(
    mut child: Child,
    mut stdout: std::process::ChildStdout,
    stop_flag: &AtomicBool,
    running_flag: &AtomicBool,
    frame_tx: &Sender<CapturedFrame>,
    frame_rx: &Receiver<CapturedFrame>,
    error_tx: &Sender<String>,
) {
    let frame_bytes = (WEBCAM_WIDTH as usize) * (WEBCAM_HEIGHT as usize) * 4;
    let start = std::time::Instant::now();

    while !stop_flag.load(Ordering::Acquire) {
        let mut buf = vec![0_u8; frame_bytes];
        if stdout.read_exact(&mut buf).is_err() {
            break;
        }
        let frame = CapturedFrame {
            width: WEBCAM_WIDTH,
            height: WEBCAM_HEIGHT,
            timestamp_ns: start.elapsed().as_nanos() as u64,
            format: PixelFormat::Rgba8,
            bytes: buf,
        };
        if let Err(TrySendError::Full(latest)) = frame_tx.try_send(frame) {
            let _ = frame_rx.try_recv();
            let _ = frame_tx.try_send(latest);
        }
    }

    running_flag.store(false, Ordering::Release);
    let _ = child.kill();
    if let Ok(out) = child.wait_with_output()
        && !stop_flag.load(Ordering::Acquire)
    {
        let err_msg = String::from_utf8_lossy(&out.stderr).trim().to_owned();
        if !err_msg.is_empty() {
            let _ = error_tx.try_send(format!("Webcam error: {err_msg}"));
        }
    }
}

/// Lists attached webcam devices via FFmpeg platform device enumeration
/// (`avfoundation` on macOS, `dshow` on Windows, `v4l2` on Linux).
#[must_use]
pub fn list_webcam_devices() -> Vec<WebcamDeviceInfo> {
    let Ok(ffmpeg) = find_ffmpeg_binary() else {
        return Vec::new();
    };

    #[cfg(target_os = "macos")]
    {
        let Ok(out) = Command::new(ffmpeg)
            .args([
                "-hide_banner",
                "-f",
                "avfoundation",
                "-list_devices",
                "true",
                "-i",
                "",
            ])
            .stdin(Stdio::null())
            .output()
        else {
            return Vec::new();
        };
        parse_avfoundation_video_devices(&String::from_utf8_lossy(&out.stderr))
    }

    #[cfg(target_os = "windows")]
    {
        let Ok(out) = Command::new(ffmpeg)
            .args([
                "-hide_banner",
                "-list_devices",
                "true",
                "-f",
                "dshow",
                "-i",
                "dummy",
            ])
            .stdin(Stdio::null())
            .output()
        else {
            return Vec::new();
        };
        parse_dshow_video_devices(&String::from_utf8_lossy(&out.stderr))
    }

    #[cfg(all(not(target_os = "macos"), not(target_os = "windows")))]
    {
        let _ = ffmpeg;
        list_v4l2_devices()
    }
}

/// Parses FFmpeg `avfoundation -list_devices` stderr for video devices.
#[must_use]
pub fn parse_avfoundation_video_devices(stderr: &str) -> Vec<WebcamDeviceInfo> {
    let mut devices = Vec::new();
    let mut in_video_section = false;

    for line in stderr.lines() {
        if line.contains("AVFoundation video devices:") {
            in_video_section = true;
            continue;
        }
        if line.contains("AVFoundation audio devices:") {
            break;
        }
        if !in_video_section {
            continue;
        }
        if let Some(bracket_start) = line.rfind('[')
            && let Some(bracket_end) = line[bracket_start..].find(']')
        {
            let id = line[bracket_start + 1..bracket_start + bracket_end].trim();
            let name = line[bracket_start + bracket_end + 1..].trim();
            if !id.is_empty() && !name.is_empty() && !name.contains("Capture screen") {
                devices.push(WebcamDeviceInfo {
                    id: id.to_owned(),
                    name: name.to_owned(),
                    backend: "avfoundation",
                });
            }
        }
    }

    devices
}

/// Parses FFmpeg `dshow -list_devices` stderr for video devices.
#[must_use]
pub fn parse_dshow_video_devices(stderr: &str) -> Vec<WebcamDeviceInfo> {
    let mut devices = Vec::new();
    for line in stderr.lines() {
        if !line.contains("(video)") {
            continue;
        }
        if let Some(first_quote) = line.find('"')
            && let Some(end_quote) = line[first_quote + 1..].find('"')
        {
            let name = &line[first_quote + 1..first_quote + 1 + end_quote];
            devices.push(WebcamDeviceInfo {
                id: name.to_owned(),
                name: name.to_owned(),
                backend: "dshow",
            });
        }
    }
    devices
}

#[cfg(all(not(target_os = "macos"), not(target_os = "windows")))]
fn list_v4l2_devices() -> Vec<WebcamDeviceInfo> {
    let Ok(entries) = std::fs::read_dir("/sys/class/video4linux") else {
        return Vec::new();
    };
    let mut devices = Vec::new();
    for entry in entries.flatten() {
        let dev_name = entry.file_name().to_string_lossy().into_owned();
        let label = std::fs::read_to_string(entry.path().join("name"))
            .map(|s| s.trim().to_owned())
            .unwrap_or_else(|_| dev_name.clone());
        devices.push(WebcamDeviceInfo {
            id: format!("/dev/{dev_name}"),
            name: label,
            backend: "v4l2",
        });
    }
    devices
}
