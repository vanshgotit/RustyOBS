#![allow(clippy::unwrap_used, clippy::panic)]

use rustyobs_core::audio::{
    AudioBuffer, AudioFilterConfig, AudioRingBuffer, CpalAudioEngine, compute_peak_percent,
    resample_linear,
};
use rustyobs_core::capture::{
    CaptureConfig, CaptureManager, CaptureTarget, VirtualCameraSink, VirtualCameraState,
    XcapCaptureBackend, parse_avfoundation_video_devices, parse_dshow_video_devices,
};
use rustyobs_core::config::ProfileManager;
use rustyobs_core::core::{HotkeyAction, HotkeyMap};
use rustyobs_core::encoder::{
    AvailableEncoders, EncoderProfile, FfmpegRecorder, MediaClock, OutputContainer,
    RecordingConfig, RecordingSessionFiles, ReplayBuffer, TimestampTracker, find_ffmpeg_binary,
    recover_incomplete_recordings,
};
use rustyobs_core::plugins::{PluginCapability, PluginHost, PluginManifest, RustyObsPlugin};
use rustyobs_core::renderer::{PreviewRenderer, fit_aspect_ratio};
use rustyobs_core::streaming::{SecretKey, StreamConfig};
use rustyobs_core::video::{CapturedFrame, PixelFormat, VideoFilterConfig, VideoFrame};
use rustyobs_core::{
    AppCommand, AppConfig, AppEvent, AppState, AudioChannelId, BlendMode, CaptureState,
    RecordingState, RustyObsError, SceneCollection, SceneId, SceneTransition, SourceCrop, SourceId,
    SourceKind, SourceTransform, StreamingState, TransitionKind,
};

#[test]
fn default_app_state_has_active_scene_and_idle_pipelines() {
    let state = AppState::default();
    assert_eq!(state.scenes.len(), 1);
    assert!(state.scenes.active_scene().is_some());
    assert_eq!(state.capture_state, CaptureState::Idle);
    assert_eq!(state.recording_state, RecordingState::Stopped);
    assert_eq!(state.streaming_state, StreamingState::Offline);
}

#[test]
fn lifecycle_transitions_and_invalid_transitions() {
    let mut state = AppState::default();

    // Capture
    let err = state.apply(AppCommand::StopCapture).unwrap_err();
    assert!(matches!(err, RustyObsError::InvalidStateTransition(_)));
    assert_eq!(
        state.apply(AppCommand::StartCapture).unwrap(),
        vec![AppEvent::CaptureStarted]
    );
    assert_eq!(state.capture_state, CaptureState::Active);
    let err = state.apply(AppCommand::StartCapture).unwrap_err();
    assert!(matches!(err, RustyObsError::InvalidStateTransition(_)));
    assert_eq!(
        state.apply(AppCommand::StopCapture).unwrap(),
        vec![AppEvent::CaptureStopped]
    );
    assert_eq!(state.capture_state, CaptureState::Idle);

    // Recording
    let err = state.apply(AppCommand::StopRecording).unwrap_err();
    assert!(matches!(err, RustyObsError::InvalidStateTransition(_)));
    assert_eq!(
        state.apply(AppCommand::StartRecording).unwrap(),
        vec![AppEvent::RecordingStarted]
    );
    assert_eq!(state.recording_state, RecordingState::Recording);
    assert_eq!(
        state.apply(AppCommand::StopRecording).unwrap(),
        vec![AppEvent::RecordingStopped]
    );
    assert_eq!(state.recording_state, RecordingState::Stopped);

    // Streaming
    let err = state.apply(AppCommand::StopStreaming).unwrap_err();
    assert!(matches!(err, RustyObsError::InvalidStateTransition(_)));
    assert_eq!(
        state.apply(AppCommand::StartStreaming).unwrap(),
        vec![AppEvent::StreamingStarted]
    );
    assert_eq!(state.streaming_state, StreamingState::Live);
    assert_eq!(
        state.apply(AppCommand::StopStreaming).unwrap(),
        vec![AppEvent::StreamingStopped]
    );
    assert_eq!(state.streaming_state, StreamingState::Offline);
}

#[test]
fn scene_crud_reorder_and_last_scene_guard() {
    let mut state = AppState::default();
    let initial_id = state.scenes.active_scene_id().unwrap().clone();

    // Cannot delete the last remaining scene.
    let err = state
        .apply(AppCommand::DeleteScene {
            scene_id: initial_id.clone(),
        })
        .unwrap_err();
    assert!(matches!(err, RustyObsError::InvalidConfiguration(_)));

    // Empty/whitespace names are rejected.
    let err = state
        .apply(AppCommand::CreateScene {
            name: "   ".to_owned(),
        })
        .unwrap_err();
    assert!(matches!(err, RustyObsError::InvalidConfiguration(_)));

    // Create second scene and trim whitespace.
    let events = state
        .apply(AppCommand::CreateScene {
            name: "  Gaming  ".to_owned(),
        })
        .unwrap();
    let gaming_id = match &events[0] {
        AppEvent::SceneCreated { scene_id, name } => {
            assert_eq!(name, "Gaming");
            scene_id.clone()
        }
        other => panic!("unexpected event: {other:?}"),
    };

    // Rename scene.
    let events = state
        .apply(AppCommand::RenameScene {
            scene_id: gaming_id.clone(),
            name: "Live Gameplay".to_owned(),
        })
        .unwrap();
    assert_eq!(
        events,
        vec![AppEvent::SceneRenamed {
            scene_id: gaming_id.clone(),
            name: "Live Gameplay".to_owned()
        }]
    );

    // Reorder Gaming before initial scene.
    state
        .apply(AppCommand::ReorderScene {
            scene_id: gaming_id.clone(),
            new_index: 0,
        })
        .unwrap();
    assert_eq!(state.scenes.scenes()[0].id, gaming_id);
    assert_eq!(state.scenes.scenes()[1].id, initial_id);

    // Select Gaming, then delete it; active scene falls back to initial_id.
    state
        .apply(AppCommand::SelectScene {
            scene_id: gaming_id.clone(),
        })
        .unwrap();
    let events = state
        .apply(AppCommand::DeleteScene {
            scene_id: gaming_id,
        })
        .unwrap();
    assert_eq!(events.len(), 2);
    assert_eq!(state.scenes.active_scene_id(), Some(&initial_id));

    // Selecting missing scene errors.
    let err = state
        .apply(AppCommand::SelectScene {
            scene_id: SceneId::new("missing"),
        })
        .unwrap_err();
    assert!(matches!(err, RustyObsError::SceneNotFound(_)));
}

