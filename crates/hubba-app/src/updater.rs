//! Self-update from GitHub Releases.
//!
//! Each release (started by hand, see `release.yml`) is tagged `build-<N>` with one binary per
//! OS (see `.github/workflows/release.yml`). A build made by CI knows its own number
//! (`HUBBA_BUILD`, set at compile time). The app asks GitHub for the latest release in the
//! background; if it is newer, the sidebar shows "Update to <version>". Clicking it downloads
//! the new binary, swaps it in place of the running one and restarts.
//!
//! Builds made on your own machine (`cargo run`) have no build number and never update.

use std::sync::{Arc, Mutex};
use std::time::Duration;

pub const REPO: &str = "Nidllah/hubba";

/// This binary's build number, if it was built by CI.
pub fn current_build() -> Option<u64> {
    option_env!("HUBBA_BUILD").and_then(|s| s.parse().ok())
}

/// The version people see, `MAJOR.MINOR.PATCH`.
///
/// MAJOR.MINOR come from `version` in the root `Cargo.toml` (bump MINOR for a milestone;
/// 1.0 = KDE Connect-level features). PATCH is the release number, so every release gets
/// a new, higher version without anyone editing files. Local builds show `-dev`.
pub fn version_for(build: Option<u64>) -> String {
    let (major, minor) = (
        env!("CARGO_PKG_VERSION_MAJOR"),
        env!("CARGO_PKG_VERSION_MINOR"),
    );
    match build {
        Some(b) => format!("{major}.{minor}.{b}"),
        None => format!("{major}.{minor}.0-dev"),
    }
}

/// This binary's version, e.g. "0.1.3".
pub fn version_label() -> String {
    version_for(current_build())
}

/// Name of the release file for this OS/CPU. Must match release.yml.
pub fn asset_name() -> Option<&'static str> {
    match (std::env::consts::OS, std::env::consts::ARCH) {
        ("windows", "x86_64") => Some("hubba-windows-x64.exe"),
        ("linux", "x86_64") => Some("hubba-linux-x64"),
        ("macos", "aarch64") => Some("hubba-macos-arm64"),
        _ => None,
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum State {
    /// Not a CI build, or no binary for this OS.
    Unsupported,
    Idle,
    Checking,
    UpToDate,
    Available {
        build: u64,
        url: String,
        /// "What's new" of that version, as plain lines.
        notes: Vec<String>,
    },
    Downloading {
        build: u64,
    },
    /// New binary is in place; restart to use it.
    Installed {
        build: u64,
    },
    Failed(String),
}

/// Shared update status; work happens on background threads so the UI never waits.
#[derive(Clone)]
pub struct Updater {
    state: Arc<Mutex<State>>,
    /// "What's new" of the running version: None = not asked yet, Some(None) = fetching.
    current_notes: Arc<Mutex<Option<Option<Vec<String>>>>>,
    ctx: egui::Context,
}

use eframe::egui;

impl Updater {
    pub fn new(ctx: egui::Context) -> Self {
        let state = if current_build().is_some() && asset_name().is_some() {
            State::Idle
        } else {
            State::Unsupported
        };
        Self {
            state: Arc::new(Mutex::new(state)),
            current_notes: Arc::new(Mutex::new(None)),
            ctx,
        }
    }

    pub fn state(&self) -> State {
        self.state.lock().map(|s| s.clone()).unwrap_or(State::Idle)
    }

    fn set(&self, s: State) {
        if let Ok(mut g) = self.state.lock() {
            *g = s;
        }
        self.ctx.request_repaint();
    }

    /// Ask GitHub if there is a newer build. Returns immediately.
    pub fn check(&self) {
        if matches!(
            self.state(),
            State::Unsupported
                | State::Checking
                | State::Downloading { .. }
                | State::Installed { .. }
        ) {
            return;
        }
        self.set(State::Checking);
        let me = self.clone();
        std::thread::spawn(move || {
            let result = latest_release();
            me.set(match result {
                Ok(Some((build, url, notes))) if Some(build) > current_build() => {
                    State::Available { build, url, notes }
                }
                Ok(_) => State::UpToDate,
                Err(e) => State::Failed(e),
            });
        });
    }

    /// Download and install the available update. Returns immediately.
    pub fn install(&self) {
        let State::Available { build, url, .. } = self.state() else {
            return;
        };
        self.set(State::Downloading { build });
        let me = self.clone();
        std::thread::spawn(move || {
            me.set(match download_and_replace(&url) {
                Ok(()) => State::Installed { build },
                Err(e) => State::Failed(e),
            });
        });
    }
}

impl Updater {
    /// "What's new" for the version that is running. Starts a background fetch the first
    /// time it is called and returns `None` until it has arrived.
    pub fn current_notes(&self) -> Option<Vec<String>> {
        let build = current_build()?;
        let mut guard = self.current_notes.lock().ok()?;
        if let Some(n) = guard.as_ref() {
            return n.clone();
        }
        *guard = Some(None); // fetching; don't start twice
        drop(guard);
        let me = self.clone();
        std::thread::spawn(move || {
            let notes = get_release(&format!("tags/build-{build}"))
                .ok()
                .flatten()
                .map(|v| notes_lines(v["body"].as_str().unwrap_or_default()))
                .unwrap_or_default();
            if let Ok(mut g) = me.current_notes.lock() {
                *g = Some(Some(notes));
            }
            me.ctx.request_repaint();
        });
        None
    }
}

/// Turn release notes (Markdown) into plain lines for the Settings page:
/// bullets become "• …", headings, links to the PR and Markdown marks are dropped.
pub fn notes_lines(body: &str) -> Vec<String> {
    body.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#') && !l.starts_with("Details:"))
        .map(|l| {
            // Older releases only say "Automatic build of <commit>: <title>".
            let l = match l.strip_prefix("Automatic build of ") {
                Some(rest) => rest.split_once(": ").map_or(rest, |(_, t)| t),
                None => l,
            };
            let l = l.replace("**", "").replace('`', "");
            match l.strip_prefix("- ").or_else(|| l.strip_prefix("* ")) {
                Some(rest) => format!("• {rest}"),
                None => l,
            }
        })
        .collect()
}

fn agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(120)))
        // Trust the same certificates as the OS (works behind company proxies too).
        .tls_config(
            ureq::tls::TlsConfig::builder()
                .root_certs(ureq::tls::RootCerts::PlatformVerifier)
                .build(),
        )
        .build()
        .into()
}

