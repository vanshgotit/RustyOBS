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
pub mod plugins;
pub mod renderer;
pub mod scenes;
pub mod streaming;
pub mod video;

pub use crate::app::AppState;
pub use crate::audio::{
    AudioBuffer, AudioCaptureEvent, AudioChannel, AudioDeviceInfo, AudioFilterConfig,
    AudioFilterProcessor, AudioMixer, AudioRingBuffer, AudioSampleFormat, CpalAudioEngine,
    compute_peak_percent, resample_linear,
};
pub use crate::config::{
    AppConfig, CONFIG_SCHEMA_VERSION, ProfileManager, StudioProfile, default_config_dir,
    default_config_path,
};
pub use crate::core::{
    AppCommand, AppEvent, AudioChannelId, CaptureState, HotkeyAction, HotkeyBinding, HotkeyMap,
    RecordingState, SceneId, SourceId, StreamingState,
};
pub use crate::encoder::{
    AudioCodec, AudioTrackMode, AvailableEncoders, EncoderProfile, FfmpegRecorder, MediaClock,
    OutputContainer, RecordingConfig, RecordingSummary, ReplayBuffer, TimestampTracker, VideoCodec,
    default_recordings_dir, recover_incomplete_recordings,
};
pub use crate::error::{Result, RustyObsError};
pub use crate::plugins::{PluginCapability, PluginHost, PluginManifest, RustyObsPlugin};
pub use crate::scenes::{
    BlendMode, MissingSourceFile, Scene, SceneCollection, SceneTransition, Source, SourceCrop,
    SourceKind, SourceTransform, TransitionKind, default_scenes_path,
};
pub use crate::streaming::{FfmpegStreamer, SecretKey, StreamConfig, StreamStats};
