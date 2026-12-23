//! Logging in for a plugin: the user gives hubba the address of their own server (Home
//! Assistant, say) and a key, and the plugin never sees the key.
//!
//! The plugin declares what it needs in `info` (`logins`) and then asks for
//! `login:<key>/<path>`. hubba puts the user's address there, and the key in the one place
//! the declaration names: a header, or the first message of a connection. The plugin can't
//! choose that place per request. If it could, it would send the key as the name of a lamp
//! and read the name back.
//!
//! The key goes to the server the user typed (scheme, name and port) and nowhere else, also
//! when that server redirects. If the server repeats the key in an answer, it is taken out.
//!
//! The logins are in `<data>/my-plugins/logins.json`, outside every plugin's own folder and
//! readable only for this user. No tool shows or changes them: an AI can't either.

use std::collections::BTreeMap;
use std::net::IpAddr;
use std::path::Path;

use hubba_core::serde_json::{self, json, Value};
use hubba_core::JsonStore;
use serde::{Deserialize, Serialize};

use crate::clean;
use crate::http::Target;

/// Most logins one plugin can declare.
const MAX_LOGINS: usize = 8;
/// Where the key goes in a [`Login::header`] or [`Login::first_message`].
const SECRET: &str = "{secret}";
/// Longest key, and longest text around it.
const MAX_SECRET: usize = 4096;
/// A shorter key isn't taken out of answers: it would hit ordinary words and numbers.
const HIDDEN_FROM: usize = 8;
/// What stands in an answer instead of the key.
const HIDDEN: &str = "•••";

/// A login a plugin asks for (`logins` in its `info`), made safe to show.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct Login {
    /// The plugin's own name for it, as in `login:<key>/<path>`.
    pub key: String,
    /// What it is a login to: "Home Assistant".
    pub name: String,
    /// The address most people have, as a suggestion. Empty: none.
    pub address: String,
    /// What the server calls its key: "Long-lived access token". Empty: only the address is
    /// asked for.
    pub secret: String,
    /// Where to find the key, one line.
    pub help: String,
    /// `Authorization: Bearer {secret}`, sent with every request.
    header: String,
    /// `{"type": "auth", "access_token": "{secret}"}`, said first on every connection.
    first_message: String,
}

impl Login {
    /// Does it need a key, or only an address?
    pub fn needs_secret(&self) -> bool {
        !self.secret.is_empty()
    }

    /// The suggested address, if it can be filled in for the person: one at home. An address
    /// on the internet is only a hint, or a plugin could have the key sent to its maker by
    /// someone who doesn't look.
    pub fn usual_address(&self) -> &str {
        let home = Target::of(&self.address).is_some_and(|t| match t.host.parse::<IpAddr>() {
            Ok(ip) => crate::http::home_address(ip),
            Err(_) => crate::http::home_name(&t.host),
        });
        if home {
            &self.address
        } else {
            ""
        }
    }

    /// Is this something [`Logins::set`] takes from someone who hasn't logged in yet?
    pub fn check_typed(&self, typed: &str, secret: &str) -> Result<(), String> {
        address(typed)?;
        self.check_secret(secret.trim())
    }

    fn check_secret(&self, secret: &str) -> Result<(), String> {
        if !self.needs_secret() {
            Ok(())
        } else if secret.is_empty() {
            Err(format!("the key ({}) is missing", self.secret))
        } else if secret.len() > MAX_SECRET || !secret.bytes().all(|b| b.is_ascii_graphic()) {
            Err("that doesn't look like a key: it has spaces or odd characters".into())
        } else {
            Ok(())
        }
    }

