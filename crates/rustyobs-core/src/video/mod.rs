//! Video frame metadata, shared zero-copy pixel buffers, filters, and performance metrics.

use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::error::{Result, RustyObsError};

/// Supported pixel format descriptors for video frames.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum PixelFormat {
    Rgba8,
    Bgra8,
    Nv12,
    I420,
}

/// Platform-independent video frame metadata.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VideoFrame {
    pub width: u32,
    pub height: u32,
    pub timestamp_ns: u64,
    pub format: PixelFormat,
}

impl VideoFrame {
    /// Validates that frame dimensions are non-zero.
    pub fn validate(&self) -> Result<()> {
        if self.width == 0 || self.height == 0 {
            return Err(RustyObsError::UnsupportedFormat(format!(
                "invalid frame dimensions: {}x{}",
                self.width, self.height
            )));
        }
        Ok(())
    }
}

/// Immutable, reference-counted video frame so capture, preview, recording,
/// streaming, and replay can share pixel memory without full-frame clones.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CapturedFrame {
    pub width: u32,
    pub height: u32,
    pub timestamp_ns: u64,
    pub format: PixelFormat,
    pub bytes: Vec<u8>,
}

impl CapturedFrame {
    /// Validates dimensions and tight-packed byte buffer length.
    pub fn validate(&self) -> Result<()> {
        if self.width == 0 || self.height == 0 {
            return Err(RustyObsError::UnsupportedFormat(format!(
                "invalid frame dimensions: {}x{}",
                self.width, self.height
            )));
        }
        if matches!(self.format, PixelFormat::Rgba8 | PixelFormat::Bgra8) {
            let expected = (self.width as usize)
                .saturating_mul(self.height as usize)
                .saturating_mul(4);
            if self.bytes.len() != expected {
                return Err(RustyObsError::UnsupportedFormat(format!(
                    "expected {expected} bytes for {}x{} {:?}, got {}",
                    self.width,
                    self.height,
                    self.format,
                    self.bytes.len()
                )));
            }
        }
        Ok(())
    }

    /// Converts an `Rgba8` buffer to `Bgra8` in-place with zero extra allocation.
    pub fn convert_rgba_to_bgra_in_place(&mut self) {
        if self.format != PixelFormat::Rgba8 {
            return;
        }
        rgba_to_bgra_slice(&mut self.bytes);
        self.format = PixelFormat::Bgra8;
    }

    /// Wraps this frame in an [`Arc`] for zero-copy fan-out across consumers.
    #[must_use]
    pub fn into_shared(self) -> Arc<Self> {
        Arc::new(self)
    }

    /// Produces a BGRA-swizzled copy from an immutable RGBA shared frame when needed by GPUI.
    #[must_use]
    pub fn to_bgra_bytes(&self) -> Vec<u8> {
        let mut out = self.bytes.clone();
        if self.format == PixelFormat::Rgba8 {
            rgba_to_bgra_slice(&mut out);
        }
        out
    }
}

/// Fast 4-pixel unrolled RGBA <-> BGRA channel swap for SIMD auto-vectorization.
#[inline]
pub fn rgba_to_bgra_slice(bytes: &mut [u8]) {
    let mut chunks = bytes.chunks_exact_mut(16);
    for block in &mut chunks {
        block.swap(0, 2);
        block.swap(4, 6);
        block.swap(8, 10);
        block.swap(12, 14);
    }
    for pixel in chunks.into_remainder().chunks_exact_mut(4) {
        pixel.swap(0, 2);
    }
}

/// Real-time video color and opacity filter settings (Phase 9).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct VideoFilterConfig {
    pub enabled: bool,
    /// Brightness offset in `-0.5..=0.5`.
    pub brightness: f32,
    /// Contrast multiplier in `0.5..=2.0`.
    pub contrast: f32,
    /// Layer opacity in `0.1..=1.0`.
    pub opacity: f32,
}

impl Default for VideoFilterConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            brightness: 0.0,
            contrast: 1.0,
            opacity: 1.0,
        }
    }
}

impl VideoFilterConfig {
    /// Applies brightness/contrast adjustments in-place on an `Rgba8` or `Bgra8` buffer.
    pub fn apply_in_place(&self, bytes: &mut [u8]) {
        if !self.enabled {
            return;
        }
        let b_offset = self.brightness.clamp(-0.5, 0.5) * 255.0;
        let contrast = self.contrast.clamp(0.5, 2.0);
        let alpha_scale = self.opacity.clamp(0.1, 1.0);

        for px in bytes.chunks_exact_mut(4) {
            for ch in &mut px[0..3] {
                let centered = (f32::from(*ch) - 128.0) * contrast + 128.0 + b_offset;
                *ch = centered.clamp(0.0, 255.0) as u8;
            }
            if alpha_scale < 0.999 {
                px[3] = (f32::from(px[3]) * alpha_scale).clamp(0.0, 255.0) as u8;
            }
        }
    }
}

/// Lightweight telemetry counters for the capture pipeline.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CaptureMetrics {
    pub frames_received: u64,
    pub frames_dropped: u64,
    pub resolution_changes: u64,
    pub last_width: u32,
    pub last_height: u32,
}

/// Runtime performance telemetry tracked for Phase 8 benchmarking & status reporting.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct PerformanceStats {
    pub init_time_us: u64,
    pub capture_fps: f32,
    pub preview_render_us: u64,
    pub encoder_name: &'static str,
    pub hardware_accelerated: bool,
}
