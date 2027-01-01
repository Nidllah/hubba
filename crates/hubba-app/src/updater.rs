//! Self-update from GitHub Releases.
//!
//! Each release (started by hand, see `release.yml`) is tagged `build-<N>` with one binary per
//! OS (see `.github/workflows/release.yml`; the macOS one is added later by `macos.yml`). A build made by CI knows its own number
//! (`HUBBA_BUILD`, set at compile time). The app asks GitHub for the latest release in the
//! background; if it is newer, the sidebar shows "Update to <version>". Clicking it downloads
//! the new binary, swaps it in place of the running one and restarts.
//!
//! Before the swap, the downloaded file must have the checksum (sha256) GitHub gives for that
//! release file. If it differs, the file is thrown away; if GitHub gives none, nothing is
//! downloaded and the person gets a link instead. Either way the working version stays.
//! GitHub works the checksum out by itself when a file is uploaded.
//!
//! Builds made on your own machine (`cargo run`) have no build number and never update.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use hubba_wasm::github;

pub const REPO: &str = "Nidllah/hubba";

/// hubba's page on GitHub (code, releases, changes).
pub fn repo_url() -> String {
    format!("https://github.com/{REPO}")
}

/// The GitHub release page of one build, with its full notes.
pub fn release_url(build: u64) -> String {
    format!("{}/releases/tag/build-{build}", repo_url())
}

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
        file: ReleaseFile,
        /// "What's new" of that version, as plain lines.
        notes: Vec<Note>,
    },
    Downloading {
        build: u64,
        /// Bytes so far and in all (0 while not known yet).
        done: u64,
        total: u64,
    },
    /// New binary is in place; restart to use it.
    Installed {
        build: u64,
    },
    /// The update could not be checked against GitHub's checksum, so it was not installed.
    Refused {
        build: u64,
        why: Refusal,
    },
    Failed(String),
}

/// A file in a release, as GitHub describes it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReleaseFile {
    url: String,
    /// GitHub's checksum of it, `None` if it gave none.
    sha256: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// The downloaded file is not the one GitHub has.
    WrongFile,
    /// GitHub gave no checksum to compare with.
    NoChecksum,
}

impl Refusal {
    pub fn text(self) -> &'static str {
        match self {
            Self::WrongFile => {
                "The downloaded file was not the same as the one on GitHub, so hubba threw it \
                 away. You still have the version that works. Press Check for updates to try again."
            }
            Self::NoChecksum => {
                "GitHub has no checksum for this file, so hubba can't tell if the download is \
                 right and did not install it. You still have the version that works."
            }
        }
    }
}

/// Why an update was not installed.
#[derive(Debug, PartialEq)]
enum Stopped {
    Refused(Refusal),
    Failed(String),
}

impl From<String> for Stopped {
    fn from(e: String) -> Self {
        Self::Failed(e)
    }
}

/// Release notes fetched in the background. `None`: not asked for yet.
type Notes = Arc<Mutex<Option<CurrentNotes>>>;

