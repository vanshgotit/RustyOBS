//! Cross-platform CPAL audio capture engine (Core Audio, WASAPI, PipeWire/ALSA).

use std::sync::Arc;
use std::sync::atomic::{AtomicU8, Ordering};
use std::thread::{self, JoinHandle};
use std::time::Instant;

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{SampleFormat, StreamConfig};
use crossbeam_channel::{Receiver, Sender, TrySendError, bounded};

use crate::audio::AudioDeviceInfo;
use crate::audio::pipeline::{
    AudioBuffer, AudioCaptureEvent, compute_peak_percent, resample_linear,
};
use crate::error::{Result, RustyObsError};

const AUDIO_QUEUE_CAPACITY: usize = 32;

struct StreamHandle {
    stop_tx: Option<Sender<()>>,
    worker: Option<JoinHandle<()>>,
    peak_raw: Arc<AtomicU8>,
}

impl std::fmt::Debug for StreamHandle {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("StreamHandle")
            .field("active", &self.worker.is_some())
            .field("peak_raw", &self.peak_raw.load(Ordering::Relaxed))
            .finish()
    }
}

impl StreamHandle {
    fn new() -> Self {
        Self {
            stop_tx: None,
            worker: None,
            peak_raw: Arc::new(AtomicU8::new(0)),
        }
    }

    fn is_active(&self) -> bool {
        self.worker.is_some()
    }

    fn stop(&mut self) {
        self.stop_tx.take();
        if let Some(handle) = self.worker.take()
            && handle.join().is_err()
        {
            tracing::warn!("audio worker thread panicked on join");
        }
        self.peak_raw.store(0, Ordering::Relaxed);
    }
}

/// Cross-platform audio capture engine supporting microphone and system loopback buses.
#[derive(Debug)]
pub struct CpalAudioEngine {
    mic: StreamHandle,
    system: StreamHandle,
    mic_rx: Receiver<AudioBuffer>,
    mic_tx: Sender<AudioBuffer>,
    sys_rx: Receiver<AudioBuffer>,
    sys_tx: Sender<AudioBuffer>,
    event_rx: Receiver<AudioCaptureEvent>,
    event_tx: Sender<AudioCaptureEvent>,
}

impl Default for CpalAudioEngine {
    fn default() -> Self {
        Self::new()
    }
}

impl CpalAudioEngine {
    /// Creates a new idle audio engine with bounded sample and event queues.
    #[must_use]
    pub fn new() -> Self {
        let (mic_tx, mic_rx) = bounded(AUDIO_QUEUE_CAPACITY);
        let (sys_tx, sys_rx) = bounded(AUDIO_QUEUE_CAPACITY);
        let (event_tx, event_rx) = bounded(32);
        Self {
            mic: StreamHandle::new(),
            system: StreamHandle::new(),
            mic_rx,
            mic_tx,
            sys_rx,
            sys_tx,
            event_rx,
            event_tx,
        }
    }

    /// Enumerates available audio input (microphone) devices.
    pub fn list_input_devices(&self) -> Result<Vec<AudioDeviceInfo>> {
        let host = cpal::default_host();
        let devices = host
            .input_devices()
            .map_err(|err| RustyObsError::DeviceUnavailable(err.to_string()))?;

        let mut list = Vec::new();
        for dev in devices {
            let Ok(id) = dev.id() else {
                continue;
            };
            let name = dev
                .description()
                .map(|d| d.name().to_owned())
                .unwrap_or_else(|_| dev.to_string());
            let (sample_rate_hz, channels) = dev
                .default_input_config()
                .map(|cfg| (cfg.sample_rate(), cfg.channels()))
                .unwrap_or((48_000, 2));

            list.push(AudioDeviceInfo {
                id: id.to_string(),
                name,
                sample_rate_hz,
                channels,
            });
        }

        Ok(list)
    }

    /// Starts capturing microphone audio into the bounded pipeline.
    pub fn start_mic(&mut self, device_id: Option<&str>, target_sample_rate: u32) -> Result<()> {
        self.mic.stop();
        while self.mic_rx.try_recv().is_ok() {}

        let owned_id = device_id.map(str::to_owned);
        start_bus_worker(
            "mic",
            false,
            owned_id,
            target_sample_rate,
            &mut self.mic,
            self.mic_tx.clone(),
            self.event_tx.clone(),
        )
    }

    /// Starts capturing system audio (WASAPI loopback on Windows, monitor/loopback bus on macOS/Linux).
    pub fn start_system_audio(
        &mut self,
        device_id: Option<&str>,
        target_sample_rate: u32,
    ) -> Result<()> {
        self.system.stop();
        while self.sys_rx.try_recv().is_ok() {}

        let owned_id = device_id.map(str::to_owned);
        start_bus_worker(
            "system",
            true,
            owned_id,
            target_sample_rate,
            &mut self.system,
            self.sys_tx.clone(),
            self.event_tx.clone(),
        )
    }

    /// Stops microphone capture cleanly.
    pub fn stop_mic(&mut self) {
        self.mic.stop();
    }

