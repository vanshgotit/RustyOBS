//! Recording configuration, file management, and crash recovery.

use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::encoder::OutputContainer;
use crate::encoder::hw::EncoderProfile;
use crate::error::{Result, RustyObsError};

/// Supported video codecs for local recording.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum VideoCodec {
    #[default]
    H264,
    Hevc,
}

/// Supported audio codecs for local recording.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum AudioCodec {
    #[default]
    Aac,
}

/// Multi-track audio routing configuration (Phase 9).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum AudioTrackMode {
    /// Single mixed stereo track (Track 1: Mic + Desktop).
    #[default]
    SingleMix,
    /// Multi-track MKV output (Track 1: Mix, Track 2: Mic, Track 3: Desktop).
    MultiTrack,
}

/// Configuration for a single recording session.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecordingConfig {
    pub output_dir: PathBuf,
    pub container: OutputContainer,
    pub video_codec: VideoCodec,
    pub audio_codec: AudioCodec,
    pub encoder_profile: EncoderProfile,
    pub audio_track_mode: AudioTrackMode,
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    pub video_bitrate_kbps: u32,
    pub audio_bitrate_kbps: u32,
    pub include_audio: bool,
}

impl Default for RecordingConfig {
    fn default() -> Self {
        Self {
            output_dir: default_recordings_dir(),
            container: OutputContainer::Mkv,
            video_codec: VideoCodec::H264,
            audio_codec: AudioCodec::Aac,
            encoder_profile: EncoderProfile::AutoHardware,
            audio_track_mode: AudioTrackMode::SingleMix,
            width: 1920,
            height: 1080,
            fps: 30,
            video_bitrate_kbps: 6_000,
            audio_bitrate_kbps: 192,
            include_audio: true,
        }
    }
}

impl RecordingConfig {
    /// Validates recording parameters before spawning the encoder.
    pub fn validate(&self) -> Result<()> {
        if self.width == 0 || self.height == 0 {
            return Err(RustyObsError::InvalidConfiguration(format!(
                "recording dimensions must be positive, got {}x{}",
                self.width, self.height
            )));
        }
        if self.fps == 0 || self.fps > 240 {
            return Err(RustyObsError::InvalidConfiguration(format!(
                "recording fps must be 1..=240, got {}",
                self.fps
            )));
        }
        if self.video_bitrate_kbps < 100 {
            return Err(RustyObsError::InvalidConfiguration(format!(
                "video_bitrate_kbps must be >= 100, got {}",
                self.video_bitrate_kbps
            )));
        }
        if self.include_audio && self.audio_bitrate_kbps < 32 {
            return Err(RustyObsError::InvalidConfiguration(format!(
                "audio_bitrate_kbps must be >= 32, got {}",
                self.audio_bitrate_kbps
            )));
        }
        Ok(())
    }
}

/// Returns the platform-appropriate default recordings directory.
#[must_use]
pub fn default_recordings_dir() -> PathBuf {
    #[cfg(target_os = "macos")]
    let base = std::env::var_os("HOME").map(|h| PathBuf::from(h).join("Movies"));

    #[cfg(target_os = "windows")]
    let base = std::env::var_os("USERPROFILE").map(|h| PathBuf::from(h).join("Videos"));

    #[cfg(all(not(target_os = "macos"), not(target_os = "windows")))]
    let base = std::env::var_os("HOME").map(|h| PathBuf::from(h).join("Videos"));

    base.unwrap_or_else(std::env::temp_dir).join("rustyOBS")
}

/// Tracks the temporary `.part` path and final destination path of a recording.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecordingSessionFiles {
    pub part_path: PathBuf,
    pub final_path: PathBuf,
}

impl RecordingSessionFiles {
    /// Creates the output directory if needed and allocates unique `.part` and final paths.
    pub fn prepare(output_dir: &Path, container: OutputContainer) -> Result<Self> {
        fs::create_dir_all(output_dir).map_err(|err| {
            RustyObsError::OutputFailed(format!(
                "failed to create recordings directory {}: {err}",
                output_dir.display()
            ))
        })?;

        let epoch_ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis())
            .unwrap_or(0);
        let ext = container.extension();
        let stem = format!("rustyobs_{epoch_ms}");
        let final_path = output_dir.join(format!("{stem}.{ext}"));
        let part_path = output_dir.join(format!("{stem}.{ext}.part"));

        Ok(Self {
            part_path,
            final_path,
        })
    }

    /// Atomically promotes the `.part` file to its final playable path.
    pub fn finalize(&self) -> Result<PathBuf> {
        if !self.part_path.exists() {
            return Err(RustyObsError::OutputFailed(format!(
                "recording temp file missing: {}",
                self.part_path.display()
            )));
        }
        fs::rename(&self.part_path, &self.final_path).map_err(|err| {
            RustyObsError::OutputFailed(format!(
                "failed to finalize recording {}: {err}",
                self.final_path.display()
            ))
        })?;
        Ok(self.final_path.clone())
    }
}

/// Scans `output_dir` for leftover `.part` files from unclean shutdowns and recovers
/// non-empty files as `*.recovered.<ext>`.
pub fn recover_incomplete_recordings(output_dir: &Path) -> Result<Vec<PathBuf>> {
    if !output_dir.exists() {
        return Ok(Vec::new());
    }

    let entries = fs::read_dir(output_dir).map_err(|err| {
        RustyObsError::OutputFailed(format!(
            "failed to scan recordings directory {}: {err}",
            output_dir.display()
        ))
    })?;

    let mut recovered = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };

        let target_ext = if name.ends_with(".mkv.part") {
            Some("mkv")
        } else if name.ends_with(".mp4.part") {
            Some("mp4")
        } else {
            None
        };

        let Some(ext) = target_ext else {
            continue;
        };

        let size = entry.metadata().map(|m| m.len()).unwrap_or(0);
        if size == 0 {
            let _ = fs::remove_file(&path);
            continue;
        }

        let trimmed = name.trim_end_matches(".part");
        let stem = trimmed.trim_end_matches(&format!(".{ext}"));
        let recovered_path = output_dir.join(format!("{stem}.recovered.{ext}"));
        if fs::rename(&path, &recovered_path).is_ok() {
            recovered.push(recovered_path);
        }
    }

    Ok(recovered)
}
