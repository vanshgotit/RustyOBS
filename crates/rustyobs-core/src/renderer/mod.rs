//! Visual preview rendering and compositing subsystem.
//!
//! Computes aspect-preserving frame scaling, source positioning, cropping,
//! transitions, and back-to-front layer composition independently of the UI toolkit.
//! GPUI composites the resulting layers onto Metal (macOS), DirectX (Windows),
//! or Vulkan (Linux).

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::SystemTime;

use crate::core::{SceneId, SourceId};
use crate::scenes::{
    BlendMode, Scene, SceneCollection, SceneTransition, SourceCrop, SourceKind, SourceTransform,
    TransitionKind,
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
    pub flip_horizontal: bool,
    pub flip_vertical: bool,
    pub blend_mode: BlendMode,
}

#[derive(Debug, Clone, Copy)]
struct BlitOptions {
    bounds: Rect,
    crop: SourceCrop,
    flip_horizontal: bool,
    flip_vertical: bool,
    blend_mode: BlendMode,
}

impl From<&CompositorLayer> for BlitOptions {
    fn from(layer: &CompositorLayer) -> Self {
        Self {
            bounds: layer.bounds,
            crop: layer.crop,
            flip_horizontal: layer.flip_horizontal,
            flip_vertical: layer.flip_vertical,
            blend_mode: layer.blend_mode,
        }
    }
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
                flip_horizontal: source.transform.flip_horizontal,
                flip_vertical: source.transform.flip_vertical,
                blend_mode: source.blend_mode,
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
        Self::compose_transition_settings(
            scene,
            preview_w,
            preview_h,
            &SceneTransition {
                kind,
                ..SceneTransition::default()
            },
            progress,
        )
    }

    #[must_use]
    pub fn compose_transition_settings(
        scene: &Scene,
        preview_w: f32,
        preview_h: f32,
        settings: &SceneTransition,
        progress: f32,
    ) -> Vec<CompositorLayer> {
        let kind = settings.kind;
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
            TransitionKind::FadeToColor => {
                let peak = (settings.peak_percent.clamp(1, 99) as f32) / 100.0;
                let color_opacity = if t <= peak {
                    t / peak
                } else {
                    (1.0 - t) / (1.0 - peak)
                }
                .clamp(0.0, 1.0);
                layers.push(transition_overlay(
                    "fade-to-color",
                    Rect {
                        x: 0.0,
                        y: 0.0,
                        width: preview_w,
                        height: preview_h,
                    },
                    settings.color_hex,
                    color_opacity,
                    layers.len(),
                ));
            }
            TransitionKind::LumaWipe => {
                const COLUMNS: usize = 12;
                const ROWS: usize = 8;
                let mask = settings
                    .luma_mask_path
                    .as_ref()
                    .and_then(|path| image::open(path).ok())
                    .map(|image| image.to_luma8());
                for row in 0..ROWS {
                    for column in 0..COLUMNS {
                        let luminance = mask.as_ref().map_or_else(
                            || ((column * 37 + row * 61 + column * row * 13) % 101) as f32 / 100.0,
                            |mask| {
                                let x = (column * mask.width() as usize / COLUMNS)
                                    .min(mask.width().saturating_sub(1) as usize)
                                    as u32;
                                let y = (row * mask.height() as usize / ROWS)
                                    .min(mask.height().saturating_sub(1) as usize)
                                    as u32;
                                f32::from(mask.get_pixel(x, y).0[0]) / 255.0
                            },
                        );
                        let luminance = if settings.luma_invert {
                            1.0 - luminance
                        } else {
                            luminance
                        };
                        let softness = settings.luma_softness.clamp(0.0, 1.0).max(0.01);
                        let cover = ((luminance - t) / softness + 0.5).clamp(0.0, 1.0);
                        if cover > 0.0 {
                            let tile_x = column as f32 * preview_w / COLUMNS as f32;
                            let tile_y = row as f32 * preview_h / ROWS as f32;
                            layers.push(transition_overlay(
                                "luma-wipe",
                                Rect {
                                    x: tile_x,
                                    y: tile_y,
                                    width: preview_w / COLUMNS as f32 + 1.0,
                                    height: preview_h / ROWS as f32 + 1.0,
                                },
                                settings.color_hex,
                                cover,
                                layers.len(),
                            ));
                        }
                    }
                }
            }
            TransitionKind::Stinger => {
                let band_width = preview_w * 0.32;
                let mut overlay = transition_overlay(
                    "stinger",
                    Rect {
                        x: (t * 1.4 - 0.2) * preview_w,
                        y: 0.0,
                        width: band_width,
                        height: preview_h,
                    },
                    0x3478F6,
                    1.0,
                    layers.len(),
                );
                if let Some(path) = &settings.stinger_video_path {
                    overlay.kind = SourceKind::ImageFile { path: path.clone() };
                }
                layers.push(overlay);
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
            &HashMap::new(),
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
        Self::compose_collection_output_frame_with_syphon(
            collection,
            scene_id,
            out_width,
            out_height,
            screen_frame,
            webcam_frame,
            &HashMap::new(),
        )
    }

    /// Composes a scene collection with frames received from Syphon servers.
    #[must_use]
    pub fn compose_collection_output_frame_with_syphon(
        collection: &SceneCollection,
        scene_id: &SceneId,
        out_width: u32,
        out_height: u32,
        screen_frame: Option<&Arc<CapturedFrame>>,
        webcam_frame: Option<&Arc<CapturedFrame>>,
        syphon_frames: &HashMap<String, Arc<CapturedFrame>>,
    ) -> Option<Arc<CapturedFrame>> {
        Self::compose_collection_output_frame_with_sources(
            collection,
            scene_id,
            out_width,
            out_height,
            screen_frame,
            webcam_frame,
            &HashMap::new(),
            syphon_frames,
        )
    }

    /// Composes a collection with individual frames for camera and capture-card sources.
    #[must_use]
    #[allow(clippy::too_many_arguments)]
    pub fn compose_collection_output_frame_with_sources(
        collection: &SceneCollection,
        scene_id: &SceneId,
        out_width: u32,
        out_height: u32,
        screen_frame: Option<&Arc<CapturedFrame>>,
        webcam_frame: Option<&Arc<CapturedFrame>>,
        device_frames: &HashMap<String, Arc<CapturedFrame>>,
        syphon_frames: &HashMap<String, Arc<CapturedFrame>>,
    ) -> Option<Arc<CapturedFrame>> {
        Self::compose_collection_scene(
            collection,
            scene_id,
            out_width,
            out_height,
            screen_frame,
            webcam_frame,
            device_frames,
            syphon_frames,
            &mut Vec::new(),
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn compose_collection_scene(
        collection: &SceneCollection,
        scene_id: &SceneId,
        out_width: u32,
        out_height: u32,
        screen_frame: Option<&Arc<CapturedFrame>>,
        webcam_frame: Option<&Arc<CapturedFrame>>,
        device_frames: &HashMap<String, Arc<CapturedFrame>>,
        syphon_frames: &HashMap<String, Arc<CapturedFrame>>,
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
                    device_frames,
                    syphon_frames,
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
            device_frames,
            &nested,
            syphon_frames,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn compose_output_frame_with_nested(
        scene: &Scene,
        out_width: u32,
        out_height: u32,
        screen_frame: Option<&Arc<CapturedFrame>>,
        webcam_frame: Option<&Arc<CapturedFrame>>,
        device_frames: &HashMap<String, Arc<CapturedFrame>>,
        nested_frames: &HashMap<SourceId, Arc<CapturedFrame>>,
        syphon_frames: &HashMap<String, Arc<CapturedFrame>>,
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
                    BlitOptions {
                        bounds: Rect {
                            x: 0.0,
                            y: 0.0,
                            width: out_width as f32,
                            height: out_height as f32,
                        },
                        crop: SourceCrop::default(),
                        flip_horizontal: false,
                        flip_vertical: false,
                        blend_mode: BlendMode::Normal,
                    },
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
            && matches!(
                src.kind,
                SourceKind::LiveCapture | SourceKind::GameCapture { .. }
            )
            && src.blend_mode == BlendMode::Normal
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
            match layer.kind.clone() {
                SourceKind::LiveCapture | SourceKind::GameCapture { .. } => {
                    if let Some(frame) = screen_frame {
                        latest_ts = latest_ts.max(frame.timestamp_ns);
                        blit_scaled_rgba(
                            frame,
                            &mut canvas,
                            out_width,
                            out_height,
                            BlitOptions::from(&layer),
                        );
                    }
                }
                SourceKind::AudioInput { .. } | SourceKind::SystemAudio => {}
                SourceKind::Webcam { device_id } | SourceKind::CaptureCardDevice { device_id } => {
                    let source_frame = device_frames
                        .get(&device_id)
                        .or_else(|| device_frames.is_empty().then_some(webcam_frame).flatten());
                    if let Some(frame) = source_frame {
                        latest_ts = latest_ts.max(frame.timestamp_ns);
                        blit_scaled_rgba(
                            frame,
                            &mut canvas,
                            out_width,
                            out_height,
                            BlitOptions::from(&layer),
                        );
                    }
                }
                SourceKind::ColorOverlay { color_hex } => {
                    fill_rect_rgba(
                        &mut canvas,
                        out_width,
                        out_height,
                        layer.bounds,
                        color_hex,
                        layer.blend_mode,
                    );
                }
                SourceKind::ImageFile { path } => {
                    if let Some(frame) = load_image_frame(&path) {
                        blit_scaled_rgba(
                            &frame,
                            &mut canvas,
                            out_width,
                            out_height,
                            BlitOptions::from(&layer),
                        );
                    }
                }
                SourceKind::ImageSlideShow { paths, interval_ms } => {
                    let interval_ms = interval_ms.max(1);
                    let elapsed_ms = SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .unwrap_or_default()
                        .as_millis() as u64;
                    let index = if paths.is_empty() {
                        0
                    } else {
                        ((elapsed_ms / interval_ms) as usize) % paths.len()
                    };
                    if let Some(path) = paths.get(index)
                        && let Some(frame) = load_image_frame(path)
                    {
                        blit_scaled_rgba(
                            &frame,
                            &mut canvas,
                            out_width,
                            out_height,
                            BlitOptions::from(&layer),
                        );
                    }
                }
                SourceKind::NestedScene { .. } => {
                    if let Some(frame) = nested_frames.get(&layer.source_id) {
                        latest_ts = latest_ts.max(frame.timestamp_ns);
                        blit_scaled_rgba(
                            frame,
                            &mut canvas,
                            out_width,
                            out_height,
                            BlitOptions::from(&layer),
                        );
                    }
                }
                SourceKind::Text { text, color_hex } => draw_bitmap_text(
                    &mut canvas,
                    out_width,
                    out_height,
                    layer.bounds,
                    &text,
                    color_hex,
                    layer.blend_mode,
                ),
                SourceKind::MediaFile { .. } | SourceKind::Browser { .. } => {}
                SourceKind::SyphonClient { server_uuid, .. } => {
                    if let Some(frame) = syphon_frames.get(&server_uuid) {
                        latest_ts = latest_ts.max(frame.timestamp_ns);
                        blit_scaled_rgba(
                            frame,
                            &mut canvas,
                            out_width,
                            out_height,
                            BlitOptions::from(&layer),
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

fn transition_overlay(
    name: &str,
    bounds: Rect,
    color_hex: u32,
    opacity: f32,
    z_index: usize,
) -> CompositorLayer {
    CompositorLayer {
        source_id: SourceId::new(format!("__transition-{name}-{z_index}")),
        name: String::new(),
        kind: SourceKind::ColorOverlay { color_hex },
        z_index,
        bounds,
        crop: SourceCrop::default(),
        opacity,
        preserve_aspect: false,
        flip_horizontal: false,
        flip_vertical: false,
        blend_mode: BlendMode::Normal,
    }
}

fn load_image_frame(path: &Path) -> Option<Arc<CapturedFrame>> {
    type ImageCache = Mutex<HashMap<PathBuf, (Option<SystemTime>, Arc<CapturedFrame>)>>;
    static CACHE: OnceLock<ImageCache> = OnceLock::new();

    let modified = std::fs::metadata(path).ok()?.modified().ok();
    let cache = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    if let Ok(entries) = cache.lock()
        && let Some((cached_modified, frame)) = entries.get(path)
        && *cached_modified == modified
    {
        return Some(Arc::clone(frame));
    }

    let image = image::open(path).ok()?.to_rgba8();
    let (width, height) = image.dimensions();
    let frame = CapturedFrame {
        width,
        height,
        timestamp_ns: 0,
        format: PixelFormat::Rgba8,
        bytes: image.into_raw(),
    }
    .into_shared();
    if let Ok(mut entries) = cache.lock() {
        entries.insert(path.to_path_buf(), (modified, Arc::clone(&frame)));
    }
    Some(frame)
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
    options: BlitOptions,
) {
    let BlitOptions {
        bounds,
        crop,
        flip_horizontal,
        flip_vertical,
        blend_mode,
    } = options;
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
        let v = (y - dy0) as f32 / span_h as f32 + 0.5 / span_h as f32;
        let v = if flip_vertical { 1.0 - v } else { v };
        let sy = ((src_y0 + v * src_span_h) as u32).min(src.height - 1);
        let src_row_off = (sy as usize) * (src.width as usize) * 4;
        let dst_row_off = (y as usize) * (dst_w as usize) * 4;

        for x in dx0..dx1 {
            let u = (x - dx0) as f32 / span_w as f32 + 0.5 / span_w as f32;
            let u = if flip_horizontal { 1.0 - u } else { u };
            let sx = ((src_x0 + u * src_span_w) as u32).min(src.width - 1);
            let s_idx = src_row_off + (sx as usize) * 4;
            let d_idx = dst_row_off + (x as usize) * 4;
            blend_pixel(
                &mut dst[d_idx..d_idx + 4],
                &src.bytes[s_idx..s_idx + 4],
                blend_mode,
            );
        }
    }
}

fn fill_rect_rgba(
    dst: &mut [u8],
    dst_w: u32,
    dst_h: u32,
    bounds: Rect,
    color_hex: u32,
    blend_mode: BlendMode,
) {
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
            blend_pixel(&mut dst[d_idx..d_idx + 4], &[r, g, b, 255], blend_mode);
        }
    }
}

fn blend_pixel(destination: &mut [u8], source: &[u8], mode: BlendMode) {
    if mode == BlendMode::Normal {
        let alpha = f32::from(source[3]) / 255.0;
        let destination_alpha = f32::from(destination[3]) / 255.0;
        let output_alpha = alpha + destination_alpha * (1.0 - alpha);
        if output_alpha <= 0.0 {
            destination.fill(0);
            return;
        }
        for channel in 0..3 {
            let src = f32::from(source[channel]);
            let dst = f32::from(destination[channel]);
            destination[channel] = ((src * alpha + dst * destination_alpha * (1.0 - alpha))
                / output_alpha)
                .round() as u8;
        }
        destination[3] = (output_alpha * 255.0).round() as u8;
        return;
    }
    let alpha = f32::from(source[3]) / 255.0;
    for channel in 0..3 {
        let src = f32::from(source[channel]);
        let dst = f32::from(destination[channel]);
        let blended = match mode {
            BlendMode::Normal => src,
            BlendMode::Add => (src + dst).min(255.0),
            BlendMode::Subtract => (dst - src).max(0.0),
            BlendMode::Screen => 255.0 - ((255.0 - src) * (255.0 - dst) / 255.0),
            BlendMode::Multiply => src * dst / 255.0,
            BlendMode::Lighten => src.max(dst),
            BlendMode::Darken => src.min(dst),
        };
        destination[channel] = (blended * alpha + dst * (1.0 - alpha)).round() as u8;
    }
    destination[3] = 255;
}

fn draw_bitmap_text(
    dst: &mut [u8],
    dst_w: u32,
    dst_h: u32,
    bounds: Rect,
    text: &str,
    color_hex: u32,
    blend_mode: BlendMode,
) {
    let chars: Vec<_> = text.chars().take(256).collect();
    if chars.is_empty() || bounds.width <= 0.0 || bounds.height <= 0.0 {
        return;
    }
    let natural_width = chars.len() as f32 * 6.0 - 1.0;
    let scale = (bounds.width / natural_width)
        .min(bounds.height / 7.0)
        .floor()
        .max(1.0) as u32;
    let text_width = (natural_width as u32).saturating_mul(scale);
    let text_height = 7 * scale;
    let start_x = (bounds.x + (bounds.width - text_width as f32) * 0.5).max(0.0) as u32;
    let start_y = (bounds.y + (bounds.height - text_height as f32) * 0.5).max(0.0) as u32;
    let color = [
        ((color_hex >> 16) & 0xff) as u8,
        ((color_hex >> 8) & 0xff) as u8,
        (color_hex & 0xff) as u8,
        255,
    ];

    for (char_idx, ch) in chars.into_iter().enumerate() {
        let glyph = glyph_rows(ch);
        for (row_idx, row) in glyph.into_iter().enumerate() {
            for col_idx in 0..5 {
                if row & (1 << (4 - col_idx)) == 0 {
                    continue;
                }
                for y_scale in 0..scale {
                    for x_scale in 0..scale {
                        let x = start_x + (char_idx as u32 * 6 + col_idx as u32) * scale + x_scale;
                        let y = start_y + row_idx as u32 * scale + y_scale;
                        if x < dst_w && y < dst_h {
                            let index = ((y * dst_w + x) * 4) as usize;
                            blend_pixel(&mut dst[index..index + 4], &color, blend_mode);
                        }
                    }
                }
            }
        }
    }
}

fn glyph_rows(ch: char) -> [u8; 7] {
    match ch.to_ascii_uppercase() {
        'A' => [14, 17, 17, 31, 17, 17, 17],
        'B' => [30, 17, 17, 30, 17, 17, 30],
        'C' => [14, 17, 16, 16, 16, 17, 14],
        'D' => [30, 17, 17, 17, 17, 17, 30],
        'E' => [31, 16, 16, 30, 16, 16, 31],
        'F' => [31, 16, 16, 30, 16, 16, 16],
        'G' => [14, 17, 16, 23, 17, 17, 15],
        'H' => [17, 17, 17, 31, 17, 17, 17],
        'I' => [14, 4, 4, 4, 4, 4, 14],
        'J' => [7, 2, 2, 2, 18, 18, 12],
        'K' => [17, 18, 20, 24, 20, 18, 17],
        'L' => [16, 16, 16, 16, 16, 16, 31],
        'M' => [17, 27, 21, 21, 17, 17, 17],
        'N' => [17, 25, 21, 19, 17, 17, 17],
        'O' => [14, 17, 17, 17, 17, 17, 14],
        'P' => [30, 17, 17, 30, 16, 16, 16],
        'Q' => [14, 17, 17, 17, 21, 18, 13],
        'R' => [30, 17, 17, 30, 20, 18, 17],
        'S' => [15, 16, 16, 14, 1, 1, 30],
        'T' => [31, 4, 4, 4, 4, 4, 4],
        'U' => [17, 17, 17, 17, 17, 17, 14],
        'V' => [17, 17, 17, 17, 17, 10, 4],
        'W' => [17, 17, 17, 21, 21, 21, 10],
        'X' => [17, 17, 10, 4, 10, 17, 17],
        'Y' => [17, 17, 10, 4, 4, 4, 4],
        'Z' => [31, 1, 2, 4, 8, 16, 31],
        '0' => [14, 17, 19, 21, 25, 17, 14],
        '1' => [4, 12, 4, 4, 4, 4, 14],
        '2' => [14, 17, 1, 2, 4, 8, 31],
        '3' => [30, 1, 1, 14, 1, 1, 30],
        '4' => [2, 6, 10, 18, 31, 2, 2],
        '5' => [31, 16, 16, 30, 1, 1, 30],
        '6' => [14, 16, 16, 30, 17, 17, 14],
        '7' => [31, 1, 2, 4, 8, 8, 8],
        '8' => [14, 17, 17, 14, 17, 17, 14],
        '9' => [14, 17, 17, 15, 1, 1, 14],
        '.' => [0, 0, 0, 0, 0, 12, 12],
        '-' => [0, 0, 0, 31, 0, 0, 0],
        '_' => [0, 0, 0, 0, 0, 0, 31],
        ':' => [0, 12, 12, 0, 12, 12, 0],
        '/' => [1, 2, 2, 4, 8, 8, 16],
        ' ' => [0; 7],
        _ => [14, 17, 1, 2, 4, 0, 4],
    }
}
