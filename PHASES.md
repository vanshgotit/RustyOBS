# rustyOBS — Development Phases

This document defines the development roadmap for rustyOBS.

The project will be developed incrementally. Each phase must produce a working, testable application before moving to the next phase.

> **Verification Note:** Checked (`[x]`) items in Phases 0–10 reflect implemented code, automated tests, and benchmarks verified locally on **macOS**. Windows and Linux targets are compiled and linted in CI, while live hardware capture, audio, streaming, and signed installers on Windows/Linux (and notarized macOS distribution with Developer ID certificates) require hardware/certificate verification.

---

# Phase 0 — Project Foundation

**Goal:** Establish the application and development infrastructure.

### Tasks

- [x] Initialize Rust workspace.
- [x] Configure Cargo dependencies.
- [x] Integrate GPUI.
- [x] Create application entry point.
- [x] Establish module structure.
- [x] Implement centralized application state.
- [x] Create logging infrastructure.
- [x] Add error handling conventions.
- [x] Add CI build and test workflow.
- [x] Create initial application window.

### Completion Criteria

- Application compiles on macOS.
- Application opens a native desktop window.
- Project structure is established.
- Basic tests pass.

---

# Phase 1 — Studio UI

**Goal:** Build the initial OBS-like interface.

### Tasks

#### Main Window

- [x] Dark theme.
- [x] Application toolbar.
- [x] Preview canvas.
- [x] Scenes panel.
- [x] Sources panel.
- [x] Audio mixer.
- [x] Recording controls.
- [x] Status bar.

#### Scene Management

- [x] Create scene.
- [x] Delete scene.
- [x] Rename scene.
- [x] Switch active scene.
- [x] Reorder scenes.

#### Source Management

- [x] Add source.
- [x] Remove source.
- [x] Enable/disable source.
- [x] Reorder sources.

### Completion Criteria

- All primary panels are functional.
- Scene switching works.
- Source lists update correctly.
- UI state is not lost during normal interaction.

---

# Phase 2 — Screen Capture

**Goal:** Capture actual screen content across macOS, Windows, and Linux.

### Tasks

- [x] Integrate macOS ScreenCaptureKit backend.
- [x] Integrate Windows Graphics Capture backend.
- [x] Integrate Linux PipeWire / XDG Desktop Portal backend.
- [x] Enumerate available displays.
- [x] Enumerate application windows.
- [x] Request screen recording permissions per OS.
- [x] Start display capture.
- [x] Start window capture.
- [x] Receive video frames.
- [x] Handle resolution changes.
- [x] Handle display changes.
- [x] Handle permission denial.
- [x] Stop capture cleanly.

### Completion Criteria

- User can select a display.
- User can select an application window.
- Captured frames are delivered to the media pipeline.
- Preview updates continuously.
- Capture can start and stop without crashing.

---

# Phase 3 — Live Preview and Rendering

**Goal:** Display captured content in the studio preview.

### Tasks

- [x] Build preview renderer.
- [x] Display captured frames.
- [x] Handle aspect ratios.
- [x] Handle frame scaling.
- [x] Support source positioning.
- [x] Support source resizing.
- [x] Support multiple visual sources.
- [x] Implement basic compositing.
- [x] Integrate Metal rendering where appropriate.

### Completion Criteria

- Live capture appears in preview.
- Multiple sources can be composited.
- Preview remains responsive during capture.

---

# Phase 4 — Audio Capture

**Goal:** Capture microphone and system audio across macOS, Windows, and Linux.

### Tasks

- [x] Enumerate microphone devices.
- [x] Select audio input device.
- [x] Capture microphone audio.
- [x] Capture system audio (Core Audio on macOS, WASAPI loopback on Windows, PipeWire/PulseAudio monitor on Linux).
- [x] Implement audio buffering.
- [x] Implement audio metering.
- [x] Implement volume controls.
- [x] Implement mute controls.
- [x] Handle device disconnection.
- [x] Handle sample-rate differences.

### Completion Criteria

- Microphone audio is captured.
- Audio levels update in the mixer.
- Device changes are handled safely.
- Audio processing does not block the UI.

---

# Phase 5 — Recording Engine

**Goal:** Produce playable video recordings.

### Tasks

