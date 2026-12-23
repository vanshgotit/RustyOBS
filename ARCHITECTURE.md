
# rustyOBS — Architecture

## 1. Overview

rustyOBS follows a modular, layered architecture.

The application is divided into independent subsystems responsible for:

- User interface.
- Application state.
- Scene management.
- Screen and window capture.
- Audio capture and processing.
- Video processing.
- Rendering and compositing.
- Encoding and output.
- Platform integration.

The UI communicates with the media engine through explicit commands and events.

The media engine must never depend directly on GPUI.

## 2. High-Level Architecture

```text
                  USER
                   |
                   v
          +-------------------+
          |     GPUI UI       |
          |                   |
          | Scenes / Sources  |
          | Preview / Mixer   |
          | Recording Controls|
          +-------------------+
                   |
                   v
          +-------------------+
          |  Application Core |
          |                   |
          | State Management  |
          | Commands / Events |
          | Configuration     |
          +-------------------+
                   |
                   v
          +-------------------+
          |    Media Core     |
          |                   |
          | Capture Manager   |
          | Audio Engine      |
          | Video Pipeline    |
          | Scene Compositor  |
          +-------------------+
                   |
                   v
          +-------------------+
          |  Output Pipeline  |
          |                   |
          | Encoder           |
          | Muxer             |
          | Stream Output     |
          +-------------------+
```

## 3. Module Responsibilities

### app/

Application lifecycle and orchestration.

Responsibilities:
- Application initialization.
- Global application state.
- Command dispatch.
- Event coordination.
- Shutdown management.

### ui/

All GPUI-related code.

Responsibilities:
- Main studio window.
- Scene panel.
- Sources panel.
- Preview interface.
- Audio mixer.
- Recording controls.
- Settings interface.

Rules:
- UI must not perform blocking operations.
- UI must not directly manage capture devices.
- UI communicates with the application core.

### core/

Shared application logic.

Responsibilities:
- Domain models.
- Application commands.
- Application events.
- Error types.
- Shared identifiers.
- Configuration interfaces.

This module should avoid platform-specific dependencies.

### scenes/

Scene and source management.

Responsibilities:
- Scene creation.
- Scene deletion.
- Source ordering.
- Source visibility.
- Transformations.
- Scene persistence.

Initial models:

```rust
pub struct Scene {
    pub id: String,
    pub name: String,
    pub sources: Vec<Source>,
}

pub struct Source {
    pub id: String,
    pub name: String,
    pub enabled: bool,
}
```

These are initial domain models. They will evolve as source types and transformations are implemented.

### capture/

Screen and window capture.

Responsibilities:
- Display enumeration.
- Window enumeration.
- Capture lifecycle.
- Frame delivery.
- Capture permissions.
- Device changes.

Platform implementations:

```text
capture/
├── mod.rs
├── manager.rs
├── types.rs
└── platform/
    ├── macos.rs
    ├── windows.rs
    └── linux.rs
```

Planned capture backends: ScreenCaptureKit (macOS), Windows Graphics Capture (Windows), and PipeWire / XDG Desktop Portal (Linux).

### audio/

Audio input and processing.

Responsibilities:
- Audio device enumeration.
- Microphone capture.
- System audio capture.
- Audio buffering.
- Audio mixing.
- Volume control.
- Metering.
- Sample-rate conversion.

Real-time audio callbacks must avoid blocking operations, unbounded allocations, and unpredictable locks.

### video/

Video processing and frame management.

Responsibilities:
- Frame representation.
- Frame timestamps.
- Resolution management.
- Pixel format conversion.
- Frame scaling.
- Frame synchronization.

Initial frame abstraction:

```rust
pub struct VideoFrame {
    pub width: u32,
    pub height: u32,
    pub timestamp_ns: u64,
}
```

Actual pixel storage and ownership will be added to this model before the capture pipeline is implemented.

### renderer/

Visual rendering and compositing.

Responsibilities:
- Preview rendering.
- Source transformations.
- Layer compositing.
- GPU resource management.
- Texture lifecycle.

Metal will be the initial macOS graphics backend.

### encoder/

Media encoding and muxing.

Responsibilities:
- Video encoding.
- Audio encoding.
- Codec configuration.
- Timestamp conversion.
- Container muxing.
- Output file management.

FFmpeg will initially be evaluated as the encoding and muxing backend.

### streaming/

Live streaming functionality.

Responsibilities:
- RTMP connection.
- Stream configuration.
- Network output.
- Reconnection.
- Streaming statistics.

