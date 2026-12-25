# User Onboarding & OS Permissions Guide

## Required System Permissions

### macOS
1. **Screen & System Audio Recording:** Open **System Settings → Privacy & Security → Screen & System Audio Recording** and enable **RustyOBS** (or your terminal when running via `cargo run`).
2. **Microphone:** Approve the system microphone prompt when toggling **Mic: ON**.
3. **Camera:** Approve camera access when adding a webcam source.
4. **System Audio Loopback:** Install a virtual audio loopback driver (such as BlackHole) or macOS ScreenCaptureKit audio capture.

### Windows
1. **Display & Window Capture:** Uses Windows Graphics Capture / DXGI. Ensure desktop apps are allowed in **Privacy & Security**.
2. **System Audio:** Uses WASAPI loopback automatically via `cpal`.
3. **Recording / Streaming:** Ensure `ffmpeg.exe` is available on `PATH`.

### Linux
1. **Wayland / X11 Capture:** Uses PipeWire + XDG Desktop Portal on Wayland (accept the portal screen-share dialog) or X11 capture.
2. **System Audio:** Select a PipeWire/PulseAudio monitor input device.
3. **Recording / Streaming:** Ensure `ffmpeg` and PipeWire (`libpipewire-0.3`) are installed.

## First-Run Studio Checklist
1. Click **Refresh Devices** to enumerate displays, windows, microphones, and webcams.
2. Select a **Display** or **Window** target and click **Start Capture**.
3. Arrange sources in the **Sources** panel (`+ Cap`, `+ Layer`, crop, transform, reorder).
4. Check microphone levels in the **Audio Mixer** (`Noise Gate` / `Gain` / `Mute`).
5. Click **Start Recording** (MKV/MP4) or configure your RTMP URL + Stream Key for live streaming.
6. Use `Cmd/Ctrl+B` or **Save Replay** while the Replay Buffer is active to save instant replays.