/// Shared update status; work happens on background threads so the UI never waits.
#[derive(Clone)]
pub struct Updater {
    state: Arc<Mutex<State>>,
    /// "What's new" of the running version. `None`: not asked for yet.
    current_notes: Notes,
    /// The same for every version after the one used before ([`Updater::notes_since`]).
    notes_since: Notes,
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
            current_notes: Notes::default(),
            notes_since: Notes::default(),
            ctx,
        }
    }

    pub fn state(&self) -> State {
        self.state.lock().map_or(State::Idle, |s| s.clone())
    }

    /// Show an error in place of the update button (e.g. the restart failed).
    pub fn fail(&self, message: String) {
        self.set(State::Failed(message));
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
        if let Ok(mut n) = self.current_notes.lock() {
            // There may be internet by now.
            n.take_if(|n| *n == CurrentNotes::Failed);
        }
        let me = self.clone();
        std::thread::spawn(move || {
            let result = latest_release();
            me.set(match result {
                Ok(Some((build, file, notes))) if Some(build) > current_build() => {
                    State::Available { build, file, notes }
                }
                Ok(_) => State::UpToDate,
                Err(e) => State::Failed(e),
            });
        });
    }

    /// Download and install the available update. Returns immediately.
    pub fn install(&self) {
        let State::Available { build, file, .. } = self.state() else {
            return;
        };
        self.set(State::Downloading {
            build,
            done: 0,
            total: 0,
        });
        let me = self.clone();
        std::thread::spawn(move || {
            let mut last = std::time::Instant::now();
            let me2 = me.clone();
            let progress = move |done: u64, total: u64| {
                // A few updates a second are plenty for the progress text.
                if last.elapsed() >= Duration::from_millis(250) || done == total {
                    last = std::time::Instant::now();
                    me2.set(State::Downloading { build, done, total });
                }
            };
            me.set(match download_and_replace(&file, progress) {
                Ok(()) => State::Installed { build },
                Err(Stopped::Refused(why)) => State::Refused { build, why },
                Err(Stopped::Failed(e)) => State::Failed(e),
            });
        });
    }
}

impl Updater {
    /// "What's new" for the version that is running. Starts a background fetch the first
    /// time it is called. `None`: a local build, which has none.
    pub fn current_notes(&self) -> Option<CurrentNotes> {
        let build = current_build()?;
        self.fetch_notes(&self.current_notes, move || {
            let release = get_release(&format!("tags/build-{build}"))?;
            Ok(release.map_or_default(|v| notes_lines(v["body"].as_str().unwrap_or_default())))
        })
    }

    /// The same for every version after build `seen`, up to the running one, as one list.
    pub fn notes_since(&self, seen: u64) -> Option<CurrentNotes> {
        let build = current_build()?;
        self.fetch_notes(&self.notes_since, move || {
            // The phone app's releases are in the same list.
            let releases = get_json("releases?per_page=50")?.unwrap_or_default();
            Ok(notes_between(&releases, seen, build))
        })
    }

    fn fetch_notes(
        &self,
        kept: &Notes,
        fetch: impl FnOnce() -> Result<Vec<Note>, String> + Send + 'static,
    ) -> Option<CurrentNotes> {
        let mut guard = kept.lock().ok()?;
        if let Some(n) = guard.as_ref() {
            return Some(n.clone());
        }
        *guard = Some(CurrentNotes::Loading); // don't start twice
        drop(guard);
        let (kept, ctx) = (kept.clone(), self.ctx.clone());
        std::thread::spawn(move || {
            let notes = fetch().map_or(CurrentNotes::Failed, CurrentNotes::Here);
            if let Ok(mut g) = kept.lock() {
                *g = Some(notes);
            }
            ctx.request_repaint();
        });
        Some(CurrentNotes::Loading)
    }
}

/// How it goes with fetching the notes of the running version.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CurrentNotes {
    Loading,
    /// Empty if that version has none.
    Here(Vec<Note>),
    /// GitHub could not be reached.
    Failed,
}

/// One line of "What's new" in Settings.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Note {
    /// A group heading: "Features", "Improvements", "Bug fixes".
    Group(String),
    /// One change: its bold title (may be empty) and the short sentence after it.
    Item { title: String, text: String },
}

