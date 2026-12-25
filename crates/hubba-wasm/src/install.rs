//! Plugins the person installed, from GitHub or from a file: what is installed from where,
//! checked every time hubba starts one.
//!
//! `<data>/my-plugins/installed.json` holds, per plugin id, the repository and the checksum
//! of the file. An id belongs to that repository from then on: no other repository gets the
//! data and permissions that go with it, and a file that was changed on disk isn't started.
//!
//! A plugin from a file (picked in Settings, or dropped on the window) is in the list without
//! a repository. Nobody can say who made it, so a newer file with the same id takes its place
//! once the person said yes. A file that isn't in the list is the user's own, put in the
//! folder by hand or by `hubba install-plugin`.
//!
//! One step after the other, so the person sees everything before anything runs for real:
//! [`Offer::new`] (looks at the file, sealed off) → [`Offer::changes`] → [`install`].

use std::collections::BTreeMap;
use std::io::Write as _;
use std::path::{Path, PathBuf};

use hubba_core::{JsonStore, Plugin as _, PluginContext};
use serde::{Deserialize, Serialize};

use crate::github::{sha256, sha256_file, Release, Repo};
use crate::login::Logins;
use crate::permissions::Permissions;
use crate::web::WebAddress;
use crate::WasmPlugin;

/// An installed plugin.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Installed {
    pub repo: Repo,
    pub version: String,
    pub release_id: u64,
    pub published: String,
    pub sha256: String,
    /// When it was added from a file: there is no version to tell two files apart.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub added: Option<i64>,
    /// Set while an update is written, so stopping halfway leaves a plugin that starts.
    #[serde(skip_serializing_if = "Option::is_none")]
    next_sha256: Option<String>,
}

impl Installed {
    /// Added from a file, not from GitHub.
    pub fn is_from_file(&self) -> bool {
        self.repo.id == 0
    }

    /// Is `release` one to offer? Never an older one, even if GitHub calls it the latest.
    pub fn is_older_than(&self, release: &Release) -> bool {
        release.repo.id == self.repo.id
            && release.id != self.release_id
            && release.published > self.published
    }

    /// Is the file that was installed still there, as it was? If not, the plugin isn't
    /// started and can be installed again.
    pub fn is_in_place(&self, id: &str, data_dir: &Path) -> bool {
        let file = crate::folder(data_dir).join(file_name(id));
        sha256_file(&file).is_ok_and(|sha| self.check(id, &file, &sha).is_ok())
    }

    /// Why this file isn't the one that was installed.
    pub(crate) fn check(&self, id: &str, file: &Path, sha: &str) -> Result<(), String> {
        let right_name = file.file_name().is_some_and(|n| *n == *file_name(id));
        if self.is_from_file() {
            // It never was more than "a file the person had". Another one in its place gets
            // no more than this one was allowed.
            return if right_name {
                Ok(())
            } else {
                Err(format!("`{id}` is there already, as {}", file_name(id)))
            };
        }
        let right_file = sha == self.sha256 || self.next_sha256.as_deref() == Some(sha);
        if right_name && right_file {
            return Ok(());
        }
        Err(format!(
            "`{id}` is installed from github.com/{} and this is another file: install it again",
            self.repo.name
        ))
    }
}

#[derive(Serialize, Deserialize, Default)]
#[serde(default)]
struct List {
    plugins: BTreeMap<String, Installed>,
}

fn file_name(id: &str) -> String {
    format!("{id}.wasm")
}

/// Where the list is.
pub(crate) fn list_file(data_dir: &Path) -> PathBuf {
    crate::folder(data_dir).join("installed.json")
}

fn open(data_dir: &Path) -> JsonStore<List> {
    JsonStore::open(list_file(data_dir))
}

/// Everything installed, by id.
pub fn installed(data_dir: &Path) -> BTreeMap<String, Installed> {
    open(data_dir).get().plugins.clone()
}

/// The user's own files with plugin `id` in them, whatever they are called ("lamps (1).wasm").
fn files_of(id: &str, data_dir: &Path) -> Vec<PathBuf> {
    let ctx = PluginContext::new(data_dir);
    let mut files: Vec<PathBuf> = std::fs::read_dir(crate::folder(data_dir))
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|f| crate::is_plugin_file(f))
        .filter(|f| {
            f.file_name().is_some_and(|n| *n == *file_name(id))
                || WasmPlugin::load(f, &ctx).is_ok_and(|p| p.id() == id)
        })
        .collect();
    // The one that runs comes first, as in `load_all`.
    files.sort();
    files.sort_by_key(|f| f.file_name().is_none_or(|n| *n != *file_name(id)));
    files
}

/// Where a plugin comes from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Source {
    GitHub(Release),
    /// A file on this computer, by its name.
    File(String),
}

/// A plugin nobody said yes to yet: what it is and what it wants.
pub struct Offer {
    pub source: Source,
    bytes: Vec<u8>,
    plugin: WasmPlugin,
}

