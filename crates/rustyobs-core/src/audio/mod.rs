//! Audio capture and processing subsystem boundary.

use serde::{Deserialize, Serialize};

/// Metadata describing an audio input device.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AudioDeviceInfo {
    pub id: String,
    pub name: String,
    pub sample_rate_hz: u32,
    pub channels: u16,
}
