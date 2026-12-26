//! Core domain identifiers, lifecycle states, commands, and events.

pub mod hotkeys;

use std::fmt;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

pub use self::hotkeys::{HotkeyAction, HotkeyBinding, HotkeyMap};
pub use crate::audio::AudioFilterConfig;
pub use crate::error::{Result, RustyObsError};
use crate::scenes::{BlendMode, SceneTransition, SourceKind, SourceTransform};
use crate::video::VideoFilterConfig;

/// Strongly-typed identifier for a [`crate::scenes::Scene`].
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[repr(transparent)]
pub struct SceneId(String);

impl SceneId {
    /// Creates a new scene identifier from a non-empty string.
    #[must_use]
    pub fn new(id: impl Into<String>) -> Self {
        Self(id.into())
    }

    /// Returns the identifier as a string slice.
    #[inline]
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for SceneId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// Strongly-typed identifier for a [`crate::scenes::Source`].
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[repr(transparent)]
pub struct SourceId(String);

impl SourceId {
    /// Creates a new source identifier from a non-empty string.
    #[must_use]
    pub fn new(id: impl Into<String>) -> Self {
        Self(id.into())
    }

    /// Returns the identifier as a string slice.
    #[inline]
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for SourceId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// Strongly-typed identifier for an [`crate::audio::AudioChannel`].
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[repr(transparent)]
pub struct AudioChannelId(String);

impl AudioChannelId {
    /// Creates a new audio channel identifier from a string.
    #[must_use]
    pub fn new(id: impl Into<String>) -> Self {
        Self(id.into())
    }

    /// Returns the identifier as a string slice.
    #[inline]
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for AudioChannelId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// Lifecycle state of the screen/window capture subsystem.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum CaptureState {
    #[default]
    Idle,
    Starting,
    Active,
    Stopping,
}

/// Lifecycle state of the recording pipeline.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum RecordingState {
    #[default]
    Stopped,
    Starting,
    Recording,
    Paused,
    Stopping,
}

/// Lifecycle state of the live streaming pipeline.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum StreamingState {
    #[default]
    Offline,
    Connecting,
    Live,
    Stopping,
}

/// Explicit commands dispatched from the UI or automation into [`crate::AppState`].
#[derive(Debug, Clone, PartialEq)]
pub enum AppCommand {
    StartCapture,
    StopCapture,
    StartRecording,
    PauseRecording,
    ResumeRecording,
    StopRecording,
    StartStreaming,
    StopStreaming,
    SelectScene {
        scene_id: SceneId,
    },
    CreateScene {
        name: String,
    },
    DuplicateScene {
        scene_id: SceneId,
    },
    DeleteScene {
        scene_id: SceneId,
    },
    RenameScene {
        scene_id: SceneId,
        name: String,
    },
    ReorderScene {
        scene_id: SceneId,
        new_index: usize,
    },
    SetTransition {
        transition: SceneTransition,
    },
    SetSceneTransitionOverride {
        scene_id: SceneId,
        transition: Option<SceneTransition>,
    },
    SetSceneFilters {
        scene_id: SceneId,
        filters: Vec<VideoFilterConfig>,
    },
    AddSource {
        scene_id: SceneId,
        name: String,
    },
    AddOverlaySource {
        scene_id: SceneId,
        name: String,
        kind: SourceKind,
        transform: SourceTransform,
    },
    RemoveSource {
        scene_id: SceneId,
        source_id: SourceId,
    },
    RenameSource {
        scene_id: SceneId,
        source_id: SourceId,
        name: String,
    },
    DuplicateSource {
        scene_id: SceneId,
        source_id: SourceId,
    },
    SetSourceLocked {
        scene_id: SceneId,
        source_id: SourceId,
        locked: bool,
    },
    SetSourceFilePath {
        scene_id: SceneId,
        source_id: SourceId,
        path: Option<PathBuf>,
    },
    RelinkSourceFile {
        scene_id: SceneId,
        source_id: SourceId,
        path: PathBuf,
    },
    GroupSources {
        scene_id: SceneId,
        source_ids: Vec<SourceId>,
    },
    UngroupSources {
        scene_id: SceneId,
        source_ids: Vec<SourceId>,
    },
    SetSourceBlendMode {
        scene_id: SceneId,
        source_id: SourceId,
        blend_mode: BlendMode,
    },
    SetSourceEnabled {
        scene_id: SceneId,
        source_id: SourceId,
        enabled: bool,
    },
    UpdateSourceTransform {
        scene_id: SceneId,
        source_id: SourceId,
        transform: SourceTransform,
    },
    ReorderSource {
        scene_id: SceneId,
        source_id: SourceId,
        new_index: usize,
    },
    SetAudioVolume {
        channel_id: AudioChannelId,
        volume_percent: u8,
    },
    SetAudioMuted {
        channel_id: AudioChannelId,
        muted: bool,
    },
    SetAudioFilter {
        channel_id: AudioChannelId,
        filter: AudioFilterConfig,
    },
}

/// Structured events emitted after [`crate::AppState`] processes a command.
#[derive(Debug, Clone, PartialEq)]
pub enum AppEvent {
    CaptureStarted,
    CaptureStopped,
    RecordingStarted,
    RecordingPaused,
    RecordingResumed,
    RecordingStopped,
    StreamingStarted,
    StreamingStopped,
    ActiveSceneChanged {
        scene_id: SceneId,
    },
    SceneCreated {
        scene_id: SceneId,
        name: String,
    },
    SceneDeleted {
        scene_id: SceneId,
    },
    SceneRenamed {
        scene_id: SceneId,
        name: String,
    },
    SceneReordered {
        scene_id: SceneId,
        new_index: usize,
    },
    TransitionChanged {
        transition: SceneTransition,
    },
    SceneTransitionOverrideChanged {
        scene_id: SceneId,
        transition: Option<SceneTransition>,
    },
    SceneFiltersChanged {
        scene_id: SceneId,
        filters: Vec<VideoFilterConfig>,
    },
    SourceAdded {
        scene_id: SceneId,
        source_id: SourceId,
        name: String,
    },
    SourceRemoved {
        scene_id: SceneId,
        source_id: SourceId,
    },
    SourceRenamed {
        scene_id: SceneId,
        source_id: SourceId,
        name: String,
    },
    SourceLockedChanged {
        scene_id: SceneId,
        source_id: SourceId,
        locked: bool,
    },
    SourceFilePathChanged {
        scene_id: SceneId,
        source_id: SourceId,
        path: Option<PathBuf>,
    },
    SourcesGrouped {
        scene_id: SceneId,
        group_id: String,
        source_ids: Vec<SourceId>,
    },
    SourcesUngrouped {
        scene_id: SceneId,
        source_ids: Vec<SourceId>,
    },
    SourceBlendModeChanged {
        scene_id: SceneId,
        source_id: SourceId,
        blend_mode: BlendMode,
    },
    SourceEnabledChanged {
        scene_id: SceneId,
        source_id: SourceId,
        enabled: bool,
    },
    SourceTransformUpdated {
        scene_id: SceneId,
        source_id: SourceId,
        transform: SourceTransform,
    },
    SourceReordered {
        scene_id: SceneId,
        source_id: SourceId,
        new_index: usize,
    },
    AudioVolumeChanged {
        channel_id: AudioChannelId,
        volume_percent: u8,
    },
    AudioMutedChanged {
        channel_id: AudioChannelId,
        muted: bool,
    },
    AudioFilterChanged {
        channel_id: AudioChannelId,
        filter: AudioFilterConfig,
    },
}
