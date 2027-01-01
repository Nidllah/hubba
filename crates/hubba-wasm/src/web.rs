//! Web pages a plugin shows inside its own page: which addresses, and only after the
//! user's yes for each.
//!
//! The plugin names the addresses in `info` (`web`) and asks for a page with `ui_web`. It
//! never learns anything about it: not what is on it, not whether it opened. The app shows
//! it (`hubba_core::web_page`). The cookies and the sign-in are in
//! `<data>/my-plugins/.web/<plugin>/`, outside the plugin's own folder.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use hubba_core::egui::{self, Align, Layout, RichText, Ui};
use hubba_core::theme::{self, FilledButton, Palette, ThemedText, Tone};
use hubba_core::web_page::{self, origin, shown};
use serde::Deserialize;

use crate::login::{self, Logins};
use crate::permissions::Verdict;
use crate::runtime::Host;
use crate::{clean, http, WasmPlugin, HTTP_WARNING};

/// Most addresses a plugin can ask for, and other hosts per address.
const MAX_ADDRESSES: usize = 8;
const MAX_ALSO: usize = 16;

/// An address a plugin wants to show pages from (`web` in its `info`), made safe to show.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct WebAddress {
    /// `https://example.com`, or `login:<key>`: the address the user gave for that login.
    pub address: String,
    /// Other hosts its pages load things from, with their subdomains.
    pub also: Vec<String>,
}

impl WebAddress {
    fn login(&self) -> Option<&str> {
        self.address.strip_prefix("login:")
    }

    fn check(mut self, logins: &[login::Login]) -> Result<Self, String> {
        self.address = self.address.trim().to_ascii_lowercase();
        if let Some(key) = self.login() {
            if !logins.iter().any(|l| l.key == key) {
                return Err("there is no such login".into());
            }
        } else {
            let known = origin(&self.address)
                .filter(|_| web_page::host(&self.address).is_some_and(|h| http::valid_host(&h)));
            let known = known.ok_or("it must be an address like https://example.com")?;
            shown(&known).clone_into(&mut self.address);
        }
        if self.also.len() > MAX_ALSO {
            return Err(format!("more than {MAX_ALSO} hosts in `also`"));
        }
        for host in &mut self.also {
            *host = host.trim().to_ascii_lowercase();
            // A name covers what is under it, so "com" would be half the internet.
            let ip = host.parse::<std::net::IpAddr>().is_ok();
            if !http::valid_host(host) || !(ip || host.contains('.')) {
                let host = clean::line(host, 80);
                return Err(format!("{host:?} in `also` is not a host name"));
            }
        }
        self.also.sort();
        self.also.dedup();
        Ok(self)
    }

    /// Its name for the user before they gave an address.
    pub(crate) fn name(&self, logins: &[login::Login]) -> String {
        let login = self
            .login()
            .and_then(|key| logins.iter().find(|l| l.key == key));
        login.map_or_else(
            || self.address.clone(),
            |l| format!("Your own {} (the address you give)", l.name),
        )
    }

    /// Where it leads now. `None`: the user hasn't given the address yet.
    pub(crate) fn origin(&self, id: &str, logins: &mut Logins) -> Option<String> {
        match self.login() {
            Some(key) => origin(&logins.address(id, key)?),
            None => origin(&self.address),
        }
    }

    /// Something in it the user hasn't seen, if all they said yes to was `before`?
    pub(crate) fn is_new_after(&self, before: &[WebAddress]) -> bool {
        !before
            .iter()
            .any(|b| b.address == self.address && self.also.iter().all(|h| b.also.contains(h)))
    }

    /// "It can also load things from …", if it can.
    pub(crate) fn also_text(&self) -> Option<String> {
        (!self.also.is_empty()).then(|| {
            format!(
                "Its pages can also load things from {}.",
                self.also.join(", ")
            )
        })
    }
}

