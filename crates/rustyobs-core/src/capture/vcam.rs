//! Virtual camera output subsystem boundary (Phase 9).

use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::error::{Result, RustyObsError};
use crate::video::CapturedFrame;

/// Virtual camera output state.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum VirtualCameraState {
    #[default]
    Stopped,
    Active,
}

/// Manages virtual camera frame publication and OS backend requirements.
#[derive(Debug, Default)]
pub struct VirtualCameraSink {
    state: VirtualCameraState,
    frames_published: u64,
    last_frame: Option<Arc<CapturedFrame>>,
}

impl VirtualCameraSink {
    /// Returns the current virtual camera state.
    #[inline]
    #[must_use]
    pub const fn state(&self) -> VirtualCameraState {
        self.state
    }

    /// Returns total frames delivered to the virtual camera sink.
    #[inline]
    #[must_use]
    pub const fn frames_published(&self) -> u64 {
        self.frames_published
    }

    /// Starts virtual camera output.
    pub fn start(&mut self) -> Result<()> {
        if self.state == VirtualCameraState::Active {
            return Err(RustyObsError::InvalidStateTransition(
                "virtual camera is already active".to_owned(),
            ));
        }
        self.state = VirtualCameraState::Active;
        self.frames_published = 0;
        Ok(())
    }

    /// Publishes a shared frame to the virtual camera sink when active.
    pub fn publish_frame(&mut self, frame: Arc<CapturedFrame>) {
        if self.state == VirtualCameraState::Active {
            self.last_frame = Some(frame);
            self.frames_published += 1;
        }
    }

    /// Stops virtual camera output cleanly.
    pub fn stop(&mut self) {
        self.state = VirtualCameraState::Stopped;
        self.last_frame = None;
    }

    /// Returns OS-specific virtual camera driver guidance.
    #[must_use]
    pub const fn platform_driver_note() -> &'static str {
        #[cfg(target_os = "macos")]
        {
            "macOS virtual camera uses CoreMediaIO System Extension inside a signed .app bundle."
        }
        #[cfg(target_os = "windows")]
        {
            "Windows virtual camera integrates with Media Foundation / DirectShow virtual device registration."
        }
        #[cfg(all(not(target_os = "macos"), not(target_os = "windows")))]
        {
            "Linux virtual camera outputs to a v4l2loopback kernel device (/dev/video*)."
        }
    }
}