/// Turn release notes (Markdown) into the short form for the Settings page: group
/// headings ("### Bug fixes") and each top-level bullet's bold title + short sentence.
/// Indented lines (the details sub-bullets) are only for GitHub and are left out, and so
/// are other headings, links to the PR and Markdown marks.
pub fn notes_lines(body: &str) -> Vec<Note> {
    body.lines()
        .filter(|l| !l.starts_with([' ', '\t']))
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with("Details:"))
        .filter_map(|l| {
            if let Some(group) = l.strip_prefix("### ") {
                return Some(Note::Group(group.trim().to_owned()));
            }
            if l.starts_with('#') {
                return None;
            }
            // Older releases only say "Automatic build of <commit>: <title>".
            let l = match l.strip_prefix("Automatic build of ") {
                Some(rest) => rest.split_once(": ").map_or(rest, |(_, t)| t),
                None => l,
            };
            let l = l.replace('`', "");
            let l = l
                .strip_prefix("- ")
                .or_else(|| l.strip_prefix("* "))
                .unwrap_or(&l);
            let (title, text) = l
                .strip_prefix("**")
                .and_then(|rest| rest.split_once("**"))
                .unwrap_or(("", l));
            Some(Note::Item {
                title: title.trim().to_owned(),
                text: text.replace("**", "").trim().to_owned(),
            })
        })
        .collect()
}

/// The news of every build after `seen`, up to `build`, as if it were one version: each
/// group once, the newest first in it. `releases` is GitHub's list, newest first.
fn notes_between(releases: &serde_json::Value, seen: u64, build: u64) -> Vec<Note> {
    let mut groups = ["Features", "Improvements", "Bug fixes"]
        .map(|g| (g.to_owned(), Vec::new()))
        .to_vec();
    for release in releases.as_array().into_iter().flatten() {
        if !build_of(release).is_some_and(|b| b > seen && b <= build) {
            continue;
        }
        // Without a heading, as the oldest ones: among the improvements.
        let mut group = 1;
        for note in notes_lines(release["body"].as_str().unwrap_or_default()) {
            match note {
                Note::Group(name) => {
                    let known = groups.iter().position(|(g, _)| *g == name);
                    group = known.unwrap_or_else(|| {
                        groups.push((name, Vec::new()));
                        groups.len() - 1
                    });
                }
                item @ Note::Item { .. } => groups[group].1.push(item),
            }
        }
    }
    (groups.into_iter())
        .filter(|(_, items)| !items.is_empty())
        .flat_map(|(name, items)| std::iter::once(Note::Group(name)).chain(items))
        .collect()
}

/// For small API calls: the whole request must be done within a minute.
fn agent() -> ureq::Agent {
    agent_with(ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(60))))
}

/// For the download: no limit on the total time (a slow connection can take many
/// minutes for the binary), only on getting connected and on the line going silent.
fn download_agent() -> ureq::Agent {
    agent_with(
        ureq::Agent::config_builder()
            .timeout_connect(Some(Duration::from_secs(20)))
            .timeout_recv_response(Some(Duration::from_secs(30)))
            .timeout_per_read(Some(Duration::from_secs(60))),
    )
}

fn agent_with(builder: ureq::config::ConfigBuilder<ureq::typestate::AgentScope>) -> ureq::Agent {
    builder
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
    get_json(&format!("releases/{which}"))
}