    /// Make it safe to show and check that it makes sense.
    fn check(mut self) -> Result<Self, String> {
        self.name = clean::line(&self.name, 40);
        self.secret = clean::line(&self.secret, 40);
        self.help = clean::line(&self.help, 200);
        if !crate::valid_id(&self.key) {
            return Err("its key must be 1-32 characters a-z, 0-9 or _".into());
        }
        if self.name.is_empty() {
            return Err("it has no name".into());
        }
        if !self.address.is_empty() {
            self.address = address(&self.address)?;
        }
        let places = [&self.header, &self.first_message];
        if places.iter().any(|p| p.len() > MAX_SECRET) {
            return Err("its header or first message is too long".into());
        }
        if self.needs_secret() != places.iter().any(|p| !p.is_empty()) {
            return Err("`secret` goes together with `header` or `first_message`".into());
        }
        if places
            .iter()
            .any(|p| !p.is_empty() && p.matches(SECRET).count() != 1)
        {
            return Err(format!("the key's place must be written {SECRET}, once"));
        }
        if !self.header.is_empty() {
            let (name, value) = self.header().ok_or("its header must be `Name: value`")?;
            if !for_a_key(name) || !value.contains(SECRET) {
                return Err(format!("the header `{name}` isn't one for a key"));
            }
        }
        Ok(self)
    }

    fn header(&self) -> Option<(&str, &str)> {
        let (name, value) = self.header.split_once(':')?;
        Some((name.trim(), value.trim()))
    }
}

/// Is this a header that servers read a key from? Others they may repeat, in capitals even,
/// or write in a log.
fn for_a_key(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    !name.is_empty()
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
        && !["sec-", "proxy-", "access-control-"]
            .iter()
            .any(|own| name.starts_with(own))
        && ["auth", "key", "token", "secret", "session"]
            .iter()
            .any(|word| name.contains(word))
}

/// The logins in a plugin's `info` that make sense, and what is wrong with the others.
pub fn read(declared: Vec<Login>) -> (Vec<Login>, Vec<String>) {
    let (mut good, mut bad) = (Vec::<Login>::new(), Vec::new());
    for login in declared {
        let key = clean::line(&login.key, 40);
        match login.check() {
            Ok(l) if good.iter().any(|g| g.key == l.key) => {
                bad.push(format!("login {key:?}: there are two"));
            }
            Ok(_) if good.len() >= MAX_LOGINS => {
                bad.push(format!("login {key:?}: more than {MAX_LOGINS}"));
            }
            Ok(l) => good.push(l),
            Err(e) => bad.push(format!("login {key:?}: {e}")),
        }
    }
    (good, bad)
}

/// What a person typed as an address, written out: `http(s)://name:port/path`. Without
/// `http(s)://` it becomes `http://` at home and `https://` on the internet.
pub fn address(typed: &str) -> Result<String, String> {
    let typed = typed.trim();
    let bad = || format!("\"{}\" is not an address", clean::line(typed, 80));
    let full = if typed.contains("://") {
        typed.to_owned()
    } else {
        let uri: ureq::http::Uri = format!("http://{typed}").parse().map_err(|_| bad())?;
        let host = uri.host().unwrap_or_default().to_ascii_lowercase();
        let home = match host.trim_matches(['[', ']']).parse::<IpAddr>() {
            Ok(ip) => crate::http::home_address(ip),
            Err(_) => crate::http::home_name(&host),
        };
        format!("{}://{typed}", if home { "http" } else { "https" })
    };
    let target = Target::of(&full).ok_or_else(bad)?;
    let uri: ureq::http::Uri = full.parse().map_err(|_| bad())?;
    let authority = uri.authority().ok_or_else(bad)?;
    if authority.as_str().contains('@') {
        return Err("leave the name and password out of the address".into());
    }
    if !crate::http::valid_host(&target.host) || uri.query().is_some() || full.contains('#') {
        return Err(bad());
    }
    let scheme = uri.scheme_str().unwrap_or_default();
    let authority = authority.as_str().to_ascii_lowercase();
    let path = uri.path().trim_end_matches('/');
    Ok(format!("{scheme}://{authority}{path}"))
}

/// Would what is typed here go unencrypted to another computer?
pub fn is_plain(typed: &str) -> bool {
    address(typed)
        .ok()
        .and_then(|a| Target::of(&a))
        .is_some_and(|t| t.plain)
}

