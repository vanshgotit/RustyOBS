//! Hardware-accelerated video encoder discovery and software fallback.

use std::process::{Command, Stdio};

use serde::{Deserialize, Serialize};

use crate::encoder::ffmpeg::find_ffmpeg_binary;

/// User-selectable video encoder preference.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum EncoderProfile {
    /// Prefer the fastest OS hardware H.264 encoder, falling back to `libx264`.
    #[default]
    AutoHardware,
    /// Explicitly request OS hardware H.264 (falls back to `libx264` if unavailable).
    HardwareH264,
    /// Explicitly request OS hardware HEVC/H.265 (falls back to `libx265` / `libx264`).
    HardwareHevc,
    /// Force CPU software `libx264`.
    SoftwareH264,
    /// Force CPU software `libx265`.
    SoftwareHevc,
}

impl EncoderProfile {
    /// Human-readable display label.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::AutoHardware => "Auto (HW)",
            Self::HardwareH264 => "HW H.264",
            Self::HardwareHevc => "HW HEVC",
            Self::SoftwareH264 => "SW x264",
            Self::SoftwareHevc => "SW x265",
        }
    }

    /// Cycles to the next encoder profile.
    #[must_use]
    pub const fn next(self) -> Self {
        match self {
            Self::AutoHardware => Self::HardwareH264,
            Self::HardwareH264 => Self::HardwareHevc,
            Self::HardwareHevc => Self::SoftwareH264,
            Self::SoftwareH264 => Self::SoftwareHevc,
            Self::SoftwareHevc => Self::AutoHardware,
        }
    }
}

/// Discovered FFmpeg video encoders on the current machine.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AvailableEncoders {
    pub h264_hw: Vec<&'static str>,
    pub hevc_hw: Vec<&'static str>,
    pub has_libx264: bool,
    pub has_libx265: bool,
}

impl AvailableEncoders {
    /// Probes the installed `ffmpeg` binary for supported hardware and software encoders.
    #[must_use]
    pub fn probe() -> Self {
        let Ok(ffmpeg) = find_ffmpeg_binary() else {
            return Self::default();
        };
        let Ok(output) = Command::new(ffmpeg)
            .args(["-hide_banner", "-encoders"])
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .output()
        else {
            return Self::default();
        };
        if !output.status.success() {
            return Self::default();
        }
        Self::parse_ffmpeg_encoders(&String::from_utf8_lossy(&output.stdout))
    }

    /// Parses `ffmpeg -encoders` output deterministically (also unit-testable offline).
    #[must_use]
    pub fn parse_ffmpeg_encoders(stdout: &str) -> Self {
        let mut info = Self::default();

        let h264_candidates: &[&'static str] = if cfg!(target_os = "macos") {
            &["h264_videotoolbox"]
        } else if cfg!(target_os = "windows") {
            &["h264_nvenc", "h264_amf", "h264_qsv", "h264_mf"]
        } else {
            &["h264_vaapi", "h264_nvenc", "h264_qsv"]
        };

        let hevc_candidates: &[&'static str] = if cfg!(target_os = "macos") {
            &["hevc_videotoolbox"]
        } else if cfg!(target_os = "windows") {
            &["hevc_nvenc", "hevc_amf", "hevc_qsv", "hevc_mf"]
        } else {
            &["hevc_vaapi", "hevc_nvenc", "hevc_qsv"]
        };

        for &cand in h264_candidates {
            if stdout.contains(cand) {
                info.h264_hw.push(cand);
            }
        }
        for &cand in hevc_candidates {
            if stdout.contains(cand) {
                info.hevc_hw.push(cand);
            }
        }
        info.has_libx264 = stdout.contains("libx264");
        info.has_libx265 = stdout.contains("libx265");
        info
    }

    /// Resolves the preferred FFmpeg encoder name and whether it is hardware-accelerated.
    ///
    /// Note: RTMP (`flv`) requires H.264 rather than HEVC for standard compatibility, so
    /// `h264_only = true` forces an H.264 codec choice.
    #[must_use]
    pub fn resolve_codec(&self, profile: EncoderProfile, h264_only: bool) -> (&'static str, bool) {
        if h264_only {
            return match profile {
                EncoderProfile::SoftwareH264 | EncoderProfile::SoftwareHevc => ("libx264", false),
                EncoderProfile::AutoHardware
                | EncoderProfile::HardwareH264
                | EncoderProfile::HardwareHevc => {
                    if let Some(&hw) = self.h264_hw.first() {
                        (hw, true)
                    } else {
                        ("libx264", false)
                    }
                }
            };
        }

        match profile {
            EncoderProfile::AutoHardware | EncoderProfile::HardwareH264 => {
                if let Some(&hw) = self.h264_hw.first() {
                    (hw, true)
                } else {
                    ("libx264", false)
                }
            }
            EncoderProfile::HardwareHevc => {
                if let Some(&hw) = self.hevc_hw.first() {
                    (hw, true)
                } else if self.has_libx265 {
                    ("libx265", false)
                } else {
                    ("libx264", false)
                }
            }
            EncoderProfile::SoftwareH264 => ("libx264", false),
            EncoderProfile::SoftwareHevc => {
                if self.has_libx265 {
                    ("libx265", false)
                } else {
                    ("libx264", false)
                }
            }
        }
    }
}

/// Appends codec-specific FFmpeg low-latency tuning flags.
pub fn append_video_codec_args(cmd: &mut Command, codec: &str, bitrate_kbps: u32) {
    cmd.arg("-c:v").arg(codec);

    if codec == "libx264" || codec == "libx265" {
        cmd.arg("-preset").arg("veryfast");
        if codec == "libx264" {
            cmd.arg("-tune").arg("zerolatency");
        }
    } else if codec.ends_with("_videotoolbox") {
        cmd.arg("-realtime").arg("true");
        cmd.arg("-allow_sw").arg("true");
    } else if codec.ends_with("_nvenc") {
        cmd.arg("-preset").arg("p4").arg("-tune").arg("ll");
    } else if codec.ends_with("_qsv") {
        cmd.arg("-preset").arg("veryfast");
    }

    cmd.arg("-pix_fmt")
        .arg("yuv420p")
        .arg("-b:v")
        .arg(format!("{bitrate_kbps}k"));
}