/// Ask GitHub about hubba's repository. `None`: there is no such thing.
fn get_json(path: &str) -> Result<Option<serde_json::Value>, String> {
    let url = format!("https://api.github.com/repos/{REPO}/{path}");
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

/// The file called `name` in a release. The macOS file is added later than
/// the others (see `macos.yml`): until it is there this is `None`, and hubba on a Mac says
/// "up to date" and keeps the version it has.
fn file_for(release: &serde_json::Value, name: &str) -> Option<ReleaseFile> {
    let file = release["assets"]
        .as_array()?
        .iter()
        .find(|x| x["name"] == name)?;
    Some(ReleaseFile {
        url: file["browser_download_url"].as_str()?.to_owned(),
        sha256: github::checksum(file),
    })
}

/// The build a release is of. `None`: it is the phone app's.
fn build_of(release: &serde_json::Value) -> Option<u64> {
    let tag = release["tag_name"].as_str()?;
    tag.strip_prefix("build-")?.parse().ok()
}

/// (build number, file, notes) of the newest release with a binary for this OS.
fn latest_release() -> Result<Option<(u64, ReleaseFile, Vec<Note>)>, String> {
    let Some(v) = get_release("latest")? else {
        return Ok(None);
    };
    let Some(build) = build_of(&v) else {
        return Ok(None);
    };
    let file = file_for(&v, asset_name().unwrap_or_default());
    let notes = notes_lines(v["body"].as_str().unwrap_or_default());
    Ok(file.map(|f| (build, f, notes)))
}

/// "42%" (or "3.1 MB" while the size isn't known yet) for the progress text.
pub fn percent(done: u64, total: u64) -> String {
    match (done * 100).checked_div(total) {
        Some(p) => format!("{}%", p.min(100)),
        None => format!("{:.1} MB", done as f64 / 1_048_576.0),
    }
}

/// Largest binary we accept.
const MAX_DOWNLOAD: u64 = 300 * 1024 * 1024;

fn download_and_replace(file: &ReleaseFile, progress: impl FnMut(u64, u64)) -> Result<(), Stopped> {
    let exe = hubba_core::exe::path().map_err(|e| e.to_string())?;
    let tmp = exe.with_extension("update.tmp");
    download_checked(file, &tmp, progress)?;
    let r = put_in_place(&tmp, &exe).map_err(|e| format!("could not install update: {e}"));
    let _ = std::fs::remove_file(&tmp);
    Ok(r?)
}

/// Let the downloaded `new` take the place of the running program.
#[cfg(unix)]
fn put_in_place(new: &std::path::Path, exe: &std::path::Path) -> std::io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(new, std::fs::Permissions::from_mode(0o755))?;
    // What a link leads to, not the link.
    std::fs::rename(new, std::fs::canonicalize(exe)?)
}

#[cfg(not(unix))]
fn put_in_place(new: &std::path::Path, exe: &std::path::Path) -> std::io::Result<()> {
    self_replace::self_replace(new)?;
    // It copies the file: the copy too must be on the disk if the power is cut.
    let _ = std::fs::File::options()
        .write(true)
        .open(exe)
        .and_then(|f| f.sync_all());
    Ok(())
}

/// Download `file` into `path` and make sure it is the file GitHub has. Unless it is, nothing
/// is left at `path`.
fn download_checked(
    file: &ReleaseFile,
    path: &std::path::Path,
    progress: impl FnMut(u64, u64),
) -> Result<(), Stopped> {
    let Some(expected) = &file.sha256 else {
        return Err(Stopped::Refused(Refusal::NoChecksum));
    };
    let check = || {
        let size = download_to(&file.url, path, progress)?;
        // Read back from the disk: what is there now is what gets installed.
        let sha256 = github::sha256_file(path)
            .map_err(|e| format!("could not read the downloaded update: {e}"))?;
        if sha256 != *expected {
            return Err(Stopped::Refused(Refusal::WrongFile));
        }
        if size < 1024 * 1024 {
            return Err("downloaded file is too small, not installing it"
                .to_owned()
                .into());
        }
        Ok(())
    };
    check().inspect_err(|_| {
        let _ = std::fs::remove_file(path);
    })
}