/// The addresses in a plugin's `info` that make sense, and what is wrong with the others.
pub fn read(declared: Vec<WebAddress>, logins: &[login::Login]) -> (Vec<WebAddress>, Vec<String>) {
    let (mut good, mut bad) = (Vec::<WebAddress>::new(), Vec::new());
    for web in declared {
        let name = clean::line(&web.address, 80);
        match web.check(logins) {
            Ok(w) if good.iter().any(|g| g.address == w.address) => {
                bad.push(format!("{name:?} in `web`: it is there twice"));
            }
            Ok(_) if good.len() >= MAX_ADDRESSES => {
                bad.push(format!("{name:?} in `web`: more than {MAX_ADDRESSES}"));
            }
            Ok(w) => good.push(w),
            Err(e) => bad.push(format!("{name:?} in `web`: {e}")),
        }
    }
    (good, bad)
}

/// Where all plugins' pages keep their cookies. (The dot: `watch.rs` in the app doesn't look
/// for changes there.)
fn root(data_dir: &Path) -> PathBuf {
    crate::folder(data_dir).join(".web")
}

fn data(data_dir: &Path, id: &str, origin: &str) -> PathBuf {
    let plain = |c: char| {
        if c.is_ascii_alphanumeric() || ".-".contains(c) {
            c
        } else {
            '_'
        }
    };
    root(data_dir).join(id).join(
        origin
            .replace("://", "-")
            .chars()
            .map(plain)
            .collect::<String>(),
    )
}

/// Delete everything the pages of plugin `id` saved.
pub fn forget(data_dir: &Path, id: &str) {
    web_page::forget_all(&root(data_dir).join(id));
}

/// Finish what was being deleted when hubba was closed.
pub fn finish_forgetting(data_dir: &Path) {
    web_page::finish_forgetting(&root(data_dir));
}

/// An address as a browser wants it: letters that aren't plain ASCII written as `%…`.
fn tidy(url: &str) -> Option<String> {
    if url.contains('\\') || url.chars().any(char::is_control) {
        return None;
    }
    let mut out = String::with_capacity(url.len());
    for b in url.trim().bytes() {
        if b.is_ascii_graphic() && !b"\"<>`".contains(&b) {
            out.push(char::from(b));
        } else {
            let _ = write!(out, "%{b:02X}");
        }
    }
    Some(out)
}

/// What comes of a plugin's wish to show a page.
#[derive(Debug, PartialEq, Eq)]
pub enum Wish {
    Page {
        url: String,
        also: Vec<String>,
        data: PathBuf,
    },
    /// The user is being asked something above the page: for the address, or for leave.
    Wait,
    /// It can't be shown, and why.
    No(String),
}

/// May the plugin show this page now?
pub fn wish(host: &mut Host, url: &str) -> Wish {
    let place = login::split(url).map(|(key, path)| (format!("login:{key}"), path));
    let declared = |address: &str| host.web.iter().find(|w| w.address == address).cloned();
    let (web, full) = if let Some((address, path)) = &place {
        let Some(web) = declared(address) else {
            return undeclared(url);
        };
        let Some(own) = host.login_address(&address["login:".len()..]) else {
            return Wish::Wait;
        };
        // What the plugin adds can't change where it leads.
        let full = tidy(&format!("{own}{path}")).filter(|f| origin(f) == origin(&own));
        (web, full)
    } else {
        let full = tidy(url);
        let to = full.as_deref().and_then(origin);
        let Some(web) = to.and_then(|to| declared(shown(&to))) else {
            return undeclared(url);
        };
        (web, full)
    };
    let Some((url, to)) = full.and_then(|f| origin(&f).map(|to| (f, to))) else {
        return undeclared(url);
    };
    match host.web_verdict(&to, &web.also) {
        Verdict::Allowed => Wish::Page {
            data: data(host.data_dir(), &host.id, &to),
            also: web.also,
            url,
        },
        Verdict::Ask => Wish::Wait,
        Verdict::Refused => Wish::No(format!(
            "You don't allow this plugin to show web pages from {}. You can change that in \
             Settings.",
            shown(&to)
        )),
    }
}

fn undeclared(url: &str) -> Wish {
    Wish::No(format!(
        "This plugin can't show {}: it isn't an address in the `web` list of its `info`.",
        clean::line(url, 200)
    ))
}