#[test]
fn source_crud_toggle_and_reorder() {
    let mut state = AppState::default();
    let scene_id = state.scenes.active_scene_id().unwrap().clone();

    let events = state
        .apply(AppCommand::AddSource {
            scene_id: scene_id.clone(),
            name: "Display 1".to_owned(),
        })
        .unwrap();
    let s1 = match &events[0] {
        AppEvent::SourceAdded { source_id, .. } => source_id.clone(),
        other => panic!("unexpected event: {other:?}"),
    };

    let events = state
        .apply(AppCommand::AddSource {
            scene_id: scene_id.clone(),
            name: "Microphone".to_owned(),
        })
        .unwrap();
    let s2 = match &events[0] {
        AppEvent::SourceAdded { source_id, .. } => source_id.clone(),
        other => panic!("unexpected event: {other:?}"),
    };

    // Disable s1.
    state
        .apply(AppCommand::SetSourceEnabled {
            scene_id: scene_id.clone(),
            source_id: s1.clone(),
            enabled: false,
        })
        .unwrap();
    assert!(!state.scenes.active_scene().unwrap().sources[0].enabled);

    // Reorder s2 to front.
    state
        .apply(AppCommand::ReorderSource {
            scene_id: scene_id.clone(),
            source_id: s2.clone(),
            new_index: 0,
        })
        .unwrap();
    assert_eq!(state.scenes.active_scene().unwrap().sources[0].id, s2);
    assert_eq!(state.scenes.active_scene().unwrap().sources[1].id, s1);

    // Remove s1.
    state
        .apply(AppCommand::RemoveSource {
            scene_id: scene_id.clone(),
            source_id: s1,
        })
        .unwrap();
    assert_eq!(state.scenes.active_scene().unwrap().sources.len(), 1);

    // Removing missing source fails with typed error.
    let err = state
        .apply(AppCommand::RemoveSource {
            scene_id,
            source_id: SourceId::new("missing"),
        })
        .unwrap_err();
    assert!(matches!(err, RustyObsError::SourceNotFound(_)));
}

#[test]
fn config_toml_roundtrip_and_validation() {
    let config = AppConfig::default();
    let encoded = config.to_toml_string().unwrap();
    let decoded = AppConfig::from_toml_str(&encoded).unwrap();
    assert_eq!(config, decoded);

    let invalid = AppConfig {
        canvas_width: 0,
        ..AppConfig::default()
    };
    assert!(matches!(
        invalid.validate().unwrap_err(),
        RustyObsError::InvalidConfiguration(_)
    ));

    let bad_toml = "canvas_width = 1920\ncanvas_height = 1080\nfps = 0\ncontainer = \"Mkv\"\n";
    assert!(matches!(
        AppConfig::from_toml_str(bad_toml).unwrap_err(),
        RustyObsError::InvalidConfiguration(_)
    ));
}

#[test]
fn capture_and_video_validation() {
    let valid_capture = CaptureConfig {
        target: CaptureTarget::Display { display_id: 1 },
        target_fps: 60,
        show_cursor: true,
    };
    assert!(valid_capture.validate().is_ok());

    let bad_capture = CaptureConfig {
        target_fps: 0,
        ..valid_capture
    };
    assert!(matches!(
        bad_capture.validate().unwrap_err(),
        RustyObsError::InvalidConfiguration(_)
    ));

    let valid_frame = VideoFrame {
        width: 1920,
        height: 1080,
        timestamp_ns: 16_666_666,
        format: PixelFormat::Bgra8,
    };
    assert!(valid_frame.validate().is_ok());

    let bad_frame = VideoFrame {
        height: 0,
        ..valid_frame
    };
    assert!(matches!(
        bad_frame.validate().unwrap_err(),
        RustyObsError::UnsupportedFormat(_)
    ));
}

#[test]
fn audio_mixer_volume_and_mute_controls() {
    let mut state = AppState::default();
    assert_eq!(state.audio_mixer.channels().len(), 2);

    let desktop_id = state.audio_mixer.channels()[0].id.clone();

    let events = state
        .apply(AppCommand::SetAudioVolume {
            channel_id: desktop_id.clone(),
            volume_percent: 65,
        })
        .unwrap();
    assert_eq!(
        events,
        vec![AppEvent::AudioVolumeChanged {
            channel_id: desktop_id.clone(),
            volume_percent: 65,
        }]
    );
    assert_eq!(state.audio_mixer.channels()[0].volume_percent, 65);

    let events = state
        .apply(AppCommand::SetAudioMuted {
            channel_id: desktop_id.clone(),
            muted: true,
        })
        .unwrap();
    assert_eq!(
        events,
        vec![AppEvent::AudioMutedChanged {
            channel_id: desktop_id,
            muted: true,
        }]
    );
    assert!(state.audio_mixer.channels()[0].muted);

    // Out-of-range volume fails.
    let err = state
        .apply(AppCommand::SetAudioVolume {
            channel_id: state.audio_mixer.channels()[1].id.clone(),
            volume_percent: 120,
        })
        .unwrap_err();
    assert!(matches!(err, RustyObsError::InvalidConfiguration(_)));

    // Unknown channel fails.
    let err = state
        .apply(AppCommand::SetAudioMuted {
            channel_id: AudioChannelId::new("missing"),
            muted: true,
        })
        .unwrap_err();
    assert!(matches!(err, RustyObsError::DeviceUnavailable(_)));
}

#[test]
fn captured_frame_validation_and_rgba_to_bgra() {
    let mut frame = CapturedFrame {
        width: 2,
        height: 1,
        timestamp_ns: 1_000_000,
        format: PixelFormat::Rgba8,
        bytes: vec![10, 20, 30, 255, 40, 50, 60, 128],
    };
    assert!(frame.validate().is_ok());

    frame.convert_rgba_to_bgra_in_place();
    assert_eq!(frame.format, PixelFormat::Bgra8);
    assert_eq!(frame.bytes, vec![30, 20, 10, 255, 60, 50, 40, 128]);

    let bad_len = CapturedFrame {
        width: 2,
        height: 2,
        timestamp_ns: 0,
        format: PixelFormat::Rgba8,
        bytes: vec![0; 4],
    };
    assert!(matches!(
        bad_len.validate().unwrap_err(),
        RustyObsError::UnsupportedFormat(_)
    ));
}

