//! FFmpeg-backed H.264 / AAC recording pipeline for MP4 and MKV outputs.

use std::io::Write;
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use crossbeam_channel::{Receiver, Sender, TrySendError, bounded};

use crate::audio::AudioBuffer;
use crate::encoder::OutputContainer;
use crate::encoder::recording::{RecordingConfig, RecordingSessionFiles};
use crate::encoder::sync::{MediaClock, TimestampTracker};
use crate::error::{Result, RustyObsError};
use crate::video::{CapturedFrame, PixelFormat};

const VIDEO_QUEUE_CAP: usize = 16;
const AUDIO_QUEUE_CAP: usize = 64;

/// Summary returned when a recording session finishes cleanly.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecordingSummary {
    pub output_path: PathBuf,
    pub duration_ms: u64,
    pub frames_encoded: u64,
    pub bytes_written: u64,
}

/// Locates the `ffmpeg` executable on `PATH` or common system install locations.
pub fn find_ffmpeg_binary() -> Result<PathBuf> {
    let candidates = [
        "ffmpeg",
        "/opt/homebrew/bin/ffmpeg",
        "/usr/local/bin/ffmpeg",
        "/usr/bin/ffmpeg",
    ];

    for candidate in candidates {
        let status = Command::new(candidate)
            .arg("-version")
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
        if matches!(status, Ok(s) if s.success()) {
            return Ok(PathBuf::from(candidate));
        }
    }

    Err(RustyObsError::EncoderFailed(
        "ffmpeg binary not found in PATH (install FFmpeg to enable local recording)".to_owned(),
    ))
}

/// Asynchronous FFmpeg recording engine with bounded A/V queues and shared media clock.
#[derive(Debug)]
pub struct FfmpegRecorder {
    video_tx: Sender<CapturedFrame>,
    audio_tx: Sender<AudioBuffer>,
    stop_flag: Arc<AtomicBool>,
    worker: Option<JoinHandle<Result<RecordingSummary>>>,
    frames_dropped: u64,
}

impl FfmpegRecorder {
    /// Starts a new recording session writing H.264 (+ AAC when `config.include_audio`)
    /// to an MKV or fragmented MP4 file.
    pub fn start(config: RecordingConfig, initial_width: u32, initial_height: u32) -> Result<Self> {
        let mut effective = config;
        if initial_width > 0 && initial_height > 0 {
            effective.width = initial_width;
            effective.height = initial_height;
        }
        effective.validate()?;

        let ffmpeg_bin = find_ffmpeg_binary()?;
        let files = RecordingSessionFiles::prepare(&effective.output_dir, effective.container)?;

        let audio_listener = if effective.include_audio {
            Some(TcpListener::bind("127.0.0.1:0").map_err(|err| {
                RustyObsError::EncoderFailed(format!("failed to bind audio pipe socket: {err}"))
            })?)
        } else {
            None
        };
        let audio_port = audio_listener
            .as_ref()
            .and_then(|l| l.local_addr().ok())
            .map(|a| a.port());

        let child = spawn_ffmpeg_process(&ffmpeg_bin, &effective, &files, audio_port)?;

        let (video_tx, video_rx) = bounded(VIDEO_QUEUE_CAP);
        let (audio_tx, audio_rx) = bounded(AUDIO_QUEUE_CAP);
        let stop_flag = Arc::new(AtomicBool::new(false));
        let stop_clone = Arc::clone(&stop_flag);

        let worker = thread::Builder::new()
            .name("rustyobs-recording-muxer".to_owned())
            .spawn(move || {
                run_muxer_loop(
                    child,
                    effective,
                    files,
                    audio_listener,
                    video_rx,
                    audio_rx,
                    &stop_clone,
                )
            })
            .map_err(|err| {
                RustyObsError::EncoderFailed(format!("failed to spawn recording thread: {err}"))
            })?;

        Ok(Self {
            video_tx,
            audio_tx,
            stop_flag,
            worker: Some(worker),
            frames_dropped: 0,
        })
    }

