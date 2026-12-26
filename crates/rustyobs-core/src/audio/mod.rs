//! Audio capture, filtering, buffering, metering, and mixer subsystem.

pub mod engine;
pub mod filters;
pub mod pipeline;

use serde::{Deserialize, Serialize};

use crate::core::AudioChannelId;
use crate::error::{Result, RustyObsError};

pub use self::engine::CpalAudioEngine;
pub use self::filters::{AudioFilterConfig, AudioFilterProcessor};
pub use self::pipeline::{
    AudioBuffer, AudioCaptureEvent, AudioRingBuffer, AudioSampleFormat, compute_peak_percent,
    resample_linear,
};

/// Metadata describing an audio input device.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AudioDeviceInfo {
    pub id: String,
    pub name: String,
    pub sample_rate_hz: u32,
    pub channels: u16,
}

/// Mixer channel state for a single audio input or desktop output bus.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AudioChannel {
    pub id: AudioChannelId,
    pub name: String,
    pub volume_percent: u8,
    pub muted: bool,
    pub peak_level_percent: u8,
    #[serde(default)]
    pub filter: AudioFilterConfig,
}

impl AudioChannel {
    /// Creates a new unmuted audio channel at full volume.
    #[must_use]
    pub fn new(id: AudioChannelId, name: impl Into<String>) -> Self {
        Self {
            id,
            name: name.into(),
            volume_percent: 100,
            muted: false,
            peak_level_percent: 0,
            filter: AudioFilterConfig::default(),
        }
    }
}

/// Manages audio mixer channels, volume, mute, and DSP filter state.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AudioMixer {
    channels: Vec<AudioChannel>,
}

impl Default for AudioMixer {
    fn default() -> Self {
        Self {
            channels: vec![
                AudioChannel::new(AudioChannelId::new("audio-desktop"), "Desktop Audio"),
                AudioChannel::new(AudioChannelId::new("audio-mic"), "Mic/Aux"),
            ],
        }
    }
}

impl AudioMixer {
    /// Returns all mixer channels in display order.
    #[inline]
    #[must_use]
    pub fn channels(&self) -> &[AudioChannel] {
        &self.channels
    }

    /// Sets the volume (`0..=100`) of the specified channel.
    pub fn set_volume(&mut self, channel_id: &AudioChannelId, volume_percent: u8) -> Result<()> {
        if volume_percent > 100 {
            return Err(RustyObsError::InvalidConfiguration(format!(
                "audio volume must be 0..=100, got {volume_percent}"
            )));
        }
        let channel = self.channel_mut(channel_id)?;
        channel.volume_percent = volume_percent;
        Ok(())
    }

    /// Sets the mute state of the specified channel.
    pub fn set_muted(&mut self, channel_id: &AudioChannelId, muted: bool) -> Result<()> {
        let channel = self.channel_mut(channel_id)?;
        channel.muted = muted;
        Ok(())
    }

    /// Updates DSP filter settings for the specified channel.
    pub fn set_filter(
        &mut self,
        channel_id: &AudioChannelId,
        filter: AudioFilterConfig,
    ) -> Result<()> {
        let channel = self.channel_mut(channel_id)?;
        channel.filter = filter;
        Ok(())
    }

    fn channel_mut(&mut self, channel_id: &AudioChannelId) -> Result<&mut AudioChannel> {
        self.channels
            .iter_mut()
            .find(|c| &c.id == channel_id)
            .ok_or_else(|| RustyObsError::DeviceUnavailable(channel_id.to_string()))
    }
}