/// What an update has that the installed version doesn't. If there is any of it, the person
/// must be asked before [`install`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Changes {
    /// Addresses it didn't ask for before.
    pub hosts: Vec<String>,
    /// Addresses it didn't show web pages from before, or that load from more hosts now.
    pub web: Vec<WebAddress>,
    /// Names of logins that are new or work in another way now.
    pub logins: Vec<String>,
    /// Tools for AIs that are new or say something else now.
    pub tools: Vec<String>,
    /// The repository has another owner than when it was installed.
    pub new_owner: bool,
}

impl Changes {
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }
}

/// What has the offered plugin's id today.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Now {
    Nothing,
    /// An older or newer version from the same repository. For an offered file: whatever is
    /// installed.
    Same(Box<Installed>),
    /// A file the user built or copied by hand (someone who made a plugin, then put it on
    /// GitHub). For an offer from GitHub also one they added from a file.
    OwnFile,
}

impl Offer {
    /// Look at a downloaded file ([`crate::github::download`]), sealed off from everything.
    pub fn new(release: Release, bytes: Vec<u8>, ctx: &PluginContext) -> Result<Self, String> {
        Self::from(Source::GitHub(release), bytes, ctx)
    }

    /// The same for a file on this computer.
    pub fn from_file(file: &Path, ctx: &PluginContext) -> Result<Self, String> {
        let source = Source::File(crate::from_file::name(file));
        Self::from(source, crate::read_file(file)?, ctx)
    }

    fn from(source: Source, bytes: Vec<u8>, ctx: &PluginContext) -> Result<Self, String> {
        let plugin = WasmPlugin::read(&bytes, Path::new("offered"), ctx)?;
        Ok(Self {
            source,
            bytes,
            plugin,
        })
    }

    /// Its id, name, description, tools and [`WasmPlugin::declared_hosts`].
    pub fn plugin(&self) -> &WasmPlugin {
        &self.plugin
    }

    /// The release on GitHub it is from, if it is.
    pub fn release(&self) -> Option<&Release> {
        match &self.source {
            Source::GitHub(r) => Some(r),
            Source::File(_) => None,
        }
    }

    /// The plugin that has its id now, if it still works.
    pub(crate) fn current(&self, data_dir: &Path) -> Option<WasmPlugin> {
        let file = files_of(self.plugin.id(), data_dir).into_iter().next()?;
        let now = WasmPlugin::load(&file, &PluginContext::new(data_dir)).ok()?;
        (now.id() == self.plugin.id()).then_some(now)
    }

    /// Is this file the one that runs already?
    pub(crate) fn is(&self, running: &WasmPlugin) -> bool {
        self.plugin.sha256 == running.sha256
    }

    /// What has its id now, or why it can't be installed. `running`: every plugin there is,
    /// id and name of each.
    pub fn now<'a>(
        &self,
        data_dir: &Path,
        running: impl IntoIterator<Item = (&'a str, &'a str)>,
    ) -> Result<Now, String> {
        let id = self.plugin.id();
        let list = installed(data_dir);
        let known = list.get(id);
        if let Source::GitHub(release) = &self.source {
            let repo = release.repo.id;
            if let Some(k) = known.filter(|k| !k.is_from_file() && k.repo.id != repo) {
                return Err(format!(
                    "the id `{id}` belongs to the plugin from github.com/{}: remove that one first",
                    k.repo.name
                ));
            }
            // One repository, one plugin: a new id would leave the old one behind, running.
            if let Some((old, _)) = list.iter().find(|(i, k)| *i != id && k.repo.id == repo) {
                return Err(format!(
                    "this plugin used to have the id `{old}` and now has `{id}`: \
                     remove `{old}` first"
                ));
            }
        }
        let own_file = known.is_none() && !files_of(id, data_dir).is_empty();
        let others = running
            .into_iter()
            .filter(|(i, _)| *i != id || !(known.is_some() || own_file));
        if let Some(why) = crate::in_the_way(id, self.plugin.name(), others) {
            return Err(why);
        }
        Ok(match known {
            Some(k) if k.is_from_file() && self.release().is_some() => Now::OwnFile,
            Some(k) => Now::Same(Box::new(k.clone())),
            None if own_file => Now::OwnFile,
            None => Now::Nothing,
        })
    }

    /// Compare with the version that is installed.
    pub fn changes(&self, before: &Installed, running: &WasmPlugin) -> Changes {
        let had = running.declared_hosts();
        let tools = running.tools();
        Changes {
            hosts: self
                .plugin
                .declared_hosts()
                .iter()
                .filter(|h| !had.contains(h))
                .cloned()
                .collect(),
            web: self
                .plugin
                .declared_web()
                .iter()
                .filter(|w| w.is_new_after(running.declared_web()))
                .cloned()
                .collect(),
            logins: self
                .plugin
                .logins()
                .iter()
                .filter(|l| !running.logins().contains(l))
                .map(|l| l.name.clone())
                .collect(),
            tools: self
                .plugin
                .tools()
                .into_iter()
                .filter(|t| {
                    !tools.iter().any(|o| {
                        o.name == t.name
                            && o.description == t.description
                            && o.input_schema == t.input_schema
                    })
                })
                .map(|t| t.name)
                .collect(),
            new_owner: self
                .release()
                .is_some_and(|r| before.repo.owner_id != r.repo.owner_id),
        }
    }
}