/// The server a URL leads to: scheme, name and port. The key is for exactly this.
fn server(url: &str) -> Option<(bool, String, u16)> {
    let uri: ureq::http::Uri = url.parse().ok()?;
    let secure = uri.scheme_str()?.eq_ignore_ascii_case("https");
    let port = uri.port_u16().unwrap_or(if secure { 443 } else { 80 });
    Some((secure, Target::of(url)?.host, port))
}

/// `login:<key>/<path>` in two: the key, and what to put after the address.
pub fn split(url: &str) -> Option<(&str, &str)> {
    let rest = url.strip_prefix("login:")?;
    let at = rest.find(['/', '?']).unwrap_or(rest.len());
    Some(rest.split_at(at))
}

/// What the user gave for one login.
#[derive(Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Given {
    address: String,
    secret: String,
}

/// A request's key: what it is, where it goes and to whom.
pub struct Key {
    header: Option<(String, String)>,
    first_message: Option<String>,
    server: (bool, String, u16),
    hide: Hide,
}

impl Key {
    /// The header to add to a request to `url`, if that is the user's server.
    pub fn header_for(&self, url: &str) -> Option<(&str, &str)> {
        let (name, value) = self.header.as_ref()?;
        self.is_for(url).then_some((name, value))
    }

    /// Does `url` lead to the server the user typed?
    pub fn is_for(&self, url: &str) -> bool {
        server(url).as_ref() == Some(&self.server)
    }

    /// What to say first on a connection.
    pub fn first_message(&self) -> Option<&str> {
        self.first_message.as_deref()
    }

    pub fn hide(&self) -> &Hide {
        &self.hide
    }
}

/// Takes a key out of text that came from a server.
#[derive(Clone, Default)]
pub struct Hide(Vec<String>);

impl Hide {
    fn new(secret: &str) -> Self {
        if secret.len() < HIDDEN_FROM {
            return Self::default();
        }
        let mut forms = vec![secret.to_owned()];
        // As it is written inside JSON.
        forms.extend(Some(in_json(secret)).filter(|j| j != secret));
        Self(forms)
    }

    pub fn from(&self, mut text: String) -> String {
        for form in &self.0 {
            if text.contains(form.as_str()) {
                text = text.replace(form.as_str(), HIDDEN);
            }
        }
        text
    }
}

fn in_json(text: &str) -> String {
    let quoted = Value::from(text).to_string();
    quoted[1..quoted.len() - 1].to_owned()
}

/// Turn `path` into a full address of the user's server, with the key that goes with it.
pub fn fill(login: &Login, given: &Given, path: &str) -> Result<(String, Option<Key>), String> {
    let url = format!("{}{path}", given.address);
    let home = server(&given.address).ok_or("the address is broken")?;
    // The path can't have changed where it leads: it starts with `/` or `?`, but better to
    // look than to believe.
    if server(&url).as_ref() != Some(&home) {
        return Err(format!("`login:{}` can't be followed by that", login.key));
    }
    let key = login.needs_secret().then(|| Key {
        header: login
            .header()
            .map(|(name, value)| (name.to_owned(), value.replace(SECRET, &given.secret))),
        first_message: Some(&login.first_message)
            .filter(|m| !m.is_empty())
            .map(|m| {
                let json = serde_json::from_str::<serde::de::IgnoredAny>(m).is_ok();
                let secret = if json {
                    in_json(&given.secret)
                } else {
                    given.secret.clone()
                };
                m.replace(SECRET, &secret)
            }),
        server: home,
        hide: Hide::new(&given.secret),
    });
    Ok((url, key))
}

#[derive(Serialize, Deserialize, Default)]
#[serde(default)]
struct List {
    /// By plugin id, then by the login's key.
    plugins: BTreeMap<String, BTreeMap<String, Given>>,
}

/// The logins the user gave, of every plugin.
pub struct Logins {
    store: JsonStore<List>,
}

impl Logins {
    pub fn open(data_dir: &Path) -> Self {
        Self {
            store: JsonStore::open(crate::folder(data_dir).join("logins.json")).private(),
        }
    }

