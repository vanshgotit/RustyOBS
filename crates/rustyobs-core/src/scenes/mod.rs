//! Scene and source domain models, transforms, and collection management.

use serde::{Deserialize, Serialize};

use crate::core::{SceneId, SourceId};
use crate::error::{Result, RustyObsError};

/// Normalized (`0.0..=1.0`) position and size of a source within the canvas.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct SourceTransform {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    pub preserve_aspect: bool,
}

impl Default for SourceTransform {
    fn default() -> Self {
        Self {
            x: 0.0,
            y: 0.0,
            width: 1.0,
            height: 1.0,
            preserve_aspect: true,
        }
    }
}

impl SourceTransform {
    /// Clamps position and size to valid normalized canvas bounds.
    #[must_use]
    pub fn clamped(self) -> Self {
        let width = self.width.clamp(0.1, 1.0);
        let height = self.height.clamp(0.1, 1.0);
        let x = self.x.clamp(0.0, (1.0 - width).max(0.0));
        let y = self.y.clamp(0.0, (1.0 - height).max(0.0));
        Self {
            x,
            y,
            width,
            height,
            preserve_aspect: self.preserve_aspect,
        }
    }
}

/// Visual source kind used by the preview compositor.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum SourceKind {
    #[default]
    LiveCapture,
    ColorOverlay {
        color_hex: u32,
    },
}

/// A visual or audio source belonging to a [`Scene`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Source {
    pub id: SourceId,
    pub name: String,
    pub enabled: bool,
    pub kind: SourceKind,
    pub transform: SourceTransform,
}

impl Source {
    /// Creates a new enabled source with full-canvas default transform.
    #[must_use]
    pub fn new(id: SourceId, name: impl Into<String>) -> Self {
        Self {
            id,
            name: name.into(),
            enabled: true,
            kind: SourceKind::LiveCapture,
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
        Self {
            id,
            name: name.into(),
            enabled: true,
            kind,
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
}

impl Scene {
    /// Creates an empty scene.
    #[must_use]
    pub fn new(id: SceneId, name: impl Into<String>) -> Self {
        Self {
            id,
            name: name.into(),
            sources: Vec::new(),
        }
    }
}

/// Manages all scenes, deterministic ID allocation, and the active scene selection.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SceneCollection {
    scenes: Vec<Scene>,
    active_scene_id: Option<SceneId>,
    next_scene_seq: u64,
    next_source_seq: u64,
}

impl Default for SceneCollection {
    fn default() -> Self {
        let mut collection = Self {
            scenes: Vec::with_capacity(1),
            active_scene_id: None,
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

    /// Deletes a scene by ID. At least one scene must remain.
    /// If the deleted scene was active, the nearest remaining scene becomes active.
    pub fn delete_scene(&mut self, scene_id: &SceneId) -> Result<()> {
        let index = self
            .scenes
            .iter()
            .position(|s| &s.id == scene_id)
            .ok_or_else(|| RustyObsError::SceneNotFound(scene_id.to_string()))?;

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

    /// Enables or disables a source in the specified scene.
    pub fn set_source_enabled(
        &mut self,
        scene_id: &SceneId,
        source_id: &SourceId,
        enabled: bool,
    ) -> Result<()> {
        let scene = self.scene_mut(scene_id)?;
        let source = scene
            .sources
            .iter_mut()
            .find(|s| &s.id == source_id)
            .ok_or_else(|| RustyObsError::SourceNotFound(source_id.to_string()))?;
        source.enabled = enabled;
        Ok(())
    }

    /// Updates a source's normalized transform, clamping to canvas bounds.
    pub fn update_source_transform(
        &mut self,
        scene_id: &SceneId,
        source_id: &SourceId,
        transform: SourceTransform,
    ) -> Result<SourceTransform> {
        let scene = self.scene_mut(scene_id)?;
        let source = scene
            .sources
            .iter_mut()
            .find(|s| &s.id == source_id)
            .ok_or_else(|| RustyObsError::SourceNotFound(source_id.to_string()))?;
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

    fn scene_mut(&mut self, scene_id: &SceneId) -> Result<&mut Scene> {
        self.scenes
            .iter_mut()
            .find(|s| &s.id == scene_id)
            .ok_or_else(|| RustyObsError::SceneNotFound(scene_id.to_string()))
    }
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
