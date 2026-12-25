//! Live RTMP streaming engine (Phase 7).

use std::fmt;
use std::io::Write;
use std::net::{TcpListener, TcpStream};
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use crossbeam_channel::{Receiver, Sender, TrySendError, bounded};
use serde::{Deserialize, Serialize};

use crate::audio::AudioBuffer;
use crate::encoder::ffmpeg::{find_ffmpeg_binary, write_stereo_f32le};
use crate::encoder::hw::{AvailableEncoders, EncoderProfile, append_video_codec_args};
use crate::error::{Result, RustyObsError};
use crate::video::{CapturedFrame, PixelFormat};

const STREAM_VIDEO_QUEUE_CAP: usize = 16;
const STREAM_AUDIO_QUEUE_CAP: usize = 64;

/// Wrapper for sensitive stream keys whose `Debug` and `Display` implementations
/// are permanently redacted to prevent accidental log leakage.
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SecretKey(String);

impl SecretKey {
    /// Wraps a stream key string.
    #[must_use]
    pub fn new(key: impl Into<String>) -> Self {
        Self(key.into())
    }

    /// Returns `true` if no key is configured.
    #[inline]
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.0.trim().is_empty()
    }

    /// Returns the raw key slice only for building the RTMP destination URI.
    #[inline]
    #[must_use]
    pub fn expose(&self) -> &str {
        self.0.trim()
    }
}

impl fmt::Debug for SecretKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.is_empty() {
            f.write_str("SecretKey(<empty>)")
        } else {
            f.write_str("SecretKey(***)")
        }
    }
}

impl fmt::Display for SecretKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("***")
    }
}

/// Connection, bitrate, encoder, and reconnect settings for RTMP streaming.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StreamConfig {
    pub server_url: String,
    pub stream_key: SecretKey,
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    pub bitrate_kbps: u32,
    pub audio_bitrate_kbps: u32,
    pub encoder_profile: EncoderProfile,
    pub include_audio: bool,
    pub auto_reconnect: bool,
    pub max_reconnect_attempts: u32,
    pub reconnect_delay_ms: u64,
}

impl Default for StreamConfig {
    fn default() -> Self {
        Self {
            server_url: "rtmp://127.0.0.1/live".to_owned(),
            stream_key: SecretKey::default(),
            width: 1920,
            height: 1080,
            fps: 30,
            bitrate_kbps: 4_500,
            audio_bitrate_kbps: 160,
            encoder_profile: EncoderProfile::AutoHardware,
            include_audio: true,
            auto_reconnect: true,
            max_reconnect_attempts: 5,
            reconnect_delay_ms: 2_000,
        }
    }
}

impl StreamConfig {
    /// Validates RTMP URL, stream key, resolution, and bitrate limits.
    pub fn validate(&self) -> Result<()> {
        let url = self.server_url.trim();
        if !(url.starts_with("rtmp://") || url.starts_with("rtmps://")) {
            return Err(RustyObsError::InvalidConfiguration(format!(
                "streaming URL must start with rtmp:// or rtmps://, got '{url}'"
            )));
        }
        if self.stream_key.is_empty() {
            return Err(RustyObsError::InvalidConfiguration(
                "stream key cannot be empty".to_owned(),
            ));
        }
        if self.width == 0 || self.height == 0 {
            return Err(RustyObsError::InvalidConfiguration(format!(
                "stream dimensions must be positive, got {}x{}",
                self.width, self.height
            )));
        }
        if self.fps == 0 || self.fps > 120 {
            return Err(RustyObsError::InvalidConfiguration(format!(
                "stream fps must be 1..=120, got {}",
                self.fps
            )));
        }
        if !(300..=50_000).contains(&self.bitrate_kbps) {
            return Err(RustyObsError::InvalidConfiguration(format!(
                "stream bitrate_kbps must be 300..=50000, got {}",
                self.bitrate_kbps
            )));
        }
        Ok(())
    }

    /// Formats the full RTMP target URL (`<server_url>/<stream_key>`).
    #[must_use]
    pub fn rtmp_destination(&self) -> String {
        let base = self.server_url.trim().trim_end_matches('/');
        format!("{base}/{}", self.stream_key.expose())
    }
}

/// Live telemetry counters for an active RTMP stream.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct StreamStats {
    pub connected: bool,
    pub uptime_ms: u64,
    pub frames_sent: u64,
    pub frames_dropped: u64,
    pub reconnects: u32,
    pub target_bitrate_kbps: u32,
}