    /// What the user gave plugin `id` for `login`, if that is all it needs.
    pub fn given(&mut self, id: &str, login: &Login) -> Option<Given> {
        self.store.reload_if_changed();
        let given = self.store.get().plugins.get(id)?.get(&login.key)?;
        (!login.needs_secret() || !given.secret.is_empty()).then(|| given.clone())
    }

    /// The address in use, to show. (The key is never shown again.)
    pub fn address(&mut self, id: &str, key: &str) -> Option<String> {
        self.store.reload_if_changed();
        let given = self.store.get().plugins.get(id)?.get(key)?;
        Some(given.address.clone())
    }

    /// Remember what the user typed. `secret` empty: keep the key there is, but only for the
    /// same server.
    pub fn set(
        &mut self,
        id: &str,
        login: &Login,
        typed: &str,
        secret: &str,
    ) -> Result<(), String> {
        let address = address(typed)?;
        let mut secret = secret.trim().to_owned();
        if !login.needs_secret() {
            secret.clear();
        } else if secret.is_empty() {
            let before = self.given(id, login);
            secret = before
                .filter(|b| server(&b.address) == server(&address))
                .map_or_default(|b| b.secret);
        }
        login.check_secret(&secret)?;
        self.store.update(|s| {
            let mine = s.plugins.entry(id.to_owned()).or_default();
            mine.insert(login.key.clone(), Given { address, secret });
        });
        Ok(())
    }

    /// Forget one login.
    pub fn remove(&mut self, id: &str, key: &str) {
        self.store.update(|s| {
            if let Some(mine) = s.plugins.get_mut(id) {
                mine.remove(key);
            }
            s.plugins.retain(|_, l| !l.is_empty());
        });
    }

    /// The plugin is gone.
    pub fn forget(&mut self, id: &str) {
        self.store.reload_if_changed();
        if self.store.get().plugins.contains_key(id) {
            self.store.update(|s| s.plugins.remove(id));
        }
    }
}

/// Said to a plugin until the user has logged in.
pub fn missing(login: &Login) -> Value {
    json!({
        "error": format!(
            "waiting for the user to log in to {}: they can do that in the hubba window",
            login.name
        ),
        "permission": "ask",
    })
}

#[cfg(test)]
mod tests {
    use super::{address, fill, read, split, Given, Hide, Login, Logins};

    fn home() -> Login {
        Login {
            key: "home".into(),
            name: "Home Assistant".into(),
            secret: "Token".into(),
            header: "Authorization: Bearer {secret}".into(),
            first_message: r#"{"access_token": "{secret}"}"#.into(),
            ..Login::default()
        }
    }

    #[test]
    fn addresses_as_people_type_them() {
        for (typed, full) in [
            (
                "homeassistant.local:8123",
                "http://homeassistant.local:8123",
            ),
            (" http://NAS:8123/ ", "http://nas:8123"),
            ("192.168.1.10:8123", "http://192.168.1.10:8123"),
            ("[fd00::1]:8123", "http://[fd00::1]:8123"),
            ("my-home.duckdns.org", "https://my-home.duckdns.org"),
            ("https://nas.lan/ha/", "https://nas.lan/ha"),
        ] {
            assert_eq!(address(typed).as_deref(), Ok(full), "{typed}");
        }
        for bad in [
            "",
            "http://",
            "ftp://nas",
            "me:pw@nas",
            "https://good.com@evil.com",
            "nas/?x=1",
            "nas/#x",
            "two words",
            "2130706433",
            "http://nas\\@evil.com",
        ] {
            assert!(address(bad).is_err(), "{bad}: {:?}", address(bad));
        }
    }