/// Download `url` into `path`, reporting (bytes so far, total). When the connection
/// drops it tries again a few times and continues where it stopped (HTTP Range), so a
/// shaky connection still gets there. Returns the size of the file.
fn download_to(
    url: &str,
    path: &std::path::Path,
    mut progress: impl FnMut(u64, u64),
) -> Result<u64, String> {
    use std::io::{Read, Seek, Write};
    let agent = download_agent();
    let mut file =
        std::fs::File::create(path).map_err(|e| format!("could not save update: {e}"))?;
    let mut done: u64 = 0;
    let mut total: u64 = 0;
    let mut failures = 0;
    let mut buf = vec![0u8; 64 * 1024];
    loop {
        let mut req = agent.get(url).header("User-Agent", "hubba-updater");
        if done > 0 {
            req = req.header("Range", &format!("bytes={done}-"));
        }
        let result = req.call().and_then(|mut resp| {
            let len = resp.body().content_length();
            if done > 0 && resp.status() != 206 {
                // The server sent the whole file again: start over.
                done = 0;
                file.set_len(0).map_err(ureq::Error::Io)?;
                file.rewind().map_err(ureq::Error::Io)?;
            }
            if let Some(len) = len {
                total = done + len;
            }
            if total > MAX_DOWNLOAD {
                return Err(ureq::Error::BodyExceedsLimit(MAX_DOWNLOAD));
            }
            let mut reader = resp.body_mut().as_reader();
            loop {
                let n = reader.read(&mut buf).map_err(ureq::Error::Io)?;
                if n == 0 {
                    return Ok(());
                }
                file.write_all(&buf[..n]).map_err(ureq::Error::Io)?;
                done += n as u64;
                if done > MAX_DOWNLOAD {
                    return Err(ureq::Error::BodyExceedsLimit(MAX_DOWNLOAD));
                }
                progress(done, total);
            }
        });
        match result {
            Ok(()) if total == 0 || done == total => break,
            // Ended early without an error: continue from where it stopped.
            Ok(()) => failures += 1,
            Err(e) if is_transient(&e) && failures < 5 => failures += 1,
            Err(e) => return Err(friendly("The download failed", &e)),
        }
        if failures > 5 {
            return Err(
                "The download kept stopping. Check your internet connection and try again.".into(),
            );
        }
        std::thread::sleep(Duration::from_secs(2));
    }
    // On the disk before it takes hubba's place: a power cut right after the update would
    // leave a hubba that doesn't start.
    file.sync_all()
        .map_err(|e| format!("could not save update: {e}"))?;
    progress(done, done);
    Ok(done)
}

/// Set for the new copy started by [`restart`]: it waits for this copy to quit before it
/// opens its window, instead of finding this window still running and just showing it.
pub const RESTART_ENV: &str = "HUBBA_RESTARTED";

/// What this copy was started with, except the wish to start in the tray: the person just
/// pressed a button in the window, so the new copy's window shall show (T-223).
fn restart_args(args: impl Iterator<Item = String>) -> Vec<String> {
    args.filter(|a| a != crate::autostart::TRAY_ARG).collect()
}

/// Start the (new) binary again and quit this one. Returns an error (and keeps running)
/// if the new copy could not be started.
pub fn restart() -> Result<(), String> {
    let exe = hubba_core::exe::path().map_err(|e| format!("Could not restart hubba: {e}"))?;
    let args = restart_args(std::env::args().skip(1));
    std::process::Command::new(&exe)
        .args(args)
        .env(RESTART_ENV, "1")
        .spawn()
        .map_err(|e| {
            format!(
                "Could not restart hubba ({}): {e}. Close hubba and open it again to finish the update.",
                exe.display()
            )
        })?;
    std::process::exit(0);
}

