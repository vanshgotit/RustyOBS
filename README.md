
# rustyOBS

**A native, high-performance streaming and screen recording application built with Rust.**

rustyOBS is an open-source project aiming to recreate the core experience of OBS Studio using Rust and modern native desktop technologies.

The goal is simple:

- Native desktop experience.
- Low resource consumption.
- High-performance audio/video processing.
- Modular and extensible architecture.
- Cross-platform support.
- No Electron.

## Vision

OBS Studio is one of the most widely used applications for screen recording and live streaming. However, building a modern alternative provides an opportunity to explore memory-safe systems programming, real-time media processing, GPU rendering, and native desktop development.

rustyOBS aims to bring these capabilities together in a clean, modern application.

## Current Status

**Version:** 0.1.0  
**Status:** Active development (Phase 1 — Studio UI)  
**Target platforms:** macOS, Windows, and Linux (developed simultaneously)  
**UI framework:** GPUI  
**Language:** Rust

This project is under active development. Features listed in future milestones are planned, not necessarily implemented.

## Planned Features

### Recording
- Display capture
- Window capture
- Application capture
- Microphone recording
- System audio recording
- Multiple recording formats
- Hardware accelerated encoding

### Streaming
- RTMP streaming
- Stream configuration
- Encoder selection
- Live stream statistics

### Studio
- Scene management
- Multiple sources
- Source transformations
- Real-time preview
- Audio mixer
- Webcam support

### Advanced
- Plugin system
- Custom transitions
- Filters
- Hotkeys
- Virtual camera
- Multi-track recording

## Technology Stack

| Component | Technology |
|---|---|
| Programming language | Rust |
| Desktop UI | GPUI |
| Graphics | Metal (macOS), DirectX (Windows), Vulkan (Linux) via GPUI |
| Screen capture | ScreenCaptureKit (macOS), Windows Graphics Capture (Windows), PipeWire / XDG Desktop Portal (Linux) |
| Audio capture | Core Audio (macOS), WASAPI (Windows), PipeWire / PulseAudio (Linux) via CPAL / native APIs |
| Video encoding | FFmpeg initially |
| Audio processing | Custom Rust audio pipeline |
| Async runtime | Tokio where needed |
| Serialization | Serde |
| Configuration | TOML |
| Logging | tracing |
| Testing | cargo test |

Dependencies will be selected based on platform support, licensing, maintenance, and performance.

## Project Structure

```text
rustyOBS/
├── Cargo.toml
├── Cargo.lock
├── README.md
├── PHASES.md
├── ARCHITECTURE.md
├── TESTING.md
│
├── assets/
│   ├── icons/
│   └── fonts/
│
├── src/
│   ├── main.rs
│   ├── app/
│   ├── ui/
│   ├── core/
│   ├── capture/
│   ├── audio/
│   ├── video/
│   ├── encoder/
│   ├── scenes/
│   ├── streaming/
│   ├── config/
│   └── platform/
│
├── tests/
└── benches/
```

## Development Setup

### Requirements

- **All platforms:** Rust stable, Cargo
- **macOS:** Xcode Command Line Tools (full Xcode optional when using default `runtime-shaders` feature)
- **Windows:** Visual Studio Build Tools (MSVC toolchain) & Windows SDK
- **Linux:** C/C++ build tools and Wayland/X11/Vulkan development libraries (`libwayland-dev`, `libxkbcommon-dev`, `libxcb-shape0-dev`, `libxcb-xfixes0-dev`, `libfontconfig1-dev`, `libvulkan-dev`)

Install Rust:

```bash
rustup update stable
rustup default stable
```

Install Xcode Command Line Tools:

```bash
xcode-select --install
```

Ensure Xcode is selected (macOS, only needed if using full Xcode):

```bash
sudo xcode-select --switch \
  /Applications/Xcode.app/Contents/Developer
```

### Build

```bash
cargo build
```

### Run

```bash
cargo run
```

### Test

```bash
cargo test
```

## Development Principles

1. Prefer safe Rust over unsafe Rust.
2. Keep unsafe code isolated and documented.
3. Never block the UI thread with media processing.
4. Keep audio and video processing real-time safe.
5. Separate platform-specific implementations from shared logic.
6. Make performance measurable through benchmarks.
7. Avoid unnecessary dependencies.
8. Keep the application usable even when optional devices are unavailable.

## Project Documentation

- [Development Phases](PHASES.md)
- [Architecture](ARCHITECTURE.md)
- [Testing Strategy](TESTING.md)

## License

To be decided before the first public release.

## Disclaimer

rustyOBS is an independent project and is not affiliated with, endorsed by, or sponsored by OBS Studio or its contributors.
