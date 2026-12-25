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
        }
    }
}

impl AudioFilterConfig {
    /// Applies noise gate, expander, polarity inversion, gain, and soft-knee compression in-place.
    pub fn process_in_place(&self, samples: &mut [f32]) {
        if !self.enabled || samples.is_empty() {
            return;
        }

        let gate = self.noise_gate_threshold.clamp(0.0, 0.5);
        let gain = 10.0_f32.powf(self.gain_db.clamp(-24.0, 24.0) / 20.0);
        let ratio = self.compressor_ratio.clamp(1.0, 8.0);
        let expander = self.expander_ratio.clamp(1.0, 8.0);
        let comp_threshold = 0.7_f32;
        let expand_threshold = (gate * 2.5).clamp(gate, 0.5);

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
            s *= gain;
            let abs_s = s.abs();
            if ratio > 1.01 && abs_s > comp_threshold {
                let excess = abs_s - comp_threshold;
                let compressed = comp_threshold + excess / ratio;
                s = s.signum() * compressed;
            }
            *sample = s.clamp(-1.0, 1.0);
        }
    }
}
