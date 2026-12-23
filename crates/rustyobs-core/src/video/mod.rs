//! Video frame metadata and pixel format definitions.

use serde::{Deserialize, Serialize};

use crate::error::{Result, RustyObsError};

/// Supported pixel format descriptors for video frames.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum PixelFormat {
    Bgra8,
    Nv12,
    I420,
}

/// Platform-independent video frame metadata.
///
/// Actual pixel ownership (GPU surface / IOSurface / pooled buffer) will be
/// introduced in Phase 2/3 to keep zero-copy paths intact.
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
