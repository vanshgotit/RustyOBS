//! Structured logging initialization via `tracing`.

use tracing_subscriber::EnvFilter;

/// Initializes global structured logging using `RUST_LOG` when present,
/// defaulting to `info` for rustyOBS crates and `warn` for dependencies.
pub(crate) fn init() {
    let env_filter = EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| EnvFilter::new("rustyobs=info,rustyobs_core=info,warn"));

    let _ = tracing_subscriber::fmt()
        .with_env_filter(env_filter)
        .with_target(false)
        .compact()
        .try_init();
}
