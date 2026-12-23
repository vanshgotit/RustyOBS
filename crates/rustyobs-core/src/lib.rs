//! Platform-independent application core for rustyOBS.
//!
//! This crate intentionally has **no dependency on GPUI** or any UI toolkit.
//! The UI communicates with the core exclusively through explicit [`AppCommand`]
//! values and consumes resulting [`AppEvent`] values.

pub mod app;
pub mod audio;
pub mod capture;
pub mod config;
pub mod core;
pub mod encoder;
pub mod error;
pub mod platform;
pub mod renderer;
pub mod scenes;
pub mod streaming;
pub mod video;

pub use crate::app::AppState;
pub use crate::audio::{
    AudioBuffer, AudioCaptureEvent, AudioChannel, AudioDeviceInfo, AudioMixer, AudioRingBuffer,
    AudioSampleFormat, CpalAudioEngine, compute_peak_percent, resample_linear,
};
pub use crate::config::AppConfig;
pub use crate::core::{
    AppCommand, AppEvent, AudioChannelId, CaptureState, RecordingState, SceneId, SourceId,
    StreamingState,
};
pub use crate::encoder::{
    AudioCodec, FfmpegRecorder, MediaClock, OutputContainer, RecordingConfig, RecordingSummary,
    TimestampTracker, VideoCodec, default_recordings_dir, recover_incomplete_recordings,
};
pub use crate::error::{Result, RustyObsError};
pub use crate::scenes::{Scene, SceneCollection, Source, SourceKind, SourceTransform};
