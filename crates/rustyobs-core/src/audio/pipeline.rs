//! Real-time audio buffering, sample-rate conversion, and metering utilities.

use serde::{Deserialize, Serialize};

use crate::error::{Result, RustyObsError};

/// Supported incoming PCM sample formats.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum AudioSampleFormat {
    F32,
    I16,
    U16,
}

/// Normalized interleaved `f32` (`-1.0..=1.0`) audio buffer.
#[derive(Debug, Clone, PartialEq)]
pub struct AudioBuffer {
    pub samples: Vec<f32>,
    pub sample_rate_hz: u32,
    pub channels: u16,
    pub timestamp_ns: u64,
}

impl AudioBuffer {
    /// Validates audio buffer invariants (non-zero rate/channels and frame-aligned samples).
    pub fn validate(&self) -> Result<()> {
        if self.sample_rate_hz == 0 {
            return Err(RustyObsError::UnsupportedFormat(
                "audio sample_rate_hz must be positive".to_owned(),
            ));
        }
        if self.channels == 0 {
            return Err(RustyObsError::UnsupportedFormat(
                "audio channels must be positive".to_owned(),
            ));
        }
        if self.samples.len() % usize::from(self.channels) != 0 {
            return Err(RustyObsError::UnsupportedFormat(format!(
                "audio sample count {} is not aligned to {} channel(s)",
                self.samples.len(),
                self.channels
            )));
        }
        Ok(())
    }

    /// Returns the duration of this buffer in nanoseconds.
    #[must_use]
    pub fn duration_ns(&self) -> u64 {
        if self.sample_rate_hz == 0 || self.channels == 0 {
            return 0;
        }
        let frames = (self.samples.len() / usize::from(self.channels)) as u64;
        frames.saturating_mul(1_000_000_000) / u64::from(self.sample_rate_hz)
    }
}

/// Fixed-capacity ring buffer for predictable, allocation-free audio buffering.
#[derive(Debug)]
pub struct AudioRingBuffer {
    data: Vec<f32>,
    capacity: usize,
    read_pos: usize,
    write_pos: usize,
    len: usize,
    pub overruns: u64,
    pub underruns: u64,
}

impl AudioRingBuffer {
    /// Allocates a ring buffer with capacity for `capacity_samples` `f32` values.
    #[must_use]
    pub fn new(capacity_samples: usize) -> Self {
        let cap = capacity_samples.max(1);
        Self {
            data: vec![0.0; cap],
            capacity: cap,
            read_pos: 0,
            write_pos: 0,
            len: 0,
            overruns: 0,
            underruns: 0,
        }
    }

    /// Number of samples currently buffered.
    #[inline]
    #[must_use]
    pub fn len(&self) -> usize {
        self.len
    }

    /// Returns `true` if no samples are currently buffered.
    #[inline]
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// Total sample capacity of the ring buffer.
    #[inline]
    #[must_use]
    pub fn capacity(&self) -> usize {
        self.capacity
    }

    /// Pushes `samples` into the ring buffer, overwriting the oldest samples on overflow.
    pub fn push_samples(&mut self, samples: &[f32]) {
        for &sample in samples {
            if self.len == self.capacity {
                self.read_pos = (self.read_pos + 1) % self.capacity;
                self.len -= 1;
                self.overruns += 1;
            }
            self.data[self.write_pos] = sample;
            self.write_pos = (self.write_pos + 1) % self.capacity;
            self.len += 1;
        }
    }

    /// Pops up to `out.len()` samples into `out`, zero-filling any shortfall and
    /// recording an underrun if fewer than `out.len()` samples were available.
    pub fn pop_samples(&mut self, out: &mut [f32]) -> usize {
        let to_read = out.len().min(self.len);
        for slot in &mut out[..to_read] {
            *slot = self.data[self.read_pos];
            self.read_pos = (self.read_pos + 1) % self.capacity;
        }
        self.len -= to_read;
        if to_read < out.len() {
            out[to_read..].fill(0.0);
            self.underruns += 1;
        }
        to_read
    }
}

/// Multi-channel linear resampler for bridging differing hardware sample rates.
#[must_use]
pub fn resample_linear(input: &[f32], channels: usize, src_rate: u32, dst_rate: u32) -> Vec<f32> {
    if input.is_empty() || channels == 0 || src_rate == 0 || dst_rate == 0 {
        return Vec::new();
    }
    if src_rate == dst_rate {
        return input.to_vec();
    }

    let in_frames = input.len() / channels;
    if in_frames == 0 {
        return Vec::new();
    }

    let out_frames =
        ((in_frames as u64 * u64::from(dst_rate)) / u64::from(src_rate)).max(1) as usize;
    let ratio = src_rate as f64 / dst_rate as f64;
    let mut output = Vec::with_capacity(out_frames * channels);

    for out_idx in 0..out_frames {
        let src_pos = (out_idx as f64) * ratio;
        let idx0 = (src_pos.floor() as usize).min(in_frames - 1);
        let idx1 = (idx0 + 1).min(in_frames - 1);
        let frac = (src_pos - idx0 as f64) as f32;

        for ch in 0..channels {
            let s0 = input[idx0 * channels + ch];
            let s1 = input[idx1 * channels + ch];
            output.push(s0 + (s1 - s0) * frac);
        }
    }

    output
}

/// Computes a `0..=100` peak meter percentage from interleaved `f32` samples.
#[must_use]
pub fn compute_peak_percent(samples: &[f32], volume_percent: u8, muted: bool) -> u8 {
    if muted || volume_percent == 0 || samples.is_empty() {
        return 0;
    }

    let mut peak = 0.0_f32;
    for &sample in samples {
        let abs = sample.abs();
        if abs > peak {
            peak = abs;
        }
    }

    let scaled = (peak * (f32::from(volume_percent.min(100)) / 100.0)).clamp(0.0, 1.0);
    (scaled * 100.0).round() as u8
}

/// Lifecycle events emitted by the audio capture engine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AudioCaptureEvent {
    Disconnected { bus: String, reason: String },
    Error { bus: String, reason: String },
    Stopped { bus: String },
}