/// Put an offered plugin in place, or its new version over the old one. Only after the
/// person said yes. `over_own_file`: they said yes to replacing their own file too.
///
/// A running hubba starts it by itself (see [`crate::stamp`]).
pub fn install<'a>(
    offer: &Offer,
    data_dir: &Path,
    running: impl IntoIterator<Item = (&'a str, &'a str)>,
    over_own_file: bool,
) -> Result<(), String> {
    let id = offer.plugin.id();
    let now = offer.now(data_dir, running)?;
    if now == Now::OwnFile && !over_own_file {
        return Err(format!("there is a file of your own for `{id}`"));
    }
    if now == Now::Nothing {
        // Left behind by a plugin that is gone. Whose it was, nobody knows.
        forget(id, data_dir)?;
    }
    let sha = sha256(&offer.bytes);
    let entry = match offer.source.clone() {
        Source::GitHub(release) => Installed {
            repo: release.repo,
            version: release.version,
            release_id: release.id,
            published: release.published,
            sha256: sha.clone(),
            ..Installed::default()
        },
        Source::File(_) => Installed {
            sha256: sha.clone(),
            added: Some(hubba_core::time::now_unix()),
            ..Installed::default()
        },
    };
    // The same plugin under another name ("lamps (1).wasm") would come back once this one is
    // removed.
    let others: Vec<PathBuf> = match now {
        Now::Nothing => Vec::new(),
        Now::Same(_) | Now::OwnFile => files_of(id, data_dir),
    };
    let folder = crate::folder(data_dir);
    let mut list = open(data_dir);
    let before = list.get().plugins.get(id).cloned();
    // The list first (old and new file both count), then the file, then the list again.
    list.update(|l| {
        let e = l
            .plugins
            .entry(id.to_owned())
            .or_insert_with(|| entry.clone());
        e.next_sha256 = Some(sha);
    });
    let saved = (|| {
        std::fs::create_dir_all(&folder)?;
        let new = folder.join(format!(".{id}.wasm.new"));
        let mut file = std::fs::File::create(&new)?;
        file.write_all(&offer.bytes)?;
        // Or a power cut may leave the new name on the disk and nothing in it.
        file.sync_all()?;
        drop(file);
        std::fs::rename(&new, folder.join(file_name(id)))
    })();
    if let Err(e) = saved {
        list.update(|l| match before {
            Some(before) => l.plugins.insert(id.to_owned(), before),
            None => l.plugins.remove(id),
        });
        return Err(format!("could not save the plugin: {e}"));
    }
    list.update(|l| l.plugins.insert(id.to_owned(), entry));
    for file in others.iter().filter(|f| **f != folder.join(file_name(id))) {
        if let Err(e) = std::fs::remove_file(file) {
            eprintln!("hubba: can't remove the old {}: {e}", file.display());
        }
    }
    Ok(())
}

/// Take a plugin away: its file, everything it was allowed, and its data (put aside, see
/// [`forget`]). Works for a file of the user's own too, and for an installed plugin whose
/// file someone already deleted (its id would stay taken).
pub fn remove(id: &str, data_dir: &Path) -> Result<(), String> {
    let files = files_of(id, data_dir);
    if !crate::valid_id(id) || (files.is_empty() && !installed(data_dir).contains_key(id)) {
        return Err(format!("there is no plugin `{id}` to remove"));
    }
    for file in files {
        std::fs::remove_file(&file).map_err(|e| format!("{}: {e}", file.display()))?;
    }
    release(id, data_dir);
    forget(id, data_dir)
}

/// The user put a file of their own in place of an installed plugin: it is theirs now, and
/// no longer updated from GitHub. Returns the repository it came from, if it did.
pub fn release(id: &str, data_dir: &Path) -> Option<Repo> {
    let mut list = open(data_dir);
    list.get().plugins.get(id)?;
    let was = list.update(|l| l.plugins.remove(id))?;
    (!was.is_from_file()).then_some(was.repo)
}

/// A new plugin with an old id starts from nothing: no permissions, and what was saved goes
/// to `plugins/.removed/<id>-<time>` (not deleted, in case the person wants it back).
fn forget(id: &str, data_dir: &Path) -> Result<(), String> {
    Permissions::open(data_dir).forget(id);
    Logins::open(data_dir).forget(id);
    crate::web::forget(data_dir, id);
    let ctx = PluginContext::new(data_dir);
    let data = ctx.plugin_dir(id);
    if !data.exists() {
        return Ok(());
    }
    let aside = ctx.plugin_dir(".removed");
    let now = hubba_core::time::now_unix();
    let mut free = aside.join(format!("{id}-{now}"));
    let mut n = 1;
    while free.exists() {
        n += 1;
        free = aside.join(format!("{id}-{now}-{n}"));
    }
    std::fs::create_dir_all(&aside)
        .and_then(|()| std::fs::rename(&data, &free))
        .map_err(|e| format!("could not put the old data of `{id}` aside: {e}"))
}
