#![allow(clippy::unwrap_used)]

use std::hint::black_box;
use std::time::Instant;

use rustyobs_core::audio::{AudioFilterConfig, resample_linear};
use rustyobs_core::encoder::hw::{AvailableEncoders, EncoderProfile};
use rustyobs_core::encoder::{FfmpegRecorder, OutputContainer, RecordingConfig};
use rustyobs_core::renderer::PreviewRenderer;
use rustyobs_core::video::{CapturedFrame, PixelFormat, VideoFilterConfig, rgba_to_bgra_slice};
use rustyobs_core::{AppState, Scene, SceneId, Source, SourceId};

fn main() {
    println!("=== rustyOBS Pipeline Benchmarks ===");

    // 1. 1080p RGBA -> BGRA in-place swizzle
    let mut frame_1080p = vec![128_u8; 1920 * 1080 * 4];
    let t0 = Instant::now();
    for _ in 0..100 {
        rgba_to_bgra_slice(black_box(&mut frame_1080p));
    }
    let swizzle_us = t0.elapsed().as_micros() / 100;
    println!("1080p RGBA->BGRA swizzle: {swizzle_us} us/frame");

    // 2. 1080p video filter pass
    let vfilter = VideoFilterConfig {
        enabled: true,
        brightness: 0.05,
        contrast: 1.1,
        opacity: 0.95,
        ..VideoFilterConfig::default()
    };
    let t1 = Instant::now();
    for _ in 0..50 {
        vfilter.apply_in_place(black_box(&mut frame_1080p));
    }
    let vfilter_us = t1.elapsed().as_micros() / 50;
    println!("1080p VideoFilter pass:   {vfilter_us} us/frame");

    // 3. Audio DSP + 44.1kHz -> 48kHz linear resampling (1024 stereo frames)
    let mut audio_buf = vec![0.25_f32; 1024 * 2];
    let afilter = AudioFilterConfig {
        enabled: true,
        noise_gate_threshold: 0.01,
        gain_db: 3.0,
        compressor_ratio: 2.0,
        ..AudioFilterConfig::default()
    };
    let t2 = Instant::now();
    for _ in 0..1000 {
        afilter.process_in_place(black_box(&mut audio_buf));
        let _ = black_box(resample_linear(black_box(&audio_buf), 2, 44_100, 48_000));
    }
    let audio_us = t2.elapsed().as_micros() / 1000;
    println!("Audio DSP + resample:     {audio_us} us/buffer");

    // 4. Scene compositor layer resolution (8 sources)
    let mut scene = Scene::new(SceneId::new("bench"), "Bench");
    for i in 0..8 {
        scene
            .sources
            .push(Source::new(SourceId::new(format!("s-{i}")), "Source"));
    }
    let state = AppState::default();
    let _ = state.scenes.len();
    let t3 = Instant::now();
    for _ in 0..10_000 {
        let _ = black_box(PreviewRenderer::compose_scene(&scene, 1920.0, 1080.0));
    }
    let compose_ns = t3.elapsed().as_nanos() / 10_000;
    println!("Scene compose (8 layers): {compose_ns} ns/compose");

    // 5. Software vs Hardware encoding benchmark (if FFmpeg is installed)
    let available = AvailableEncoders::probe();
    println!(
        "Detected encoders: hw_h264={:?}, hw_hevc={:?}, x264={}, x265={}",
        available.h264_hw, available.hevc_hw, available.has_libx264, available.has_libx265
    );

    if rustyobs_core::encoder::find_ffmpeg_binary().is_ok() {
        let temp_dir = std::env::temp_dir().join(format!("rustyobs_bench_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&temp_dir);

        for (label, profile) in [
            ("SoftwareH264", EncoderProfile::SoftwareH264),
            ("AutoHardware", EncoderProfile::AutoHardware),
        ] {
            let cfg = RecordingConfig {
                output_dir: temp_dir.clone(),
                container: OutputContainer::Mkv,
                encoder_profile: profile,
                width: 320,
                height: 180,
                fps: 30,
                video_bitrate_kbps: 1000,
                include_audio: false,
                ..RecordingConfig::default()
            };
            let t_enc = Instant::now();
            if let Ok(mut rec) = FfmpegRecorder::start(cfg, 320, 180) {
                let codec = rec.codec_used();
                let hw = rec.is_hardware_accelerated();
                let shared = CapturedFrame {
                    width: 320,
                    height: 180,
                    timestamp_ns: 0,
                    format: PixelFormat::Rgba8,
                    bytes: vec![96_u8; 320 * 180 * 4],
                }
                .into_shared();
                for _ in 0..10 {
                    rec.push_shared_video_frame(shared.clone());
                    std::thread::sleep(std::time::Duration::from_millis(18));
                }
                if let Ok(summary) = rec.stop() {
                    println!(
                        "Encode [{label}] codec={codec} hw={hw}: {} frames in {} ms ({} bytes)",
                        summary.frames_encoded,
                        t_enc.elapsed().as_millis(),
                        summary.bytes_written
                    );
                }
            }
        }
        let _ = std::fs::remove_dir_all(&temp_dir);
    }
}
