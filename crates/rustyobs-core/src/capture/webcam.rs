//! Cross-platform webcam discovery and capture metadata (Phase 9).

use std::process::{Command, Stdio};

use serde::{Deserialize, Serialize};

use crate::encoder::find_ffmpeg_binary;

/// Metadata describing an attached webcam / video capture device.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WebcamDeviceInfo {
    pub id: String,
    pub name: String,
    pub backend: &'static str,
}

/// Lists attached webcam devices via FFmpeg platform device enumeration
/// (`avfoundation` on macOS, `dshow` on Windows, `v4l2` on Linux).
#[must_use]
pub fn list_webcam_devices() -> Vec<WebcamDeviceInfo> {
    let Ok(ffmpeg) = find_ffmpeg_binary() else {
        return Vec::new();
    };

    #[cfg(target_os = "macos")]
    {
        let Ok(out) = Command::new(ffmpeg)
            .args([
                "-hide_banner",
                "-f",
                "avfoundation",
                "-list_devices",
                "true",
                "-i",
                "",
            ])
            .stdin(Stdio::null())
            .output()
        else {
            return Vec::new();
        };
        parse_avfoundation_video_devices(&String::from_utf8_lossy(&out.stderr))
    }

    #[cfg(target_os = "windows")]
    {
        let Ok(out) = Command::new(ffmpeg)
            .args([
                "-hide_banner",
                "-list_devices",
                "true",
                "-f",
                "dshow",
                "-i",
                "dummy",
            ])
            .stdin(Stdio::null())
            .output()
        else {
            return Vec::new();
        };
        parse_dshow_video_devices(&String::from_utf8_lossy(&out.stderr))
    }

    #[cfg(all(not(target_os = "macos"), not(target_os = "windows")))]
    {
        let _ = ffmpeg;
        list_v4l2_devices()
    }
}

/// Parses FFmpeg `avfoundation -list_devices` stderr for video devices.
#[must_use]
pub fn parse_avfoundation_video_devices(stderr: &str) -> Vec<WebcamDeviceInfo> {
    let mut devices = Vec::new();
    let mut in_video_section = false;

    for line in stderr.lines() {
        if line.contains("AVFoundation video devices:") {
            in_video_section = true;
            continue;
        }
        if line.contains("AVFoundation audio devices:") {
            break;
        }
        if !in_video_section {
            continue;
        }
        if let Some(bracket_start) = line.rfind('[')
            && let Some(bracket_end) = line[bracket_start..].find(']')
        {
            let id = line[bracket_start + 1..bracket_start + bracket_end].trim();
            let name = line[bracket_start + bracket_end + 1..].trim();
            if !id.is_empty() && !name.is_empty() && !name.contains("Capture screen") {
                devices.push(WebcamDeviceInfo {
                    id: id.to_owned(),
                    name: name.to_owned(),
                    backend: "avfoundation",
                });
            }
        }
    }

    devices
}

/// Parses FFmpeg `dshow -list_devices` stderr for video devices.
#[must_use]
pub fn parse_dshow_video_devices(stderr: &str) -> Vec<WebcamDeviceInfo> {
    let mut devices = Vec::new();
    for line in stderr.lines() {
        if !line.contains("(video)") {
            continue;
        }
        if let Some(first_quote) = line.find('"')
            && let Some(end_quote) = line[first_quote + 1..].find('"')
        {
            let name = &line[first_quote + 1..first_quote + 1 + end_quote];
            devices.push(WebcamDeviceInfo {
                id: name.to_owned(),
                name: name.to_owned(),
                backend: "dshow",
            });
        }
    }
    devices
}

#[cfg(all(not(target_os = "macos"), not(target_os = "windows")))]
fn list_v4l2_devices() -> Vec<WebcamDeviceInfo> {
    let Ok(entries) = std::fs::read_dir("/sys/class/video4linux") else {
        return Vec::new();
    };
    let mut devices = Vec::new();
    for entry in entries.flatten() {
        let dev_name = entry.file_name().to_string_lossy().into_owned();
        let label = std::fs::read_to_string(entry.path().join("name"))
            .map(|s| s.trim().to_owned())
            .unwrap_or_else(|_| dev_name.clone());
        devices.push(WebcamDeviceInfo {
            id: format!("/dev/{dev_name}"),
            name: label,
            backend: "v4l2",
        });
    }
    devices
}
