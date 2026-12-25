# Changelog

All notable changes to RustyOBS will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Added
- **Phase 0 — Project Foundation:** Cargo workspace (`rustyobs-core`, `rustyobs-app`), GPUI 0.3.0 native window, `thiserror` error hierarchy, `tracing` logging, TOML configuration, and macOS/Windows/Linux GitHub Actions CI.
- **Phase 1 — Studio UI:** Dark-themed GPUI Studio layout with toolbar, preview canvas, Scenes panel, Sources panel, Audio Mixer, Controls, and Status Bar.
- **Phase 2 — Screen Capture:** Cross-platform `xcap` display and window capture backend with bounded latest-frame queues, resolution-change detection, and live GPUI preview.
- **Phase 3 — Live Preview & Compositing:** Aspect-ratio fitting, `SourceTransform`, `SourceKind`, and multi-source layer composition.
- **Phase 4 — Audio Capture:** Cross-platform `cpal` microphone and loopback/monitor capture, ring buffer, linear resampling, and live peak metering.
- **Phase 5 — Recording Engine:** FFmpeg-backed H.264 + AAC recording to MKV and fragmented MP4, `MediaClock` A/V sync, atomic `.part` finalization, and crash recovery.
- **Phase 6 — Scene Composition:** Source cropping (`SourceCrop`), animated transitions (`Cut`, `Fade`, `SlideLeft`, `SlideRight`, `Zoom`), scene duplication, and TOML scene persistence/import/export.
- **Phase 7 — Streaming:** RTMP streaming (`FfmpegStreamer`), `SecretKey` log redaction, bitrate & encoder selection, reconnect logic, and live stream telemetry.
- **Phase 8 — Hardware Acceleration:** Dynamic FFmpeg hardware encoder discovery (`VideoToolbox`, `NVENC`, `AMF`, `QSV`, `VA-API`) with software fallback, `Arc<CapturedFrame>` zero-copy fan-out, unrolled SIMD-friendly RGBA→BGRA swizzle, and `pipeline_bench` benchmarks.
- **Phase 9 — Advanced Features:** Webcam device discovery, audio DSP filters (noise gate, gain, compressor), video filters, hotkeys, bounded `ReplayBuffer`, `VirtualCameraSink`, multi-track audio config, `ProfileManager`, and panic-isolated `PluginHost`.
- **Phase 10 — Release & Distribution:** Packaging scripts/manifests (`packaging/macos/`, `packaging/windows/`, `packaging/linux/`), tag-triggered release workflow (`.github/workflows/release.yml`), sanitized local crash-reporting panic hook, and onboarding/release/crash docs.
- **Open-Source Governance:** Added `CONTRIBUTING.md`, `CODE_OF_CONDUCT.md`, `SECURITY.md`, `CHANGELOG.md`, `CODEOWNERS`, issue templates, and PR template.

### Fixed
- Fixed Windows `unused-mut` Clippy error in `xcap_backend.rs` and added `libpipewire-0.3-dev` / `libclang-dev` to Ubuntu CI.
- Corrected `Cargo.toml` repository URL and reconciled `README.md` / `PHASES.md` status and MIT license metadata.
