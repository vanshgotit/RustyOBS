//! Visual preview rendering and compositing subsystem.
//!
//! Computes aspect-preserving frame scaling, source positioning, cropping,
//! transitions, and back-to-front layer composition independently of the UI toolkit.
//! GPUI composites the resulting layers onto Metal (macOS), DirectX (Windows),
//! or Vulkan (Linux).

use std::collections::HashMap;
use std::sync::Arc;

use crate::core::{SceneId, SourceId};
use crate::scenes::{
    Scene, SceneCollection, SourceCrop, SourceKind, SourceTransform, TransitionKind,
};
use crate::video::{CapturedFrame, PixelFormat};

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
            TransitionKind::SlideLeft | TransitionKind::SwipeLeft => {
                let offset = (1.0 - t) * preview_w;
                for layer in &mut layers {
                    layer.bounds.x += offset;
                }
            }
            TransitionKind::SlideRight | TransitionKind::SwipeRight => {
                let offset = (1.0 - t) * preview_w;
                for layer in &mut layers {
                    layer.bounds.x -= offset;
                }
            }
            TransitionKind::SlideUp | TransitionKind::SwipeUp => {
                let offset = (1.0 - t) * preview_h;
                for layer in &mut layers {
                    layer.bounds.y += offset;
                }
            }
            TransitionKind::SlideDown | TransitionKind::SwipeDown => {
                let offset = (1.0 - t) * preview_h;
                for layer in &mut layers {
                    layer.bounds.y -= offset;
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

    /// Software-composites all enabled sources in `scene` into an exact
    /// `out_width x out_height` `Rgba8` [`CapturedFrame`] for recording/streaming.
    ///
    /// Fast-paths when there is a single full-canvas `LiveCapture` matching
    /// `out_width x out_height` with no crop.
    #[must_use]
    pub fn compose_output_frame(
        scene: &Scene,
        out_width: u32,
        out_height: u32,
        screen_frame: Option<&Arc<CapturedFrame>>,
        webcam_frame: Option<&Arc<CapturedFrame>>,
    ) -> Option<Arc<CapturedFrame>> {
        Self::compose_output_frame_with_nested(
            scene,
            out_width,
            out_height,
            screen_frame,
            webcam_frame,
            &HashMap::new(),
        )
    }

    /// Composes a scene collection, recursively rendering nested scene sources.
    #[must_use]
    pub fn compose_collection_output_frame(
        collection: &SceneCollection,
        scene_id: &SceneId,
        out_width: u32,
        out_height: u32,
        screen_frame: Option<&Arc<CapturedFrame>>,
        webcam_frame: Option<&Arc<CapturedFrame>>,
    ) -> Option<Arc<CapturedFrame>> {
        Self::compose_collection_scene(
            collection,
            scene_id,
            out_width,
            out_height,
            screen_frame,
            webcam_frame,
            &mut Vec::new(),
        )
    }

    fn compose_collection_scene(
        collection: &SceneCollection,
        scene_id: &SceneId,
        out_width: u32,
        out_height: u32,
        screen_frame: Option<&Arc<CapturedFrame>>,
        webcam_frame: Option<&Arc<CapturedFrame>>,
        visited: &mut Vec<SceneId>,
    ) -> Option<Arc<CapturedFrame>> {
        if visited.contains(scene_id) {
            return None;
        }
        let scene = collection.get(scene_id)?;
        visited.push(scene_id.clone());
        let mut nested = HashMap::new();
        for source in &scene.sources {
            if let SourceKind::NestedScene {
                scene_id: nested_id,
            } = &source.kind
                && let Some(frame) = Self::compose_collection_scene(
                    collection,
                    nested_id,
                    out_width,
                    out_height,
                    screen_frame,
                    webcam_frame,
                    visited,
                )
            {
                nested.insert(source.id.clone(), frame);
            }
        }
        visited.pop();
        Self::compose_output_frame_with_nested(
            scene,
            out_width,
            out_height,
            screen_frame,
            webcam_frame,
            &nested,
        )
    }

    fn compose_output_frame_with_nested(
        scene: &Scene,
        out_width: u32,
        out_height: u32,
        screen_frame: Option<&Arc<CapturedFrame>>,
        webcam_frame: Option<&Arc<CapturedFrame>>,
        nested_frames: &HashMap<SourceId, Arc<CapturedFrame>>,
    ) -> Option<Arc<CapturedFrame>> {
        if out_width == 0 || out_height == 0 {
            return None;
        }

        let enabled_count = scene.sources.iter().filter(|s| s.enabled).count();
        if enabled_count == 0 {
            // Fall back to raw screen or webcam if active when no explicit sources are enabled.
            if let Some(frame) = screen_frame.or(webcam_frame) {
                if frame.width == out_width && frame.height == out_height {
                    return Some(apply_scene_filters(scene, Arc::clone(frame)));
                }
                let mut canvas = vec![0_u8; (out_width as usize) * (out_height as usize) * 4];
                blit_scaled_rgba(
                    frame,
                    &mut canvas,
                    out_width,
                    out_height,
                    Rect {
                        x: 0.0,
                        y: 0.0,
                        width: out_width as f32,
                        height: out_height as f32,
                    },
                    SourceCrop::default(),
                );
                return Some(apply_scene_filters(
                    scene,
                    CapturedFrame {
                        width: out_width,
                        height: out_height,
                        timestamp_ns: frame.timestamp_ns,
                        format: PixelFormat::Rgba8,
                        bytes: canvas,
                    }
                    .into_shared(),
                ));
            }
            return None;
        }

        // Fast-path zero-copy share when a single full-canvas LiveCapture matches output size.
        if enabled_count == 1
            && scene.filters.iter().all(|filter| !filter.enabled)
            && let Some(src) = scene.sources.iter().find(|s| s.enabled)
            && matches!(src.kind, SourceKind::LiveCapture)
            && src.transform == SourceTransform::default()
            && let Some(frame) = screen_frame
            && frame.width == out_width
            && frame.height == out_height
        {
            return Some(apply_scene_filters(scene, Arc::clone(frame)));
        }

        let layers = Self::compose_scene(scene, out_width as f32, out_height as f32);
        let mut canvas = vec![0_u8; (out_width as usize) * (out_height as usize) * 4];
        for px in canvas.chunks_exact_mut(4) {
            px[3] = 255;
        }

        let mut latest_ts = 0_u64;
        for layer in layers {
            match layer.kind {
                SourceKind::LiveCapture => {
                    if let Some(frame) = screen_frame {
                        latest_ts = latest_ts.max(frame.timestamp_ns);
                        blit_scaled_rgba(
                            frame,
                            &mut canvas,
                            out_width,
                            out_height,
                            layer.bounds,
                            layer.crop,
                        );
                    }
                }
                SourceKind::Webcam { .. } => {
                    if let Some(frame) = webcam_frame {
                        latest_ts = latest_ts.max(frame.timestamp_ns);
                        blit_scaled_rgba(
                            frame,
                            &mut canvas,
                            out_width,
                            out_height,
                            layer.bounds,
                            layer.crop,
                        );
                    }
                }
                SourceKind::ColorOverlay { color_hex } => {
                    fill_rect_rgba(&mut canvas, out_width, out_height, layer.bounds, color_hex);
                }
                SourceKind::NestedScene { .. } => {
                    if let Some(frame) = nested_frames.get(&layer.source_id) {
                        latest_ts = latest_ts.max(frame.timestamp_ns);
                        blit_scaled_rgba(
                            frame,
                            &mut canvas,
                            out_width,
                            out_height,
                            layer.bounds,
                            layer.crop,
                        );
                    }
                }
            }
        }

        Some(apply_scene_filters(
            scene,
            CapturedFrame {
                width: out_width,
                height: out_height,
                timestamp_ns: latest_ts,
                format: PixelFormat::Rgba8,
                bytes: canvas,
            }
            .into_shared(),
        ))
    }
}

fn apply_scene_filters(scene: &Scene, frame: Arc<CapturedFrame>) -> Arc<CapturedFrame> {
    if scene.filters.iter().all(|filter| !filter.enabled) {
        return frame;
    }

    let mut filtered = (*frame).clone();
    for filter in &scene.filters {
        filter.apply_in_place(&mut filtered.bytes);
    }
    Arc::new(filtered)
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

fn blit_scaled_rgba(
    src: &CapturedFrame,
    dst: &mut [u8],
    dst_w: u32,
    dst_h: u32,
    bounds: Rect,
    crop: SourceCrop,
) {
    if src.width == 0
        || src.height == 0
        || src.bytes.len() < (src.width as usize * src.height as usize * 4)
    {
        return;
    }
    let dx0 = (bounds.x.max(0.0) as u32).min(dst_w);
    let dy0 = (bounds.y.max(0.0) as u32).min(dst_h);
    let dx1 = ((bounds.x + bounds.width).max(0.0) as u32).min(dst_w);
    let dy1 = ((bounds.y + bounds.height).max(0.0) as u32).min(dst_h);
    let span_w = dx1.saturating_sub(dx0);
    let span_h = dy1.saturating_sub(dy0);
    if span_w == 0 || span_h == 0 {
        return;
    }

    let c = crop.clamped();
    let (vis_w, vis_h) = c.visible_fraction();
    let src_x0 = c.left * src.width as f32;
    let src_y0 = c.top * src.height as f32;
    let src_span_w = vis_w * src.width as f32;
    let src_span_h = vis_h * src.height as f32;

    for y in dy0..dy1 {
        let v = (y - dy0) as f32 / span_h as f32;
        let sy = ((src_y0 + v * src_span_h) as u32).min(src.height - 1);
        let src_row_off = (sy as usize) * (src.width as usize) * 4;
        let dst_row_off = (y as usize) * (dst_w as usize) * 4;

        for x in dx0..dx1 {
            let u = (x - dx0) as f32 / span_w as f32;
            let sx = ((src_x0 + u * src_span_w) as u32).min(src.width - 1);
            let s_idx = src_row_off + (sx as usize) * 4;
            let d_idx = dst_row_off + (x as usize) * 4;
            dst[d_idx..d_idx + 4].copy_from_slice(&src.bytes[s_idx..s_idx + 4]);
        }
    }
}

fn fill_rect_rgba(dst: &mut [u8], dst_w: u32, dst_h: u32, bounds: Rect, color_hex: u32) {
    let r = ((color_hex >> 16) & 0xff) as u8;
    let g = ((color_hex >> 8) & 0xff) as u8;
    let b = (color_hex & 0xff) as u8;
    let dx0 = (bounds.x.max(0.0) as u32).min(dst_w);
    let dy0 = (bounds.y.max(0.0) as u32).min(dst_h);
    let dx1 = ((bounds.x + bounds.width).max(0.0) as u32).min(dst_w);
    let dy1 = ((bounds.y + bounds.height).max(0.0) as u32).min(dst_h);

    for y in dy0..dy1 {
        let row_off = (y as usize) * (dst_w as usize) * 4;
        for x in dx0..dx1 {
            let d_idx = row_off + (x as usize) * 4;
            dst[d_idx] = r;
            dst[d_idx + 1] = g;
            dst[d_idx + 2] = b;
            dst[d_idx + 3] = 255;
        }
    }
}
