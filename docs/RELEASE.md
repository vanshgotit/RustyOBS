# Release Process & Signing Guide

## Versioning

RustyOBS follows [Semantic Versioning](https://semver.org/). All releases update `Cargo.toml` and `CHANGELOG.md`.

## Pre-Release Verification Checklist

1. Run formatting, strict Clippy, full test suite, benchmarks, and release build:
   ```bash
   cargo fmt --all -- --check
   cargo clippy --workspace --all-targets -- -D warnings
   cargo test --workspace --all-targets
   cargo bench -p rustyobs-core
   cargo build --release --workspace
   ```
2. Complete a security review (check `SecretKey` redaction, `.part` atomic writes, `unsafe_code = "deny"`, no hardcoded credentials).
3. Verify macOS bundle creation (`bash packaging/macos/bundle.sh`).

## Code Signing & Notarization

- **macOS:** Set `APPLE_SIGNING_IDENTITY` ("Developer ID Application: ...") and `APPLE_NOTARY_PROFILE` before running `packaging/macos/bundle.sh` to sign with Hardened Runtime (`packaging/macos/entitlements.plist`), notarize via `xcrun notarytool`, and staple the `.app` and `.dmg`.
- **Windows:** Build the MSI via WiX v4 using `wix build packaging/windows/rustyobs.wxs -o dist/windows/RustyOBS-windows-x86_64.msi`. The release workflow performs this packaging step. Sign `rustyobs.exe` and the `.msi` with an Authenticode certificate (`signtool.exe`) for SmartScreen reputation.
- **Linux:** Run `packaging/linux/build-appimage.sh` to produce `RustyOBS-linux-x86_64.tar.gz` (`AppDir` with `.desktop` + `AppRun`).

## Automated GitHub Releases

Pushing a tag matching `v*` (e.g. `git tag v0.1.0 && git push origin v0.1.0`) triggers `.github/workflows/release.yml`, which runs tests, packages macOS/Windows/Linux artifacts with SHA-256 checksums, and creates a GitHub Release.