#[derive(Debug, Default)]
struct SharedStreamCounters {
    connected: AtomicBool,
    frames_sent: AtomicU64,
    frames_dropped: AtomicU64,
    reconnects: AtomicU32,
}

/// Asynchronous RTMP streamer backed by FFmpeg FLV muxing with reconnect support.
#[derive(Debug)]
pub struct FfmpegStreamer {
    video_tx: Sender<Arc<CapturedFrame>>,
    audio_tx: Sender<AudioBuffer>,
    stop_flag: Arc<AtomicBool>,
    counters: Arc<SharedStreamCounters>,
    started_at: Instant,
    target_bitrate_kbps: u32,
    codec_used: &'static str,
    worker: Option<JoinHandle<()>>,
}

impl FfmpegStreamer {
    /// Validates `config`, spawns the RTMP worker thread, and begins streaming.
    pub fn start(config: StreamConfig) -> Result<Self> {
        config.validate()?;
        let ffmpeg_bin = find_ffmpeg_binary()?;
        let available = AvailableEncoders::probe();
        // RTMP / FLV requires H.264.
        let (codec, _hw) = available.resolve_codec(config.encoder_profile, true);

        let (video_tx, video_rx) = bounded(STREAM_VIDEO_QUEUE_CAP);
        let (audio_tx, audio_rx) = bounded(STREAM_AUDIO_QUEUE_CAP);
        let stop_flag = Arc::new(AtomicBool::new(false));
        let stop_clone = Arc::clone(&stop_flag);
        let counters = Arc::new(SharedStreamCounters::default());
        let counters_clone = Arc::clone(&counters);
        let target_bitrate = config.bitrate_kbps;

        let worker = thread::Builder::new()
            .name("rustyobs-rtmp-streamer".to_owned())
            .spawn(move || {
                run_stream_loop(
                    &ffmpeg_bin,
                    &config,
                    codec,
                    &video_rx,
                    &audio_rx,
                    &stop_clone,
                    &counters_clone,
                );
            })
            .map_err(|err| {
                RustyObsError::OutputFailed(format!("failed to spawn streaming thread: {err}"))
            })?;

        Ok(Self {
            video_tx,
            audio_tx,
            stop_flag,
            counters,
            started_at: Instant::now(),
            target_bitrate_kbps: target_bitrate,
            codec_used: codec,
            worker: Some(worker),
        })
    }

    /// Pushes a shared video frame without blocking.
    pub fn push_shared_video_frame(&self, frame: Arc<CapturedFrame>) {
        if let Err(TrySendError::Full(_)) = self.video_tx.try_send(frame) {
            self.counters.frames_dropped.fetch_add(1, Ordering::Relaxed);
        }
    }

    /// Pushes an audio buffer without blocking.
    pub fn push_audio_buffer(&self, buffer: AudioBuffer) {
        let _ = self.audio_tx.try_send(buffer);
    }

    /// Returns a snapshot of current streaming statistics.
    #[must_use]
    pub fn stats(&self) -> StreamStats {
        StreamStats {
            connected: self.counters.connected.load(Ordering::Acquire),
            uptime_ms: self.started_at.elapsed().as_millis() as u64,
            frames_sent: self.counters.frames_sent.load(Ordering::Relaxed),
            frames_dropped: self.counters.frames_dropped.load(Ordering::Relaxed),
            reconnects: self.counters.reconnects.load(Ordering::Relaxed),
            target_bitrate_kbps: self.target_bitrate_kbps,
        }
    }

    /// Returns the video encoder used for this stream.
    #[inline]
    #[must_use]
    pub const fn codec_used(&self) -> &'static str {
        self.codec_used
    }

    /// Gracefully stops the stream and joins the worker thread.
    pub fn stop(mut self) {
        self.stop_internal();
    }

    fn stop_internal(&mut self) {
        self.stop_flag.store(true, Ordering::Release);
        self.counters.connected.store(false, Ordering::Release);
        if let Some(handle) = self.worker.take()
            && handle.join().is_err()
        {
            tracing::warn!("rtmp streaming thread panicked on join");
        }
    }
}

impl Drop for FfmpegStreamer {
    fn drop(&mut self) {
        self.stop_internal();
    }
}

