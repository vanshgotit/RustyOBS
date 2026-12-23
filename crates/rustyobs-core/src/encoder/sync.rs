//! Shared media clock and A/V timestamp synchronization.

use std::time::Instant;

/// Monotonic media clock shared across video and audio recording pipelines.
#[derive(Debug, Clone)]
pub struct MediaClock {
    origin: Instant,
}

impl Default for MediaClock {
    fn default() -> Self {
        Self::new()
    }
}

impl MediaClock {
    /// Starts a new media clock anchored at `Instant::now()`.
    #[must_use]
    pub fn new() -> Self {
        Self {
            origin: Instant::now(),
        }
    }

    /// Elapsed nanoseconds since the recording session started.
    #[inline]
    #[must_use]
    pub fn elapsed_ns(&self) -> u64 {
        self.origin.elapsed().as_nanos() as u64
    }

    /// Computes presentation timestamp in nanoseconds for `frame_index` at `fps`.
    #[inline]
    #[must_use]
    pub fn pts_for_frame(frame_index: u64, fps: u32) -> u64 {
        let fps_u64 = u64::from(fps.max(1));
        frame_index.saturating_mul(1_000_000_000) / fps_u64
    }

    /// Signed A/V drift in milliseconds (`video_ts_ns - audio_ts_ns`).
    #[inline]
    #[must_use]
    pub fn av_drift_ms(video_ts_ns: u64, audio_ts_ns: u64) -> i64 {
        let diff_ns = (video_ts_ns as i128) - (audio_ts_ns as i128);
        (diff_ns / 1_000_000) as i64
    }

    /// Returns `true` if A/V drift is within `tolerance_ms`.
    #[inline]
    #[must_use]
    pub fn is_within_tolerance(video_ts_ns: u64, audio_ts_ns: u64, tolerance_ms: i64) -> bool {
        Self::av_drift_ms(video_ts_ns, audio_ts_ns).abs() <= tolerance_ms.abs()
    }
}

/// Tracks monotonic timestamps and pacing statistics during a recording session.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct TimestampTracker {
    pub last_video_pts_ns: Option<u64>,
    pub last_audio_pts_ns: Option<u64>,
    pub video_frames_encoded: u64,
    pub duplicated_frames: u64,
    pub dropped_frames: u64,
}

impl TimestampTracker {
    /// Records an encoded video frame timestamp, enforcing monotonic progression.
    pub fn record_video_pts(&mut self, pts_ns: u64) -> u64 {
        let monotonic = match self.last_video_pts_ns {
            Some(prev) if pts_ns <= prev => prev.saturating_add(1),
            _ => pts_ns,
        };
        self.last_video_pts_ns = Some(monotonic);
        self.video_frames_encoded += 1;
        monotonic
    }

    /// Records an encoded audio buffer timestamp, enforcing monotonic progression.
    pub fn record_audio_pts(&mut self, pts_ns: u64) -> u64 {
        let monotonic = match self.last_audio_pts_ns {
            Some(prev) if pts_ns <= prev => prev.saturating_add(1),
            _ => pts_ns,
        };
        self.last_audio_pts_ns = Some(monotonic);
        monotonic
    }
}