#[test]
fn capture_backend_stop_when_idle_is_safe() {
    let mut backend = XcapCaptureBackend::new();
    assert!(backend.stop().is_ok());
    assert!(backend.try_recv_frame().is_none());
    assert!(backend.try_recv_event().is_none());
    assert_eq!(backend.metrics().frames_received, 0);
}

#[test]
fn preview_renderer_aspect_fit_and_multi_source_compositing() {
    // 16:9 source inside a 4:3 destination should letterbox vertically.
    let letterboxed = fit_aspect_ratio(1920.0, 1080.0, 0.0, 0.0, 800.0, 600.0);
    assert!((letterboxed.width - 800.0).abs() < 0.01);
    assert!((letterboxed.height - 450.0).abs() < 0.01);
    assert!((letterboxed.y - 75.0).abs() < 0.01);

    let mut state = AppState::default();
    let scene_id = state.scenes.active_scene_id().unwrap().clone();

    state
        .apply(AppCommand::AddSource {
            scene_id: scene_id.clone(),
            name: "Main Capture".to_owned(),
        })
        .unwrap();

    let overlay_events = state
        .apply(AppCommand::AddOverlaySource {
            scene_id: scene_id.clone(),
            name: "Lower Third".to_owned(),
            kind: SourceKind::ColorOverlay {
                color_hex: 0x1d4ed8,
            },
            transform: SourceTransform {
                x: 0.05,
                y: 0.75,
                width: 0.4,
                height: 0.15,
                preserve_aspect: false,
                crop: SourceCrop::default(),
                ..SourceTransform::default()
            },
        })
        .unwrap();
    let overlay_id = match &overlay_events[0] {
        AppEvent::SourceAdded { source_id, .. } => source_id.clone(),
        other => panic!("unexpected event: {other:?}"),
    };

    // Transform updates clamp to normalized canvas bounds.
    state
        .apply(AppCommand::UpdateSourceTransform {
            scene_id: scene_id.clone(),
            source_id: overlay_id,
            transform: SourceTransform {
                x: 0.9,
                y: 0.9,
                width: 0.4,
                height: 0.3,
                preserve_aspect: true,
                crop: SourceCrop::default(),
                ..SourceTransform::default()
            },
        })
        .unwrap();

    let scene = state.scenes.active_scene().unwrap();
    let layers = PreviewRenderer::compose_scene(scene, 640.0, 360.0);
    assert_eq!(layers.len(), 2);
    assert_eq!(layers[0].z_index, 0);
    assert_eq!(layers[1].z_index, 1);
    // x clamped to 1.0 - 0.4 = 0.6 -> 0.6 * 640 = 384
    assert!((layers[1].bounds.x - 384.0).abs() < 0.01);
}

#[test]
fn audio_ring_buffer_resampling_and_metering() {
    let mut ring = AudioRingBuffer::new(4);
    ring.push_samples(&[0.1, 0.2, 0.3, 0.4, 0.5]);
    assert_eq!(ring.overruns, 1);
    assert_eq!(ring.len(), 4);

    let mut out = [0.0_f32; 6];
    let read = ring.pop_samples(&mut out);
    assert_eq!(read, 4);
    assert_eq!(ring.underruns, 1);
    assert!((out[0] - 0.2).abs() < 1e-6);
    assert!((out[3] - 0.5).abs() < 1e-6);
    assert!((out[4] - 0.0).abs() < 1e-6);

    let buf = AudioBuffer {
        samples: vec![0.25, -0.5, 0.1, -0.2],
        sample_rate_hz: 48_000,
        channels: 2,
        timestamp_ns: 0,
    };
    assert!(buf.validate().is_ok());

    let resampled = resample_linear(&[0.0, 0.0, 1.0, 1.0], 2, 24_000, 48_000);
    assert_eq!(resampled.len(), 8);

    assert_eq!(compute_peak_percent(&[0.5, -0.8], 50, false), 40);
    assert_eq!(compute_peak_percent(&[0.5, -0.8], 100, true), 0);

    let mut engine = CpalAudioEngine::new();
    engine.stop_all();
    assert!(!engine.is_mic_active());
    assert!(!engine.is_system_active());
    assert_eq!(engine.mic_peak_raw(), 0);
}

