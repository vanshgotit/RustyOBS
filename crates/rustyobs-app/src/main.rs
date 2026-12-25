//! rustyOBS application entry point.

mod logging;
mod ui;

use std::time::Instant;

use gpui::App;
use rustyobs_core::{
    AppConfig, AppState, SceneCollection, default_config_path, default_scenes_path, platform,
};

fn main() {
    let start = Instant::now();
    logging::init();
    logging::install_crash_hook();

    let cfg_path = default_config_path();
    let config = AppConfig::load_from_path(&cfg_path).unwrap_or_default();
    if let Err(err) = config.validate() {
        tracing::error!(error = %err, "invalid configuration");
        std::process::exit(1);
    }

    let mut state = AppState::new(config);
    let scenes_path = default_scenes_path();
    if let Ok(saved_scenes) = SceneCollection::load_from_path(&scenes_path) {
        state.scenes = saved_scenes;
    }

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
