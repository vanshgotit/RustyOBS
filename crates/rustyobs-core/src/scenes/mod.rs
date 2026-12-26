//! Scene and source domain models, transforms, transitions, and collection persistence.

use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::core::{SceneId, SourceId};
use crate::error::{Result, RustyObsError};
use crate::video::VideoFilterConfig;

/// Normalized (`0.0..=0.45`) edge crop fractions applied to a source.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct SourceCrop {
    pub left: f32,
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
}

impl SourceCrop {
    /// Clamps crop values so opposite edges never overlap or invert.
    #[must_use]
    pub fn clamped(self) -> Self {
        Self {
            left: self.left.clamp(0.0, 0.45),
            top: self.top.clamp(0.0, 0.45),
            right: self.right.clamp(0.0, 0.45),
            bottom: self.bottom.clamp(0.0, 0.45),
        }
    }

    /// Returns the remaining visible fraction `(width_frac, height_frac)`.
    #[must_use]
    pub fn visible_fraction(self) -> (f32, f32) {
        let c = self.clamped();
        (
            (1.0 - c.left - c.right).max(0.05),
            (1.0 - c.top - c.bottom).max(0.05),
        )
    }
}

/// Normalized (`0.0..=1.0`) position, size, and crop of a source within the canvas.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct SourceTransform {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    pub preserve_aspect: bool,
    #[serde(default)]
    pub crop: SourceCrop,
    #[serde(default)]
    pub rotation_deg: f32,
    #[serde(default)]
    pub flip_horizontal: bool,
    #[serde(default)]
    pub flip_vertical: bool,
}

impl Default for SourceTransform {
    fn default() -> Self {
        Self {
            x: 0.0,
            y: 0.0,
            width: 1.0,
            height: 1.0,
            preserve_aspect: true,
            crop: SourceCrop::default(),
            rotation_deg: 0.0,
            flip_horizontal: false,
            flip_vertical: false,
        }
    }
}

impl SourceTransform {
    /// Clamps position, size, crop, and rotation to valid normalized canvas bounds.
    #[must_use]
    pub fn clamped(self) -> Self {
        let width = self.width.clamp(0.1, 1.0);
        let height = self.height.clamp(0.1, 1.0);
        let x = self.x.clamp(0.0, (1.0 - width).max(0.0));
        let y = self.y.clamp(0.0, (1.0 - height).max(0.0));
        let rotation_deg = if self.rotation_deg.is_finite() {
            self.rotation_deg.rem_euclid(360.0)
        } else {
            0.0
        };
        Self {
            x,
            y,
            width,
            height,
            preserve_aspect: self.preserve_aspect,
            crop: self.crop.clamped(),
            rotation_deg,
            flip_horizontal: self.flip_horizontal,
            flip_vertical: self.flip_vertical,
        }
    }
}

/// Built-in and custom scene transition styles.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum TransitionKind {
    Cut,
    #[default]
    Fade,
    SlideLeft,
    SlideRight,
    SlideUp,
    SlideDown,
    SwipeLeft,
    SwipeRight,
    SwipeUp,
    SwipeDown,
    Zoom,
    FadeToColor,
    LumaWipe,
    Stinger,
}

/// Pixel blend operation used when compositing a source over earlier layers.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum BlendMode {
    #[default]
    Normal,
    Add,
    Subtract,
    Screen,
    Multiply,
    Lighten,
    Darken,
}

impl BlendMode {
    #[must_use]
    pub const fn next(self) -> Self {
        match self {
            Self::Normal => Self::Add,
            Self::Add => Self::Subtract,
            Self::Subtract => Self::Screen,
            Self::Screen => Self::Multiply,
            Self::Multiply => Self::Lighten,
            Self::Lighten => Self::Darken,
            Self::Darken => Self::Normal,
        }
    }
}

