//! The list of plugins.
//!
//! Built-in plugins are compiled into the app: create one (see AGENTS.md), add it to
//! `crates/hubba-app/Cargo.toml` and to the workspace, then add one line below. The order
//! here is the sidebar order.
//!
//! Your own plugins are `.wasm` files in the `my-plugins` folder of the data folder (see
//! `crates/hubba-wasm`). They come after the built-in ones and survive hubba updates.

use hubba_core::{Plugin, PluginContext};

pub fn all(ctx: &PluginContext) -> Vec<Box<dyn Plugin>> {
    let mut plugins: Vec<Box<dyn Plugin>> = vec![
        Box::new(hubba_tasks::TasksPlugin::new(ctx)),
        Box::new(hubba_devices::DevicesPlugin::new(ctx)),
        // Box::new(hubba_weather::WeatherPlugin::new(ctx)),
    ];
    let built_in: Vec<&str> = plugins.iter().map(|p| p.id()).collect();
    let (mine, errors) = hubba_wasm::load_all(ctx, &built_in);
    for e in errors {
        eprintln!(
            "hubba: plugin {} not started: {}",
            e.file.display(),
            e.error
        );
    }
    plugins.extend(mine.into_iter().map(|p| Box::new(p) as Box<dyn Plugin>));
    plugins
}
