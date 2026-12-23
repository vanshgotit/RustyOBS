//! Persistent application configuration (TOML / Serde).

use serde::{Deserialize, Serialize};

use crate::encoder::OutputContainer;
use crate::error::{Result, RustyObsError};

/// Top-level application configuration.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AppConfig {
    pub canvas_width: u32,
    pub canvas_height: u32,
    pub fps: u32,
    pub container: OutputContainer,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            canvas_width: 1920,
            canvas_height: 1080,
            fps: 60,
            container: OutputContainer::Mkv,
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
}