    /// Stops system audio capture cleanly.
    pub fn stop_system_audio(&mut self) {
        self.system.stop();
    }

    /// Stops all active audio streams.
    pub fn stop_all(&mut self) {
        self.mic.stop();
        self.system.stop();
    }

    /// Returns `true` if microphone capture is active.
    #[inline]
    #[must_use]
    pub fn is_mic_active(&self) -> bool {
        self.mic.is_active()
    }

    /// Returns `true` if system audio capture is active.
    #[inline]
    #[must_use]
    pub fn is_system_active(&self) -> bool {
        self.system.is_active()
    }

    /// Returns the raw (`0..=100`) peak level of the microphone bus.
    #[inline]
    #[must_use]
    pub fn mic_peak_raw(&self) -> u8 {
        self.mic.peak_raw.load(Ordering::Relaxed)
    }

    /// Returns the raw (`0..=100`) peak level of the system audio bus.
    #[inline]
    #[must_use]
    pub fn system_peak_raw(&self) -> u8 {
        self.system.peak_raw.load(Ordering::Relaxed)
    }

    /// Non-blocking poll for the next microphone audio buffer.
    #[must_use]
    pub fn try_recv_mic_buffer(&self) -> Option<AudioBuffer> {
        self.mic_rx.try_recv().ok()
    }

    /// Non-blocking poll for the next system audio buffer.
    #[must_use]
    pub fn try_recv_system_buffer(&self) -> Option<AudioBuffer> {
        self.sys_rx.try_recv().ok()
    }

    /// Non-blocking poll for audio disconnection/error events.
    #[must_use]
    pub fn try_recv_event(&self) -> Option<AudioCaptureEvent> {
        self.event_rx.try_recv().ok()
    }
}

impl Drop for CpalAudioEngine {
    fn drop(&mut self) {
        self.stop_all();
    }
}

