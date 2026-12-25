# RustyOBS

**A native streaming and recording studio, built with Rust.**

An open-source effort to build a modern, high-performance desktop streaming and recording application with a native Rust architecture — no Electron.

- **Native desktop UI:** [GPUI](https://gpui.rs/) (Metal on macOS, DirectX on Windows, Vulkan on Linux)
- **Decoupled media core:** `rustyobs-core` has zero UI framework dependencies
- **License:** [MIT](LICENSE)
- **Status:** Active development (`v0.1.0` — Phases 0–10 implemented; verified on macOS, cross-platform CI for Windows & Linux, seeking hardware QA on Windows & Linux)

> Independent project. Not affiliated with, endorsed by, or sponsored by OBS Studio or its contributors.

---

## Implemented vs. Open Verification

We separate **implemented** features from **open hardware/release verification** so contributors and users know the exact state of the codebase.

### Implemented (`v0.1.0`)

- **Studio UI (`crates/rustyobs-app`):** Dark-themed GPUI desktop window with toolbar, profile/encoder selectors, aspect-locked preview canvas, Scenes panel (create, duplicate, delete, rename, switch, reorder, transitions), Sources panel (capture, overlay, webcam, visibility, reorder, position/size/crop transforms), Audio Mixer, Controls, Status Bar, and Help/Onboarding banner.
- **Screen, Window & Webcam Capture (`crates/rustyobs-core::capture`):** Cross-platform capture via `xcap` (ScreenCaptureKit on macOS, Windows Graphics Capture / DXGI on Windows, PipeWire / XDG Desktop Portal & X11 on Linux) with bounded latest-frame queues, resolution-change tracking, webcam discovery (`avfoundation` / `dshow` / `v4l2`), and `VirtualCameraSink`.
- **Live Preview & Compositing (`crates/rustyobs-core::renderer`):** Multi-source layer composition, edge cropping, aspect-ratio fitting, and animated transitions (`Cut`, `Fade`, `SlideLeft`, `SlideRight`, `Zoom`).
- **Audio Capture, DSP & Metering (`crates/rustyobs-core::audio`):** Cross-platform microphone and loopback/monitor capture via `cpal` (Core Audio, WASAPI, ALSA/PipeWire), lock-free peak metering, ring buffer, linear resampling, per-bus volume/mute, and real-time DSP filters (noise gate, gain, soft compressor).
- **Local Recording (`crates/rustyobs-core::encoder`):** FFmpeg-backed H.264/HEVC + AAC recording to MKV and fragmented MP4, shared `MediaClock` A/V sync, atomic `.part` finalization, startup crash recovery, and bounded in-memory `ReplayBuffer`.
- **RTMP Live Streaming (`crates/rustyobs-core::streaming`):** FFmpeg FLV/RTMP output with redacted `SecretKey`, bitrate controls, automatic reconnect loop, live stats, and graceful shutdown.
- **Hardware Acceleration (`crates/rustyobs-core::encoder::hw`):** OS hardware encoder discovery & fallback (`VideoToolbox` on macOS, `NVENC`/`AMF`/`QSV` on Windows, `VA-API`/`NVENC` on Linux, `libx264`/`libx265` fallback), `Arc<CapturedFrame>` zero-copy fan-out, and `pipeline_bench` benchmarks.
- **Advanced & Release Infrastructure:** Studio `ProfileManager`, TOML scene/config persistence, configurable `HotkeyMap`, panic-isolated `PluginHost` (`catch_unwind` quarantine), sanitized local crash-report hook, multi-OS packaging scripts (`packaging/`), and tag-triggered release workflow (`.github/workflows/release.yml`).

### Open Verification Items

- Verify live display/window capture, WASAPI/PipeWire audio, RTMP streaming, and hardware encoders (`NVENC`/`AMF`/`QSV`/`VA-API`) on physical Windows and Linux machines.
- Configure maintainer Developer ID (macOS) and Authenticode (Windows) signing secrets for notarized/signed public binary releases.

---

## Repository Structure

```text
RustyOBS/
├── .github/
│   ├── ISSUE_TEMPLATE/
│   │   ├── bug_report.yml
│   │   └── feature_request.yml
│   ├── workflows/
│   │   ├── ci.yml               # macOS, Ubuntu, and Windows format/clippy/test/build
│   │   └── release.yml          # Tag-triggered cross-platform release packaging
│   ├── CODEOWNERS
│   └── PULL_REQUEST_TEMPLATE.md
├── crates/
│   ├── rustyobs-core/           # Platform-independent core, capture, audio, renderer, encoder, streaming, plugins
│   │   ├── benches/
│   │   ├── src/
│   │   └── tests/
│   └── rustyobs-app/            # Native GPUI desktop application & Studio UI
│       └── src/
├── docs/
│   ├── CRASH_REPORTING.md
│   ├── ONBOARDING.md
│   └── RELEASE.md
├── packaging/
│   ├── linux/
│   ├── macos/
│   └── windows/
├── ARCHITECTURE.md
├── CHANGELOG.md
├── CODE_OF_CONDUCT.md
├── CONTRIBUTING.md
├── LICENSE
├── PHASES.md
├── SECURITY.md
├── TESTING.md
├── Cargo.toml
└── Cargo.lock
```

---

## Technology Stack

| Component | Technology |
|---|---|
| Language | Rust (Edition 2024, MSRV 1.85) |
| Desktop UI | GPUI (`0.3.0`) |
| Graphics | Metal (macOS), DirectX (Windows), Vulkan (Linux) via GPUI |
| Screen Capture | `xcap` (ScreenCaptureKit / WGC & DXGI / PipeWire & X11) |
| Audio Capture | `cpal` (Core Audio / WASAPI / ALSA & PipeWire) |
| Encoding / Streaming | FFmpeg CLI (`VideoToolbox` / `NVENC` / `AMF` / `QSV` / `VA-API` / `libx264` / `libx265` + `aac`) |
| Configuration | Serde + TOML |
| Logging | `tracing` + `tracing-subscriber` |

---

## Getting Started

### Prerequisites

- **All platforms:** [Rust](https://rustup.rs/) (`1.85+`), Cargo, and `ffmpeg` in `PATH` (for recording and RTMP streaming)
- **macOS:** Xcode Command Line Tools (`xcode-select --install`). Full `Xcode.app` is optional because the default `runtime-shaders` feature compiles Metal shaders at startup.
- **Windows:** Visual Studio Build Tools (MSVC toolchain) and Windows SDK
- **Linux:** C/C++ toolchain (`clang`, `pkg-config`) and system libraries:
  ```bash
  sudo apt-get install -y \
    pkg-config clang libclang-dev libasound2-dev libpipewire-0.3-dev \
    libfontconfig1-dev libwayland-dev libxkbcommon-dev libxkbcommon-x11-dev \
    libxcb1-dev libxcb-render0-dev libxcb-shape0-dev libxcb-xfixes0-dev \
    libvulkan-dev libssl-dev
  ```

### Build, Run, Benchmark & Test

```bash
# Build the workspace
cargo build --workspace

# Run the desktop application (debug)
cargo run -p rustyobs-app

# Run the optimized release build (recommended for live capture/recording)
cargo run --release -p rustyobs-app

# Optional: set stream key via environment variable before launching
RUSTYOBS_STREAM_KEY="your-stream-key" cargo run --release -p rustyobs-app

# Run all unit and integration tests
cargo test --workspace --all-targets

# Run pipeline microbenchmarks
cargo bench -p rustyobs-core

# Check formatting and lints (enforced in CI)
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
```

See [docs/ONBOARDING.md](docs/ONBOARDING.md) for OS permissions setup and first-run instructions.

---

## Contributing

Contributions are welcome! Please read [CONTRIBUTING.md](CONTRIBUTING.md) and our [Code of Conduct](CODE_OF_CONDUCT.md) before opening an issue or pull request.

- Check [PHASES.md](PHASES.md) for the roadmap and [ARCHITECTURE.md](ARCHITECTURE.md) for module boundaries.
- Report bugs or request features using the [GitHub Issue Templates](https://github.com/vanshgotit/RustyOBS/issues/new/choose).

## License

RustyOBS is licensed under the [MIT License](LICENSE).