impl TransitionKind {
    /// Human-readable transition name.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Cut => "Cut",
            Self::Fade => "Fade",
            Self::SlideLeft => "Slide Left",
            Self::SlideRight => "Slide Right",
            Self::SlideUp => "Slide Up",
            Self::SlideDown => "Slide Down",
            Self::SwipeLeft => "Swipe Left",
            Self::SwipeRight => "Swipe Right",
            Self::SwipeUp => "Swipe Up",
            Self::SwipeDown => "Swipe Down",
            Self::Zoom => "Zoom",
            Self::FadeToColor => "Fade to Color",
            Self::LumaWipe => "Luma Wipe",
            Self::Stinger => "Stinger",
        }
    }

    /// Cycles to the next transition style.
    #[must_use]
    pub const fn next(self) -> Self {
        match self {
            Self::Cut => Self::Fade,
            Self::Fade => Self::SlideLeft,
            Self::SlideLeft => Self::SlideRight,
            Self::SlideRight => Self::SlideUp,
            Self::SlideUp => Self::SlideDown,
            Self::SlideDown => Self::SwipeLeft,
            Self::SwipeLeft => Self::SwipeRight,
            Self::SwipeRight => Self::SwipeUp,
            Self::SwipeUp => Self::SwipeDown,
            Self::SwipeDown => Self::Zoom,
            Self::Zoom => Self::FadeToColor,
            Self::FadeToColor => Self::LumaWipe,
            Self::LumaWipe => Self::Stinger,
            Self::Stinger => Self::Cut,
        }
    }
}

/// Active transition settings used when switching scenes.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SceneTransition {
    pub kind: TransitionKind,
    pub duration_ms: u32,
    #[serde(default = "default_transition_color")]
    pub color_hex: u32,
    #[serde(default = "default_transition_peak")]
    pub peak_percent: u8,
    #[serde(default)]
    pub luma_mask_path: Option<PathBuf>,
    #[serde(default)]
    pub luma_softness: f32,
    #[serde(default)]
    pub luma_invert: bool,
    #[serde(default)]
    pub stinger_video_path: Option<PathBuf>,
    #[serde(default)]
    pub stinger_audio_path: Option<PathBuf>,
    #[serde(default = "default_stinger_point")]
    pub stinger_point_percent: u8,
    #[serde(default)]
    pub stinger_audio_fade_ms: u32,
}

const fn default_transition_color() -> u32 {
    0x000000
}
const fn default_transition_peak() -> u8 {
    50
}
const fn default_stinger_point() -> u8 {
    50
}

impl Default for SceneTransition {
    fn default() -> Self {
        Self {
            kind: TransitionKind::Fade,
            duration_ms: 250,
            color_hex: default_transition_color(),
            peak_percent: default_transition_peak(),
            luma_mask_path: None,
            luma_softness: 0.1,
            luma_invert: false,
            stinger_video_path: None,
            stinger_audio_path: None,
            stinger_point_percent: default_stinger_point(),
            stinger_audio_fade_ms: 0,
        }
    }
}

/// Visual source kind used by the preview compositor.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum SourceKind {
    #[default]
    LiveCapture,
    /// A Windows game window captured with the selected Windows capture API.
    GameCapture {
        window_id: u32,
        #[serde(default)]
        backend: GameCaptureBackend,
    },
    /// A microphone or line input routed to the studio audio mixer.
    AudioInput {
        device_id: String,
    },
    /// System loopback audio routed to the studio audio mixer.
    SystemAudio,
    /// A video capture card exposed as a camera device.
    CaptureCardDevice {
        device_id: String,
    },
    Webcam {
        device_id: String,
    },
    ColorOverlay {
        color_hex: u32,
    },
    NestedScene {
        scene_id: SceneId,
    },
    Text {
        text: String,
        color_hex: u32,
    },
    ImageFile {
        path: PathBuf,
    },
    /// Rotating sequence of images, in display order.
    ImageSlideShow {
        paths: Vec<PathBuf>,
        #[serde(default = "default_slideshow_interval")]
        interval_ms: u64,
    },
    MediaFile {
        path: PathBuf,
    },
    Browser {
        url: String,
        width: u32,
        height: u32,
    },
    /// Syphon server UUID and display name used to reconnect on launch.
    SyphonClient {
        #[serde(default)]
        server_uuid: String,
        server_name: String,
    },
}