/// Is this sent unencrypted to another computer?
fn is_plain(origin: &str) -> bool {
    http::Target::of(origin).is_some_and(|t| t.plain)
}

impl WasmPlugin {
    /// Addresses the plugin may ask to show pages from (`web` in its `info`).
    pub fn declared_web(&self) -> &[WebAddress] {
        &self.web
    }

    /// Where each of them leads (`None`: the user hasn't given the address yet).
    fn web_origins(&self) -> Vec<(Option<String>, &WebAddress)> {
        if self.web.is_empty() {
            return Vec::new();
        }
        let mut logins = Logins::open(self.ctx.data_dir());
        self.web
            .iter()
            .map(|w| (w.origin(self.id, &mut logins), w))
            .collect()
    }

    /// Those the user hasn't allowed or refused yet, as `https://example.com:443`: the page
    /// asks about them. Also when an allowed one wants to load things from more hosts.
    pub fn undecided_web(&self) -> Vec<(String, &WebAddress)> {
        let all = self.web_origins();
        if all.is_empty() {
            return Vec::new();
        }
        let decided = self.network_decisions();
        all.into_iter()
            .filter_map(|(origin, w)| Some((origin?, w)))
            .filter(|(origin, w)| decided.web(origin, &w.also) == Verdict::Ask)
            .collect()
    }

    /// The user's answer: may this plugin show web pages from here? Only addresses it
    /// declared count.
    pub fn allow_web(&self, address: &str, allow: bool) {
        let Some(wanted) = origin(address) else {
            return;
        };
        for (_, web) in self
            .web_origins()
            .iter()
            .filter(|(o, _)| o.as_ref() == Some(&wanted))
        {
            self.with_permissions(|p| p.decide_web(self.id, &wanted, &web.also, allow));
        }
        self.ctx.request_repaint();
    }

    /// Asks about each address the user hasn't answered yet, above the plugin's page.
    pub(crate) fn web_cards(&self, ui: &mut Ui) {
        let p = theme::palette(ui.ctx());
        for (origin, web) in self.undecided_web() {
            theme::card(&p, false).show(ui, |ui| {
                ui.set_width(ui.available_width());
                let title = format!(
                    "{} wants to show web pages from {}",
                    self.name,
                    shown(&origin)
                );
                ui.label(RichText::new(title).size(p.size.group).title(&p));
                if is_plain(&origin) {
                    ui.label(RichText::new(HTTP_WARNING).color(p.warning));
                }
                if let Some(also) = web.also_text() {
                    ui.label(RichText::new(also).color(p.text));
                }
                let text = format!(
                    "They open here, like in a browser. {} can't see what is on them or how \
                     you sign in.",
                    self.name
                );
                ui.label(RichText::new(text).color(p.muted));
                change_later(ui, &p, self.id);
                ui.add_space(6.0);
                if let Some(answer) = allow_or_not(ui, &p) {
                    self.allow_web(&origin, answer);
                }
            });
            ui.add_space(12.0);
        }
    }

    /// Settings: one switch per address, and a way to forget its sign-in.
    pub(crate) fn web_settings(&self, ui: &mut Ui) {
        let p = theme::palette(ui.ctx());
        let decided = self.network_decisions();
        for (i, (origin, web)) in self.web_origins().into_iter().enumerate() {
            if i > 0 {
                ui.separator();
            }
            let Some(origin) = origin else {
                let name = web.name(&self.logins);
                theme::setting(ui, &p, &name, "No address given yet", 0.0, |_| ());
                continue;
            };
            let verdict = decided.web(&origin, &web.also);
            let mut on = verdict == Verdict::Allowed;
            let help = if is_plain(&origin) {
                (HTTP_WARNING, p.warning)
            } else if on {
                let help = "Its pages can open here. The plugin can't see what is on them.";
                (help, p.muted)
            } else if verdict == Verdict::Ask {
                ("Its pages can't open here until you allow it", p.muted)
            } else {
                ("Its pages can't open here", p.muted)
            };
            let data = data(self.ctx.data_dir(), self.id, &origin);
            let signed_in = web_page::has_data(&data);
            let width = if signed_in { 150.0 } else { 34.0 };
            theme::setting(ui, &p, shown(&origin), help, width, |ui| {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let toggle = theme::toggle(ui, &mut on);
                    let toggle = match web.also_text() {
                        Some(also) => toggle.on_hover_text(also),
                        None => toggle,
                    };
                    if toggle.changed() {
                        self.allow_web(&origin, on);
                        web_page::close(ui.ctx());
                    }
                    if signed_in
                        && theme::text_button(ui, "Forget sign-in", p.size.body, Tone::Danger)
                            .on_hover_text("Signs you out of the page and deletes its cookies.")
                            .clicked()
                    {
                        web_page::close(ui.ctx());
                        web_page::forget(&data);
                    }
                });
            });
        }
    }
}

