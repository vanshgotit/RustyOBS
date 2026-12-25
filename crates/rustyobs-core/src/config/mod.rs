//! Persistent application configuration, profiles, and backward-compatible schema versioning.

use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::encoder::{EncoderProfile, OutputContainer};
use crate::error::{Result, RustyObsError};

/// Current configuration schema version.
pub const CONFIG_SCHEMA_VERSION: u32 = 1;

/// Top-level application configuration.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AppConfig {
    #[serde(default = "default_schema_version")]
    pub schema_version: u32,
    pub canvas_width: u32,
    pub canvas_height: u32,
    pub fps: u32,
    pub container: OutputContainer,
    #[serde(default)]
    pub encoder: EncoderProfile,
    #[serde(default = "default_replay_seconds")]
    pub replay_buffer_seconds: u32,
    #[serde(default = "crate::encoder::default_recordings_dir")]
    pub recording_dir: PathBuf,
    #[serde(default = "default_true")]
    pub show_cursor: bool,
}

const fn default_schema_version() -> u32 {
    CONFIG_SCHEMA_VERSION
}

const fn default_replay_seconds() -> u32 {
    15
}

const fn default_true() -> bool {
    true
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            schema_version: CONFIG_SCHEMA_VERSION,
            canvas_width: 1920,
            canvas_height: 1080,
            fps: 60,
            container: OutputContainer::Mkv,
            encoder: EncoderProfile::AutoHardware,
            replay_buffer_seconds: 15,
            recording_dir: crate::encoder::default_recordings_dir(),
            show_cursor: true,
        }
    }
}

impl AppConfig {
    /// Validates configuration invariants.
    pub fn validate(&self) -> Result<()> {
        if self.canvas_width == 0 || self.canvas_height == 0 {
            return Err(RustyObsError::InvalidConfiguration(format!(
                "canvas dimensions must be positive, got {}x{}",
                self.canvas_width, self.canvas_height
            )));
        }
        if self.fps == 0 || self.fps > 240 {
            return Err(RustyObsError::InvalidConfiguration(format!(
                "fps must be within 1..=240, got {}",
                self.fps
            )));
        }
        if self.replay_buffer_seconds == 0 || self.replay_buffer_seconds > 300 {
            return Err(RustyObsError::InvalidConfiguration(format!(
                "replay_buffer_seconds must be within 1..=300, got {}",
                self.replay_buffer_seconds
            )));
        }
        Ok(())
    }

    /// Serializes this configuration as TOML.
    pub fn to_toml_string(&self) -> Result<String> {
        toml::to_string_pretty(self)
            .map_err(|err| RustyObsError::InvalidConfiguration(err.to_string()))
    }

    /// Parses and validates a configuration from TOML.
    pub fn from_toml_str(input: &str) -> Result<Self> {
        let config: Self = toml::from_str(input)
            .map_err(|err| RustyObsError::InvalidConfiguration(err.to_string()))?;
        config.validate()?;
        Ok(config)
    }

    /// Saves this configuration atomically to `path`.
    pub fn save_to_path(&self, path: &Path) -> Result<()> {
        self.validate()?;
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|err| {
                RustyObsError::OutputFailed(format!(
                    "failed to create config directory {}: {err}",
                    parent.display()
                ))
            })?;
        }
        let body = self.to_toml_string()?;
        fs::write(path, body).map_err(|err| {
            RustyObsError::OutputFailed(format!("failed to write config {}: {err}", path.display()))
        })?;
        Ok(())
    }

    /// Loads and validates configuration from `path`.
    pub fn load_from_path(path: &Path) -> Result<Self> {
        let raw = fs::read_to_string(path).map_err(|err| {
            RustyObsError::InvalidConfiguration(format!(
                "failed to read config {}: {err}",
                path.display()
            ))
        })?;
        Self::from_toml_str(&raw)
    }
}

/// Named studio profile pairing an [`AppConfig`] with a human-readable name.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StudioProfile {
    pub name: String,
    pub config: AppConfig,
}

/// Manages named profiles (e.g. "Default", "Low Latency Stream", "High Quality Local").
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProfileManager {
    profiles: Vec<StudioProfile>,
    active_profile: String,
}

impl Default for ProfileManager {
    fn default() -> Self {
        Self {
            profiles: vec![
                StudioProfile {
                    name: "Default".to_owned(),
                    config: AppConfig::default(),
                },
                StudioProfile {
                    name: "Low-Latency 720p60".to_owned(),
                    config: AppConfig {
                        canvas_width: 1280,
                        canvas_height: 720,
                        fps: 60,
                        ..AppConfig::default()
                    },
                },
            ],
            active_profile: "Default".to_owned(),
        }
    }
}

impl ProfileManager {
    /// Returns all available profiles.
    #[inline]
    #[must_use]
    pub fn profiles(&self) -> &[StudioProfile] {
        &self.profiles
    }

