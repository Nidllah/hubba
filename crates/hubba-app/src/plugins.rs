//! The list of plugins.
//!
//! Built-in plugins are compiled into the app: create one (see AGENTS.md), add it to
//! `crates/hubba-app/Cargo.toml` and to the workspace, then add one line to [`built_in`].
//! The order there is the sidebar order.
//!
//! Your own plugins are `.wasm` files in the `my-plugins` folder of the data folder (see
//! `crates/hubba-wasm`). They come after the built-in ones, survive hubba updates, and are
//! loaded again as soon as a file there changes (no restart needed).

use hubba_core::{Plugin, PluginContext};
use hubba_wasm::manage::About;
pub use hubba_wasm::LoadError;

fn built_in(ctx: &PluginContext) -> Vec<Box<dyn Plugin>> {
    vec![
        Box::new(hubba_tasks::TasksPlugin::new(ctx)),
        Box::new(hubba_devices::DevicesPlugin::new(ctx)),
        // Box::new(hubba_weather::WeatherPlugin::new(ctx)),
    ]
}

/// The state of the user's own plugins, as last loaded.
#[derive(Debug)]
pub struct Own {
    /// How many plugins at the start of the list are built in (the rest are own).
    pub built_in: usize,
    /// Fingerprint of the plugin files ([`hubba_wasm::stamp`]).
    stamp: u64,
    /// Files that could not be started, and why.
    pub errors: Vec<LoadError>,
    /// The own plugins, in the order of the list, for Settings.
    pub about: Vec<About>,
}

/// Every plugin: built-in ones, then the user's own.
pub fn all(ctx: &PluginContext) -> (Vec<Box<dyn Plugin>>, Own) {
    let mut plugins = built_in(ctx);
    let mut own = Own {
        built_in: plugins.len(),
        stamp: hubba_wasm::stamp(ctx.data_dir()),
        errors: Vec::new(),
        about: Vec::new(),
    };
    load_own(ctx, &mut plugins, &mut own);
    (plugins, own)
}

fn load_own(ctx: &PluginContext, plugins: &mut Vec<Box<dyn Plugin>>, own: &mut Own) {
    let taken: Vec<&str> = plugins[..own.built_in].iter().map(|p| p.id()).collect();
    let (mine, errors) = hubba_wasm::load_all(ctx, &taken);
    for e in &errors {
        eprintln!(
            "hubba: plugin {} not started: {}",
            e.file.display(),
            e.error
        );
    }
    own.errors = errors;
    own.about = mine.iter().map(hubba_wasm::WasmPlugin::about).collect();
    plugins.extend(mine.into_iter().map(|p| Box::new(p) as Box<dyn Plugin>));
}

/// Load the own plugins again if a file in `my-plugins` was added, changed or removed.
/// Returns `true` if it did (the list after `own.built_in` is then new).
pub fn reload_if_changed(
    ctx: &PluginContext,
    plugins: &mut Vec<Box<dyn Plugin>>,
    own: &mut Own,
) -> bool {
    let stamp = hubba_wasm::stamp(ctx.data_dir());
    if stamp == own.stamp {
        return false;
    }
    own.stamp = stamp;
    plugins.truncate(own.built_in);
    load_own(ctx, plugins, own);
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    const TESTKIT: &[u8] = include_bytes!("../../hubba-wasm/tests/fixtures/testkit-api1.wasm");

    #[test]
    fn own_plugins_come_and_go_without_a_restart() {
        let dir = std::env::temp_dir().join(format!("hubba-own-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let ctx = PluginContext::new(&dir);
        let (mut plugins, mut own) = all(&ctx);
        assert_eq!(plugins.len(), own.built_in);
        assert!(!reload_if_changed(&ctx, &mut plugins, &mut own));

        let folder = hubba_wasm::folder(&dir);
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("testkit.wasm"), TESTKIT).unwrap();
        assert!(reload_if_changed(&ctx, &mut plugins, &mut own));
        assert_eq!(plugins.last().unwrap().id(), "testkit");

        std::fs::write(folder.join("broken.wasm"), b"nope").unwrap();
        assert!(reload_if_changed(&ctx, &mut plugins, &mut own));
        assert_eq!(own.errors.len(), 1);
        assert_eq!(plugins.len(), own.built_in + 1);

        std::fs::remove_file(folder.join("testkit.wasm")).unwrap();
        assert!(reload_if_changed(&ctx, &mut plugins, &mut own));
        assert_eq!(plugins.len(), own.built_in);
    }
}
