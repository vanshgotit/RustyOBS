# Crash Reporting Strategy

RustyOBS handles panics and fatal startup errors locally first, with strict privacy guarantees.

## Local Crash Logs

`rustyobs-app` installs a panic hook at startup that writes structured crash diagnostics to the platform config directory:

- **macOS:** `~/Library/Application Support/rustyOBS/crashes/`
- **Windows:** `%APPDATA%\rustyOBS\crashes\`
- **Linux:** `~/.config/rustyOBS/crashes/`

## Privacy & Sanitization Rules

- Stream keys wrapped in `SecretKey` have redacted `Debug`/`Display` implementations (`SecretKey(***)`) and are never written to crash logs or `tracing` output.
- Crash reports record only:
  - Application version and OS/architecture
  - Panic message and source location (`file:line:column`)
  - Sanitized backtrace when `RUST_BACKTRACE=1` is enabled

## Reporting a Crash

Attach the latest `.log` file from the `crashes/` directory using the [Bug Report template](../.github/ISSUE_TEMPLATE/bug_report.yml).
