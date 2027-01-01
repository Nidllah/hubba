//! hubba: a personal hub app where every feature is a plugin.
//!
//! ```text
//! hubba                 open the window
//! hubba --tray          start hidden in the tray (used when starting at login)
//! hubba mcp             run the MCP server on stdin/stdout (for AI agents)
//! hubba tools           print every agent tool as JSON
//! hubba guide           print what an AI is told about using hubba
//! hubba chat            talk to hubba's own assistant (a model in Ollama on this computer)
//! hubba connect-claude  add hubba to Claude Desktop and Claude Code
//! hubba connect-ai APP  add hubba to another AI app (without APP: list them)
//! hubba disconnect-ai APP  take it out again
//! hubba uninstall       remove hubba (asks first; data is kept unless chosen)
//! hubba --data-dir DIR  use another data folder (also: HUBBA_DATA_DIR)
//! ```

// On Windows, release builds open without a black console window behind the app.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod ai_apps;
mod ai_config;
mod ai_text;
mod ai_ui;
mod ai_yaml;
mod app;
mod app_icon;
mod art;
mod assistant;
mod autostart;
mod backgrounds;
mod claude;
mod commands;
mod glass;
mod gpu;
mod guard;
mod guide;
mod history;
mod instance;
mod logo;
mod mcp;
mod motion;
mod new_plugin;
mod news;
mod pictures;
mod plugins;
mod settings;
mod shortcuts_ui;
mod sidebar;
#[cfg(target_os = "linux")]
mod start_hidden;
mod theme_preview;
mod theme_ui;
mod tray;
mod uninstall;
mod uninstall_ui;
mod updater;
mod watch;
mod web;
mod window_place;

use std::path::PathBuf;

use hubba_core::PluginContext;

const USAGE: &str = "\
hubba - your personal hub

USAGE:
    hubba [--data-dir DIR]          open the app
    hubba --tray                    start hidden in the tray (as at login)
    hubba mcp [--data-dir DIR]      run the MCP server (stdio) for AI agents
    hubba tools [--data-dir DIR]    list all agent tools as JSON
    hubba guide [--data-dir DIR]    print the guide an AI reads when it uses hubba
    hubba chat [--data-dir DIR]     talk to hubba's own assistant, which runs on this
                                    computer (needs Ollama)
    hubba connect-claude            add hubba to Claude Desktop and Claude Code
    hubba connect-ai [APP]          add hubba to another AI app (Codex, Cursor, VS Code…);
                                    without APP: list them and whether they have hubba
    hubba disconnect-ai APP         take hubba out of that app again
    hubba where                     print where your data is stored
    hubba new-plugin NAME           start your own plugin (a folder with a template)
    hubba install-plugin FILE.wasm  check a built plugin and add it to hubba
    hubba uninstall                 remove hubba from this computer (asks first)
    hubba uninstall --yes           remove it without asking; your data is kept
    hubba uninstall --yes --delete-data
                                    remove it and delete your data too

The data folder can also be set with the HUBBA_DATA_DIR environment variable.";

fn default_data_dir() -> PathBuf {
    if let Some(dir) = std::env::var_os("HUBBA_DATA_DIR") {
        return dir.into();
    }
    standard_data_dir()
}

