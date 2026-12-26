//! Centralized application state and command orchestration.

use crate::audio::AudioMixer;
use crate::config::AppConfig;
use crate::core::{AppCommand, AppEvent, CaptureState, RecordingState, StreamingState};
use crate::error::{Result, RustyObsError};
use crate::plugins::PluginHost;
use crate::scenes::SceneCollection;

/// Single source of truth for rustyOBS application state.
///
/// Kept independent of GPUI so state transitions can be unit tested directly
/// without initializing a window or graphics context.
#[derive(Debug, Clone, PartialEq)]
pub struct AppState {
    pub config: AppConfig,
    pub scenes: SceneCollection,
    pub audio_mixer: AudioMixer,
    pub capture_state: CaptureState,
    pub recording_state: RecordingState,
    pub streaming_state: StreamingState,
}

impl Default for AppState {
    fn default() -> Self {
        Self::new(AppConfig::default())
    }
}

impl AppState {
    /// Creates a new application state initialized with `config` and a default scene.
    #[must_use]
    pub fn new(config: AppConfig) -> Self {
        Self {
            config,
            scenes: SceneCollection::default(),
            audio_mixer: AudioMixer::default(),
            capture_state: CaptureState::Idle,
            recording_state: RecordingState::Stopped,
            streaming_state: StreamingState::Offline,
        }
    }

    /// Processes a single [`AppCommand`], updating state atomically and returning
    /// any emitted [`AppEvent`]s.
    pub fn apply(&mut self, command: AppCommand) -> Result<Vec<AppEvent>> {
        self.apply_inner(command)
    }

    /// Processes a single [`AppCommand`] and dispatches emitted events to a
    /// panic-isolated [`PluginHost`].
    pub fn apply_with_plugins(
        &mut self,
        command: AppCommand,
        plugins: &mut PluginHost,
    ) -> Result<Vec<AppEvent>> {
        let events = self.apply_inner(command)?;
        for event in &events {
            plugins.dispatch_event(event);
        }
        Ok(events)
    }

