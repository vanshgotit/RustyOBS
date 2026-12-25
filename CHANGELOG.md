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
- **Open-Source Governance:** Added `CONTRIBUTING.md`, `CODE_OF_CONDUCT.md`, `SECURITY.md`, `CHANGELOG.md`, `CODEOWNERS`, issue templates, and PR template.

### Fixed
- Fixed Windows `unused-mut` Clippy error in `xcap_backend.rs` and added `libpipewire-0.3-dev` / `libclang-dev` to Ubuntu CI.
- Corrected `Cargo.toml` repository URL and reconciled `README.md` / `PHASES.md` status and MIT license metadata.
