//! Platform-independent capture manager trait.

use crate::capture::types::{CaptureConfig, DisplayInfo, WindowInfo};
use crate::error::Result;

/// Abstraction implemented by platform capture backends (e.g. ScreenCaptureKit on macOS).
pub trait CaptureManager: Send {
    /// Enumerates currently connected displays.
    fn list_displays(&self) -> Result<Vec<DisplayInfo>>;

    /// Enumerates currently capturable windows.
    fn list_windows(&self) -> Result<Vec<WindowInfo>>;

    /// Starts capturing with the given configuration.
    fn start(&mut self, config: CaptureConfig) -> Result<()>;

    /// Stops the active capture session cleanly.
    fn stop(&mut self) -> Result<()>;
}
