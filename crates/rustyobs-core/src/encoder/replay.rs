//! Bounded in-memory replay buffer for instant replay saving (Phase 9).

use std::collections::VecDeque;
use std::sync::Arc;
use std::time::Duration;

use crate::audio::AudioBuffer;
use crate::encoder::ffmpeg::{FfmpegRecorder, RecordingSummary};
use crate::encoder::recording::RecordingConfig;
use crate::error::{Result, RustyObsError};
use crate::video::CapturedFrame;

/// Keeps the trailing `max_duration` of captured video frames and audio buffers
/// in memory using shared `Arc` buffers so preview/recording/replay avoid frame copies.
#[derive(Debug)]
pub struct ReplayBuffer {
    max_duration_ns: u64,
    frames: VecDeque<Arc<CapturedFrame>>,
    audio: VecDeque<AudioBuffer>,
}

impl ReplayBuffer {
    /// Creates a new replay buffer retaining up to `seconds` of media (`1..=300`).
    #[must_use]
    pub fn new(seconds: u32) -> Self {
        let clamped = u64::from(seconds.clamp(1, 300));
        Self {
            max_duration_ns: clamped.saturating_mul(1_000_000_000),
            frames: VecDeque::new(),
            audio: VecDeque::new(),
        }
    }

    /// Returns the number of buffered video frames.
    #[inline]
    #[must_use]
    pub fn frame_count(&self) -> usize {
        self.frames.len()
    }

    /// Returns the number of buffered audio packets.
    #[inline]
    #[must_use]
    pub fn audio_count(&self) -> usize {
        self.audio.len()
    }

    /// Appends a shared video frame and evicts frames older than the replay window.
    pub fn push_frame(&mut self, frame: Arc<CapturedFrame>) {
        let newest_ts = frame.timestamp_ns;
        self.frames.push_back(frame);
        let cutoff = newest_ts.saturating_sub(self.max_duration_ns);
        while let Some(front) = self.frames.front() {
            if front.timestamp_ns < cutoff && self.frames.len() > 1 {
                self.frames.pop_front();
            } else {
                break;
            }
        }
    }

    /// Appends an audio packet and evicts packets older than the replay window.
    pub fn push_audio(&mut self, buffer: AudioBuffer) {
        let newest_ts = buffer.timestamp_ns;
        self.audio.push_back(buffer);
        let cutoff = newest_ts.saturating_sub(self.max_duration_ns);
        while let Some(front) = self.audio.front() {
            if front.timestamp_ns < cutoff && self.audio.len() > 1 {
                self.audio.pop_front();
            } else {
                break;
            }
        }
    }

    /// Clears all buffered replay media.
    pub fn clear(&mut self) {
        self.frames.clear();
        self.audio.clear();
    }

    /// Flushes the buffered frames and audio into a playable replay file via [`FfmpegRecorder`].
    pub fn save_replay(&self, mut config: RecordingConfig) -> Result<RecordingSummary> {
        let Some(first) = self.frames.front() else {
            return Err(RustyObsError::OutputFailed(
                "replay buffer is empty; start capture first".to_owned(),
            ));
        };

        config.width = first.width;
        config.height = first.height;
        config.include_audio = !self.audio.is_empty();

        let mut recorder = FfmpegRecorder::start(config.clone(), first.width, first.height)?;
        for buf in &self.audio {
            recorder.push_audio_buffer(buf.clone());
        }

        let step = Duration::from_nanos(1_000_000_000_u64 / u64::from(config.fps.max(1)));
        for frame in &self.frames {
            recorder.push_shared_video_frame(Arc::clone(frame));
            std::thread::sleep(step / 2);
        }

        recorder.stop()
    }
}
