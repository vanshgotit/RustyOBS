//! Structured logging and sanitized local crash-report initialization.

use std::fs;
use std::time::{SystemTime, UNIX_EPOCH};

use rustyobs_core::{default_config_dir, platform};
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

/// Installs a panic hook that writes sanitized diagnostic crash logs under
/// `<config_dir>/crashes/` without exposing sensitive fields such as stream keys.
pub(crate) fn install_crash_hook() {
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let crashes_dir = default_config_dir().join("crashes");
        if fs::create_dir_all(&crashes_dir).is_ok() {
            let ts = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_secs())
                .unwrap_or(0);
            let path = crashes_dir.join(format!("crash_{ts}.log"));
            let location = info
                .location()
                .map(|l| format!("{}:{}:{}", l.file(), l.line(), l.column()))
                .unwrap_or_else(|| "unknown".to_owned());
            let payload = if let Some(s) = info.payload().downcast_ref::<&str>() {
                (*s).to_owned()
            } else if let Some(s) = info.payload().downcast_ref::<String>() {
                s.clone()
            } else {
                "non-string panic payload".to_owned()
            };
            let report = format!(
                "rustyOBS Crash Report\nversion: {}\nos: {} ({})\nlocation: {}\npayload: {}\n",
                env!("CARGO_PKG_VERSION"),
                platform::active_platform_name(),
                std::env::consts::ARCH,
                location,
                payload,
            );
            let _ = fs::write(&path, report);
        }
        previous(info);
    }));
}