    /// Enqueues a captured video frame without blocking the caller.
    pub fn push_video_frame(&mut self, frame: CapturedFrame) {
        if let Err(TrySendError::Full(_)) = self.video_tx.try_send(frame) {
            self.frames_dropped += 1;
        }
    }

    /// Enqueues an audio buffer without blocking the real-time audio callback.
    pub fn push_audio_buffer(&self, buffer: AudioBuffer) {
        let _ = self.audio_tx.try_send(buffer);
    }

    /// Returns the number of video frames dropped due to backpressure.
    #[inline]
    #[must_use]
    pub fn frames_dropped(&self) -> u64 {
        self.frames_dropped
    }

    /// Signals the muxer to flush, finalizes the output file, and returns the summary.
    pub fn stop(mut self) -> Result<RecordingSummary> {
        self.stop_internal()
    }

    fn stop_internal(&mut self) -> Result<RecordingSummary> {
        self.stop_flag.store(true, Ordering::Release);
        let Some(handle) = self.worker.take() else {
            return Err(RustyObsError::InvalidStateTransition(
                "recording already stopped".to_owned(),
            ));
        };
        handle.join().map_err(|_| {
            RustyObsError::EncoderFailed("recording muxer thread panicked".to_owned())
        })?
    }
}

impl Drop for FfmpegRecorder {
    fn drop(&mut self) {
        if self.worker.is_some() {
            let _ = self.stop_internal();
        }
    }
}

fn spawn_ffmpeg_process(
    ffmpeg_bin: &PathBuf,
    config: &RecordingConfig,
    files: &RecordingSessionFiles,
    audio_port: Option<u16>,
) -> Result<Child> {
    let mut cmd = Command::new(ffmpeg_bin);
    cmd.arg("-y")
        .arg("-hide_banner")
        .arg("-loglevel")
        .arg("error")
        // Video input from stdin
        .arg("-f")
        .arg("rawvideo")
        .arg("-pixel_format")
        .arg("rgba")
        .arg("-video_size")
        .arg(format!("{}x{}", config.width, config.height))
        .arg("-framerate")
        .arg(config.fps.to_string())
        .arg("-i")
        .arg("pipe:0");

    if let Some(port) = audio_port {
        cmd.arg("-f")
            .arg("f32le")
            .arg("-ar")
            .arg("48000")
            .arg("-ac")
            .arg("2")
            .arg("-i")
            .arg(format!("tcp://127.0.0.1:{port}"));
    }

    // Video encoding: H.264 with yuv420p for universal playback compatibility.
    cmd.arg("-c:v")
        .arg("libx264")
        .arg("-preset")
        .arg("veryfast")
        .arg("-tune")
        .arg("zerolatency")
        .arg("-pix_fmt")
        .arg("yuv420p")
        .arg("-b:v")
        .arg(format!("{}k", config.video_bitrate_kbps));

    if audio_port.is_some() {
        cmd.arg("-c:a")
            .arg("aac")
            .arg("-b:a")
            .arg(format!("{}k", config.audio_bitrate_kbps))
            .arg("-shortest");
    }

    match config.container {
        OutputContainer::Mkv => {
            cmd.arg("-f").arg("matroska");
        }
        OutputContainer::Mp4 => {
            // Fragmented MP4 ensures recorded segments remain recoverable if interrupted.
            cmd.arg("-f")
                .arg("mp4")
                .arg("-movflags")
                .arg("+frag_keyframe+empty_moov+default_base_moof");
        }
    }

    cmd.arg(&files.part_path)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped());

    cmd.spawn()
        .map_err(|err| RustyObsError::EncoderFailed(format!("failed to launch ffmpeg: {err}")))
}