Streaming must consume encoded media rather than interfere with capture callbacks.

### config/

Persistent application configuration.

Responsibilities:
- User preferences.
- Recording settings.
- Scene collections.
- Audio preferences.
- Video settings.

Serde and TOML are the initial configuration choices.

### platform/

Platform-specific services.

Responsibilities:
- macOS permissions.
- Native device integration.
- Platform-specific capture.
- Platform-specific audio.
- Hardware encoder discovery.

## 4. Media Pipeline

The planned video pipeline:

```text
Screen Capture
      |
      v
Frame Acquisition
      |
      v
Timestamp Assignment
      |
      v
Frame Processing
      |
      v
Scene Composition
      |
      v
Video Encoder
      |
      v
Container Muxer
      |
      v
Recording File
```

The planned audio pipeline:

```text
Microphone / System Audio
           |
           v
      Audio Capture
           |
           v
      Audio Buffer
           |
           v
      Audio Mixer
           |
           v
      Audio Encoder
           |
           v
      Container Muxer
```

Both pipelines must share a coherent media clock and timestamp strategy.

## 5. Threading Model

The application should use separate execution contexts for different workloads.

```text
Main Thread
    |
    +-- GPUI Event Loop
    |
    +-- Application State

Capture Workers
    |
    +-- Screen Capture
    +-- Window Capture

Audio Workers
    |
    +-- Audio Capture
    +-- Audio Processing

Video Workers
    |
    +-- Frame Processing
    +-- Composition

Output Workers
    |
    +-- Encoding
    +-- Muxing
    +-- Streaming
```

Important rules:

1. Never block the GPUI event loop with encoding.
2. Never wait for UI updates inside real-time audio callbacks.
3. Use bounded queues for frames and audio packets.
4. Define explicit behavior when queues become full.
5. Ensure capture workers can be stopped and joined cleanly.
6. Avoid holding application-state locks during expensive operations.

## 6. Communication Model

The application core exposes commands and events.

Example commands:

```rust
pub enum AppCommand {
    StartCapture,
    StopCapture,
    StartRecording,
    StopRecording,
}
```

Example events:

```rust
pub enum AppEvent {
    CaptureStarted,
    CaptureStopped,
    RecordingStarted,
    RecordingStopped,
}
```

These are conceptual initial definitions. The actual implementation should include structured payloads and error reporting.

The UI sends commands and subscribes to events.

The media engine does not know that GPUI exists.

## 7. Error Handling

Use typed errors for subsystem boundaries.

Suggested approach:
- thiserror for error definitions.
- anyhow for application-level error propagation where appropriate.
- tracing for diagnostics.

Errors must be propagated rather than silently ignored.

Expected error categories:

- PermissionDenied
- DeviceUnavailable
- CaptureFailed
- EncoderFailed
- OutputFailed
- InvalidConfiguration
- UnsupportedFormat

## 8. Performance Principles

- Minimize frame copies.
- Prefer GPU-native texture paths when practical.
- Avoid unnecessary pixel format conversions.
- Use bounded memory buffers.
- Avoid unbounded queues.
- Measure frame latency.
- Track dropped frames.
- Track audio underruns.
- Profile CPU and GPU usage.
- Keep real-time workloads predictable.

Zero-copy behavior should be treated as an optimization goal, not an assumption.

## 9. Platform Strategy

First-class simultaneous targets:

- **macOS** (ScreenCaptureKit, Core Audio, Metal, VideoToolbox)
- **Windows** (Windows Graphics Capture, WASAPI, DirectX, NVENC/AMF/QSV)
- **Linux** (PipeWire / XDG Desktop Portal, PipeWire/PulseAudio, Vulkan, VA-API/NVENC)

Shared modules (`rustyobs-core`, `ui/`) remain platform-independent. Platform-specific APIs are isolated behind internal traits and `#[cfg(target_os = "...")]` modules so every OS builds and evolves together.

## 10. Architecture Evolution

The architecture will evolve as real media requirements become clear.

Do not prematurely introduce:
- Distributed services.
- Complex plugin loading.
- Unnecessary microservices.
- Multiple rendering abstractions.
- Custom codecs.

Build only the abstractions justified by actual requirements.

## 11. External References

- GPUI: https://gpui.rs/docs/
- ScreenCaptureKit: https://developer.apple.com/documentation/screencapturekit
- Core Audio: https://developer.apple.com/documentation/coreaudio
- FFmpeg: https://ffmpeg.org/documentation.html
- Rust: https://doc.rust-lang.org/book/