/// "You can change this later in Settings", with a link there.
pub(crate) fn change_later(ui: &mut egui::Ui, p: &Palette, plugin: &'static str) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        ui.label(RichText::new("You can change this later in ").color(p.muted));
        if theme::text_button(ui, "Settings", p.size.body, Tone::Link).clicked() {
            hubba_core::plugin::open_settings(ui.ctx(), plugin);
        }
    });
}

/// The two answers to a question on a plugin's page.
pub(crate) fn allow_or_not(ui: &mut Ui, p: &Palette) -> Option<bool> {
    ui.horizontal(|ui| {
        let text = RichText::new("Allow").color(crate::ui::text_on(p.accent));
        let allow = ui
            .add(egui::Button::new(text.bold(p)).filled(p, p.accent))
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        let not = theme::text_button(ui, "Don't allow", p.size.body, Tone::Quiet);
        if allow.clicked() {
            Some(true)
        } else {
            not.clicked().then_some(false)
        }
    })
    .inner
}

#[cfg(test)]
mod tests {
    use super::{read, tidy, WebAddress};
    use crate::login::Login;
    use hubba_core::serde_json::{self, json};

    fn web(address: &str, also: &[&str]) -> WebAddress {
        WebAddress {
            address: address.into(),
            also: also.iter().map(|h| (*h).to_owned()).collect(),
        }
    }

    #[test]
    fn addresses_that_make_sense() {
        let home = json!({"key": "home", "name": "Media server"});
        let logins: [Login; 1] = [serde_json::from_value(home).unwrap()];
        for (address, clean) in [
            ("https://Example.com", "https://example.com"),
            ("https://example.com:443/start?x", "https://example.com"),
            ("http://nas.local:8096/", "http://nas.local:8096"),
            ("http://192.168.1.5", "http://192.168.1.5"),
            ("login:home", "login:home"),
        ] {
            let (good, bad) = read(vec![web(address, &["b.org", "A.org", "b.org"])], &logins);
            assert_eq!(
                good,
                [web(clean, &["a.org", "b.org"])],
                "{address}: {bad:?}"
            );
        }
        for bad in [
            "",
            "example.com",
            "file:///etc/passwd",
            "javascript:alert(1)",
            "https://user@example.com",
            "https://example.com@evil.com",
            "https://2130706433",
            "https://*.com",
            "login:other",
            "login:",
        ] {
            assert_eq!(read(vec![web(bad, &[])], &logins).0, [], "{bad}");
        }
        for bad in [
            "com",
            "*",
            "*.com",
            "a.com/x",
            "https://a.com",
            "",
            "a b.com",
        ] {
            let (good, _) = read(vec![web("https://a.b", &[bad])], &logins);
            assert_eq!(good, [], "{bad}");
        }
        let twice = vec![web("https://a.b", &[]), web("https://a.b/x", &["c.d"])];
        assert_eq!(read(twice, &logins).0.len(), 1);
    }

    #[test]
    fn an_address_for_the_browser() {
        assert_eq!(
            tidy("https://a.b/köket?x=\"1\"").as_deref(),
            Some("https://a.b/k%C3%B6ket?x=%221%22")
        );
        assert_eq!(tidy("https://a.b\\@c.d/"), None);
        assert_eq!(tidy("https://a.b\n.c.d/"), None);
    }
}