/// The data folder when nothing else is asked for (no flag, no environment variable).
pub fn standard_data_dir() -> PathBuf {
    directories::ProjectDirs::from("", "", "hubba").map_or_else(
        || PathBuf::from("hubba-data"),
        |d| d.data_dir().to_path_buf(),
    )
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
    let _ = app::STARTED.set(std::time::Instant::now());
    #[cfg(windows)]
    if std::env::args().len() > 1 && std::env::args().nth(1).as_deref() != Some("mcp") {
        attach_parent_console();
    }
    let mut args = std::env::args().skip(1);
    let mut command: Option<String> = None;
    let mut data_dir = None;
    let mut yes = false;
    let mut delete_data = false;
    let mut in_tray = false;
    let mut operand: Option<String> = None;
    while let Some(a) = args.next() {
        match a.as_str() {
            "--data-dir" => data_dir = args.next().map(PathBuf::from),
            "-h" | "--help" | "help" => {
                println!("{USAGE}");
                return;
            }
            "--yes" | "-y" => yes = true,
            "--delete-data" => delete_data = true,
            autostart::TRAY_ARG => in_tray = true,
            "-V" | "--version" => {
                println!("hubba {}", updater::version_label());
                return;
            }
            _ if command.is_none() => command = Some(a),
            _ if operand.is_none()
                && matches!(
                    command.as_deref(),
                    Some("new-plugin" | "install-plugin" | "connect-ai" | "disconnect-ai")
                ) =>
            {
                operand = Some(a);
            }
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
            // Started by "Restart to finish update": let the old copy quit first.
            updater::wait_for_old_copy(&data_dir);
            // Already open (maybe hidden in the tray)? Then bring that window back instead.
            let listener = match instance::claim(&data_dir) {
                instance::Claim::Shown => return,
                instance::Claim::Mine(listener) => listener,
            };
            uninstall::register_windows();
            let in_tray = in_tray && autostart::first_since_login(&data_dir);
            if in_tray {
                // Started at login: the panel (and its tray) may still be on its way.
                tray::wait_for_tray(std::time::Duration::from_secs(20));
            }
            if let Err(err) = app::run(ctx.with_background_services(true), listener, in_tray) {
                eprintln!("hubba: {err}");
                std::process::exit(1);
            }
        }
        #[cfg(target_os = "linux")]
        Some("web-view") => {
            web::helper();
        }
        Some("mcp") => mcp::serve(&ctx),
        Some("tools") => {
            let tools = mcp::tool_list(&plugins::all(&ctx).0);
            println!(
                "{}",
                serde_json::to_string_pretty(&tools).unwrap_or_default()
            );
        }
        Some("guide") => print!("{}", mcp::Server::new(&ctx).guide()),
        Some("chat") => assistant::terminal::run(&data_dir),
        Some("connect-claude") => {
            let launch = match claude::Launch::current(&data_dir, &standard_data_dir()) {
                Ok(l) => l,
                Err(e) => {
                    eprintln!("hubba: {e}");
                    std::process::exit(1);
                }
            };
            let report = claude::connect_all(&launch);
            for (ok, line) in &report.lines {
                println!("{} {line}", if *ok { "ok " } else { "!! " });
            }
            println!("\nBy hand:\n  {}", launch.claude_code_command());
            if !report.ok() {
                std::process::exit(1);
            }
        }
        Some(cmd @ ("connect-ai" | "disconnect-ai")) => {
            let done = claude::Launch::current(&data_dir, &standard_data_dir())
                .and_then(|launch| ai_apps::command(cmd == "connect-ai", operand, &launch));
            match done {
                Ok(text) => println!("{text}"),
                Err(e) => {
                    eprintln!("hubba: {e}");
                    std::process::exit(1);
                }
            }
        }
        Some("where") => println!("{}", data_dir.display()),
        Some("new-plugin") => {
            let name = operand.unwrap_or_else(|| {
                eprintln!("usage: hubba new-plugin NAME");
                std::process::exit(2);
            });
            match new_plugin::scaffold(&name, &std::env::current_dir().unwrap_or_default()) {
                Ok(dir) => println!(
                    "Created {}.\nNext: cd into it, read README.md, then build and install:\n  \
                     cargo build --release --target wasm32-unknown-unknown\n  \
                     hubba install-plugin target/wasm32-unknown-unknown/release/{}.wasm",
                    dir.display(),
                    dir.file_name().unwrap_or_default().to_string_lossy()
                ),
                Err(e) => {
                    eprintln!("hubba: {e}");
                    std::process::exit(1);
                }
            }
        }
        Some("install-plugin") => {
            let file = operand.unwrap_or_else(|| {
                eprintln!("usage: hubba install-plugin FILE.wasm");
                std::process::exit(2);
            });
            match new_plugin::install(std::path::Path::new(&file), &data_dir) {
                Ok(msg) => println!("{msg}"),
                Err(e) => {
                    eprintln!("hubba: {e}");
                    std::process::exit(1);
                }
            }
        }
        Some("uninstall") if yes => {
            uninstall_ui::quit_running_window(&data_dir);
            let report = uninstall::uninstall(&data_dir, delete_data);
            for (ok, line) in &report {
                println!("{} {line}", if *ok { "ok " } else { "!! " });
            }
            if report.iter().any(|(ok, _)| !ok) {
                std::process::exit(1);
            }
        }
        Some("uninstall") => {
            if let Err(err) = uninstall_ui::run(ctx) {
                eprintln!("hubba: {err}");
                std::process::exit(1);
            }
        }
        Some(other) => {
            eprintln!("unknown command `{other}`\n\n{USAGE}");
            std::process::exit(2);
        }
    }
}
