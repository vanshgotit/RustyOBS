//! rustyOBS application entry point.

mod logging;
mod ui;

use std::time::Instant;

use gpui::App;
use rustyobs_core::{AppConfig, AppState, platform};

fn main() {
    let start = Instant::now();
    logging::init();

    let config = AppConfig::default();
    if let Err(err) = config.validate() {
        tracing::error!(error = %err, "invalid default configuration");
        std::process::exit(1);
    }

    let state = AppState::new(config);
    tracing::info!(
        platform = platform::active_platform_name(),
        scenes = state.scenes.len(),
        init_us = start.elapsed().as_micros() as u64,
        "starting rustyOBS"
    );

    gpui_platform::application().run(move |cx: &mut App| {
        ui::open_main_window(cx, state);
    });
}