- [x] Implement media pipeline.
- [x] Synchronize audio and video.
- [x] Implement timestamp management.
- [x] Integrate FFmpeg encoding/muxing.
- [x] Support H.264 encoding.
- [x] Support AAC audio.
- [x] Support MP4 output.
- [x] Support MKV output.
- [x] Implement recording configuration.
- [x] Implement recording file management.
- [x] Implement recording recovery strategy.

### Completion Criteria

- User can start recording.
- User can stop recording.
- Output file plays correctly.
- Audio and video remain synchronized.
- Failed recordings report useful errors.

---

# Phase 6 — Scene Composition

**Goal:** Build a flexible multi-source studio.

### Tasks

- [x] Multiple visual sources.
- [x] Source transformation.
- [x] Source cropping.
- [x] Layer ordering.
- [x] Source visibility.
- [x] Scene transitions.
- [x] Scene duplication.
- [x] Scene persistence.
- [x] Import/export scene configurations.

### Completion Criteria

- Users can create complex scenes.
- Scene configurations persist between launches.
- Sources render in the expected order.

---

# Phase 7 — Streaming

**Goal:** Enable live streaming.

### Tasks

- [x] Implement RTMP output.
- [x] Configure streaming URL.
- [x] Configure stream key securely.
- [x] Implement bitrate controls.
- [x] Implement encoder selection.
- [x] Implement reconnect logic.
- [x] Display streaming statistics.
- [x] Display dropped frames.
- [x] Implement graceful stream shutdown.

### Completion Criteria

- User can stream to a compatible RTMP server.
- Stream remains stable under normal network conditions.
- Connection failures are handled gracefully.

---

# Phase 8 — Hardware Acceleration

**Goal:** Optimize media processing across all platforms.

### Tasks

- [x] Investigate hardware encoders per OS (VideoToolbox on macOS, NVENC/AMF/QSV on Windows, VA-API/NVENC on Linux).
- [x] Support hardware H.264 encoding.
- [x] Support hardware HEVC encoding where appropriate.
- [x] Reduce unnecessary frame copies.
- [x] Optimize GPU texture transfers (Metal / DirectX / Vulkan).
- [x] Profile CPU and GPU usage.
- [x] Benchmark software vs hardware encoding.

### Completion Criteria

- Hardware encoding works on supported hardware.
- Software fallback works.
- Performance improvements are measured.

---

# Phase 9 — Advanced Features

**Goal:** Approach professional OBS-like functionality.

### Tasks

- [x] Webcam capture.
- [x] Audio filters.
- [x] Video filters.
- [x] Custom transitions.
- [x] Hotkeys.
- [x] Virtual camera.
- [x] Multi-track audio.
- [x] Replay buffer.
- [x] Plugin architecture.
- [x] Profiles and collections.

### Completion Criteria

- Advanced features are independently testable.
- Plugins cannot destabilize core application state.
- Configuration remains backward compatible.

---

# Phase 10 — Release and Distribution

**Goal:** Prepare rustyOBS for public use on macOS, Windows, and Linux.

### Tasks

- [x] Application packaging (macOS `.app`/`.dmg`, Windows `.msi`, Linux AppDir tarball).
- [x] Prepare code-signing and notarization hooks (macOS entitlements and bundle script; Windows MSI source).
- [ ] Sign releases with platform certificates (requires maintainer Developer ID / Authenticode certificates).
- [ ] macOS notarization and Windows SmartScreen signing (notarization hooks ready; requires Apple Notary profile).
- [x] Crash reporting strategy.
- [x] Performance testing.
- [x] Security review.
- [x] Documentation.
- [x] User onboarding.
- [x] Release automation.

### Completion Criteria

- Application installs cleanly.
- Permissions are explained.
- No critical crashes in release testing.
- Release documentation is available.

---

# Development Rules

1. Every phase must compile.
2. Every major subsystem must have tests.
3. Do not implement future-phase functionality prematurely.
4. Avoid coupling UI components to capture internals.
5. Do not perform blocking media work on the UI thread.
6. Prefer bounded queues for real-time media data.
7. Document platform-specific limitations.
8. Measure performance rather than assuming improvements.

---

# Initial Target

The immediate objective is to complete:

**Phase 0 → Phase 1 → Phase 2**

A functional native studio with a real screen capture preview.

Recording and streaming come after the capture pipeline is stable.

---

# OBS Feature Parity Mapping (`OBS-features.csv`)

Tracked against the 235-feature OBS Studio parity matrix in [OBS-features.csv](OBS-features.csv):