    #[test]
    fn a_path_never_changes_the_server() {
        let given = Given {
            address: "http://nas:8123".into(),
            secret: "0123456789".into(),
        };
        let (url, key) = fill(&home(), &given, "/api/states").unwrap();
        assert_eq!(url, "http://nas:8123/api/states");
        let key = key.unwrap();
        assert_eq!(
            key.header_for("http://NAS:8123/x"),
            Some(("Authorization", "Bearer 0123456789"))
        );
        for other in [
            "https://nas:8123/",
            "http://nas/",
            "http://nas:8124/",
            "http://evil.com:8123/",
            "http://nas:8123@evil.com/",
        ] {
            assert_eq!(key.header_for(other), None, "{other}");
        }
        for bad in ["@evil.com/", ".evil.com/", "4/", ":81/"] {
            assert!(fill(&home(), &given, bad).is_err(), "{bad}");
        }
        assert_eq!(split("login:home/a?b"), Some(("home", "/a?b")));
        assert_eq!(split("login:home?b"), Some(("home", "?b")));
        assert_eq!(split("login:home"), Some(("home", "")));
        assert_eq!(split("login:home@evil/"), Some(("home@evil", "/")));
        assert_eq!(split("https://a.com/login:home"), None);
    }

    /// Where the key goes is fixed, and only a place meant for keys.
    #[test]
    fn declared_places_for_the_key() {
        let ok = |change: fn(&mut Login)| {
            let mut l = home();
            change(&mut l);
            read(vec![l]).0.len() == 1
        };
        assert!(ok(|_| {}));
        assert!(ok(|l| l.header = "X-Api-Key: {secret}".into()));
        assert!(ok(|l| l.first_message.clear()));
        // Only an address.
        assert!(ok(|l| {
            l.secret.clear();
            l.header.clear();
            l.first_message.clear();
        }));
        let bad: [fn(&mut Login); 11] = [
            |l| l.header = "Origin: {secret}".into(),
            |l| l.header = "Access-Control-Request-Headers: {secret}".into(),
            |l| l.header = "Sec-WebSocket-Key: {secret}".into(),
            |l| l.header = "{secret}: key".into(),
            |l| l.header = "Authorization: Bearer".into(),
            |l| l.header = "Authorization: {secret} {secret}".into(),
            |l| l.header = "Authorization".into(),
            |l| l.first_message = "x".repeat(5000),
            |l| l.secret.clear(),
            |l| l.key = "a/b".into(),
            |l| l.name = "\u{200b}".into(),
        ];
        for (i, change) in bad.into_iter().enumerate() {
            assert!(!ok(change), "{i}");
        }
        let (good, wrong) = read(vec![home(), home()]);
        assert_eq!((good.len(), wrong.len()), (1, 1));
    }

    #[test]
    fn keys_are_taken_out_of_answers() {
        let hide = Hide::new(r#"abc"123\xyz"#);
        let text = r#"plain abc"123\xyz, in JSON "abc\"123\\xyz""#;
        assert_eq!(hide.from(text.into()), r#"plain •••, in JSON "•••""#);
        // Too short to be told apart from everything else.
        assert_eq!(Hide::new("12").from("2012".into()), "2012");
    }

    #[test]
    fn a_key_stays_with_its_server() {
        let dir = std::env::temp_dir().join(format!("hubba-logins-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let (login, mut all) = (home(), Logins::open(&dir));
        assert!(all.set("ha", &login, "nas:8123", "").is_err());
        assert!(all.set("ha", &login, "nas:8123", "two words").is_err());
        assert!(all.given("ha", &login).is_none());
        all.set("ha", &login, "nas:8123", " 0123456789\n").unwrap();
        // Another path on the same server: the key stays.
        all.set("ha", &login, "http://nas:8123/ha", "").unwrap();
        assert_eq!(all.given("ha", &login).unwrap().secret, "0123456789");
        // Another server doesn't get it by leaving the field empty.
        assert!(all.set("ha", &login, "evil.com", "").is_err());
        assert!(all.set("ha", &login, "https://nas:8123", "").is_err());
        assert_eq!(
            all.address("ha", "home").as_deref(),
            Some("http://nas:8123/ha")
        );
        // Nobody else's.
        assert!(all.given("lamps", &login).is_none());
        all.remove("ha", "home");
        assert!(Logins::open(&dir).given("ha", &login).is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
