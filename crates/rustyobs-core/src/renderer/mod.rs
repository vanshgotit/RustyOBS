//! Visual preview rendering and compositing subsystem.
//!
//! Computes aspect-preserving frame scaling, source positioning, cropping,
//! transitions, and back-to-front layer composition independently of the UI toolkit.
//! GPUI composites the resulting layers onto Metal (macOS), DirectX (Windows),
//! or Vulkan (Linux).

use crate::core::SourceId;
use crate::scenes::{Scene, SourceCrop, SourceKind, SourceTransform, TransitionKind};

/// A rectangle in normalized (`0.0..=1.0`) or pixel coordinates.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

/// A resolved visual layer ready for GPU compositing.
#[derive(Debug, Clone, PartialEq)]
pub struct CompositorLayer {
    pub source_id: SourceId,
    pub name: String,
    pub kind: SourceKind,
    pub z_index: usize,
    pub bounds: Rect,
    pub crop: SourceCrop,
    pub opacity: f32,
    pub preserve_aspect: bool,
}

/// Computes an aspect-ratio-preserving rectangle centered inside `(dst_x, dst_y, dst_w, dst_h)`.
#[must_use]
pub fn fit_aspect_ratio(
    src_w: f32,
    src_h: f32,
    dst_x: f32,
    dst_y: f32,
    dst_w: f32,
    dst_h: f32,
) -> Rect {
    if src_w <= 0.0 || src_h <= 0.0 || dst_w <= 0.0 || dst_h <= 0.0 {
        return Rect {
            x: dst_x,
            y: dst_y,
            width: dst_w.max(0.0),
            height: dst_h.max(0.0),
        };
    }

    let src_aspect = src_w / src_h;
    let dst_aspect = dst_w / dst_h;

    if src_aspect > dst_aspect {
        let fitted_h = dst_w / src_aspect;
        Rect {
            x: dst_x,
            y: dst_y + (dst_h - fitted_h) * 0.5,
            width: dst_w,
            height: fitted_h,
        }
    } else {
        let fitted_w = dst_h * src_aspect;
        Rect {
            x: dst_x + (dst_w - fitted_w) * 0.5,
            y: dst_y,
            width: fitted_w,
            height: dst_h,
        }
    }
}

/// Stateless scene compositor that resolves enabled sources into ordered layers.
#[derive(Debug, Clone, Copy, Default)]
pub struct PreviewRenderer;

impl PreviewRenderer {
    /// Composes all enabled sources in `scene` into back-to-front [`CompositorLayer`]s
    /// scaled to `(preview_w, preview_h)`.
    #[must_use]
    pub fn compose_scene(scene: &Scene, preview_w: f32, preview_h: f32) -> Vec<CompositorLayer> {
        let mut layers = Vec::with_capacity(scene.sources.len());

        for (z_index, source) in scene.sources.iter().enumerate() {
            if !source.enabled {
                continue;
            }
            let crop = source.transform.crop.clamped();
            let bounds = resolve_transform(&source.transform, preview_w, preview_h);
            layers.push(CompositorLayer {
                source_id: source.id.clone(),
                name: source.name.clone(),
                kind: source.kind.clone(),
                z_index,
                bounds,
                crop,
                opacity: 1.0,
                preserve_aspect: source.transform.preserve_aspect,
            });
        }

        layers
    }

    /// Applies transition progress (`0.0..=1.0`) for incoming scene layers.
    #[must_use]
    pub fn compose_transition(
        scene: &Scene,
        preview_w: f32,
        preview_h: f32,
        kind: TransitionKind,
        progress: f32,
    ) -> Vec<CompositorLayer> {
        let t = progress.clamp(0.0, 1.0);
        let mut layers = Self::compose_scene(scene, preview_w, preview_h);

        match kind {
            TransitionKind::Cut => {}
            TransitionKind::Fade => {
                for layer in &mut layers {
                    layer.opacity = t;
                }
            }
            TransitionKind::SlideLeft => {
                let offset = (1.0 - t) * preview_w;
                for layer in &mut layers {
                    layer.bounds.x += offset;
                }
            }
            TransitionKind::SlideRight => {
                let offset = (1.0 - t) * preview_w;
                for layer in &mut layers {
                    layer.bounds.x -= offset;
                }
            }
            TransitionKind::Zoom => {
                let scale = 0.25 + 0.75 * t;
                for layer in &mut layers {
                    let cx = layer.bounds.x + layer.bounds.width * 0.5;
                    let cy = layer.bounds.y + layer.bounds.height * 0.5;
                    layer.bounds.width *= scale;
                    layer.bounds.height *= scale;
                    layer.bounds.x = cx - layer.bounds.width * 0.5;
                    layer.bounds.y = cy - layer.bounds.height * 0.5;
                    layer.opacity = t;
                }
            }
        }

        layers
    }
}

fn resolve_transform(transform: &SourceTransform, preview_w: f32, preview_h: f32) -> Rect {
    let (vis_w, vis_h) = transform.crop.visible_fraction();
    let crop = transform.crop.clamped();
    let full_w = transform.width * preview_w;
    let full_h = transform.height * preview_h;
    Rect {
        x: transform.x * preview_w + full_w * crop.left,
        y: transform.y * preview_h + full_h * crop.top,
        width: full_w * vis_w,
        height: full_h * vis_h,
    }
}