fn start_bus_worker(
    bus: &'static str,
    loopback: bool,
    device_id: Option<String>,
    target_sample_rate: u32,
    handle_slot: &mut StreamHandle,
    buffer_tx: Sender<AudioBuffer>,
    event_tx: Sender<AudioCaptureEvent>,
) -> Result<()> {
    let (init_tx, init_rx) = bounded::<Result<()>>(1);
    let (stop_tx, stop_rx) = bounded::<()>(1);
    let peak_raw = Arc::clone(&handle_slot.peak_raw);

    let join = thread::Builder::new()
        .name(format!("rustyobs-audio-{bus}"))
        .spawn(move || {
            run_audio_worker(
                bus,
                loopback,
                device_id.as_deref(),
                target_sample_rate,
                &init_tx,
                &stop_rx,
                &buffer_tx,
                &event_tx,
                &peak_raw,
            );
        })
        .map_err(|err| {
            RustyObsError::DeviceUnavailable(format!("failed to spawn audio thread: {err}"))
        })?;

    match init_rx.recv() {
        Ok(Ok(())) => {
            handle_slot.stop_tx = Some(stop_tx);
            handle_slot.worker = Some(join);
            Ok(())
        }
        Ok(Err(err)) => {
            let _ = join.join();
            Err(err)
        }
        Err(_) => {
            let _ = join.join();
            Err(RustyObsError::DeviceUnavailable(
                "audio worker exited during initialization".to_owned(),
            ))
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn run_audio_worker(
    bus: &'static str,
    loopback: bool,
    device_id: Option<&str>,
    target_sample_rate: u32,
    init_tx: &Sender<Result<()>>,
    stop_rx: &Receiver<()>,
    buffer_tx: &Sender<AudioBuffer>,
    event_tx: &Sender<AudioCaptureEvent>,
    peak_raw: &Arc<AtomicU8>,
) {
    let host = cpal::default_host();
    let device = match select_device(&host, loopback, device_id) {
        Ok(dev) => dev,
        Err(err) => {
            let _ = init_tx.send(Err(err));
            return;
        }
    };

    let supported = if loopback && cfg!(target_os = "windows") {
        device.default_output_config()
    } else {
        device.default_input_config()
    };

    let supported = match supported {
        Ok(cfg) => cfg,
        Err(err) => {
            let _ = init_tx.send(Err(RustyObsError::DeviceUnavailable(err.to_string())));
            return;
        }
    };

    let src_rate = supported.sample_rate();
    let channels = supported.channels();
    let sample_format = supported.sample_format();
    let stream_config: StreamConfig = supported.into();
    let start_instant = Instant::now();

    let err_tx = event_tx.clone();
    let err_cb = move |err: cpal::Error| {
        let _ = err_tx.try_send(AudioCaptureEvent::Disconnected {
            bus: bus.to_owned(),
            reason: err.to_string(),
        });
    };

    let stream = match sample_format {
        SampleFormat::F32 => {
            let tx = buffer_tx.clone();
            let peak = Arc::clone(peak_raw);
            device.build_input_stream(
                stream_config,
                move |data: &[f32], _| {
                    push_audio_slice(
                        data,
                        channels,
                        src_rate,
                        target_sample_rate,
                        start_instant,
                        &tx,
                        &peak,
                    );
                },
                err_cb,
                None,
            )
        }
        SampleFormat::I16 => {
            let tx = buffer_tx.clone();
            let peak = Arc::clone(peak_raw);
            device.build_input_stream(
                stream_config,
                move |data: &[i16], _| {
                    let floats: Vec<f32> = data.iter().map(|&s| f32::from(s) / 32768.0).collect();
                    push_audio_slice(
                        &floats,
                        channels,
                        src_rate,
                        target_sample_rate,
                        start_instant,
                        &tx,
                        &peak,
                    );
                },
                err_cb,
                None,
            )
        }
        SampleFormat::U16 => {
            let tx = buffer_tx.clone();
            let peak = Arc::clone(peak_raw);
            device.build_input_stream(
                stream_config,
                move |data: &[u16], _| {
                    let floats: Vec<f32> = data
                        .iter()
                        .map(|&s| (f32::from(s) - 32768.0) / 32768.0)
                        .collect();
                    push_audio_slice(
                        &floats,
                        channels,
                        src_rate,
                        target_sample_rate,
                        start_instant,
                        &tx,
                        &peak,
                    );
                },
                err_cb,
                None,
            )
        }
        other => {
            let _ = init_tx.send(Err(RustyObsError::UnsupportedFormat(format!(
                "unsupported CPAL sample format: {other:?}"
            ))));
            return;
        }
    };

    let stream = match stream {
        Ok(s) => s,
        Err(err) => {
            let _ = init_tx.send(Err(RustyObsError::DeviceUnavailable(err.to_string())));
            return;
        }
    };

    if let Err(err) = stream.play() {
        let _ = init_tx.send(Err(RustyObsError::DeviceUnavailable(err.to_string())));
        return;
    }

    let _ = init_tx.send(Ok(()));

    // Block this worker thread until `stop_tx` is dropped or signaled.
    let _ = stop_rx.recv();
    drop(stream);
    let _ = event_tx.try_send(AudioCaptureEvent::Stopped {
        bus: bus.to_owned(),
    });
}

fn select_device(
    host: &cpal::Host,
    loopback: bool,
    device_id: Option<&str>,
) -> Result<cpal::Device> {
    if loopback {
        #[cfg(target_os = "windows")]
        {
            if let Some(id) = device_id
                && let Ok(mut devs) = host.output_devices()
                && let Some(found) = devs.find(|d| d.id().ok().is_some_and(|i| i.to_string() == id))
            {
                return Ok(found);
            }
            return host.default_output_device().ok_or_else(|| {
                RustyObsError::DeviceUnavailable(
                    "no default output device for WASAPI loopback".to_owned(),
                )
            });
        }

        #[cfg(not(target_os = "windows"))]
        {
            let inputs = host
                .input_devices()
                .map_err(|err| RustyObsError::DeviceUnavailable(err.to_string()))?;
            for dev in inputs {
                let id_matches =
                    device_id.is_some_and(|id| dev.id().ok().is_some_and(|i| i.to_string() == id));
                let name = dev
                    .description()
                    .map(|d| d.name().to_owned())
                    .unwrap_or_else(|_| dev.to_string())
                    .to_ascii_lowercase();
                if id_matches
                    || name.contains("monitor")
                    || name.contains("loopback")
                    || name.contains("blackhole")
                    || name.contains("soundflower")
                {
                    return Ok(dev);
                }
            }
            return Err(RustyObsError::DeviceUnavailable(
                "no system audio loopback/monitor input found (install BlackHole on macOS or use PipeWire monitor on Linux)".to_owned(),
            ));
        }
    }

    if let Some(id) = device_id
        && let Ok(mut devs) = host.input_devices()
        && let Some(found) = devs.find(|d| d.id().ok().is_some_and(|i| i.to_string() == id))
    {
        return Ok(found);
    }

    host.default_input_device().ok_or_else(|| {
        RustyObsError::DeviceUnavailable("no default audio input device found".to_owned())
    })
}

fn push_audio_slice(
    samples: &[f32],
    channels: u16,
    src_rate: u32,
    dst_rate: u32,
    start_instant: Instant,
    tx: &Sender<AudioBuffer>,
    peak_raw: &Arc<AtomicU8>,
) {
    if samples.is_empty() {
        return;
    }

    let level = compute_peak_percent(samples, 100, false);
    peak_raw.store(level, Ordering::Relaxed);

    let out_samples = if src_rate != dst_rate && dst_rate > 0 {
        resample_linear(samples, usize::from(channels), src_rate, dst_rate)
    } else {
        samples.to_vec()
    };

    let buffer = AudioBuffer {
        samples: out_samples,
        sample_rate_hz: if dst_rate > 0 { dst_rate } else { src_rate },
        channels,
        timestamp_ns: start_instant.elapsed().as_nanos() as u64,
    };

    // Real-time audio callback must never block.
    if let Err(TrySendError::Full(_)) = tx.try_send(buffer) {
        // Bounded queue full: drop packet to preserve real-time callback latency.
    }
}