    /// Returns the active profile name.
    #[inline]
    #[must_use]
    pub fn active_name(&self) -> &str {
        &self.active_profile
    }

    /// Returns the active profile's configuration.
    #[must_use]
    pub fn active_config(&self) -> &AppConfig {
        self.profiles
            .iter()
            .find(|p| p.name == self.active_profile)
            .map_or(&self.profiles[0].config, |p| &p.config)
    }

    /// Switches the active profile by name.
    pub fn select_profile(&mut self, name: &str) -> Result<&AppConfig> {
        if !self.profiles.iter().any(|p| p.name == name) {
            return Err(RustyObsError::InvalidConfiguration(format!(
                "profile not found: {name}"
            )));
        }
        self.active_profile = name.to_owned();
        Ok(self.active_config())
    }

    /// Creates or updates a named profile.
    pub fn upsert_profile(&mut self, name: impl Into<String>, config: AppConfig) -> Result<()> {
        config.validate()?;
        let trimmed = name.into().trim().to_owned();
        if trimmed.is_empty() {
            return Err(RustyObsError::InvalidConfiguration(
                "profile name cannot be empty".to_owned(),
            ));
        }
        if let Some(existing) = self.profiles.iter_mut().find(|p| p.name == trimmed) {
            existing.config = config;
        } else {
            self.profiles.push(StudioProfile {
                name: trimmed,
                config,
            });
        }
        Ok(())
    }

    /// Renames an existing profile.
    pub fn rename_profile(&mut self, old_name: &str, new_name: impl Into<String>) -> Result<()> {
        let trimmed = new_name.into().trim().to_owned();
        if trimmed.is_empty() {
            return Err(RustyObsError::InvalidConfiguration(
                "profile name cannot be empty".to_owned(),
            ));
        }
        if self.profiles.iter().any(|p| p.name == trimmed) {
            return Err(RustyObsError::InvalidConfiguration(format!(
                "profile already exists: {trimmed}"
            )));
        }
        let profile = self
            .profiles
            .iter_mut()
            .find(|p| p.name == old_name)
            .ok_or_else(|| {
                RustyObsError::InvalidConfiguration(format!("profile not found: {old_name}"))
            })?;
        profile.name = trimmed.clone();
        if self.active_profile == old_name {
            self.active_profile = trimmed;
        }
        Ok(())
    }

    /// Duplicates an existing profile under `new_name`.
    pub fn duplicate_profile(
        &mut self,
        source_name: &str,
        new_name: impl Into<String>,
    ) -> Result<()> {
        let trimmed = new_name.into().trim().to_owned();
        if trimmed.is_empty() {
            return Err(RustyObsError::InvalidConfiguration(
                "profile name cannot be empty".to_owned(),
            ));
        }
        if self.profiles.iter().any(|p| p.name == trimmed) {
            return Err(RustyObsError::InvalidConfiguration(format!(
                "profile already exists: {trimmed}"
            )));
        }
        let cfg = self
            .profiles
            .iter()
            .find(|p| p.name == source_name)
            .ok_or_else(|| {
                RustyObsError::InvalidConfiguration(format!("profile not found: {source_name}"))
            })?
            .config
            .clone();
        self.profiles.push(StudioProfile {
            name: trimmed,
            config: cfg,
        });
        Ok(())
    }

    /// Removes a profile by name (refusing to remove the last remaining profile).
    pub fn remove_profile(&mut self, name: &str) -> Result<()> {
        if self.profiles.len() <= 1 {
            return Err(RustyObsError::InvalidConfiguration(
                "cannot remove the last remaining profile".to_owned(),
            ));
        }
        let idx = self
            .profiles
            .iter()
            .position(|p| p.name == name)
            .ok_or_else(|| {
                RustyObsError::InvalidConfiguration(format!("profile not found: {name}"))
            })?;
        self.profiles.remove(idx);
        if self.active_profile == name {
            self.active_profile = self.profiles[0].name.clone();
        }
        Ok(())
    }
}

/// Returns the platform-appropriate configuration directory for rustyOBS.
#[must_use]
pub fn default_config_dir() -> PathBuf {
    #[cfg(target_os = "macos")]
    let base = std::env::var_os("HOME")
        .map(|h| PathBuf::from(h).join("Library").join("Application Support"));

    #[cfg(target_os = "windows")]
    let base = std::env::var_os("APPDATA").map(PathBuf::from);

    #[cfg(all(not(target_os = "macos"), not(target_os = "windows")))]
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")));

    base.unwrap_or_else(std::env::temp_dir).join("rustyOBS")
}

/// Returns the default application config file path.
#[must_use]
pub fn default_config_path() -> PathBuf {
    default_config_dir().join("config.toml")
}
