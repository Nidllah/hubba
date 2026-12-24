//! Plugins that live in their own GitHub repository: find the newest release, download its
//! `.wasm` file and make sure it is the file GitHub has. Nothing here installs anything or
//! starts the plugin for real; that is `install.rs`, after the person said yes.
//!
//! A repository is remembered by its number, not its name. A name can be given up and taken
//! by someone else, who would then hand out the updates ("repo-jacking").

use std::fmt;
use std::time::Duration;

use hubba_core::serde_json::{self, Value};
use serde::{Deserialize, Serialize};

use crate::limits::PLUGIN_FILE;

/// `owner/name` on github.com.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Link {
    owner: String,
    name: String,
}

impl Link {
    /// From what a person pastes: the repository's address, any page inside it, or just
    /// `owner/name`.
    pub fn parse(text: &str) -> Option<Self> {
        let text = text.trim();
        let rest = match text.split_once("://") {
            Some((scheme, rest)) if ["http", "https"].contains(&scheme) => Some(rest),
            Some(_) => return None,
            None => None,
        };
        let path = match rest.unwrap_or(text).split_once('/') {
            Some((host, path))
                if ["github.com", "www.github.com"]
                    .contains(&host.to_ascii_lowercase().as_str()) =>
            {
                path
            }
            _ if rest.is_some() => return None,
            // `owner/name` and nothing more.
            Some((_, name)) if !name.trim_end_matches('/').contains('/') => text,
            _ => return None,
        };
        let path = path.split(['?', '#']).next()?;
        let mut parts = path.split('/').filter(|p| !p.is_empty());
        let (owner, name) = (parts.next()?, parts.next()?);
        let name = name.strip_suffix(".git").unwrap_or(name);
        let plain = |s: &str, more: &[u8]| {
            (1..=100).contains(&s.len())
                && s.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || more.contains(&b))
        };
        (plain(owner, b"-") && plain(name, b"-_.") && ![".", ".."].contains(&name)).then(|| Self {
            owner: owner.to_owned(),
            name: name.to_owned(),
        })
    }
}

impl fmt::Display for Link {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}/{}", self.owner, self.name)
    }
}

/// The repository a plugin comes from.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Repo {
    /// Its number, the same for as long as it exists.
    pub id: u64,
    /// The account that has it. Another one means it was handed over.
    pub owner_id: u64,
    /// `owner/name` as it is now, to show.
    pub name: String,
}

/// A release with a plugin file in it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Release {
    pub repo: Repo,
    pub id: u64,
    /// Its tag, e.g. "v1.2".
    pub version: String,
    /// As GitHub writes it (`2026-12-23T17:00:00Z`): later sorts after earlier.
    pub published: String,
    file: String,
    size: u64,
    /// Of the file, as GitHub worked it out when it was uploaded.
    sha256: String,
}

impl Release {
    pub fn sha256(&self) -> &str {
        &self.sha256
    }
}

/// How to reach GitHub (tests answer themselves).
pub trait Fetch {
    /// The body of `url`, at most `most` bytes. `accept`: the `Accept` header.
    fn get(&self, url: &str, accept: &str, most: u64) -> Result<Vec<u8>, String>;
}

const API: &str = "https://api.github.com";
const JSON: &str = "application/vnd.github+json";

/// github.com itself. Blocks: use it on a thread of its own.
pub struct Online(ureq::Agent);

impl Default for Online {
    fn default() -> Self {
        Self(
            ureq::Agent::config_builder()
                // Also for where a download is sent on to.
                .https_only(true)
                .http_status_as_error(false)
                .timeout_connect(Some(Duration::from_secs(20)))
                .timeout_global(Some(Duration::from_secs(180)))
                .user_agent("hubba-plugins")
                .tls_config(
                    ureq::tls::TlsConfig::builder()
                        .root_certs(ureq::tls::RootCerts::PlatformVerifier)
                        .build(),
                )
                .build()
                .into(),
        )
    }
}

