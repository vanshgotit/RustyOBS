
# rustyOBS — Testing Strategy

## 1. Purpose

This document defines the testing standards for rustyOBS.

The goal is to ensure that every subsystem is reliable, independently testable, and safe to integrate into the complete application.

Testing is required throughout development, not just before releases.

## 2. Testing Levels

rustyOBS uses five primary testing levels.

| Level | Purpose |
|---|---|
| Unit tests | Validate individual functions and types |
| Integration tests | Validate subsystem interactions |
| UI tests | Validate application interactions |
| Performance tests | Measure resource usage and latency |
| Manual tests | Validate real hardware and OS behavior |

## 3. Unit Testing

Every major module should include unit tests.

### Scenes
- [ ] Create scene.
- [ ] Delete scene.
- [ ] Rename scene.
- [ ] Add source.
- [ ] Remove source.
- [ ] Reorder sources.
- [ ] Switch active scene.

### Capture
- [ ] Validate capture configuration.
- [ ] Validate frame dimensions.
- [ ] Validate timestamp handling.
- [ ] Validate capture state transitions.
- [ ] Validate error propagation.

### Audio
- [ ] Validate sample formats.
- [ ] Validate sample-rate conversion.
- [ ] Validate audio buffer boundaries.
- [ ] Validate volume calculations.
- [ ] Validate mute behavior.

### Video
- [ ] Validate frame dimensions.
- [ ] Validate timestamps.
- [ ] Validate pixel format metadata.
- [ ] Validate frame ordering.
- [ ] Validate resolution changes.

### Encoder
- [ ] Validate codec configuration.
- [ ] Validate timestamp conversion.
- [ ] Validate output configuration.
- [ ] Validate error handling.

## 4. Integration Testing

Integration tests verify that separate modules work together.

### Capture Integration
- [ ] Capture manager initializes.
- [ ] Display enumeration works.
- [ ] Capture can start and stop.
- [ ] Frames reach the video pipeline.
- [ ] Permission errors are handled.

### Audio Integration
- [ ] Input devices can be enumerated.
- [ ] Microphone samples reach the audio engine.
- [ ] Audio levels update.
- [ ] Device disconnection is handled.

### Recording Integration
- [ ] Video frames reach the encoder.
- [ ] Audio packets reach the encoder.
- [ ] Audio and video timestamps remain coherent.
- [ ] Container output is valid.
- [ ] Recording can be stopped cleanly.

## 5. UI Testing

Test the following application interactions:

- [ ] Application launches.
- [ ] Main window renders.
- [ ] Scene selection works.
- [ ] Source selection works.
- [ ] Source visibility toggles.
- [ ] Recording button updates application state.
- [ ] Settings can be opened.
- [ ] Error notifications appear.
- [ ] Window resizing does not break the layout.

UI tests should not require actual screen recording unless specifically testing the capture integration.

## 6. Cross-Platform Hardware Testing

These tests require real desktop environments on each target OS (macOS, Windows, and Linux).

### Screen Capture
- [ ] Screen Recording permission granted.
- [ ] Screen Recording permission denied.
- [ ] Permission revoked during development/testing.
- [ ] Multiple displays.
- [ ] Display resolution changes.
- [ ] Window capture.
- [ ] Application window minimized.
- [ ] Application window closed during capture.

### Audio
- [ ] Built-in microphone.
- [ ] External microphone.
- [ ] Bluetooth audio device.
- [ ] Device disconnection.
- [ ] Audio input changes.
- [ ] System audio capture.

### Recording
- [ ] Short recording.
- [ ] Long recording.
- [ ] High-resolution recording.
- [ ] Application shutdown during recording.
- [ ] Insufficient disk space.
- [ ] Output file recovery behavior.

## 7. Performance Testing

Performance must be measured rather than estimated.

Track these metrics:

| Metric | What to measure |
|---|---|
| Startup time | Time to usable UI |
| CPU usage | Capture and recording load |
| Memory usage | Resident memory over time |
| GPU usage | Preview and compositing load |
| Frame rate | Captured and rendered FPS |
| Dropped frames | Lost video frames |
| Audio underruns | Audio processing failures |
| Frame latency | Capture-to-output delay |
| A/V sync | Difference between audio/video timing |

### Initial Performance Targets

These are engineering targets, not measured guarantees.

- UI remains responsive during recording.
- No unbounded memory growth.
- No unbounded frame queues.
- Stable 1080p30 recording on a suitable development machine.
- No persistent audio underruns under normal conditions.
- Audio/video synchronization remains within a defined tolerance.

## 8. Stress Testing

Test under unfavorable conditions:

- [ ] Long-running recording sessions.
- [ ] High CPU utilization.
- [ ] High memory utilization.
- [ ] Slow storage.
- [ ] Disk nearly full.
- [ ] Audio device changes.
- [ ] Display disconnection.
- [ ] Rapid capture start/stop.
- [ ] Repeated scene switching.
- [ ] Rapid source addition/removal.

The application should fail gracefully instead of crashing or silently corrupting output.

## 9. Automated Checks

Run these commands before submitting changes:

### Formatting

```bash
cargo fmt --all -- --check
```

### Linting

```bash
cargo clippy --all-targets --all-features -- -D warnings
```

### Unit Tests

```bash
cargo test --lib
```

### Integration Tests

```bash
cargo test --tests
```

### Full Test Suite

```bash
cargo test --all-targets
```

### Build

```bash
cargo build
```

### Release Build

```bash
cargo build --release
```

## 10. Continuous Integration

Every pull request should run on **macOS, Windows, and Linux** runners:

1. Rust formatting (`cargo fmt --all -- --check`).
2. Clippy (`cargo clippy --workspace --all-targets -- -D warnings`).
3. Unit and integration tests that do not require capture hardware.
4. Workspace build.

Hardware-dependent tests should run on dedicated OS runners or be documented as manual tests.

## 11. Bug Reporting

Every bug report should include:

- Operating system version.
- rustyOBS version or commit.
- Hardware information where relevant.
- Steps to reproduce.
- Expected behavior.
- Actual behavior.
- Relevant logs.
- Whether the issue is reproducible.

## 12. Definition of Done

A feature is considered complete when:

- [ ] Implementation is complete.
- [ ] Relevant unit tests pass.
- [ ] Relevant integration tests pass.
- [ ] Error handling is implemented.
- [ ] No new Clippy warnings are introduced.
- [ ] Documentation is updated.
- [ ] Manual verification is completed where required.

## 13. Release Quality

Before every release:

- Run the complete automated test suite.
- Perform a clean release build.
- Test on supported macOS hardware.
- Validate recording output.
- Check memory usage.
- Check CPU usage.
- Review application logs.
- Verify graceful shutdown.
- Review known issues.

Testing standards should become stricter as rustyOBS approaches public release.