#[test]
fn media_clock_av_sync_and_recording_recovery() {
    let pts0 = MediaClock::pts_for_frame(0, 30);
    let pts1 = MediaClock::pts_for_frame(1, 30);
    assert_eq!(pts0, 0);
    assert_eq!(pts1, 33_333_333);
    assert!(MediaClock::is_within_tolerance(
        100_000_000,
        115_000_000,
        20
    ));
    assert!(!MediaClock::is_within_tolerance(
        100_000_000,
        150_000_000,
        20
    ));

    let mut tracker = TimestampTracker::default();
    assert_eq!(tracker.record_video_pts(100), 100);
    assert_eq!(tracker.record_video_pts(90), 101);
    assert_eq!(tracker.video_frames_encoded, 2);

    let cfg = RecordingConfig {
        video_bitrate_kbps: 50,
        ..RecordingConfig::default()
    };
    assert!(matches!(
        cfg.validate().unwrap_err(),
        RustyObsError::InvalidConfiguration(_)
    ));

    // Recording file prepare, finalize, and crash-recovery test.
    let temp_dir = std::env::temp_dir().join(format!("rustyobs_rec_test_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&temp_dir);

    let session = RecordingSessionFiles::prepare(&temp_dir, OutputContainer::Mkv).unwrap();
    std::fs::write(&session.part_path, b"partial-mkv-bytes").unwrap();
    let finalized = session.finalize().unwrap();
    assert!(finalized.exists());

    // Simulate a crashed .mp4.part file and recover it.
    let crashed_part = temp_dir.join("rustyobs_crashed.mp4.part");
    std::fs::write(&crashed_part, b"moof-mdat-bytes").unwrap();
    let recovered = recover_incomplete_recordings(&temp_dir).unwrap();
    assert_eq!(recovered.len(), 1);
    assert!(recovered[0].to_string_lossy().ends_with(".recovered.mp4"));

    // End-to-end FFmpeg H.264 + AAC MKV encoding test when ffmpeg is installed.
    if find_ffmpeg_binary().is_ok() {
        let rec_cfg = RecordingConfig {
            output_dir: temp_dir.clone(),
            container: OutputContainer::Mkv,
            width: 64,
            height: 64,
            fps: 30,
            video_bitrate_kbps: 500,
            audio_bitrate_kbps: 96,
            include_audio: true,
            ..RecordingConfig::default()
        };
        let mut recorder = FfmpegRecorder::start(rec_cfg, 64, 64).unwrap();
        let frame_bytes = vec![128_u8; 64 * 64 * 4];
        for i in 0..8 {
            recorder.push_video_frame(CapturedFrame {
                width: 64,
                height: 64,
                timestamp_ns: i * 33_333_333,
                format: PixelFormat::Rgba8,
                bytes: frame_bytes.clone(),
            });
            recorder.push_audio_buffer(AudioBuffer {
                samples: vec![0.05_f32; 1600 * 2],
                sample_rate_hz: 48_000,
                channels: 2,
                timestamp_ns: i * 33_333_333,
            });
            std::thread::sleep(std::time::Duration::from_millis(25));
        }
        let summary = recorder.stop().unwrap();
        assert!(summary.output_path.exists());
        assert!(summary.bytes_written > 0);
        assert!(summary.frames_encoded >= 1);
    }

    let _ = std::fs::remove_dir_all(&temp_dir);
}

#[test]
fn phase_6_crop_duplication_transitions_and_persistence() {
    let mut state = AppState::default();
    let initial_id = state.scenes.active_scene_id().unwrap().clone();

    state
        .apply(AppCommand::AddOverlaySource {
            scene_id: initial_id.clone(),
            name: "Cropped Box".to_owned(),
            kind: SourceKind::ColorOverlay {
                color_hex: 0x0f766e,
            },
            transform: SourceTransform {
                x: 0.0,
                y: 0.0,
                width: 1.0,
                height: 1.0,
                preserve_aspect: true,
                crop: SourceCrop {
                    left: 0.1,
                    top: 0.2,
                    right: 0.1,
                    bottom: 0.2,
                },
                ..SourceTransform::default()
            },
        })
        .unwrap();

    let scene = state.scenes.active_scene().unwrap();
    let layers =
        PreviewRenderer::compose_transition(scene, 1000.0, 500.0, TransitionKind::Fade, 0.5);
    assert_eq!(layers.len(), 1);
    assert!((layers[0].bounds.x - 100.0).abs() < 0.1);
    assert!((layers[0].bounds.y - 100.0).abs() < 0.1);
    assert!((layers[0].bounds.width - 800.0).abs() < 0.1);
    assert!((layers[0].bounds.height - 300.0).abs() < 0.1);
    assert!((layers[0].opacity - 0.5).abs() < 1e-6);

    let fade_to_color =
        PreviewRenderer::compose_transition(scene, 1000.0, 500.0, TransitionKind::FadeToColor, 0.5);
    assert_eq!(fade_to_color.len(), 2);
    assert!(matches!(
        fade_to_color.last().map(|layer| &layer.kind),
        Some(SourceKind::ColorOverlay { color_hex: 0 })
    ));
    assert!((fade_to_color[1].opacity - 1.0).abs() < f32::EPSILON);

    let luma_wipe =
        PreviewRenderer::compose_transition(scene, 1000.0, 500.0, TransitionKind::LumaWipe, 0.5);
    assert!(luma_wipe.len() > 1);
    assert!(
        luma_wipe
            .iter()
            .skip(1)
            .all(|layer| matches!(layer.kind, SourceKind::ColorOverlay { color_hex: 0 }))
    );

    let stinger =
        PreviewRenderer::compose_transition(scene, 1000.0, 500.0, TransitionKind::Stinger, 0.5);
    assert!(matches!(
        stinger.last().map(|layer| &layer.kind),
        Some(SourceKind::ColorOverlay {
            color_hex: 0x3478f6
        })
    ));

    // Duplicate scene & set transition.
    let dup_events = state
        .apply(AppCommand::DuplicateScene {
            scene_id: initial_id,
        })
        .unwrap();
    assert!(matches!(dup_events[0], AppEvent::SceneCreated { .. }));
    assert_eq!(state.scenes.len(), 2);

    state
        .apply(AppCommand::SetTransition {
            transition: SceneTransition {
                kind: TransitionKind::SlideLeft,
                duration_ms: 300,
                ..SceneTransition::default()
            },
        })
        .unwrap();

    // Persistence round-trip.
    let toml_str = state.scenes.to_toml_string().unwrap();
    let loaded = SceneCollection::from_toml_str(&toml_str).unwrap();
    assert_eq!(loaded.len(), 2);
    assert_eq!(loaded.transition.kind, TransitionKind::SlideLeft);
}

#[test]
fn phase_7_streaming_validation_and_secret_redaction() {
    let key = SecretKey::new("live_super_secret_token");
    assert!(!format!("{key:?}").contains("super_secret"));
    assert!(!format!("{key}").contains("super_secret"));

    let bad_url = StreamConfig {
        server_url: "http://example.com".to_owned(),
        stream_key: key.clone(),
        ..StreamConfig::default()
    };
    assert!(matches!(
        bad_url.validate().unwrap_err(),
        RustyObsError::InvalidConfiguration(_)
    ));

    let valid = StreamConfig {
        server_url: "rtmp://live.twitch.tv/app/".to_owned(),
        stream_key: key,
        ..StreamConfig::default()
    };
    assert!(valid.validate().is_ok());
    assert_eq!(
        valid.rtmp_destination(),
        "rtmp://live.twitch.tv/app/live_super_secret_token"
    );
}

#[test]
fn phase_8_hardware_encoder_resolution_and_shared_frames() {
    let parsed = AvailableEncoders::parse_ffmpeg_encoders(
        " V....D h264_videotoolbox\n V....D hevc_videotoolbox\n V....D libx264\n",
    );
    let (codec, is_hw) = parsed.resolve_codec(EncoderProfile::AutoHardware, false);
    if cfg!(target_os = "macos") {
        assert_eq!(codec, "h264_videotoolbox");
        assert!(is_hw);
    } else {
        assert_eq!(codec, "libx264");
        assert!(!is_hw);
    }

    // RTMP forces H.264 even when HEVC is selected.
    let (rtmp_codec, _) = parsed.resolve_codec(EncoderProfile::SoftwareHevc, true);
    assert_eq!(rtmp_codec, "libx264");

    // Shared frame reference counting works with zero pixel clones.
    let shared = CapturedFrame {
        width: 2,
        height: 1,
        timestamp_ns: 0,
        format: PixelFormat::Rgba8,
        bytes: vec![10, 20, 30, 255, 40, 50, 60, 255],
    }
    .into_shared();
    assert_eq!(shared.to_bgra_bytes()[0..4], [30, 20, 10, 255]);
}

#[test]
fn phase_9_filters_hotkeys_replay_webcam_vcam_profiles_and_plugin_isolation() {
    // Audio & Video filters
    let mut audio = vec![0.005_f32, 0.9_f32, -0.9_f32];
    AudioFilterConfig {
        enabled: true,
        noise_gate_threshold: 0.02,
        gain_db: 6.0,
        compressor_ratio: 4.0,
        ..AudioFilterConfig::default()
    }
    .process_in_place(&mut audio);
    assert_eq!(audio[0], 0.0);
    assert!(audio[1] <= 1.0);

    let mut pixels = vec![100_u8, 120, 140, 200];
    VideoFilterConfig {
        enabled: true,
        brightness: 0.1,
        contrast: 1.2,
        opacity: 0.5,
        ..VideoFilterConfig::default()
    }
    .apply_in_place(&mut pixels);
    assert_eq!(pixels[3], 100);

    // Hotkeys
    let hotkeys = HotkeyMap::default();
    assert_eq!(
        hotkeys.match_key("R", true, false),
        Some(HotkeyAction::ToggleRecording)
    );
    assert_eq!(
        hotkeys.match_key("s", true, true),
        Some(HotkeyAction::ToggleStreaming)
    );

    // Replay buffer bounded eviction
    let mut replay = ReplayBuffer::new(1);
    for sec in 0..4_u64 {
        replay.push_frame(
            CapturedFrame {
                width: 4,
                height: 4,
                timestamp_ns: sec * 1_000_000_000,
                format: PixelFormat::Rgba8,
                bytes: vec![0; 64],
            }
            .into_shared(),
        );
    }
    assert_eq!(replay.frame_count(), 2);

    // Webcam parsers & Virtual camera lifecycle
    let mac_cams = parse_avfoundation_video_devices(
        "[AVFoundation indev @ 0x1] AVFoundation video devices:\n\
         [AVFoundation indev @ 0x1] [0] FaceTime HD Camera\n\
         [AVFoundation indev @ 0x1] [1] Capture screen 0\n\
         [AVFoundation indev @ 0x1] AVFoundation audio devices:",
    );
    assert_eq!(mac_cams.len(), 1);
    assert_eq!(mac_cams[0].name, "FaceTime HD Camera");

    let win_cams = parse_dshow_video_devices("[dshow] \"Integrated Webcam\" (video)\n");
    assert_eq!(win_cams.len(), 1);

    let mut vcam = VirtualCameraSink::default();
    vcam.start().unwrap();
    assert_eq!(vcam.state(), VirtualCameraState::Active);
    vcam.stop();
    assert_eq!(vcam.state(), VirtualCameraState::Stopped);

    // Profiles
    let mut profiles = ProfileManager::default();
    profiles
        .upsert_profile("Stream", AppConfig::default())
        .unwrap();
    assert!(profiles.select_profile("Stream").is_ok());

    // Panic-isolated plugin architecture
    struct PanickingPlugin;
    impl RustyObsPlugin for PanickingPlugin {
        fn manifest(&self) -> PluginManifest {
            PluginManifest {
                id: "bad-plugin".to_owned(),
                name: "Bad Plugin".to_owned(),
                version: "0.1.0".to_owned(),
                capabilities: vec![PluginCapability::EventObserver],
            }
        }
        fn on_event(&mut self, _event: &AppEvent) {
            panic!("simulated plugin crash");
        }
    }

    let mut host = PluginHost::new();
    host.register(Box::new(PanickingPlugin));
    host.dispatch_event(&AppEvent::CaptureStarted);
    // Plugin must be quarantined without crashing the host or core state.
    assert_eq!(
        host.summaries(),
        vec![("bad-plugin".to_owned(), false, true)]
    );
}

#[test]
fn output_frame_compositor_combines_screen_webcam_and_overlay() {
    let mut state = AppState::default();
    let scene_id = state.scenes.active_scene_id().unwrap().clone();

    state
        .apply(AppCommand::AddSource {
            scene_id: scene_id.clone(),
            name: "Display".to_owned(),
        })
        .unwrap();
    state
        .apply(AppCommand::AddOverlaySource {
            scene_id,
            name: "Facecam".to_owned(),
            kind: SourceKind::Webcam {
                device_id: "0".to_owned(),
            },
            transform: SourceTransform {
                x: 0.5,
                y: 0.5,
                width: 0.5,
                height: 0.5,
                preserve_aspect: true,
                crop: SourceCrop::default(),
                ..SourceTransform::default()
            },
        })
        .unwrap();

    let screen = CapturedFrame {
        width: 4,
        height: 4,
        timestamp_ns: 100,
        format: PixelFormat::Rgba8,
        bytes: [10, 20, 30, 255].repeat(16),
    }
    .into_shared();
    let cam = CapturedFrame {
        width: 2,
        height: 2,
        timestamp_ns: 200,
        format: PixelFormat::Rgba8,
        bytes: [200, 100, 50, 255].repeat(4),
    }
    .into_shared();

    let scene = state.scenes.active_scene().unwrap();
    let out =
        PreviewRenderer::compose_output_frame(scene, 8, 8, Some(&screen), Some(&cam)).unwrap();
    assert_eq!(out.width, 8);
    assert_eq!(out.height, 8);
    assert_eq!(out.timestamp_ns, 200);
    // Top-left pixel comes from screen capture.
    assert_eq!(&out.bytes[0..4], &[10, 20, 30, 255]);
    // Bottom-right pixel (7, 7) comes from webcam PiP.
    let br = ((7 * 8) + 7) * 4;
    assert_eq!(&out.bytes[br..br + 4], &[200, 100, 50, 255]);
}

#[test]
fn phase_10_partial_features_parity() {
    use rustyobs_core::video::VideoFilterConfig;
    use rustyobs_core::{AudioFilterConfig, ProfileManager, SceneTransition, TransitionKind};

    // 1. Per-scene transition override + directional Swipe/Slide transitions
    let mut state = AppState::default();
    let scene_a = state.scenes.active_scene_id().unwrap().clone();
    let scene_b = match &state
        .apply(AppCommand::CreateScene {
            name: "Scene B".to_owned(),
        })
        .unwrap()[0]
    {
        AppEvent::SceneCreated { scene_id, .. } => scene_id.clone(),
        other => panic!("unexpected event: {other:?}"),
    };

    let custom_tr = SceneTransition {
        kind: TransitionKind::SwipeLeft,
        duration_ms: 400,
        ..SceneTransition::default()
    };
    state
        .apply(AppCommand::SetSceneTransitionOverride {
            scene_id: scene_b.clone(),
            transition: Some(custom_tr.clone()),
        })
        .unwrap();
    assert_eq!(
        state.scenes.effective_transition(&scene_a),
        state.scenes.transition
    );
    assert_eq!(state.scenes.effective_transition(&scene_b), custom_tr);
    assert_eq!(TransitionKind::SwipeLeft.label(), "Swipe Left");

    // 2. Transform rotation clamping
    let rotated = SourceTransform {
        rotation_deg: -45.0,
        ..SourceTransform::default()
    }
    .clamped();
    assert!((rotated.rotation_deg - 315.0).abs() < 0.01);

    // 3. AudioFilterConfig invert polarity + expander
    let mut samples = [0.5_f32, -0.5_f32, 0.005_f32];
    AudioFilterConfig {
        enabled: true,
        invert_polarity: true,
        expander_ratio: 2.0,
        noise_gate_threshold: 0.01,
        ..AudioFilterConfig::default()
    }
    .process_in_place(&mut samples);
    assert!(samples[0] < 0.0);
    assert!(samples[1] > 0.0);
    assert_eq!(samples[2], 0.0);

    // 4. VideoFilterConfig gamma/saturation/hue/opacity
    let mut rgba = [200_u8, 100, 50, 200];
    VideoFilterConfig {
        enabled: true,
        gamma: 1.2,
        saturation: 0.0,
        opacity: 0.5,
        ..VideoFilterConfig::default()
    }
    .apply_in_place(&mut rgba);
    // Desaturated (saturation = 0.0) makes R == G == B within rounding
    assert!((i16::from(rgba[0]) - i16::from(rgba[1])).abs() <= 1);
    assert!((i16::from(rgba[1]) - i16::from(rgba[2])).abs() <= 1);
    assert!(rgba[3] <= 105);

    // 5. ProfileManager full CRUD
    let mut pm = ProfileManager::default();
    pm.duplicate_profile("Default", "Streaming").unwrap();
    pm.rename_profile("Streaming", "Podcast").unwrap();
    pm.select_profile("Podcast").unwrap();
    assert_eq!(pm.active_name(), "Podcast");
    pm.remove_profile("Podcast").unwrap();
    assert_ne!(pm.active_name(), "Podcast");

    // 6. AppConfig recording_dir & show_cursor TOML roundtrip
    let cfg = AppConfig {
        show_cursor: false,
        ..AppConfig::default()
    };
    let toml_str = cfg.to_toml_string().unwrap();
    let parsed = AppConfig::from_toml_str(&toml_str).unwrap();
    assert!(!parsed.show_cursor);
    assert_eq!(parsed.recording_dir, cfg.recording_dir);
}

#[test]
fn source_groups_nested_scenes_flips_blends_filters_and_file_recovery() {
    fn add_source(
        state: &mut AppState,
        scene_id: &SceneId,
        name: &str,
        kind: SourceKind,
    ) -> SourceId {
        match state
            .apply(AppCommand::AddOverlaySource {
                scene_id: scene_id.clone(),
                name: name.to_owned(),
                kind,
                transform: SourceTransform::default(),
            })
            .unwrap()
            .first()
            .unwrap()
        {
            AppEvent::SourceAdded { source_id, .. } => source_id.clone(),
            other => panic!("unexpected event: {other:?}"),
        }
    }

    let mut state = AppState::default();
    let parent_id = state.scenes.active_scene_id().unwrap().clone();
    let child_id = match state
        .apply(AppCommand::CreateScene {
            name: "Child".to_owned(),
        })
        .unwrap()
        .first()
        .unwrap()
    {
        AppEvent::SceneCreated { scene_id, .. } => scene_id.clone(),
        other => panic!("unexpected event: {other:?}"),
    };

    let child_overlay = add_source(
        &mut state,
        &child_id,
        "Child fill",
        SourceKind::ColorOverlay {
            color_hex: 0x204060,
        },
    );
    let nested_id = add_source(
        &mut state,
        &parent_id,
        "Nested child",
        SourceKind::NestedScene {
            scene_id: child_id.clone(),
        },
    );
    assert!(matches!(
        state.apply(AppCommand::AddOverlaySource {
            scene_id: child_id.clone(),
            name: "Cycle".to_owned(),
            kind: SourceKind::NestedScene {
                scene_id: parent_id.clone(),
            },
            transform: SourceTransform::default(),
        }),
        Err(RustyObsError::InvalidConfiguration(_))
    ));

    let nested_frame = PreviewRenderer::compose_collection_output_frame(
        &state.scenes,
        &parent_id,
        2,
        2,
        None,
        None,
    )
    .unwrap();
    assert_eq!(&nested_frame.bytes[0..4], &[0x20, 0x40, 0x60, 255]);

    let sibling_a = add_source(
        &mut state,
        &parent_id,
        "A",
        SourceKind::ColorOverlay {
            color_hex: 0x112233,
        },
    );
    let sibling_b = add_source(
        &mut state,
        &parent_id,
        "B",
        SourceKind::ColorOverlay {
            color_hex: 0x445566,
        },
    );
    state
        .apply(AppCommand::GroupSources {
            scene_id: parent_id.clone(),
            source_ids: vec![sibling_a.clone(), sibling_b.clone()],
        })
        .unwrap();
    let parent = state.scenes.get(&parent_id).unwrap();
    let group_a = parent
        .sources
        .iter()
        .find(|s| s.id == sibling_a)
        .unwrap()
        .group_id
        .clone();
    let group_b = parent
        .sources
        .iter()
        .find(|s| s.id == sibling_b)
        .unwrap()
        .group_id
        .clone();
    assert!(group_a.is_some());
    assert_eq!(group_a, group_b);
    state
        .apply(AppCommand::UngroupSources {
            scene_id: parent_id.clone(),
            source_ids: vec![sibling_a.clone()],
        })
        .unwrap();
    assert!(
        state
            .scenes
            .get(&parent_id)
            .unwrap()
            .sources
            .iter()
            .filter(|source| source.id == sibling_a || source.id == sibling_b)
            .all(|source| source.group_id.is_none())
    );

    state
        .apply(AppCommand::SetSceneFilters {
            scene_id: parent_id.clone(),
            filters: vec![VideoFilterConfig {
                enabled: true,
                brightness: 0.1,
                ..VideoFilterConfig::default()
            }],
        })
        .unwrap();
    assert!(state.scenes.get(&parent_id).unwrap().filters[0].enabled);
    let filtered = PreviewRenderer::compose_collection_output_frame(
        &state.scenes,
        &parent_id,
        2,
        2,
        None,
        None,
    )
    .unwrap();
    assert!(filtered.bytes[0] > 0x44);
    assert!(
        state
            .scenes
            .get(&child_id)
            .unwrap()
            .sources
            .iter()
            .any(|s| s.id == child_overlay)
    );
    assert!(
        state
            .scenes
            .get(&parent_id)
            .unwrap()
            .sources
            .iter()
            .any(|s| s.id == nested_id)
    );

    let temp_root = std::env::temp_dir().join(format!("rustyobs-feature-{}", std::process::id()));
    std::fs::create_dir_all(&temp_root).unwrap();
    let located_file = temp_root.join("missing-source.png");
    std::fs::write(&located_file, b"fixture").unwrap();
    let image_source = add_source(
        &mut state,
        &parent_id,
        "Missing image",
        SourceKind::ImageFile {
            path: temp_root.join("old-location/missing-source.png"),
        },
    );
    state
        .scenes
        .set_source_file_path(
            &parent_id,
            &image_source,
            Some(temp_root.join("old-location/missing-source.png")),
        )
        .unwrap();
    assert_eq!(state.scenes.missing_source_files().len(), 1);
    let replacement = state
        .scenes
        .search_for_missing_source_file(&parent_id, &image_source, std::slice::from_ref(&temp_root))
        .unwrap();
    assert_eq!(replacement, located_file);
    state
        .apply(AppCommand::RelinkSourceFile {
            scene_id: parent_id.clone(),
            source_id: image_source.clone(),
            path: replacement,
        })
        .unwrap();
    assert!(state.scenes.missing_source_files().is_empty());
    let source = state
        .scenes
        .get(&parent_id)
        .unwrap()
        .sources
        .iter()
        .find(|source| source.id == image_source)
        .unwrap();
    assert!(matches!(&source.kind, SourceKind::ImageFile { path } if path == &located_file));
    let _ = std::fs::remove_dir_all(temp_root);
}

#[test]
fn source_flip_and_blend_modes_change_composited_pixels() {
    let mut state = AppState::default();
    let scene_id = state.scenes.active_scene_id().unwrap().clone();
    let flipped = match state
        .apply(AppCommand::AddSource {
            scene_id: scene_id.clone(),
            name: "Flipped capture".to_owned(),
        })
        .unwrap()
        .first()
        .unwrap()
    {
        AppEvent::SourceAdded { source_id, .. } => source_id.clone(),
        other => panic!("unexpected event: {other:?}"),
    };
    state
        .apply(AppCommand::UpdateSourceTransform {
            scene_id: scene_id.clone(),
            source_id: flipped,
            transform: SourceTransform {
                flip_horizontal: true,
                ..SourceTransform::default()
            },
        })
        .unwrap();
    let input = CapturedFrame {
        width: 2,
        height: 1,
        timestamp_ns: 1,
        format: PixelFormat::Rgba8,
        bytes: vec![10, 0, 0, 255, 200, 0, 0, 255],
    }
    .into_shared();
    let flipped_output = PreviewRenderer::compose_output_frame(
        state.scenes.active_scene().unwrap(),
        2,
        1,
        Some(&input),
        None,
    )
    .unwrap();
    assert_eq!(flipped_output.bytes[0], 200);
    assert_eq!(flipped_output.bytes[4], 10);

    let overlay = match state
        .apply(AppCommand::AddOverlaySource {
            scene_id: scene_id.clone(),
            name: "Multiply overlay".to_owned(),
            kind: SourceKind::ColorOverlay {
                color_hex: 0x8040c8,
            },
            transform: SourceTransform::default(),
        })
        .unwrap()
        .first()
        .unwrap()
    {
        AppEvent::SourceAdded { source_id, .. } => source_id.clone(),
        other => panic!("unexpected event: {other:?}"),
    };
    state
        .apply(AppCommand::SetSourceBlendMode {
            scene_id: scene_id.clone(),
            source_id: overlay,
            blend_mode: BlendMode::Multiply,
        })
        .unwrap();
    let blended = PreviewRenderer::compose_output_frame(
        state.scenes.active_scene().unwrap(),
        2,
        1,
        Some(&input),
        None,
    )
    .unwrap();
    assert_eq!(blended.bytes[0], 100);
    assert_eq!(blended.bytes[4], 5);
}

#[test]
fn image_and_text_sources_are_composited() {
    let temp_root =
        std::env::temp_dir().join(format!("rustyobs-source-render-{}", std::process::id()));
    std::fs::create_dir_all(&temp_root).unwrap();
    let image_path = temp_root.join("pixel.png");
    image::RgbaImage::from_pixel(1, 1, image::Rgba([25, 50, 75, 255]))
        .save(&image_path)
        .unwrap();

    let mut state = AppState::default();
    let scene_id = state.scenes.active_scene_id().unwrap().clone();
    state
        .apply(AppCommand::AddOverlaySource {
            scene_id: scene_id.clone(),
            name: "Image".to_owned(),
            kind: SourceKind::ImageFile { path: image_path },
            transform: SourceTransform::default(),
        })
        .unwrap();
    let image_output = PreviewRenderer::compose_collection_output_frame(
        &state.scenes,
        &scene_id,
        2,
        2,
        None,
        None,
    )
    .unwrap();
    assert_eq!(&image_output.bytes[..3], &[25, 50, 75]);

    let mut text_state = AppState::default();
    let text_scene_id = text_state.scenes.active_scene_id().unwrap().clone();
    text_state
        .apply(AppCommand::AddOverlaySource {
            scene_id: text_scene_id.clone(),
            name: "Text".to_owned(),
            kind: SourceKind::Text {
                text: "A".to_owned(),
                color_hex: 0xff0000,
            },
            transform: SourceTransform::default(),
        })
        .unwrap();
    let text_output = PreviewRenderer::compose_collection_output_frame(
        &text_state.scenes,
        &text_scene_id,
        8,
        8,
        None,
        None,
    )
    .unwrap();
    assert!(
        text_output
            .bytes
            .chunks_exact(4)
            .any(|pixel| pixel[0] == 255)
    );
    let _ = std::fs::remove_dir_all(temp_root);
}

#[test]
fn game_capture_persistence_and_per_device_capture_card_frames() {
    use rustyobs_core::SceneCollection;
    use rustyobs_core::capture::{CaptureConfig, CaptureTarget};
    use rustyobs_core::scenes::GameCaptureBackend;
    use std::collections::HashMap;
    use std::sync::Arc;

    // 1. GameCapture persists window_id and backend (WGC vs DXGI) across TOML roundtrip.
    let mut state = AppState::default();
    let scene_id = state.scenes.active_scene_id().unwrap().clone();
    state
        .apply(AppCommand::AddOverlaySource {
            scene_id: scene_id.clone(),
            name: "Game (DXGI)".to_owned(),
            kind: SourceKind::GameCapture {
                window_id: 4242,
                backend: GameCaptureBackend::Dxgi,
            },
            transform: SourceTransform::default(),
        })
        .unwrap();

    let serialized = state.scenes.to_toml_string().unwrap();
    let restored = SceneCollection::from_toml_str(&serialized).unwrap();
    let restored_src = &restored.active_scene().unwrap().sources[0];
    assert_eq!(
        restored_src.kind,
        SourceKind::GameCapture {
            window_id: 4242,
            backend: GameCaptureBackend::Dxgi,
        }
    );

    // CaptureConfig accepts both Wgc and Dxgi GameWindow targets.
    for backend in [GameCaptureBackend::Wgc, GameCaptureBackend::Dxgi] {
        let cfg = CaptureConfig {
            target: CaptureTarget::GameWindow {
                window_id: 4242,
                backend,
            },
            target_fps: 60,
            show_cursor: true,
        };
        assert!(cfg.validate().is_ok());
    }

    // 2. Multiple CaptureCardDevice / Webcam sources render their own per-device frames.
    state
        .apply(AppCommand::AddOverlaySource {
            scene_id: scene_id.clone(),
            name: "DeckLink".to_owned(),
            kind: SourceKind::CaptureCardDevice {
                device_id: "decklink-1".to_owned(),
            },
            transform: SourceTransform {
                x: 0.0,
                y: 0.0,
                width: 0.5,
                height: 1.0,
                ..SourceTransform::default()
            },
        })
        .unwrap();
    state
        .apply(AppCommand::AddOverlaySource {
            scene_id: scene_id.clone(),
            name: "AJA".to_owned(),
            kind: SourceKind::CaptureCardDevice {
                device_id: "aja-2".to_owned(),
            },
            transform: SourceTransform {
                x: 0.5,
                y: 0.0,
                width: 0.5,
                height: 1.0,
                ..SourceTransform::default()
            },
        })
        .unwrap();

    let decklink_frame = CapturedFrame {
        width: 2,
        height: 2,
        timestamp_ns: 100,
        format: PixelFormat::Rgba8,
        bytes: [10, 200, 30, 255].repeat(4),
    }
    .into_shared();
    let aja_frame = CapturedFrame {
        width: 2,
        height: 2,
        timestamp_ns: 150,
        format: PixelFormat::Rgba8,
        bytes: [220, 40, 80, 255].repeat(4),
    }
    .into_shared();

    let mut device_frames = HashMap::new();
    device_frames.insert("decklink-1".to_owned(), Arc::clone(&decklink_frame));
    device_frames.insert("aja-2".to_owned(), Arc::clone(&aja_frame));

    let syphon_frames = HashMap::new();
    let out = PreviewRenderer::compose_collection_output_frame_with_sources(
        &state.scenes,
        &scene_id,
        8,
        4,
        None,
        None,
        &device_frames,
        &syphon_frames,
    )
    .unwrap();

    // Left half (x=1, y=1) must come from DeckLink, right half (x=6, y=1) from AJA.
    let left_idx = (8 + 1) * 4;
    let right_idx = (8 + 6) * 4;
    assert_eq!(&out.bytes[left_idx..left_idx + 4], &[10, 200, 30, 255]);
    assert_eq!(&out.bytes[right_idx..right_idx + 4], &[220, 40, 80, 255]);
}

#[test]
fn recording_pause_resume_and_audio_limiter_sidechain() {
    use rustyobs_core::{AudioFilterConfig, RecordingState};

    let mut state = AppState::default();
    assert!(matches!(
        state.apply(AppCommand::PauseRecording),
        Err(RustyObsError::InvalidStateTransition(_))
    ));

    state.apply(AppCommand::StartRecording).unwrap();
    assert_eq!(state.recording_state, RecordingState::Recording);

    state.apply(AppCommand::PauseRecording).unwrap();
    assert_eq!(state.recording_state, RecordingState::Paused);

    state.apply(AppCommand::ResumeRecording).unwrap();
    assert_eq!(state.recording_state, RecordingState::Recording);

    state.apply(AppCommand::PauseRecording).unwrap();
    state.apply(AppCommand::StopRecording).unwrap();
    assert_eq!(state.recording_state, RecordingState::Stopped);

    // Brickwall limiter + sidechain ducking
    let filter = AudioFilterConfig {
        enabled: true,
        limiter_ceiling_db: -6.0,
        sidechain_duck_db: 12.0,
        ..AudioFilterConfig::default()
    };
    let mut loud = [0.9_f32, -0.9_f32];
    filter.process_with_sidechain(&mut loud, 0.0);
    let expected_limit = 10.0_f32.powf(-6.0 / 20.0);
    assert!(loud[0] <= expected_limit + 0.001);
    assert!(loud[1] >= -expected_limit - 0.001);

    let mut ducked = [0.5_f32, -0.5_f32];
    filter.process_with_sidechain(&mut ducked, 0.4);
    assert!(ducked[0] < 0.2);
    assert!(ducked[1] > -0.2);
}
