//! Shared capture configuration and device metadata types.

use serde::{Deserialize, Serialize};

use crate::error::{Result, RustyObsError};

/// Metadata describing an available display.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DisplayInfo {
    pub id: u32,
    pub name: String,
    pub width: u32,
    pub height: u32,
}

/// Metadata describing a capturable application window.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WindowInfo {
    pub id: u32,
    pub title: String,
    pub app_name: String,
    pub width: u32,
    pub height: u32,
}

/// What a capture session should capture.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum CaptureTarget {
    Display { display_id: u32 },
    Window { window_id: u32 },
}

/// Configuration for a capture session.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CaptureConfig {
    pub target: CaptureTarget,
    pub target_fps: u32,
    pub show_cursor: bool,
}

impl CaptureConfig {
    /// Validates capture parameters before starting a platform backend.
    pub fn validate(&self) -> Result<()> {
        if self.target_fps == 0 || self.target_fps > 240 {
            return Err(RustyObsError::InvalidConfiguration(format!(
                "target_fps must be within 1..=240, got {}",
                self.target_fps
            )));
        }
        Ok(())
    }
}
