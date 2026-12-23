//! Video frame metadata, pixel buffers, and capture metrics.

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

/// Owned video frame delivered from the capture pipeline.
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
        for pixel in self.bytes.chunks_exact_mut(4) {
            pixel.swap(0, 2);
        }
        self.format = PixelFormat::Bgra8;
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