    fn apply_inner(&mut self, command: AppCommand) -> Result<Vec<AppEvent>> {
        match command {
            AppCommand::StartCapture => {
                if self.capture_state != CaptureState::Idle {
                    return Err(RustyObsError::InvalidStateTransition(format!(
                        "cannot start capture from {:?}",
                        self.capture_state
                    )));
                }
                self.capture_state = CaptureState::Active;
                tracing::debug!(state = ?self.capture_state, "capture started");
                Ok(vec![AppEvent::CaptureStarted])
            }
            AppCommand::StopCapture => {
                if self.capture_state != CaptureState::Active {
                    return Err(RustyObsError::InvalidStateTransition(format!(
                        "cannot stop capture from {:?}",
                        self.capture_state
                    )));
                }
                self.capture_state = CaptureState::Idle;
                tracing::debug!(state = ?self.capture_state, "capture stopped");
                Ok(vec![AppEvent::CaptureStopped])
            }
            AppCommand::StartRecording => {
                if self.recording_state != RecordingState::Stopped {
                    return Err(RustyObsError::InvalidStateTransition(format!(
                        "cannot start recording from {:?}",
                        self.recording_state
                    )));
                }
                self.recording_state = RecordingState::Recording;
                tracing::debug!(state = ?self.recording_state, "recording started");
                Ok(vec![AppEvent::RecordingStarted])
            }
            AppCommand::PauseRecording => {
                if self.recording_state != RecordingState::Recording {
                    return Err(RustyObsError::InvalidStateTransition(format!(
                        "cannot pause recording from {:?}",
                        self.recording_state
                    )));
                }
                self.recording_state = RecordingState::Paused;
                tracing::debug!(state = ?self.recording_state, "recording paused");
                Ok(vec![AppEvent::RecordingPaused])
            }
            AppCommand::ResumeRecording => {
                if self.recording_state != RecordingState::Paused {
                    return Err(RustyObsError::InvalidStateTransition(format!(
                        "cannot resume recording from {:?}",
                        self.recording_state
                    )));
                }
                self.recording_state = RecordingState::Recording;
                tracing::debug!(state = ?self.recording_state, "recording resumed");
                Ok(vec![AppEvent::RecordingResumed])
            }
            AppCommand::StopRecording => {
                if !matches!(
                    self.recording_state,
                    RecordingState::Recording | RecordingState::Paused
                ) {
                    return Err(RustyObsError::InvalidStateTransition(format!(
                        "cannot stop recording from {:?}",
                        self.recording_state
                    )));
                }
                self.recording_state = RecordingState::Stopped;
                tracing::debug!(state = ?self.recording_state, "recording stopped");
                Ok(vec![AppEvent::RecordingStopped])
            }
            AppCommand::StartStreaming => {
                if self.streaming_state != StreamingState::Offline {
                    return Err(RustyObsError::InvalidStateTransition(format!(
                        "cannot start streaming from {:?}",
                        self.streaming_state
                    )));
                }
                self.streaming_state = StreamingState::Live;
                tracing::debug!(state = ?self.streaming_state, "streaming started");
                Ok(vec![AppEvent::StreamingStarted])
            }
            AppCommand::StopStreaming => {
                if self.streaming_state != StreamingState::Live {
                    return Err(RustyObsError::InvalidStateTransition(format!(
                        "cannot stop streaming from {:?}",
                        self.streaming_state
                    )));
                }
                self.streaming_state = StreamingState::Offline;
                tracing::debug!(state = ?self.streaming_state, "streaming stopped");
                Ok(vec![AppEvent::StreamingStopped])
            }
            AppCommand::SelectScene { scene_id } => {
                self.scenes.set_active_scene(&scene_id)?;
                Ok(vec![AppEvent::ActiveSceneChanged { scene_id }])
            }
            AppCommand::CreateScene { name } => {
                let scene_id = self.scenes.create_scene(name.clone())?;
                let stored_name = self
                    .scenes
                    .get(&scene_id)
                    .map(|s| s.name.clone())
                    .unwrap_or(name);
                Ok(vec![AppEvent::SceneCreated {
                    scene_id,
                    name: stored_name,
                }])
            }
            AppCommand::DuplicateScene { scene_id } => {
                let (new_id, name) = self.scenes.duplicate_scene(&scene_id)?;
                Ok(vec![AppEvent::SceneCreated {
                    scene_id: new_id,
                    name,
                }])
            }
            AppCommand::DeleteScene { scene_id } => {
                let prev_active = self.scenes.active_scene_id().cloned();
                self.scenes.delete_scene(&scene_id)?;
                let mut events = vec![AppEvent::SceneDeleted { scene_id }];
                if self.scenes.active_scene_id() != prev_active.as_ref()
                    && let Some(active) = self.scenes.active_scene_id()
                {
                    events.push(AppEvent::ActiveSceneChanged {
                        scene_id: active.clone(),
                    });
                }
                Ok(events)
            }
            AppCommand::RenameScene { scene_id, name } => {
                let updated = self.scenes.rename_scene(&scene_id, name)?;
                Ok(vec![AppEvent::SceneRenamed {
                    scene_id,
                    name: updated,
                }])
            }
            AppCommand::ReorderScene {
                scene_id,
                new_index,
            } => {
                let target = self.scenes.reorder_scene(&scene_id, new_index)?;
                Ok(vec![AppEvent::SceneReordered {
                    scene_id,
                    new_index: target,
                }])
            }
            AppCommand::SetTransition { transition } => {
                self.scenes.transition = transition.clone();
                Ok(vec![AppEvent::TransitionChanged { transition }])
            }
            AppCommand::SetSceneTransitionOverride {
                scene_id,
                transition,
            } => {
                self.scenes
                    .set_scene_transition_override(&scene_id, transition.clone())?;
                Ok(vec![AppEvent::SceneTransitionOverrideChanged {
                    scene_id,
                    transition,
                }])
            }
            AppCommand::SetSceneFilters { scene_id, filters } => {
                self.scenes.set_scene_filters(&scene_id, filters.clone())?;
                Ok(vec![AppEvent::SceneFiltersChanged { scene_id, filters }])
            }
            AppCommand::AddSource { scene_id, name } => {
                let (source_id, stored_name) = self.scenes.add_source(&scene_id, name)?;
                Ok(vec![AppEvent::SourceAdded {
                    scene_id,
                    source_id,
                    name: stored_name,
                }])
            }
            AppCommand::AddOverlaySource {
                scene_id,
                name,
                kind,
                transform,
            } => {
                let (source_id, stored_name) = self
                    .scenes
                    .add_source_with_kind(&scene_id, name, kind, transform)?;
                Ok(vec![AppEvent::SourceAdded {
                    scene_id,
                    source_id,
                    name: stored_name,
                }])
            }
            AppCommand::RemoveSource {
                scene_id,
                source_id,
            } => {
                self.scenes.remove_source(&scene_id, &source_id)?;
                Ok(vec![AppEvent::SourceRemoved {
                    scene_id,
                    source_id,
                }])
            }
            AppCommand::RenameSource {
                scene_id,
                source_id,
                name,
            } => {
                let name = self.scenes.rename_source(&scene_id, &source_id, name)?;
                Ok(vec![AppEvent::SourceRenamed {
                    scene_id,
                    source_id,
                    name,
                }])
            }
            AppCommand::DuplicateSource {
                scene_id,
                source_id,
            } => {
                let (new_id, name) = self.scenes.duplicate_source(&scene_id, &source_id)?;
                Ok(vec![AppEvent::SourceAdded {
                    scene_id,
                    source_id: new_id,
                    name,
                }])
            }
            AppCommand::SetSourceLocked {
                scene_id,
                source_id,
                locked,
            } => {
                self.scenes
                    .set_source_locked(&scene_id, &source_id, locked)?;
                Ok(vec![AppEvent::SourceLockedChanged {
                    scene_id,
                    source_id,
                    locked,
                }])
            }
            AppCommand::SetSourceFilePath {
                scene_id,
                source_id,
                path,
            } => {
                self.scenes
                    .set_source_file_path(&scene_id, &source_id, path.clone())?;
                Ok(vec![AppEvent::SourceFilePathChanged {
                    scene_id,
                    source_id,
                    path,
                }])
            }
            AppCommand::RelinkSourceFile {
                scene_id,
                source_id,
                path,
            } => {
                self.scenes
                    .relink_source_file(&scene_id, &source_id, path.clone())?;
                Ok(vec![AppEvent::SourceFilePathChanged {
                    scene_id,
                    source_id,
                    path: Some(path),
                }])
            }
            AppCommand::GroupSources {
                scene_id,
                source_ids,
            } => {
                let group_id = self.scenes.group_sources(&scene_id, &source_ids)?;
                Ok(vec![AppEvent::SourcesGrouped {
                    scene_id,
                    group_id,
                    source_ids,
                }])
            }
            AppCommand::UngroupSources {
                scene_id,
                source_ids,
            } => {
                self.scenes.ungroup_sources(&scene_id, &source_ids)?;
                Ok(vec![AppEvent::SourcesUngrouped {
                    scene_id,
                    source_ids,
                }])
            }
            AppCommand::SetSourceBlendMode {
                scene_id,
                source_id,
                blend_mode,
            } => {
                self.scenes
                    .set_source_blend_mode(&scene_id, &source_id, blend_mode)?;
                Ok(vec![AppEvent::SourceBlendModeChanged {
                    scene_id,
                    source_id,
                    blend_mode,
                }])
            }
            AppCommand::SetSourceEnabled {
                scene_id,
                source_id,
                enabled,
            } => {
                self.scenes
                    .set_source_enabled(&scene_id, &source_id, enabled)?;
                Ok(vec![AppEvent::SourceEnabledChanged {
                    scene_id,
                    source_id,
                    enabled,
                }])
            }
            AppCommand::UpdateSourceTransform {
                scene_id,
                source_id,
                transform,
            } => {
                let clamped = self
                    .scenes
                    .update_source_transform(&scene_id, &source_id, transform)?;
                Ok(vec![AppEvent::SourceTransformUpdated {
                    scene_id,
                    source_id,
                    transform: clamped,
                }])
            }
            AppCommand::ReorderSource {
                scene_id,
                source_id,
                new_index,
            } => {
                let target = self
                    .scenes
                    .reorder_source(&scene_id, &source_id, new_index)?;
                Ok(vec![AppEvent::SourceReordered {
                    scene_id,
                    source_id,
                    new_index: target,
                }])
            }
            AppCommand::SetAudioVolume {
                channel_id,
                volume_percent,
            } => {
                self.audio_mixer.set_volume(&channel_id, volume_percent)?;
                Ok(vec![AppEvent::AudioVolumeChanged {
                    channel_id,
                    volume_percent,
                }])
            }
            AppCommand::SetAudioMuted { channel_id, muted } => {
                self.audio_mixer.set_muted(&channel_id, muted)?;
                Ok(vec![AppEvent::AudioMutedChanged { channel_id, muted }])
            }
            AppCommand::SetAudioFilter { channel_id, filter } => {
                self.audio_mixer.set_filter(&channel_id, filter)?;
                Ok(vec![AppEvent::AudioFilterChanged { channel_id, filter }])
            }
        }
    }
}
