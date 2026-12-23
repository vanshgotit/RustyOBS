//! Media encoding and container muxing subsystem boundary.

use serde::{Deserialize, Serialize};

/// Planned container formats for local recording.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum OutputContainer {
    #[default]
    Mkv,
    Mp4,
}