fn run_muxer_loop(
    mut child: Child,
    config: RecordingConfig,
    files: RecordingSessionFiles,
    audio_listener: Option<TcpListener>,
    video_rx: Receiver<CapturedFrame>,
    audio_rx: Receiver<AudioBuffer>,
    stop_flag: &AtomicBool,
) -> Result<RecordingSummary> {
    if let Some(ref listener) = audio_listener {
        let _ = listener.set_nonblocking(true);
    }
    let mut audio_stream: Option<TcpStream> = None;

    let mut stdin = child
        .stdin
        .take()
        .ok_or_else(|| RustyObsError::EncoderFailed("ffmpeg stdin pipe unavailable".to_owned()))?;

    let clock = MediaClock::new();
    let mut tracker = TimestampTracker::default();
    let frame_interval = Duration::from_nanos(1_000_000_000_u64 / u64::from(config.fps.max(1)));
    let expected_frame_bytes = (config.width as usize)
        .saturating_mul(config.height as usize)
        .saturating_mul(4);
    let mut last_rgba_frame: Option<Vec<u8>> = None;
    let mut next_tick = Instant::now();

    while !stop_flag.load(Ordering::Acquire) {
        // Non-blocking accept so FFmpeg can open pipe:0 and tcp:// in any order without deadlocking.
        if audio_stream.is_none()
            && let Some(ref listener) = audio_listener
            && let Ok((stream, _)) = listener.accept()
        {
            let _ = stream.set_nonblocking(false);
            audio_stream = Some(stream);
        }

        // Drain available audio packets once FFmpeg's audio input socket connects.
        if let Some(ref mut stream) = audio_stream {
            while let Ok(buf) = audio_rx.try_recv() {
                tracker.record_audio_pts(clock.elapsed_ns());
                write_stereo_f32le(stream, &buf);
            }
        }

        // Pull latest video frame if available.
        let mut latest_frame: Option<CapturedFrame> = None;
        while let Ok(frame) = video_rx.try_recv() {
            latest_frame = Some(frame);
        }

        if let Some(frame) = latest_frame
            && frame.format == PixelFormat::Rgba8
            && frame.bytes.len() == expected_frame_bytes
        {
            last_rgba_frame = Some(frame.bytes);
        }

        let now = Instant::now();
        if now >= next_tick {
            if let Some(ref bytes) = last_rgba_frame {
                if let Err(err) = stdin.write_all(bytes) {
                    tracing::warn!(error = %err, "ffmpeg video pipe write failed");
                    break;
                }
                let pts = MediaClock::pts_for_frame(tracker.video_frames_encoded, config.fps);
                tracker.record_video_pts(pts);
            }
            next_tick += frame_interval;
            if next_tick < now {
                next_tick = now + frame_interval;
            }
        }

        thread::sleep(Duration::from_millis(2));
    }

    // Flush remaining audio packets and close pipes so FFmpeg finalizes container headers.
    drop(stdin);
    drop(audio_stream);

    let output = child.wait_with_output().map_err(|err| {
        RustyObsError::EncoderFailed(format!("failed waiting for ffmpeg exit: {err}"))
    })?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(RustyObsError::EncoderFailed(format!(
            "ffmpeg exited with {}: {}",
            output.status,
            stderr.trim()
        )));
    }

    let final_path = files.finalize()?;
    let bytes_written = std::fs::metadata(&final_path).map(|m| m.len()).unwrap_or(0);
    let duration_ms = clock.elapsed_ns() / 1_000_000;

    Ok(RecordingSummary {
        output_path: final_path,
        duration_ms,
        frames_encoded: tracker.video_frames_encoded,
        bytes_written,
    })
}

fn write_stereo_f32le(stream: &mut TcpStream, buf: &AudioBuffer) {
    let ch = usize::from(buf.channels.max(1));
    let mut bytes = Vec::with_capacity((buf.samples.len() / ch) * 8);

    for frame in buf.samples.chunks_exact(ch) {
        let left = frame[0];
        let right = if ch >= 2 { frame[1] } else { left };
        bytes.extend_from_slice(&left.to_le_bytes());
        bytes.extend_from_slice(&right.to_le_bytes());
    }

    let _ = stream.write_all(&bytes);
}