/// A release from the GitHub API (`latest` or `tags/<tag>`), `None` if there is none.
fn get_release(which: &str) -> Result<Option<serde_json::Value>, String> {
    let url = format!("https://api.github.com/repos/{REPO}/releases/{which}");
    let body = with_retries(|| {
        agent()
            .get(&url)
            .header("User-Agent", "hubba-updater")
            .header("Accept", "application/vnd.github+json")
            .call()?
            .body_mut()
            .read_to_string()
    });
    let body = match body {
        Ok(b) => b,
        Err(ureq::Error::StatusCode(404)) => return Ok(None),
        Err(e) => return Err(friendly("Could not reach GitHub", &e)),
    };
    serde_json::from_str(&body)
        .map(Some)
        .map_err(|e| e.to_string())
}

/// Run a network request, trying again (after 1 s, then 3 s) when the connection
/// drops or times out. Wifi hiccups and half-closed connections are common, so one
/// failed try should not show an error. HTTP errors like 404 are not retried.
fn with_retries<T>(mut f: impl FnMut() -> Result<T, ureq::Error>) -> Result<T, ureq::Error> {
    let waits = [1, 3];
    let mut attempt = 0;
    loop {
        match f() {
            Err(e) if is_transient(&e) && attempt < waits.len() => {
                std::thread::sleep(Duration::from_secs(waits[attempt]));
                attempt += 1;
            }
            r => return r,
        }
    }
}

fn is_transient(e: &ureq::Error) -> bool {
    match e {
        ureq::Error::StatusCode(code) => *code >= 500 || *code == 429,
        ureq::Error::Io(_)
        | ureq::Error::Timeout(_)
        | ureq::Error::ConnectionFailed
        | ureq::Error::HostNotFound
        | ureq::Error::Protocol(_)
        | ureq::Error::Tls(_)
        | ureq::Error::Rustls(_) => true,
        _ => false,
    }
}

/// An error message a person can act on, with the technical reason after it.
fn friendly(what: &str, e: &ureq::Error) -> String {
    format!("{what}. Check your internet connection and press Check again. ({e})")
}

/// (build number, download url, notes) of the newest release with a binary for this OS.
fn latest_release() -> Result<Option<(u64, String, Vec<String>)>, String> {
    let Some(v) = get_release("latest")? else {
        return Ok(None);
    };
    let Some(build) = v["tag_name"]
        .as_str()
        .and_then(|t| t.strip_prefix("build-"))
        .and_then(|n| n.parse::<u64>().ok())
    else {
        return Ok(None);
    };
    let want = asset_name().unwrap_or_default();
    let url = v["assets"].as_array().and_then(|a| {
        a.iter()
            .find(|x| x["name"] == want)
            .and_then(|x| x["browser_download_url"].as_str())
            .map(str::to_owned)
    });
    let notes = notes_lines(v["body"].as_str().unwrap_or_default());
    Ok(url.map(|u| (build, u, notes)))
}

fn download_and_replace(url: &str) -> Result<(), String> {
    let bytes = with_retries(|| {
        agent()
            .get(url)
            .header("User-Agent", "hubba-updater")
            .call()?
            .body_mut()
            .with_config()
            .limit(300 * 1024 * 1024)
            .read_to_vec()
    })
    .map_err(|e| friendly("The download failed", &e))?;
    if bytes.len() < 1024 * 1024 {
        return Err("downloaded file is too small, not installing it".into());
    }
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let tmp = exe.with_extension("update.tmp");
    std::fs::write(&tmp, &bytes).map_err(|e| format!("could not save update: {e}"))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o755));
    }
    let r = self_replace::self_replace(&tmp).map_err(|e| format!("could not install update: {e}"));
    let _ = std::fs::remove_file(&tmp);
    r
}

/// Start the (new) binary again and quit this one.
pub fn restart() {
    if let Ok(exe) = std::env::current_exe() {
        let args: Vec<String> = std::env::args().skip(1).collect();
        if std::process::Command::new(exe).args(args).spawn().is_ok() {
            std::process::exit(0);
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    #[ignore = "needs internet"]
    fn ask_github() {
        println!("{:?}", super::latest_release());
    }
}

#[cfg(test)]
mod version_tests {
    #[test]
    fn release_notes_become_plain_lines() {
        let body = "## What's new\n\n- **Linux** now starts on `Mint`\n- Second\n\nDetails: #2\n";
        assert_eq!(
            super::notes_lines(body),
            vec!["• Linux now starts on Mint", "• Second"]
        );
        assert_eq!(
            super::notes_lines("Automatic build of abc123: Fix Linux (#2)"),
            vec!["Fix Linux (#2)"]
        );
    }

    #[test]
    fn versions() {
        let major = env!("CARGO_PKG_VERSION_MAJOR");
        let minor = env!("CARGO_PKG_VERSION_MINOR");
        assert_eq!(super::version_for(Some(7)), format!("{major}.{minor}.7"));
        assert!(super::version_for(None).ends_with("-dev"));
    }
}