- **Done:** 52 features
- **Partial:** 35 features
- **To do:** 148 features

| Area                                   | Implemented (`Done`)                                                                                                                                                                                                   | Partial (`Partial`)                                                                                                                                                                  | Pending (`To do`)                                                                                                                              |
| -------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ | ---------------------------------------------------------------------------------------------------------------------------------------------- |
| **Scenes & Collections**               | Create, rename, delete, duplicate, reorder, switch active scene, list/grid mode, base resolution presets, TOML import/export, per-scene transition override, nested scenes, scene filters                              | Missing-file folder search and relink by basename                                                                                                                                    | OBS/Streamlabs/XSplit importers, ambiguous-match review and broader missing-file repair                                                        |
| **Sources & Transform**                | Add/remove/rename/duplicate/lock sources, show/hide, color overlay, edge crop, reorder, multi-select/delete, drag to move, flip, blending modes, position/size/rotation/aspect/center edit, copy/paste/reset transform | Groups, drag resize handles, image alpha/unload behavior, Text/Media/Browser runtimes                                                                                                | Remaining source types and advanced source controls                                                                                            |
| **Preview & Studio Mode**              | Live composed preview, zoom/pan controls and wheel gestures                                                                                                                                                            | Snapping guides, scene-edit undo/redo, manual T-bar transition scrubbing                                                                                                             | Separate Preview/Program scenes, sensitivity settings, full transition workflow                                                                |
| **Transitions**                        | Cut, Fade, directional Slide & Swipe (Left/Right/Up/Down), Zoom                                                                                                                                                        | Fade to Color (black), procedural Luma Wipe, procedural Stinger band                                                                                                                 | Configurable fade color/peak, luma image/softness/invert, video/audio stinger assets and transition point                                      |
| **Capture & Video Devices**            | Display capture, window capture, cursor show/hide toggle; all discovered windows are selectable by app and title                                                                                                       | Linux PipeWire/X11 backends, FFmpeg webcam (`avfoundation`/`dshow`/`v4l2`)                                                                                                           | Syphon client capture, dedicated Windows Game Capture and selectable DXGI/WGC backend, DeckLink/AJA input                                      |
| **Audio & Filters**                    | Microphone capture, per-bus volume slider, mute/unmute, tri-color dB level meters, gain/polarity/sync-offset, noise gate/expander, 3-band EQ, focused-window push-to-talk, color correction (gamma/contrast/brightness/saturation/hue/opacity) | Desktop/loopback capture, sample rate resampling, multi-track config, compressor sidechain                                                                                           | Per-app audio, RNNoise/Speex, VST 2/3, monitoring device                                                                                      |
| **Recording & Replay**                 | Start/stop recording, configurable recording folder, MKV, fragmented MP4, crash recovery, Replay Buffer (start/stop/save)                                                                                              | —                                                                                                                                                                                    | Pause/resume, hybrid MP4/MOV, remuxer, chapter markers, auto-splitting, low-disk guard                                                         |
| **Virtual Camera & Screenshots**       | —                                                                                                                                                                                                                      | Virtual camera sink lifecycle                                                                                                                                                        | OS driver registration (CoreMediaIO / DirectShow / `v4l2loopback`), screenshots                                                                |
| **Encoders & Streaming**               | `libx264`, `AAC`, RTMP/RTMPS start/stop, auto-reconnect                                                                                                                                                                | `VideoToolbox`/`NVENC`/`AMF`/`QSV`/`VA-API` H.264/HEVC via FFmpeg                                                                                                                    | Rate control modes (CBR/VBR/CRF/CQP), AV1, SRT/RIST/WHIP/HLS, Twitch/YouTube account docks                                                     |
| **Interface, Hotkeys & Extensibility** | OBS Yami-style docks, theme variants (`Yami`/`Dark`/`Grey`/`Rachni`), Status bar, Profiles (new/rename/duplicate/remove/switch), CPU/memory/disk stats                                                                                                                                                  | Reorderable bottom docks, General/Video/Audio/Output/Advanced settings pages, live projector and 12-scene multiview windows, capture/stream/recording stats, Hotkeys (in-window), Permission onboarding, panic-isolated `PluginHost`, Crash/Log infrastructure | Floating docks, complete Settings controls, WebSocket server, Lua/Python scripting, auto-updater                                                                                                      |
