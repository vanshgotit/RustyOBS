# rustyOBS

```text
██████╗ ██╗   ██╗███████╗████████╗██╗   ██╗ ██████╗ ██████╗ ███████╗
██╔══██╗██║   ██║██╔════╝╚══██╔══╝╚██╗ ██╔╝██╔═══██╗██╔══██╗██╔════╝
██████╔╝██║   ██║███████╗   ██║    ╚████╔╝ ██║   ██║██████╔╝███████╗
██╔══██╗██║   ██║╚════██║   ██║     ╚██╔╝  ██║   ██║██╔══██╗╚════██║
██║  ██║╚██████╔╝███████║   ██║      ██║   ╚██████╔╝██║  ██║███████║
╚═╝  ╚═╝ ╚═════╝ ╚══════╝   ╚═╝      ╚═╝    ╚═════╝ ╚═╝  ╚═╝╚══════╝
```

### 🎛️ The Rust-built broadcast cockpit with the knobs still exposed.

**Scenes. Sources. Capture. Audio. Recording. Streaming.** One native desktop studio, with a media core that doesn't need the UI to do its job.

> ⚡ This project is actively evolving. Some source types and platform paths are still under construction; see [What's live](#whats-live) before you wire it into a show.

<p align="center">
  <b>🦀 Rust</b> &nbsp;·&nbsp; <b>🪟 Native GPUI</b> &nbsp;·&nbsp; <b>🎥 FFmpeg pipeline</b> &nbsp;·&nbsp; <b>🧰 MIT licensed</b>
</p>

---

## 🚨 What is this thing?

RustyOBS is an open-source attempt to build a capable streaming and recording studio in Rust. It has a native GPUI desktop shell, a separate `rustyobs-core` crate, and a growing collection of capture, composition, audio, recording, and streaming systems.

The goal is a fast, understandable studio that can grow without turning its core into a UI-shaped knot. The current reality is a working foundation with meaningful features and some very visible TODOs. That's the fun part: there is real machinery here, and plenty left to build.

**Independent project.** RustyOBS is not affiliated with, endorsed by, or sponsored by OBS Studio or its contributors.

## 🎬 What's live

### The studio floor

- Native dark-themed desktop UI with preview, scenes, sources, audio mixer, controls, and status.
- Scene creation, rename, duplicate, reorder, delete, switching, and transitions.
- Source visibility, reorder, transform, crop, grouping, and multi-selection.
- Preview interaction: drag sources to move; grab the corner handle to resize. Shift-drag also resizes.
- Bottom docks can be reordered from their header arrows. Settings are grouped into General, Video, Audio, Output, and Advanced pages.
- Open a live projector window or a multiview window with up to 12 scene previews. The Stats panel reports CPU, memory, recording-volume disk space, capture, recording, and stream metrics.
- Horizontal/vertical flip and blend modes for composited sources.
- Nested scenes and scene filters in the composition model.

### Media machinery

- Screen/window capture through `xcap`, with display discovery and a target picker that lists every discovered window by app and title. The active capture backend is selected by `xcap` for the platform; there is no user-selectable DXGI/WGC mode yet.
- Webcam discovery and capture integration.
- Microphone and system-audio capture through `cpal`, audio metering, volume/mute, buffering, resampling, and basic DSP filters.
- FFmpeg-backed local recording and RTMP streaming paths, with A/V clocking, reconnect handling, and recording recovery.
- Hardware encoder discovery/fallback paths, profiles, hotkeys, plugin isolation, and TOML persistence.
- Image-file and bitmap text sources in the renderer.
- macOS display/window capture uses the platform capture path provided by `xcap`; Syphon client capture, dedicated Windows Game Capture, and DeckLink/AJA input are not implemented.

### Still cooking 🔥

- **Browser sources:** the source model and UI entry exist; embedded web rendering is not wired up yet.
- **Media sources:** the source model and UI entry exist; video playback and audio routing are not wired up yet.
- **Specialized capture:** Syphon, dedicated Game Capture/backend selection, and DeckLink/AJA require separate integrations and remain pending.
- **Importers:** OBS, Streamlabs, and XSplit project import is not implemented yet.
- **Missing-file finder:** use **Find Missing** in the Sources dock, choose search folders, and matching image/media files are relinked by basename. Ambiguous matches currently take the first discovered path.
- **Cross-platform hardware QA:** Windows and Linux builds are covered by CI, but capture/audio/encoder behavior still needs hands-on validation on real machines.

Check [PHASES.md](PHASES.md) for the longer runway and [OBS-features.csv](OBS-features.csv) for the feature-by-feature ledger.

## 🧭 A quick cockpit map

```text
┌───────────────────────┐       ┌──────────────────────────────────────┐
│ SCENES                │       │                                      │
│  ├─ Main              │       │          LIVE PREVIEW                 │
│  ├─ Intermission      │       │    drag · resize · compose            │
│  └─ Outro             │       │                                      │
│ SOURCES               │       ├──────────────────────────────────────┤
│  ├─ Capture           │       │ AUDIO MIXER     TRANSITIONS  CONTROL │
│  ├─ Image             │       └──────────────────────────────────────┘
│  └─ Text              │
└───────────────────────┘
```

## 🧱 Under the hood

```text
crates/
├── rustyobs-app/    Native GPUI application and studio interface
└── rustyobs-core/   State, scenes, capture, audio, renderer, encoder, streaming
```

The app depends on the core; the core does not depend on the UI framework. That boundary is deliberate: media behavior and domain logic should stay testable without booting a window.

| Layer | Main ingredients |
|---|---|
| Language | Rust, Edition 2024 (MSRV 1.85) |
| Desktop | GPUI 0.3 |
| Capture | `xcap`, `cpal` |
| Encode/stream | FFmpeg CLI, platform encoders when available |
| State/config | Serde + TOML |
| Diagnostics | `tracing` + `tracing-subscriber` |

## 🚀 Boot it up

### Before launch

- Rust 1.85+ and Cargo
- FFmpeg on `PATH` for recording and RTMP streaming
- macOS: Xcode Command Line Tools
- Windows: MSVC Build Tools and Windows SDK
- Linux: C/C++ toolchain and the system libraries below

```bash
sudo apt-get install -y \
  pkg-config clang libclang-dev libasound2-dev libpipewire-0.3-dev \
  libfontconfig1-dev libwayland-dev libxkbcommon-dev libxkbcommon-x11-dev \
  libxcb1-dev libxcb-render0-dev libxcb-shape0-dev libxcb-xfixes0-dev \
  libvulkan-dev libssl-dev
```

### Launch sequence

```bash
# Build every crate
cargo build --workspace

# Fire up the desktop app
cargo run -p rustyobs-app

# Release build for a more realistic media workload
cargo run --release -p rustyobs-app

# Optional: supply a stream key without putting it in config
RUSTYOBS_STREAM_KEY="your-stream-key" cargo run --release -p rustyobs-app
```

First run and OS permission notes live in [docs/ONBOARDING.md](docs/ONBOARDING.md).

## 🧪 Check the machinery

```bash
cargo test --workspace --all-targets
cargo clippy --workspace --all-targets -- -D warnings
cargo fmt --all -- --check
cargo bench -p rustyobs-core
```

CI builds, lints, and tests on macOS, Windows, and Linux. Hardware capture and media behavior still deserve real-device testing on each platform.

## 🧑‍🔧 Want to help build the control room?

Issues, bug reports, and pull requests are welcome. Start with:

- [CONTRIBUTING.md](CONTRIBUTING.md) — how to make a change
- [ARCHITECTURE.md](ARCHITECTURE.md) — where the systems live
- [PHASES.md](PHASES.md) — current roadmap
- [docs/ONBOARDING.md](docs/ONBOARDING.md) — setup and first run
- [GitHub issues](https://github.com/vanshgotit/RustyOBS/issues/new/choose) — bugs and feature requests

Bring a feature, a test, a weird platform bug, or a better idea for how this cockpit should work. Please read the [Code of Conduct](CODE_OF_CONDUCT.md) first.

## 📜 License

MIT. See [LICENSE](LICENSE).
