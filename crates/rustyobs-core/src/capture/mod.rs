//! Screen and window capture subsystem boundary.

pub mod manager;
pub mod types;

pub use self::manager::CaptureManager;
pub use self::types::{CaptureConfig, CaptureTarget, DisplayInfo, WindowInfo};
