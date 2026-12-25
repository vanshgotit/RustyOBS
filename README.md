# RustyOBS

**A native streaming and recording studio, built with Rust.**

An open-source effort to build a modern, high-performance desktop streaming and recording application with a native Rust architecture — no Electron.

- **Native desktop UI:** [GPUI](https://gpui.rs/) (Metal on macOS, DirectX on Windows, Vulkan on Linux)
- **Decoupled media core:** `rustyobs-core` has zero UI framework dependencies
- **License:** [MIT](LICENSE)
- **Status:** Early development (`v0.1.0` — Phases 0–5 implemented; tested on macOS, seeking hardware verification on Windows & Linux)

> Independent project. Not affiliated with, endorsed by, or sponsored by OBS Studio or its contributors.

---

## Implemented vs. Planned Functionality

We separate **implemented** features from **planned** roadmap items so contributors and users know the exact state of the codebase.

### Implemented (`v0.1.0`)

- **Studio UI (`crates/rustyobs-app`):** Dark-themed GPUI desktop window with toolbar, aspect-locked preview canvas, Scenes panel (create, delete, rename, switch, reorder), Sources panel (add capture/overlay layers, toggle visibility, reorder, position/resize transforms), Audio Mixer, Controls, and Status Bar.
- **Screen & Window Capture (`crates/rustyobs-core::capture`):** Cross-platform capture via `xcap` (ScreenCaptureKit on macOS, Windows Graphics Capture / DXGI on Windows, PipeWire / XDG Desktop Portal & X11 on Linux) with bounded latest-frame queues and resolution-change tracking.
- **Live Preview & Compositing (`crates/rustyobs-core::renderer`):** Multi-source layer composition and aspect-ratio fitting rendered via GPUI.
- **Audio Capture & Metering (`crates/rustyobs-core::audio`):** Cross-platform microphone and loopback/monitor capture via `cpal` (Core Audio, WASAPI, ALSA/PipeWire), lock-free peak metering, ring buffer, linear resampling, and per-bus volume/mute controls.
- **Local Recording (`crates/rustyobs-core::encoder`):** FFmpeg-backed H.264 + AAC recording to MKV and fragmented MP4, shared `MediaClock` A/V sync, atomic `.part` finalization, and startup crash recovery.

> **Platform verification note:** Core unit/integration tests and live macOS runtime checks pass locally. Windows and Linux builds are checked in CI, while live capture/audio/recording on Windows and Linux hardware still need community verification.

### Planned (Phases 6–10)

- **Phase 6:** Scene persistence, cropping, transitions, scene duplication, import/export
- **Phase 7:** RTMP live streaming, bitrate/reconnect controls, stream stats
- **Phase 8:** Native hardware encoders (VideoToolbox, NVENC, AMF, QSV, VA-API) and zero-copy GPU paths
- **Phase 9:** Webcam capture, audio/video filters, hotkeys, virtual camera, plugin architecture
- **Phase 10:** Signed/notarized installers, release automation, onboarding

---

## Repository Structure

```text
RustyOBS/
├── .github/
│   ├── ISSUE_TEMPLATE/
│   │   ├── bug_report.yml
│   │   └── feature_request.yml
│   ├── workflows/
│   │   └── ci.yml
│   ├── CODEOWNERS
│   └── PULL_REQUEST_TEMPLATE.md
├── crates/
│   ├── rustyobs-core/       # Platform-independent state, scenes, capture, audio, renderer, encoder
│   │   ├── src/
│   │   └── tests/
│   └── rustyobs-app/        # Native GPUI desktop application & Studio UI
│       └── src/
├── ARCHITECTURE.md          # Subsystem boundaries, threading model, and data flow
├── CHANGELOG.md             # Release and milestone history
├── CODE_OF_CONDUCT.md       # Community standards
├── CONTRIBUTING.md          # Contributor setup and PR workflow
├── LICENSE                  # MIT License
├── PHASES.md                # Detailed development roadmap (Phases 0–10)
├── SECURITY.md              # Vulnerability reporting policy
├── TESTING.md               # Testing levels and automated checks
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
| Encoding / Muxing | FFmpeg CLI (`libx264` + `aac` into MKV / fragmented MP4) |
| Configuration | Serde + TOML |
| Logging | `tracing` + `tracing-subscriber` |

---

## Getting Started

### Prerequisites

- **All platforms:** [Rust](https://rustup.rs/) (`1.85+`), Cargo, and `ffmpeg` in `PATH` (for local recording)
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

### Build, Run & Test

```bash
# Build the workspace
cargo build --workspace

# Run the desktop application
cargo run -p rustyobs-app

# Run an optimized release build
cargo run --release -p rustyobs-app

# Run all unit and integration tests
cargo test --workspace --all-targets

# Check formatting and lints (enforced in CI)
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
```

---

## Contributing

Contributions are welcome! Please read [CONTRIBUTING.md](CONTRIBUTING.md) and our [Code of Conduct](CODE_OF_CONDUCT.md) before opening an issue or pull request.

- Check [PHASES.md](PHASES.md) for the roadmap and [ARCHITECTURE.md](ARCHITECTURE.md) for module boundaries.
- Report bugs or request features using the [GitHub Issue Templates](https://github.com/vanshgotit/RustyOBS/issues/new/choose).

## License

RustyOBS is licensed under the [MIT License](LICENSE).
