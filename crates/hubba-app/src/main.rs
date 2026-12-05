//! hubba: a personal hub app where every feature is a plugin.
//!
//! ```text
//! hubba                 open the window
//! hubba mcp             run the MCP server on stdin/stdout (for AI agents)
//! hubba tools           print every agent tool as JSON
//! hubba --data-dir DIR  use another data folder (also: HUBBA_DATA_DIR)
//! ```

// On Windows, release builds open without a black console window behind the app.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod app;
mod guard;
mod instance;
mod mcp;
mod plugins;
mod settings;
mod tray;
mod updater;

use std::path::PathBuf;

use hubba_core::PluginContext;

const USAGE: &str = "\
hubba - your personal hub

USAGE:
    hubba [--data-dir DIR]          open the app
    hubba mcp [--data-dir DIR]      run the MCP server (stdio) for AI agents
    hubba tools [--data-dir DIR]    list all agent tools as JSON
    hubba where                     print where your data is stored

The data folder can also be set with the HUBBA_DATA_DIR environment variable.";

fn default_data_dir() -> PathBuf {
    if let Some(dir) = std::env::var_os("HUBBA_DATA_DIR") {
        return dir.into();
    }
    directories::ProjectDirs::from("", "", "hubba")
        .map(|d| d.data_dir().to_path_buf())
        .unwrap_or_else(|| PathBuf::from("hubba-data"))
}

/// With `windows_subsystem = "windows"` there is no console, so `hubba tools` typed in a
/// terminal would print nothing. Re-attach to the terminal it was started from, if any.
/// Not for `hubba mcp`: agents talk to it over pipes, which must stay untouched.
#[cfg(windows)]
fn attach_parent_console() {
    #[link(name = "kernel32")]
    extern "system" {
        fn AttachConsole(process_id: u32) -> i32;
    }
    const ATTACH_PARENT_PROCESS: u32 = u32::MAX;
    // SAFETY: plain Win32 call with a constant argument; failure is harmless.
    unsafe {
        AttachConsole(ATTACH_PARENT_PROCESS);
    }
}

fn main() {
    #[cfg(windows)]
    if std::env::args().len() > 1 && std::env::args().nth(1).as_deref() != Some("mcp") {
        attach_parent_console();
    }
    let mut args = std::env::args().skip(1);
    let mut command: Option<String> = None;
    let mut data_dir = None;
    while let Some(a) = args.next() {
        match a.as_str() {
            "--data-dir" => data_dir = args.next().map(PathBuf::from),
            "-h" | "--help" | "help" => {
                println!("{USAGE}");
                return;
            }
            "-V" | "--version" => {
                println!("hubba {}", updater::version_label());
                return;
            }
            _ if command.is_none() => command = Some(a),
            _ => {
                eprintln!("unexpected argument `{a}`\n\n{USAGE}");
                std::process::exit(2);
            }
        }
    }
    let data_dir = data_dir.unwrap_or_else(default_data_dir);
    let ctx = PluginContext::new(&data_dir);

    match command.as_deref() {
        None | Some("gui") => {
            // Already open (maybe hidden in the tray)? Then bring that window back instead.
            let listener = match instance::claim(&data_dir) {
                instance::Claim::Shown => return,
                instance::Claim::Mine(listener) => listener,
            };
            if let Err(err) = app::run(ctx.with_background_services(true), listener) {
                eprintln!("hubba: {err}");
                std::process::exit(1);
            }
        }
        Some("mcp") => mcp::serve(&ctx),
        Some("tools") => {
            let tools = mcp::tool_list(&plugins::all(&ctx));
            println!(
                "{}",
                serde_json::to_string_pretty(&tools).unwrap_or_default()
            );
        }
        Some("where") => println!("{}", data_dir.display()),
        Some(other) => {
            eprintln!("unknown command `{other}`\n\n{USAGE}");
            std::process::exit(2);
        }
    }
}
