//! The list of plugins compiled into the app.
//!
//! To add a plugin: create it (see AGENTS.md), add it to `crates/hubba-app/Cargo.toml`
//! and to the workspace, then add one line below. The order here is the sidebar order.

use hubba_core::{Plugin, PluginContext};

pub fn all(ctx: &PluginContext) -> Vec<Box<dyn Plugin>> {
    vec![
        Box::new(hubba_tasks::TasksPlugin::new(ctx)),
        Box::new(hubba_devices::DevicesPlugin::new(ctx)),
        // Box::new(hubba_weather::WeatherPlugin::new(ctx)),
    ]
}