impl Fetch for Online {
    fn get(&self, url: &str, accept: &str, most: u64) -> Result<Vec<u8>, String> {
        let mut answer = self
            .0
            .get(url)
            .header("Accept", accept)
            .call()
            .map_err(|e| format!("could not reach GitHub: {e}"))?;
        match answer.status().as_u16() {
            200 => {}
            404 => return Err("GitHub has no such page (a private repository?)".into()),
            403 | 429 => {
                return Err("GitHub wants a pause (too many questions): try again later".into())
            }
            other => return Err(format!("GitHub answered {other}")),
        }
        answer
            .body_mut()
            .with_config()
            .limit(most)
            .read_to_vec()
            .map_err(|e| format!("the download stopped: {e}"))
    }
}

fn json(web: &dyn Fetch, url: &str) -> Result<Value, String> {
    let body = web.get(url, JSON, 4 << 20)?;
    serde_json::from_slice(&body).map_err(|_| "GitHub's answer can't be read".to_owned())
}

/// The newest release at a link someone pasted.
pub fn look_up(web: &dyn Fetch, link: &Link) -> Result<Release, String> {
    let repo = read_repo(&json(web, &format!("{API}/repos/{link}"))?)?;
    newest(web, repo)
}

/// The newest release of a repository known since before, whatever it is called now.
pub fn look_again(web: &dyn Fetch, known: &Repo) -> Result<Release, String> {
    let repo = read_repo(&json(web, &format!("{API}/repositories/{}", known.id))?)?;
    if repo.id != known.id {
        return Err("GitHub answered with another repository".into());
    }
    newest(web, repo)
}

fn read_repo(v: &Value) -> Result<Repo, String> {
    let number = |v: &Value| v.as_u64().filter(|n| *n > 0);
    let (Some(id), Some(owner_id), Some(name)) = (
        number(&v["id"]),
        number(&v["owner"]["id"]),
        v["full_name"].as_str().and_then(Link::parse),
    ) else {
        return Err("GitHub's answer can't be read".into());
    };
    Ok(Repo {
        id,
        owner_id,
        name: name.to_string(),
    })
}

fn newest(web: &dyn Fetch, repo: Repo) -> Result<Release, String> {
    let url = format!("{API}/repositories/{}/releases/latest", repo.id);
    let v = json(web, &url).map_err(|e| format!("{} has no release to install: {e}", repo.name))?;
    let files: Vec<&Value> = v["assets"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|a| {
            a["name"].as_str().is_some_and(|n| {
                n.rsplit_once('.')
                    .is_some_and(|(_, end)| end.eq_ignore_ascii_case("wasm"))
            })
        })
        .collect();
    let version = crate::clean::line(v["tag_name"].as_str().unwrap_or_default(), 40);
    let [file] = files[..] else {
        return Err(format!(
            "the release {version} of {} should have one .wasm file and has {}",
            repo.name,
            files.len()
        ));
    };
    let (Some(id), Some(published), Some(asset), Some(size)) = (
        v["id"].as_u64(),
        v["published_at"].as_str().filter(|t| is_time(t)),
        file["id"].as_u64(),
        file["size"].as_u64(),
    ) else {
        return Err("GitHub's answer can't be read".into());
    };
    if size > PLUGIN_FILE {
        return Err(format!(
            "the plugin file is larger than {} MB",
            PLUGIN_FILE >> 20
        ));
    }
    let sha256 = checksum(file)
        .ok_or("GitHub has no checksum for the plugin file: upload it to the release again")?;
    Ok(Release {
        // Built here from numbers, never an address out of the answer.
        file: format!("{API}/repositories/{}/releases/assets/{asset}", repo.id),
        repo,
        id,
        version,
        published: published.to_owned(),
        size,
        sha256,
    })
}

/// The checksum GitHub worked out for a release file (an entry of a release's `assets`), as
/// 64 lowercase hex characters. `None` if it has none, or one of another kind.
pub fn checksum(file: &Value) -> Option<String> {
    file["digest"]
        .as_str()?
        .strip_prefix("sha256:")
        .filter(|d| d.len() == 64 && d.bytes().all(|b| b.is_ascii_hexdigit()))
        .map(str::to_ascii_lowercase)
}

/// `2026-12-23T17:00:00Z`, so comparing the texts compares the times.
fn is_time(t: &str) -> bool {
    t.len() == 20
        && t.bytes().zip(*b"0000-00-00T00:00:00Z").all(|(b, like)| {
            if like == b'0' {
                b.is_ascii_digit()
            } else {
                b == like
            }
        })
}