fn run_stream_loop(
    ffmpeg_bin: &std::path::Path,
    config: &StreamConfig,
    codec: &str,
    video_rx: &Receiver<Arc<CapturedFrame>>,
    audio_rx: &Receiver<AudioBuffer>,
    stop_flag: &AtomicBool,
    counters: &SharedStreamCounters,
) {
    let mut attempt: u32 = 0;

    while !stop_flag.load(Ordering::Acquire) {
        let audio_listener = if config.include_audio {
            TcpListener::bind("127.0.0.1:0").ok()
        } else {
            None
        };
        if let Some(ref listener) = audio_listener {
            let _ = listener.set_nonblocking(true);
        }
        let audio_port = audio_listener
            .as_ref()
            .and_then(|l| l.local_addr().ok())
            .map(|a| a.port());

        let mut child = match spawn_rtmp_ffmpeg(ffmpeg_bin, config, audio_port, codec) {
            Ok(c) => c,
            Err(err) => {
                tracing::error!(error = %err, "failed to launch RTMP ffmpeg");
                break;
            }
        };

        counters.connected.store(true, Ordering::Release);
        let mut audio_stream: Option<TcpStream> = None;
        let mut stdin = child.stdin.take();
        let frame_interval = Duration::from_nanos(1_000_000_000_u64 / u64::from(config.fps.max(1)));
        let expected_bytes = (config.width as usize)
            .saturating_mul(config.height as usize)
            .saturating_mul(4);
        let mut last_frame: Option<Arc<CapturedFrame>> = None;
        let mut next_tick = Instant::now();

        while !stop_flag.load(Ordering::Acquire) {
            if audio_stream.is_none()
                && let Some(ref listener) = audio_listener
                && let Ok((stream, _)) = listener.accept()
            {
                let _ = stream.set_nonblocking(false);
                audio_stream = Some(stream);
            }

            if let Some(ref mut stream) = audio_stream {
                while let Ok(buf) = audio_rx.try_recv() {
                    write_stereo_f32le(stream, &buf);
                }
            }

            let mut latest: Option<Arc<CapturedFrame>> = None;
            while let Ok(f) = video_rx.try_recv() {
                latest = Some(f);
            }
            if let Some(f) = latest
                && f.format == PixelFormat::Rgba8
                && f.bytes.len() == expected_bytes
            {
                last_frame = Some(f);
            }

            let now = Instant::now();
            if now >= next_tick {
                if let (Some(pipe), Some(frame)) = (&mut stdin, &last_frame) {
                    if pipe.write_all(&frame.bytes).is_err() {
                        break;
                    }
                    counters.frames_sent.fetch_add(1, Ordering::Relaxed);
                }
                next_tick += frame_interval;
                if next_tick < now {
                    next_tick = now + frame_interval;
                }
            }

            if let Ok(Some(_)) = child.try_wait() {
                break;
            }
            thread::sleep(Duration::from_millis(2));
        }

        drop(stdin);
        drop(audio_stream);
        let _ = child.wait();
        counters.connected.store(false, Ordering::Release);

        if stop_flag.load(Ordering::Acquire)
            || !config.auto_reconnect
            || attempt >= config.max_reconnect_attempts
        {
            break;
        }

        attempt += 1;
        counters.reconnects.fetch_add(1, Ordering::Relaxed);
        tracing::warn!(attempt, "RTMP stream disconnected; reconnecting");
        thread::sleep(Duration::from_millis(config.reconnect_delay_ms));
    }
}

fn spawn_rtmp_ffmpeg(
    ffmpeg_bin: &std::path::Path,
    config: &StreamConfig,
    audio_port: Option<u16>,
    codec: &str,
) -> Result<Child> {
    let mut cmd = Command::new(ffmpeg_bin);
    cmd.arg("-hide_banner")
        .arg("-loglevel")
        .arg("error")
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

    append_video_codec_args(&mut cmd, codec, config.bitrate_kbps);
    cmd.arg("-g").arg((config.fps * 2).to_string());

    if audio_port.is_some() {
        cmd.arg("-c:a")
            .arg("aac")
            .arg("-b:a")
            .arg(format!("{}k", config.audio_bitrate_kbps));
    }

    cmd.arg("-f")
        .arg("flv")
        .arg(config.rtmp_destination())
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped());

    cmd.spawn()
        .map_err(|err| RustyObsError::OutputFailed(format!("failed to start RTMP ffmpeg: {err}")))
}
