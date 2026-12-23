//! Typed error definitions for subsystem boundaries.

use thiserror::Error;

/// Convenience result alias using [`RustyObsError`].
pub type Result<T> = std::result::Result<T, RustyObsError>;

/// Categorized errors produced by rustyOBS subsystems.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum RustyObsError {
    /// Required OS permission (e.g. Screen Recording or Microphone) was denied.
    #[error("permission denied: {0}")]
    PermissionDenied(String),

    /// Requested capture or audio device is unavailable or disconnected.
    #[error("device unavailable: {0}")]
    DeviceUnavailable(String),

    /// Screen or window capture failed.
    #[error("capture failed: {0}")]
    CaptureFailed(String),

    /// Video or audio encoder failed.
    #[error("encoder failed: {0}")]
    EncoderFailed(String),

    /// Output muxer, file writer, or streaming destination failed.
    #[error("output failed: {0}")]
    OutputFailed(String),

    /// Invalid configuration or user input.
    #[error("invalid configuration: {0}")]
    InvalidConfiguration(String),

    /// Unsupported pixel format, sample format, codec, or container.
    #[error("unsupported format: {0}")]
    UnsupportedFormat(String),

    /// Referenced scene identifier does not exist.
    #[error("scene not found: {0}")]
    SceneNotFound(String),

    /// Referenced source identifier does not exist.
    #[error("source not found: {0}")]
    SourceNotFound(String),

    /// Requested state transition is not valid from the current state.
    #[error("invalid state transition: {0}")]
    InvalidStateTransition(String),
}
