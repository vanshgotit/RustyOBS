//! Real-time audio DSP filters (Noise Gate, Gain, Soft Compressor) and multi-track routing.

use serde::{Deserialize, Serialize};

/// Per-channel audio DSP filter configuration.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct AudioFilterConfig {
    pub enabled: bool,
    /// Linear amplitude threshold (`0.0..=0.5`) below which audio is gated.
    pub noise_gate_threshold: f32,
    /// Gain in decibels (`-24.0..=24.0`).
    pub gain_db: f32,
    /// Soft compressor ratio (`1.0..=8.0`; `1.0` disables compression).
    pub compressor_ratio: f32,
    /// Inverts waveform phase polarity (`sample = -sample`).
    #[serde(default)]
    pub invert_polarity: bool,
    /// Downward expander ratio (`1.0..=8.0`; `1.0` disables expansion).
    #[serde(default = "default_ratio_one")]
    pub expander_ratio: f32,
    /// Audio/video sync offset in milliseconds (`-950..=950`).
    #[serde(default)]
    pub sync_offset_ms: i32,
    /// Low shelf gain in decibels (`-18.0..=18.0`).
    #[serde(default)]
    pub eq_low_db: f32,
    /// Mid band gain in decibels (`-18.0..=18.0`).
    #[serde(default)]
    pub eq_mid_db: f32,
    /// High shelf gain in decibels (`-18.0..=18.0`).
    #[serde(default)]
    pub eq_high_db: f32,
    /// Enables the three-band equalizer independently of dynamics processing.
    #[serde(default)]
    pub eq_enabled: bool,
    /// Brickwall limiter ceiling in decibels (`-30.0..=0.0`; `0.0` disables limiting).
    #[serde(default)]
    pub limiter_ceiling_db: f32,
    /// Sidechain ducking attenuation in decibels (`0.0..=24.0`).
    #[serde(default)]
    pub sidechain_duck_db: f32,
}

const fn default_ratio_one() -> f32 {
    1.0
}

impl Default for AudioFilterConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            noise_gate_threshold: 0.015,
            gain_db: 0.0,
            compressor_ratio: 1.0,
            invert_polarity: false,
            expander_ratio: 1.0,
            sync_offset_ms: 0,
            eq_low_db: 0.0,
            eq_mid_db: 0.0,
            eq_high_db: 0.0,
            eq_enabled: false,
            limiter_ceiling_db: 0.0,
            sidechain_duck_db: 0.0,
        }
    }
}

/// Stateful three-band equalizer used across consecutive audio buffers.
///
/// The bands are split at 200 Hz and 4 kHz using one-pole filters. Keeping the
/// filter history here avoids clicks at capture-buffer boundaries.
#[derive(Debug, Default)]
pub struct AudioFilterProcessor {
    low_state: Vec<f32>,
    high_state: Vec<f32>,
}

impl AudioFilterProcessor {
    /// Applies configured EQ followed by the gate, expander, gain, polarity,
    /// and compressor stages to interleaved audio samples.
    pub fn process_in_place(
        &mut self,
        config: &AudioFilterConfig,
        samples: &mut [f32],
        sample_rate_hz: u32,
        channels: u16,
    ) {
        if (!config.enabled && !config.eq_enabled) || channels == 0 || samples.is_empty() {
            return;
        }

        if config.eq_enabled {
            let channel_count = usize::from(channels);
            if self.low_state.len() != channel_count {
                self.low_state.resize(channel_count, 0.0);
                self.high_state.resize(channel_count, 0.0);
            }

            let rate = sample_rate_hz.max(1) as f32;
            let low_alpha = 1.0 - (-std::f32::consts::TAU * 200.0 / rate).exp();
            let high_alpha = 1.0 - (-std::f32::consts::TAU * 4_000.0 / rate).exp();
            let low_gain = 10.0_f32.powf(config.eq_low_db.clamp(-18.0, 18.0) / 20.0);
            let mid_gain = 10.0_f32.powf(config.eq_mid_db.clamp(-18.0, 18.0) / 20.0);
            let high_gain = 10.0_f32.powf(config.eq_high_db.clamp(-18.0, 18.0) / 20.0);

            for (index, sample) in samples.iter_mut().enumerate() {
                let channel = index % channel_count;
                let input = *sample;
                self.low_state[channel] += low_alpha * (input - self.low_state[channel]);
                self.high_state[channel] += high_alpha * (input - self.high_state[channel]);
                let low = self.low_state[channel];
                let mid = self.high_state[channel] - low;
                let high = input - self.high_state[channel];
                *sample = low * low_gain + mid * mid_gain + high * high_gain;
            }
        }

        config.process_in_place(samples);
    }
}

impl AudioFilterConfig {
    /// Applies noise gate, expander, polarity inversion, gain, compressor, sidechain ducking, and limiter in-place.
    pub fn process_in_place(&self, samples: &mut [f32]) {
        self.process_with_sidechain(samples, 0.0);
    }

    /// Processes samples with an optional external `sidechain_peak` (`0.0..=1.0`) for ducking.
    pub fn process_with_sidechain(&self, samples: &mut [f32], sidechain_peak: f32) {
        if !self.enabled || samples.is_empty() {
            return;
        }

        let gate = self.noise_gate_threshold.clamp(0.0, 0.5);
        let gain = 10.0_f32.powf(self.gain_db.clamp(-24.0, 24.0) / 20.0);
        let ratio = self.compressor_ratio.clamp(1.0, 8.0);
        let expander = self.expander_ratio.clamp(1.0, 8.0);
        let comp_threshold = 0.7_f32;
        let expand_threshold = (gate * 2.5).clamp(gate, 0.5);
        let duck_gain = if sidechain_peak > 0.05 && self.sidechain_duck_db > 0.1 {
            10.0_f32.powf(-self.sidechain_duck_db.clamp(0.0, 24.0) / 20.0)
        } else {
            1.0
        };
        let limiter_ceiling = if self.limiter_ceiling_db < -0.05 {
            10.0_f32.powf(self.limiter_ceiling_db.clamp(-30.0, 0.0) / 20.0)
        } else {
            1.0
        };

        for sample in samples {
            let mut s = *sample;
            if self.invert_polarity {
                s = -s;
            }
            let abs_in = s.abs();
            if abs_in < gate {
                *sample = 0.0;
                continue;
            }
            if expander > 1.01 && abs_in < expand_threshold {
                let atten = (abs_in / expand_threshold).powf(expander - 1.0);
                s *= atten;
            }
            s *= gain * duck_gain;
            let abs_s = s.abs();
            if ratio > 1.01 && abs_s > comp_threshold {
                let excess = abs_s - comp_threshold;
                let compressed = comp_threshold + excess / ratio;
                s = s.signum() * compressed;
            }
            *sample = s.clamp(-limiter_ceiling, limiter_ceiling);
        }
    }
}