/// Download the plugin file of `release`; anything but the file GitHub described is an error.
pub fn download(web: &dyn Fetch, release: &Release) -> Result<Vec<u8>, String> {
    let bytes = web.get(&release.file, "application/octet-stream", PLUGIN_FILE)?;
    if crate::limits::units(bytes.len()) != release.size || sha256(&bytes) != release.sha256 {
        return Err("the downloaded file is not the one GitHub has: nothing was installed".into());
    }
    Ok(bytes)
}

const RAW: &str = "application/vnd.github.raw+json";

/// The README of the repository, as it was at `release`.
pub fn readme(web: &dyn Fetch, release: &Release, most: u64) -> Result<Vec<u8>, String> {
    let (repo, tag) = (release.repo.id, escaped(&release.version, b""));
    web.get(
        &format!("{API}/repositories/{repo}/readme?ref={tag}"),
        RAW,
        most,
    )
}

/// A file in the repository, as it was at `release`.
pub fn file(web: &dyn Fetch, release: &Release, path: &str, most: u64) -> Result<Vec<u8>, String> {
    // `%` as it is: in a README, a path is written the way it stands in an address.
    let (path, tag) = (escaped(path, b"/%"), escaped(&release.version, b""));
    let repo = release.repo.id;
    web.get(
        &format!("{API}/repositories/{repo}/contents/{path}?ref={tag}"),
        RAW,
        most,
    )
}

/// `s` as a part of an address; `keep`: signs that stay as they are.
fn escaped(s: &str, keep: &[u8]) -> String {
    use std::fmt::Write as _;
    s.bytes().fold(String::new(), |mut out, b| {
        if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) || keep.contains(&b) {
            out.push(char::from(b));
        } else {
            let _ = write!(out, "%{b:02X}");
        }
        out
    })
}

/// As 64 hex characters.
pub fn sha256(bytes: &[u8]) -> String {
    hex(&aws_lc_rs::digest::digest(
        &aws_lc_rs::digest::SHA256,
        bytes,
    ))
}

/// The same for a file on disk, without holding all of it in memory.
pub fn sha256_file(path: &std::path::Path) -> std::io::Result<String> {
    use std::io::Read as _;
    let mut file = std::fs::File::open(path)?;
    let mut sum = aws_lc_rs::digest::Context::new(&aws_lc_rs::digest::SHA256);
    let mut buf = vec![0; 64 * 1024];
    loop {
        match file.read(&mut buf) {
            Ok(0) => return Ok(hex(&sum.finish())),
            Ok(n) => sum.update(&buf[..n]),
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e),
        }
    }
}

fn hex(digest: &aws_lc_rs::digest::Digest) -> String {
    use std::fmt::Write as _;
    digest.as_ref().iter().fold(String::new(), |mut s, b| {
        let _ = write!(s, "{b:02x}");
        s
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn links_people_paste() {
        for good in [
            "https://github.com/Nidllah/hubba-lamps",
            " http://www.github.com/Nidllah/hubba-lamps/ ",
            "https://github.com/Nidllah/hubba-lamps.git",
            "https://GitHub.com/Nidllah/hubba-lamps/releases/tag/v1?x=1#top",
            "github.com/Nidllah/hubba-lamps",
            "Nidllah/hubba-lamps",
        ] {
            let link = Link::parse(good).map(|l| l.to_string());
            assert_eq!(link.as_deref(), Some("Nidllah/hubba-lamps"), "{good}");
        }
        for bad in [
            "",
            "hubba-lamps",
            "https://github.com/",
            "https://github.com/Nidllah",
            "https://github.com.evil.com/a/b",
            "https://github.com@evil.com/a/b",
            "https://evil.com/github.com/a/b",
            "https://gitlab.com/a/b",
            "file:///a/b",
            "evil.com/a/b",
            "a/..",
            "a/b%2f..",
            "../../user",
        ] {
            assert_eq!(Link::parse(bad), None, "{bad}");
        }
    }

    #[test]
    fn times_and_checksums() {
        assert!(is_time("2026-12-23T17:00:00Z"));
        assert!(!is_time("2026-12-23") && !is_time("9999999999999999999Z"));
        assert_eq!(
            sha256(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }
}
