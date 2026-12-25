# Contributing to RustyOBS

Thank you for your interest in contributing to RustyOBS! We welcome bug reports, documentation improvements, platform testing, and code contributions across macOS, Windows, and Linux.

## Code of Conduct

All contributors are expected to follow our [Code of Conduct](CODE_OF_CONDUCT.md).

## Architecture Rules

Before writing code, please review [ARCHITECTURE.md](ARCHITECTURE.md) and keep these boundaries intact:

1. **Keep `rustyobs-core` UI-free:** `crates/rustyobs-core` must never depend on `gpui` or `gpui_platform`.
2. **Command/Event separation:** The UI (`crates/rustyobs-app`) communicates with `AppState` through `AppCommand` and `AppEvent`.
3. **Never block the UI or real-time audio threads:** Use bounded queues (`crossbeam_channel::bounded`) for media frames and audio packets.
4. **No `unsafe` or `.unwrap()` in library/app code:** The workspace denies `unsafe_code` and `clippy::unwrap_used`.
5. **Cross-platform by default:** Isolate OS-specific behavior behind traits or `#[cfg(target_os = "...")]` modules so macOS, Windows, and Linux builds stay green.

## Development Setup

1. Install [Rust](https://rustup.rs/) (`1.85+`) with `rustfmt` and `clippy`.
2. Install platform dependencies listed in [README.md](README.md#prerequisites).
3. Clone and verify your environment:
   ```bash
   git clone https://github.com/vanshgotit/RustyOBS.git
   cd RustyOBS
   cargo test --workspace --all-targets
   ```

## Submitting a Pull Request

1. Fork the repository and create a feature branch from `main`.
2. Keep changes focused and small. If proposing a major feature, open an issue first to align on design.
3. Add or update unit/integration tests in `crates/rustyobs-core/tests/` when changing core behavior.
4. Run all local checks before pushing:
   ```bash
   cargo fmt --all -- --check
   cargo clippy --workspace --all-targets -- -D warnings
   cargo test --workspace --all-targets
   cargo build --workspace
   ```
5. Fill out the Pull Request template and note which OS(es) you tested on.
