//! Screen, window, webcam, and virtual camera capture subsystem.

pub mod manager;
pub mod syphon;
pub mod types;
pub mod vcam;
pub mod webcam;
pub mod xcap_backend;

pub use self::manager::CaptureManager;
pub use self::syphon::{SyphonCaptureBackend, SyphonServerInfo};
pub use self::types::{
    CaptureConfig, CapturePipelineEvent, CaptureTarget, DisplayInfo, WindowInfo,
};
pub use self::vcam::{VirtualCameraSink, VirtualCameraState};
pub use self::webcam::{
    WebcamCaptureBackend, WebcamDeviceInfo, list_webcam_devices, parse_avfoundation_video_devices,
    parse_dshow_video_devices,
};
pub use self::xcap_backend::XcapCaptureBackend;