/// Capture API used by a Windows game capture source.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum GameCaptureBackend {
    /// Capture the selected window using Windows Graphics Capture.
    #[default]
    Wgc,
    /// Capture the display containing the selected window using desktop duplication.
    Dxgi,
}

const fn default_slideshow_interval() -> u64 {
    5_000
}

/// A visual or audio source belonging to a [`Scene`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Source {
    pub id: SourceId,
    pub name: String,
    pub enabled: bool,
    /// Prevents accidental changes to this source in editing workflows.
    #[serde(default)]
    pub locked: bool,
    pub kind: SourceKind,
    #[serde(default)]
    pub blend_mode: BlendMode,
    #[serde(default)]
    pub group_id: Option<String>,
    /// Optional media path, retained for import and missing-file recovery.
    #[serde(default)]
    pub file_path: Option<PathBuf>,
    pub transform: SourceTransform,
}

/// File-backed source reference whose path no longer resolves on disk.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MissingSourceFile {
    pub scene_id: SceneId,
    pub source_id: SourceId,
    pub source_name: String,
    pub path: PathBuf,
}

impl Source {
    /// Creates a new enabled source with full-canvas default transform.
    #[must_use]
    pub fn new(id: SourceId, name: impl Into<String>) -> Self {
        Self {
            id,
            name: name.into(),
            enabled: true,
            locked: false,
            kind: SourceKind::LiveCapture,
            blend_mode: BlendMode::Normal,
            group_id: None,
            file_path: None,
            transform: SourceTransform::default(),
        }
    }

    /// Creates a new enabled source with an explicit [`SourceKind`] and [`SourceTransform`].
    #[must_use]
    pub fn with_kind_and_transform(
        id: SourceId,
        name: impl Into<String>,
        kind: SourceKind,
        transform: SourceTransform,
    ) -> Self {
        let file_path = match &kind {
            SourceKind::ImageFile { path } | SourceKind::MediaFile { path } => Some(path.clone()),
            SourceKind::ImageSlideShow { paths, .. } => paths.first().cloned(),
            _ => None,
        };
        Self {
            id,
            name: name.into(),
            enabled: true,
            locked: false,
            kind,
            blend_mode: BlendMode::Normal,
            group_id: None,
            file_path,
            transform: transform.clamped(),
        }
    }
}

/// A named collection of ordered sources.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Scene {
    pub id: SceneId,
    pub name: String,
    pub sources: Vec<Source>,
    #[serde(default)]
    pub transition_override: Option<SceneTransition>,
    #[serde(default)]
    pub filters: Vec<VideoFilterConfig>,
}

impl Scene {
    /// Creates an empty scene.
    #[must_use]
    pub fn new(id: SceneId, name: impl Into<String>) -> Self {
        Self {
            id,
            name: name.into(),
            sources: Vec::new(),
            transition_override: None,
            filters: Vec::new(),
        }
    }
}

/// Manages all scenes, deterministic ID allocation, transitions, and active scene selection.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SceneCollection {
    #[serde(default = "default_schema_version")]
    pub schema_version: u32,
    scenes: Vec<Scene>,
    active_scene_id: Option<SceneId>,
    #[serde(default)]
    pub transition: SceneTransition,
    next_scene_seq: u64,
    next_source_seq: u64,
}

const fn default_schema_version() -> u32 {
    1
}

impl Default for SceneCollection {
    fn default() -> Self {
        let mut collection = Self {
            schema_version: 1,
            scenes: Vec::with_capacity(1),
            active_scene_id: None,
            transition: SceneTransition::default(),
            next_scene_seq: 1,
            next_source_seq: 1,
        };
        if let Ok(default_id) = collection.create_scene("Scene") {
            collection.active_scene_id = Some(default_id);
        }
        collection
    }
}

impl SceneCollection {
    /// Returns an immutable slice of all scenes in display order.
    #[inline]
    #[must_use]
    pub fn scenes(&self) -> &[Scene] {
        &self.scenes
    }

    /// Returns the number of scenes.
    #[inline]
    #[must_use]
    pub fn len(&self) -> usize {
        self.scenes.len()
    }

