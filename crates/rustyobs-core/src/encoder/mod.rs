//! Media encoding, hardware acceleration, replay buffering, A/V sync, and muxing.

pub mod ffmpeg;
pub mod hw;
pub mod recording;
pub mod replay;
pub mod sync;

use serde::{Deserialize, Serialize};

pub use self::ffmpeg::{FfmpegRecorder, RecordingSummary, find_ffmpeg_binary};
pub use self::hw::{AvailableEncoders, EncoderProfile, append_video_codec_args};
pub use self::recording::{
    AudioCodec, AudioTrackMode, RecordingConfig, RecordingSessionFiles, VideoCodec,
    default_recordings_dir, recover_incomplete_recordings,
};
pub use self::replay::ReplayBuffer;
pub use self::sync::{MediaClock, TimestampTracker};

/// Container formats for local recording.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum OutputContainer {
    #[default]
    Mkv,
    Mp4,
}

impl OutputContainer {
    /// File extension for this container format.
    #[inline]
    #[must_use]
    pub const fn extension(self) -> &'static str {
        match self {
            Self::Mkv => "mkv",
            Self::Mp4 => "mp4",
        }
    }
}
