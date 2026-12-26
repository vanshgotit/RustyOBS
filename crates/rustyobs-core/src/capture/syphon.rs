//! Syphon server discovery and frame reception.

#[cfg(target_os = "macos")]
use std::collections::HashMap;
use std::sync::Arc;
#[cfg(target_os = "macos")]
use std::time::{SystemTime, UNIX_EPOCH};

use crate::error::{Result, RustyObsError};
use crate::video::CapturedFrame;
#[cfg(target_os = "macos")]
use crate::video::PixelFormat;

/// A currently announced Syphon server.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SyphonServerInfo {
    pub uuid: String,
    pub name: String,
    pub app_name: String,
}

impl SyphonServerInfo {
    /// Returns the server's display name, falling back to its owning app.
    #[must_use]
    pub fn display_name(&self) -> &str {
        if self.name.is_empty() {
            &self.app_name
        } else {
            &self.name
        }
    }
}

/// Receives frames from one or more Syphon servers.
#[derive(Default)]
pub struct SyphonCaptureBackend {
    #[cfg(target_os = "macos")]
    clients: HashMap<String, syphon_core::SyphonClient>,
}

impl std::fmt::Debug for SyphonCaptureBackend {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SyphonCaptureBackend")
            .field("connected_clients", &self.client_count())
            .finish()
    }
}

impl SyphonCaptureBackend {
    /// Lists servers currently announced to the Syphon directory.
    #[must_use]
    pub fn list_servers() -> Vec<SyphonServerInfo> {
        #[cfg(target_os = "macos")]
        {
            syphon_core::SyphonServerDirectory::servers()
                .into_iter()
                .map(|server| SyphonServerInfo {
                    uuid: server.uuid,
                    name: server.name,
                    app_name: server.app_name,
                })
                .collect()
        }
        #[cfg(not(target_os = "macos"))]
        Vec::new()
    }

    /// Connects to a server by UUID, or by display name for older saved sources.
    pub fn connect(&mut self, server_uuid: &str, server_name: &str) -> Result<String> {
        #[cfg(target_os = "macos")]
        {
            let info = syphon_core::SyphonServerDirectory::servers()
                .into_iter()
                .find(|server| {
                    if server_uuid.is_empty() {
                        server.display_name() == server_name || server.app_name == server_name
                    } else {
                        server.uuid == server_uuid
                    }
                })
                .ok_or_else(|| {
                    RustyObsError::DeviceUnavailable(format!("Syphon server '{server_name}'"))
                })?;
            let uuid = info.uuid.clone();
            let client = syphon_core::SyphonClient::connect_by_info(&info)
                .map_err(|err| RustyObsError::CaptureFailed(err.to_string()))?;
            if !client.is_connected() {
                return Err(RustyObsError::CaptureFailed(format!(
                    "Syphon server '{}' did not accept the connection",
                    info.display_name()
                )));
            }
            self.clients.insert(uuid.clone(), client);
            Ok(uuid)
        }
        #[cfg(not(target_os = "macos"))]
        {
            let _ = (server_uuid, server_name);
            Err(RustyObsError::CaptureFailed(
                "Syphon input is only available on macOS".to_owned(),
            ))
        }
    }

    /// Disconnects from one Syphon server.
    pub fn disconnect(&mut self, server_uuid: &str) {
        #[cfg(target_os = "macos")]
        self.clients.remove(server_uuid);
        #[cfg(not(target_os = "macos"))]
        let _ = server_uuid;
    }

    /// Returns whether any Syphon client is connected.
    #[must_use]
    pub fn is_active(&self) -> bool {
        self.client_count() > 0
    }

    /// Polls connected servers and returns newly published tight-packed BGRA frames.
    pub fn try_recv_frames(&self) -> Vec<(String, Arc<CapturedFrame>)> {
        #[cfg(target_os = "macos")]
        {
            let mut frames = Vec::new();
            for (uuid, client) in &self.clients {
                let Ok(Some(mut frame)) = client.try_receive() else {
                    continue;
                };
                let width = frame.width;
                let height = frame.height;
                if width == 0 || height == 0 {
                    continue;
                }
                let stride = frame.bytes_per_row();
                let Ok(padded) = frame.to_vec() else {
                    continue;
                };
                let row_bytes = width as usize * 4;
                if stride < row_bytes || padded.len() < stride.saturating_mul(height as usize) {
                    continue;
                }
                let mut bytes = Vec::with_capacity(row_bytes.saturating_mul(height as usize));
                for row in padded.chunks_exact(stride).take(height as usize) {
                    bytes.extend_from_slice(&row[..row_bytes]);
                }
                frames.push((
                    uuid.clone(),
                    Arc::new(CapturedFrame {
                        width,
                        height,
                        timestamp_ns: SystemTime::now()
                            .duration_since(UNIX_EPOCH)
                            .unwrap_or_default()
                            .as_nanos() as u64,
                        format: PixelFormat::Bgra8,
                        bytes,
                    }),
                ));
            }
            frames
        }
        #[cfg(not(target_os = "macos"))]
        Vec::new()
    }

    fn client_count(&self) -> usize {
        #[cfg(target_os = "macos")]
        {
            self.clients.len()
        }
        #[cfg(not(target_os = "macos"))]
        {
            0
        }
    }
}
