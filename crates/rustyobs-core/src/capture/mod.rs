//! Screen and window capture subsystem boundary.

pub mod manager;
pub mod types;
pub mod xcap_backend;

pub use self::manager::CaptureManager;
pub use self::types::{
    CaptureConfig, CapturePipelineEvent, CaptureTarget, DisplayInfo, WindowInfo,
};
pub use self::xcap_backend::XcapCaptureBackend;