/// In the copy started by [`restart`]: wait (at most 10 s) until the old copy has quit.
pub fn wait_for_old_copy(data_dir: &std::path::Path) {
    if std::env::var_os(RESTART_ENV).is_none() {
        return;
    }
    // Don't pass it on to anything this copy starts.
    // SAFETY: called at startup, before any other thread exists.
    unsafe { std::env::remove_var(RESTART_ENV) };
    let until = std::time::Instant::now() + Duration::from_secs(10);
    while hubba_core::window::is_open(data_dir) && std::time::Instant::now() < until {
        std::thread::sleep(Duration::from_millis(100));
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_news_of_several_versions_are_one_list() {
        let release = |tag: &str, body: &str| serde_json::json!({"tag_name": tag, "body": body});
        let releases = serde_json::json!([
            release("build-9", "### Features\n- **Too new.** x"),
            release("build-8", "### Bug fixes\n- **Fix 8.** x"),
            release("android-0.5.1", "### Features\n- **Phone.** x"),
            release(
                "build-7",
                "### Features\n- **New 7.** x\n\n### Bug fixes\n- **Fix 7.** x"
            ),
            release("build-6", "### Features\n- **Seen.** x"),
        ]);
        let list = super::notes_between(&releases, 6, 8);
        let list: Vec<&str> = (list.iter())
            .map(|n| match n {
                super::Note::Group(g) => g.as_str(),
                super::Note::Item { title, .. } => title.as_str(),
            })
            .collect();
        assert_eq!(
            list,
            ["Features", "New 7.", "Bug fixes", "Fix 8.", "Fix 7."]
        );
    }

    #[test]
    fn a_restart_shows_the_window_also_when_hubba_started_in_the_tray() {
        let args = ["--tray", "--data-dir", "/tmp/x"].map(String::from);
        assert_eq!(
            super::restart_args(args.into_iter()),
            ["--data-dir", "/tmp/x"]
        );
    }

    /// A release starts with only the Windows and Linux files: they update at once, a Mac
    /// sees no update (and no error) until its file has been added.
    #[test]
    fn release_without_the_macos_file() {
        let file = |name: &str| serde_json::json!({"name": name, "browser_download_url": format!("https://x/{name}")});
        let mut release = serde_json::json!({
            "tag_name": "build-9",
            "assets": [file("hubba-linux-x64"), file("hubba-windows-x64.exe")],
        });
        let url = |r: &serde_json::Value, name| super::file_for(r, name).map(|f| f.url);
        assert_eq!(
            url(&release, "hubba-linux-x64").unwrap(),
            "https://x/hubba-linux-x64"
        );
        assert_eq!(
            url(&release, "hubba-windows-x64.exe").unwrap(),
            "https://x/hubba-windows-x64.exe"
        );
        assert_eq!(url(&release, "hubba-macos-arm64"), None);
        release["assets"]
            .as_array_mut()
            .unwrap()
            .push(file("hubba-macos-arm64"));
        assert_eq!(
            url(&release, "hubba-macos-arm64").unwrap(),
            "https://x/hubba-macos-arm64"
        );
    }

    #[test]
    fn percent_text() {
        assert_eq!(super::percent(50, 200), "25%");
        assert_eq!(super::percent(1_048_576, 0), "1.0 MB");
    }

    /// A local server with one file that cuts every connection after 1 MB. Returns the
    /// file's address and an unused path to download it to.
    fn serve(data: &[u8]) -> (String, std::path::PathBuf) {
        use std::io::{BufRead, BufReader, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let served = data.to_vec();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let mut stream = stream.unwrap();
                let mut start = 0usize;
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                loop {
                    let mut line = String::new();
                    if reader.read_line(&mut line).unwrap_or(0) == 0 || line == "\r\n" {
                        break;
                    }
                    if let Some(r) = line.to_ascii_lowercase().strip_prefix("range: bytes=") {
                        start = r.trim().trim_end_matches('-').parse().unwrap();
                    }
                }
                let rest = &served[start..];
                let status = if start > 0 {
                    "206 Partial Content"
                } else {
                    "200 OK"
                };
                let head = format!(
                    "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    rest.len()
                );
                let _ = stream.write_all(head.as_bytes());
                let _ = stream.write_all(&rest[..rest.len().min(1_000_000)]);
            }
        });
        (
            format!("http://127.0.0.1:{port}/x"),
            std::env::temp_dir().join(format!("hubba-dl-test-{port}")),
        )
    }

    /// The download must continue where it stopped (Range) and end up with exactly the
    /// right bytes.
    #[test]
    fn download_resumes_after_drops() {
        let data: Vec<u8> = (0..3_500_000u32).map(|i| (i % 251) as u8).collect();
        let (url, path) = serve(&data);
        let mut last = (0, 0);
        let size = super::download_to(&url, &path, |d, t| {
            last = (d, t);
        })
        .unwrap();
        assert_eq!(size, data.len() as u64);
        assert_eq!(last, (size, size));
        assert_eq!(std::fs::read(&path).unwrap(), data);
        let _ = std::fs::remove_file(&path);
    }

    /// Only the file GitHub described is kept; anything else is refused and removed.
    #[test]
    fn update_must_match_githubs_checksum() {
        use super::{download_checked, github, Refusal, ReleaseFile, Stopped};
        let data = vec![7u8; 1_500_000];
        let (url, path) = serve(&data);
        let file = |sha256: Option<String>| ReleaseFile {
            url: url.clone(),
            sha256,
        };

        let right = file(Some(github::sha256(&data)));
        assert_eq!(download_checked(&right, &path, |_, _| {}), Ok(()));
        assert_eq!(std::fs::read(&path).unwrap(), data);
        std::fs::remove_file(&path).unwrap();

        let wrong = file(Some(github::sha256(b"another file")));
        assert_eq!(
            download_checked(&wrong, &path, |_, _| {}),
            Err(Stopped::Refused(Refusal::WrongFile))
        );
        assert!(!path.exists());

        // Not even downloaded.
        let mut asked = false;
        assert_eq!(
            download_checked(&file(None), &path, |_, _| asked = true),
            Err(Stopped::Refused(Refusal::NoChecksum))
        );
        assert!(!asked && !path.exists());
    }

    #[test]
    fn checksum_from_githubs_answer() {
        let sum = |digest: serde_json::Value| {
            let release = serde_json::json!({"assets": [
                {"name": "hubba-linux-x64", "browser_download_url": "https://x", "digest": digest}
            ]});
            // The file is found either way: a missing checksum is told, not hidden.
            super::file_for(&release, "hubba-linux-x64").unwrap().sha256
        };
        let hex = "Ab".repeat(32);
        assert_eq!(
            sum(format!("sha256:{hex}").into()),
            Some(hex.to_lowercase())
        );
        for bad in [
            serde_json::Value::Null,
            "".into(),
            "sha256:".into(),
            "sha256:abc".into(),
            hex.as_str().into(),
            format!("sha512:{hex}").into(),
        ] {
            assert_eq!(sum(bad.clone()), None, "{bad}");
        }
    }

    /// The newest real release: this computer's file has a checksum and downloads right.
    #[test]
    #[ignore = "needs internet"]
    fn ask_github() {
        let (build, file, _) = super::latest_release().unwrap().unwrap();
        println!("{build}: {file:?}");
        let path = std::env::temp_dir().join(format!("hubba-ask-github-{}", std::process::id()));
        let result = super::download_checked(&file, &path, |_, _| {});
        let _ = std::fs::remove_file(&path);
        assert_eq!(result, Ok(()));
    }
}

#[cfg(test)]
mod version_tests {
    #[test]
    fn release_notes_become_plain_lines() {
        use super::Note::{Group, Item};
        let item = |title: &str, text: &str| Item {
            title: title.to_owned(),
            text: text.to_owned(),
        };
        let body = "## What's new\n\n- **Linux** now starts on `Mint`\n- Second\n\nDetails: #2\n";
        assert_eq!(
            super::notes_lines(body),
            vec![item("Linux", "now starts on Mint"), item("", "Second")]
        );
        let body = "### Features\n\n- **New thing.** Short line.\n  - Long details.\n  more\n\n### Bug fixes\n\n- **Fixed:** it **works**\n";
        assert_eq!(
            super::notes_lines(body),
            vec![
                Group("Features".to_owned()),
                item("New thing.", "Short line."),
                Group("Bug fixes".to_owned()),
                item("Fixed:", "it works"),
            ]
        );
        assert_eq!(
            super::notes_lines("Automatic build of abc123: Fix Linux (#2)"),
            vec![item("", "Fix Linux (#2)")]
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