    /// Returns `true` if there are no scenes.
    #[inline]
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.scenes.is_empty()
    }

    /// Returns the currently active scene ID, if any.
    #[inline]
    #[must_use]
    pub fn active_scene_id(&self) -> Option<&SceneId> {
        self.active_scene_id.as_ref()
    }

    /// Returns a reference to the currently active scene, if any.
    #[must_use]
    pub fn active_scene(&self) -> Option<&Scene> {
        let id = self.active_scene_id.as_ref()?;
        self.scenes.iter().find(|s| &s.id == id)
    }

    /// Looks up a scene by ID.
    #[must_use]
    pub fn get(&self, scene_id: &SceneId) -> Option<&Scene> {
        self.scenes.iter().find(|s| &s.id == scene_id)
    }

    /// Creates a new scene with a validated, trimmed name.
    /// If no scene is currently active, the newly created scene becomes active.
    pub fn create_scene(&mut self, name: impl Into<String>) -> Result<SceneId> {
        let name = validate_name(&name.into(), "scene name")?;
        let id = SceneId::new(format!("scene-{}", self.next_scene_seq));
        self.next_scene_seq += 1;

        self.scenes.push(Scene::new(id.clone(), name));
        if self.active_scene_id.is_none() {
            self.active_scene_id = Some(id.clone());
        }
        Ok(id)
    }

    /// Duplicates an existing scene and all of its sources with fresh identifiers.
    pub fn duplicate_scene(&mut self, scene_id: &SceneId) -> Result<(SceneId, String)> {
        let original = self
            .scenes
            .iter()
            .find(|s| &s.id == scene_id)
            .ok_or_else(|| RustyObsError::SceneNotFound(scene_id.to_string()))?
            .clone();

        let new_id = SceneId::new(format!("scene-{}", self.next_scene_seq));
        self.next_scene_seq += 1;
        let new_name = format!("{} (Copy)", original.name);

        let mut duplicated_sources = Vec::with_capacity(original.sources.len());
        for src in original.sources {
            let src_id = SourceId::new(format!("source-{}", self.next_source_seq));
            self.next_source_seq += 1;
            duplicated_sources.push(Source {
                id: src_id,
                name: src.name,
                enabled: src.enabled,
                locked: src.locked,
                kind: src.kind,
                blend_mode: src.blend_mode,
                group_id: src.group_id,
                file_path: src.file_path,
                transform: src.transform,
            });
        }

        self.scenes.push(Scene {
            id: new_id.clone(),
            name: new_name.clone(),
            sources: duplicated_sources,
            transition_override: original.transition_override,
            filters: original.filters,
        });
        Ok((new_id, new_name))
    }

    /// Deletes a scene by ID. At least one scene must remain.
    /// If the deleted scene was active, the nearest remaining scene becomes active.
    pub fn delete_scene(&mut self, scene_id: &SceneId) -> Result<()> {
        let index = self
            .scenes
            .iter()
            .position(|s| &s.id == scene_id)
            .ok_or_else(|| RustyObsError::SceneNotFound(scene_id.to_string()))?;

        if self.scenes.iter().any(|scene| {
            scene.id != *scene_id
                && scene.sources.iter().any(|source| {
                    matches!(&source.kind, SourceKind::NestedScene { scene_id: nested_id }
                        if nested_id == scene_id)
                })
        }) {
            return Err(RustyObsError::InvalidConfiguration(format!(
                "cannot delete scene {scene_id} while another scene references it"
            )));
        }

        if self.scenes.len() == 1 {
            return Err(RustyObsError::InvalidConfiguration(
                "cannot delete the last remaining scene".to_owned(),
            ));
        }

        self.scenes.remove(index);
        if self.active_scene_id.as_ref() == Some(scene_id) {
            let fallback_idx = index.min(self.scenes.len() - 1);
            self.active_scene_id = Some(self.scenes[fallback_idx].id.clone());
        }
        Ok(())
    }

    /// Renames an existing scene.
    pub fn rename_scene(&mut self, scene_id: &SceneId, name: impl Into<String>) -> Result<String> {
        let trimmed = validate_name(&name.into(), "scene name")?;
        let scene = self.scene_mut(scene_id)?;
        scene.name = trimmed.clone();
        Ok(trimmed)
    }

    /// Sets the active scene by ID.
    pub fn set_active_scene(&mut self, scene_id: &SceneId) -> Result<()> {
        if !self.scenes.iter().any(|s| &s.id == scene_id) {
            return Err(RustyObsError::SceneNotFound(scene_id.to_string()));
        }
        self.active_scene_id = Some(scene_id.clone());
        Ok(())
    }

    /// Moves a scene to `new_index` in-place without reallocating.
    pub fn reorder_scene(&mut self, scene_id: &SceneId, new_index: usize) -> Result<usize> {
        let current = self
            .scenes
            .iter()
            .position(|s| &s.id == scene_id)
            .ok_or_else(|| RustyObsError::SceneNotFound(scene_id.to_string()))?;
        let target = new_index.min(self.scenes.len() - 1);
        move_item(&mut self.scenes, current, target);
        Ok(target)
    }

    /// Sets or clears a per-scene transition override.
    pub fn set_scene_transition_override(
        &mut self,
        scene_id: &SceneId,
        transition: Option<SceneTransition>,
    ) -> Result<()> {
        let scene = self.scene_mut(scene_id)?;
        scene.transition_override = transition;
        Ok(())
    }

    /// Replaces the ordered video filters applied after a scene is composited.
    pub fn set_scene_filters(
        &mut self,
        scene_id: &SceneId,
        filters: Vec<VideoFilterConfig>,
    ) -> Result<()> {
        self.scene_mut(scene_id)?.filters = filters;
        Ok(())
    }

    /// Returns the effective transition for `scene_id` (override if set, otherwise global).
    #[must_use]
    pub fn effective_transition(&self, scene_id: &SceneId) -> SceneTransition {
        self.get(scene_id)
            .and_then(|s| s.transition_override.clone())
            .unwrap_or_else(|| self.transition.clone())
    }

    /// Adds a new live-capture source to the specified scene.
    pub fn add_source(
        &mut self,
        scene_id: &SceneId,
        name: impl Into<String>,
    ) -> Result<(SourceId, String)> {
        self.add_source_with_kind(
            scene_id,
            name,
            SourceKind::LiveCapture,
            SourceTransform::default(),
        )
    }

    /// Adds a new source with explicit [`SourceKind`] and [`SourceTransform`].
    pub fn add_source_with_kind(
        &mut self,
        scene_id: &SceneId,
        name: impl Into<String>,
        kind: SourceKind,
        transform: SourceTransform,
    ) -> Result<(SourceId, String)> {
        let trimmed = validate_name(&name.into(), "source name")?;
        if let SourceKind::NestedScene {
            scene_id: nested_id,
        } = &kind
        {
            self.validate_nested_scene_reference(scene_id, nested_id)?;
        }
        let id = SourceId::new(format!("source-{}", self.next_source_seq));
        let scene = self.scene_mut(scene_id)?;
        scene.sources.push(Source::with_kind_and_transform(
            id.clone(),
            trimmed.clone(),
            kind,
            transform,
        ));
        self.next_source_seq += 1;
        Ok((id, trimmed))
    }

    /// Removes a source from the specified scene.
    pub fn remove_source(&mut self, scene_id: &SceneId, source_id: &SourceId) -> Result<()> {
        let scene = self.scene_mut(scene_id)?;
        let index = scene
            .sources
            .iter()
            .position(|s| &s.id == source_id)
            .ok_or_else(|| RustyObsError::SourceNotFound(source_id.to_string()))?;
        scene.sources.remove(index);
        Ok(())
    }

    /// Renames an existing source.
    pub fn rename_source(
        &mut self,
        scene_id: &SceneId,
        source_id: &SourceId,
        name: impl Into<String>,
    ) -> Result<String> {
        let name = validate_name(&name.into(), "source name")?;
        let source = self.source_mut(scene_id, source_id)?;
        source.name = name.clone();
        Ok(name)
    }

    /// Duplicates a source, preserving its settings while assigning a fresh identifier.
    pub fn duplicate_source(
        &mut self,
        scene_id: &SceneId,
        source_id: &SourceId,
    ) -> Result<(SourceId, String)> {
        let original = self.source_mut(scene_id, source_id)?.clone();
        let new_id = SourceId::new(format!("source-{}", self.next_source_seq));
        self.next_source_seq += 1;
        let name = format!("{} (Copy)", original.name);
        let mut duplicate = original;
        duplicate.id = new_id.clone();
        duplicate.name = name.clone();
        self.scene_mut(scene_id)?.sources.push(duplicate);
        Ok((new_id, name))
    }

    /// Sets whether a source is locked against editing operations.
    pub fn set_source_locked(
        &mut self,
        scene_id: &SceneId,
        source_id: &SourceId,
        locked: bool,
    ) -> Result<()> {
        self.source_mut(scene_id, source_id)?.locked = locked;
        Ok(())
    }

    /// Groups two or more sources so selection and transform operations can treat them together.
    pub fn group_sources(&mut self, scene_id: &SceneId, source_ids: &[SourceId]) -> Result<String> {
        if source_ids.len() < 2 {
            return Err(RustyObsError::InvalidConfiguration(
                "select at least two sources to group".to_owned(),
            ));
        }
        let scene = self.scene_mut(scene_id)?;
        let mut indices = Vec::with_capacity(source_ids.len());
        for source_id in source_ids {
            let index = scene
                .sources
                .iter()
                .position(|source| &source.id == source_id)
                .ok_or_else(|| RustyObsError::SourceNotFound(source_id.to_string()))?;
            if !indices.contains(&index) {
                indices.push(index);
            }
        }
        if indices.len() < 2 {
            return Err(RustyObsError::InvalidConfiguration(
                "select at least two distinct sources to group".to_owned(),
            ));
        }
        let group_id = format!("group-{}", source_ids[0]);
        for index in indices {
            scene.sources[index].group_id = Some(group_id.clone());
        }
        Ok(group_id)
    }

    /// Removes grouping metadata from selected sources.
    pub fn ungroup_sources(&mut self, scene_id: &SceneId, source_ids: &[SourceId]) -> Result<()> {
        let scene = self.scene_mut(scene_id)?;
        let mut groups = Vec::new();
        for source_id in source_ids {
            let source = scene
                .sources
                .iter()
                .find(|source| &source.id == source_id)
                .ok_or_else(|| RustyObsError::SourceNotFound(source_id.to_string()))?;
            if let Some(group_id) = &source.group_id {
                groups.push(group_id.clone());
            }
        }
        for source in &mut scene.sources {
            if source_ids.contains(&source.id)
                || source
                    .group_id
                    .as_ref()
                    .is_some_and(|group| groups.contains(group))
            {
                source.group_id = None;
            }
        }
        Ok(())
    }

    /// Updates the source blend mode.
    pub fn set_source_blend_mode(
        &mut self,
        scene_id: &SceneId,
        source_id: &SourceId,
        blend_mode: BlendMode,
    ) -> Result<()> {
        self.source_mut(scene_id, source_id)?.blend_mode = blend_mode;
        Ok(())
    }

    /// Associates a file path with a source for import and recovery workflows.
    pub fn set_source_file_path(
        &mut self,
        scene_id: &SceneId,
        source_id: &SourceId,
        path: Option<PathBuf>,
    ) -> Result<()> {
        self.source_mut(scene_id, source_id)?.file_path = path;
        Ok(())
    }

    /// Relinks an image or media source and its recovery metadata to a new path.
    pub fn relink_source_file(
        &mut self,
        scene_id: &SceneId,
        source_id: &SourceId,
        path: PathBuf,
    ) -> Result<()> {
        let source = self.source_mut(scene_id, source_id)?;
        match &mut source.kind {
            SourceKind::ImageFile { path: current } | SourceKind::MediaFile { path: current } => {
                *current = path.clone();
                source.file_path = Some(path);
                Ok(())
            }
            SourceKind::ImageSlideShow { paths, .. } => {
                let Some(current) = paths.first_mut() else {
                    return Err(RustyObsError::InvalidConfiguration(
                        "slideshow has no images".to_owned(),
                    ));
                };
                *current = path.clone();
                source.file_path = Some(path);
                Ok(())
            }
            _ => Err(RustyObsError::InvalidConfiguration(
                "only image and media sources can be relinked".to_owned(),
            )),
        }
    }

    /// Lists file-backed sources whose configured path is missing or not a regular file.
    #[must_use]
    pub fn missing_source_files(&self) -> Vec<MissingSourceFile> {
        self.scenes
            .iter()
            .flat_map(|scene| {
                scene.sources.iter().filter_map(move |source| {
                    let path = source.file_path.as_ref()?;
                    (!path.is_file()).then(|| MissingSourceFile {
                        scene_id: scene.id.clone(),
                        source_id: source.id.clone(),
                        source_name: source.name.clone(),
                        path: path.clone(),
                    })
                })
            })
            .collect()
    }

    /// Searches directories for a file with the same basename as a missing source path.
    #[must_use]
    pub fn search_for_missing_source_file(
        &self,
        scene_id: &SceneId,
        source_id: &SourceId,
        roots: &[PathBuf],
    ) -> Option<PathBuf> {
        let path = self
            .get(scene_id)?
            .sources
            .iter()
            .find(|s| &s.id == source_id)?
            .file_path
            .as_ref()?;
        let file_name = path.file_name()?;
        let mut pending = roots.to_vec();
        while let Some(directory) = pending.pop() {
            let Ok(entries) = fs::read_dir(directory) else {
                continue;
            };
            for entry in entries.flatten() {
                let entry_path = entry.path();
                let Ok(kind) = entry.file_type() else {
                    continue;
                };
                if kind.is_file() && entry_path.file_name() == Some(file_name) {
                    return Some(entry_path);
                }
                if kind.is_dir() {
                    pending.push(entry_path);
                }
            }
        }
        None
    }

    /// Enables or disables a source in the specified scene.
    pub fn set_source_enabled(
        &mut self,
        scene_id: &SceneId,
        source_id: &SourceId,
        enabled: bool,
    ) -> Result<()> {
        self.source_mut(scene_id, source_id)?.enabled = enabled;
        Ok(())
    }

    /// Updates a source's normalized transform, clamping to canvas bounds.
    pub fn update_source_transform(
        &mut self,
        scene_id: &SceneId,
        source_id: &SourceId,
        transform: SourceTransform,
    ) -> Result<SourceTransform> {
        let source = self.source_mut(scene_id, source_id)?;
        if source.locked {
            return Err(RustyObsError::InvalidStateTransition(format!(
                "cannot change transform of locked source {source_id}"
            )));
        }
        let clamped = transform.clamped();
        source.transform = clamped;
        Ok(clamped)
    }

    /// Moves a source to `new_index` inside the specified scene in-place.
    pub fn reorder_source(
        &mut self,
        scene_id: &SceneId,
        source_id: &SourceId,
        new_index: usize,
    ) -> Result<usize> {
        let scene = self.scene_mut(scene_id)?;
        let current = scene
            .sources
            .iter()
            .position(|s| &s.id == source_id)
            .ok_or_else(|| RustyObsError::SourceNotFound(source_id.to_string()))?;
        let target = new_index.min(scene.sources.len() - 1);
        move_item(&mut scene.sources, current, target);
        Ok(target)
    }

    /// Exports the scene collection as pretty-printed TOML.
    pub fn to_toml_string(&self) -> Result<String> {
        toml::to_string_pretty(self)
            .map_err(|err| RustyObsError::InvalidConfiguration(err.to_string()))
    }

    /// Imports and validates a scene collection from TOML.
    pub fn from_toml_str(input: &str) -> Result<Self> {
        let mut parsed: Self = toml::from_str(input)
            .map_err(|err| RustyObsError::InvalidConfiguration(err.to_string()))?;
        if parsed.scenes.is_empty() {
            return Err(RustyObsError::InvalidConfiguration(
                "imported scene collection must contain at least one scene".to_owned(),
            ));
        }
        if parsed.active_scene().is_none() {
            parsed.active_scene_id = parsed.scenes.first().map(|s| s.id.clone());
        }
        parsed.validate_scene_references()?;
        Ok(parsed)
    }

    /// Saves this scene collection atomically to `path`.
    pub fn save_to_path(&self, path: &Path) -> Result<()> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|err| {
                RustyObsError::OutputFailed(format!(
                    "failed to create scene config directory {}: {err}",
                    parent.display()
                ))
            })?;
        }
        let body = self.to_toml_string()?;
        let tmp = path.with_extension("toml.tmp");
        fs::write(&tmp, body).map_err(|err| {
            RustyObsError::OutputFailed(format!(
                "failed to write scene collection {}: {err}",
                tmp.display()
            ))
        })?;
        fs::rename(&tmp, path).map_err(|err| {
            RustyObsError::OutputFailed(format!(
                "failed to save scene collection {}: {err}",
                path.display()
            ))
        })?;
        Ok(())
    }

    /// Loads a scene collection from `path`.
    pub fn load_from_path(path: &Path) -> Result<Self> {
        let raw = fs::read_to_string(path).map_err(|err| {
            RustyObsError::InvalidConfiguration(format!(
                "failed to read scene collection {}: {err}",
                path.display()
            ))
        })?;
        Self::from_toml_str(&raw)
    }

    fn scene_mut(&mut self, scene_id: &SceneId) -> Result<&mut Scene> {
        self.scenes
            .iter_mut()
            .find(|s| &s.id == scene_id)
            .ok_or_else(|| RustyObsError::SceneNotFound(scene_id.to_string()))
    }

    fn source_mut(&mut self, scene_id: &SceneId, source_id: &SourceId) -> Result<&mut Source> {
        self.scene_mut(scene_id)?
            .sources
            .iter_mut()
            .find(|source| &source.id == source_id)
            .ok_or_else(|| RustyObsError::SourceNotFound(source_id.to_string()))
    }

    fn validate_nested_scene_reference(
        &self,
        parent_id: &SceneId,
        nested_id: &SceneId,
    ) -> Result<()> {
        if self.get(parent_id).is_none() {
            return Err(RustyObsError::SceneNotFound(parent_id.to_string()));
        }
        if self.get(nested_id).is_none() {
            return Err(RustyObsError::SceneNotFound(nested_id.to_string()));
        }
        if parent_id == nested_id || self.scene_reaches(nested_id, parent_id, &mut Vec::new()) {
            return Err(RustyObsError::InvalidConfiguration(
                "nested scenes cannot create a cycle".to_owned(),
            ));
        }
        Ok(())
    }

    fn scene_reaches(
        &self,
        current_id: &SceneId,
        target_id: &SceneId,
        visited: &mut Vec<SceneId>,
    ) -> bool {
        if current_id == target_id {
            return true;
        }
        if visited.contains(current_id) {
            return false;
        }
        visited.push(current_id.clone());
        self.get(current_id).is_some_and(|scene| {
            scene.sources.iter().any(|source| {
                matches!(&source.kind, SourceKind::NestedScene { scene_id }
                    if self.scene_reaches(scene_id, target_id, visited))
            })
        })
    }

    fn validate_scene_references(&self) -> Result<()> {
        for scene in &self.scenes {
            for source in &scene.sources {
                if let SourceKind::NestedScene { scene_id } = &source.kind {
                    self.validate_nested_scene_reference(&scene.id, scene_id)?;
                }
            }
        }
        Ok(())
    }
}

/// Returns the default persistent scene collection file path for the current OS.
#[must_use]
pub fn default_scenes_path() -> PathBuf {
    crate::config::default_config_dir().join("scenes.toml")
}

fn validate_name(raw: &str, label: &str) -> Result<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(RustyObsError::InvalidConfiguration(format!(
            "{label} cannot be empty"
        )));
    }
    Ok(trimmed.to_owned())
}

#[inline]
fn move_item<T>(items: &mut [T], from: usize, to: usize) {
    if from < to {
        items[from..=to].rotate_left(1);
    } else if from > to {
        items[to..=from].rotate_right(1);
    }
}
