//! Live streaming subsystem boundary (RTMP planned for Phase 7).

use serde::{Deserialize, Serialize};

/// Connection settings for a live stream output.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StreamConfig {
    pub server_url: String,
    pub bitrate_kbps: u32,
}
