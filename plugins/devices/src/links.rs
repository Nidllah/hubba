//! "Open on device": send a web link to a paired device and it opens in that device's
//! browser. Only `http` and `https` links are sent or opened (no `file:`, no programs).
//! No networking here; `service.rs` decides who may send.

/// Longest link we send or open.
pub const MAX_URL: usize = 8 * 1024;

/// Clean up what a person or agent typed into a link we can open, or say why not.
/// "example.com/page" becomes "https://example.com/page".
pub fn normalize(input: &str) -> Result<String, String> {
    let t = input.trim();
    if t.is_empty() {
        return Err("the link is empty".into());
    }
    if t.len() > MAX_URL {
        return Err("the link is too long (max 8 KB)".into());
    }
    if t.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err("a link can't contain spaces or line breaks".into());
    }
    let url = match t.split_once("://") {
        Some((scheme, _)) => {
            let s = scheme.to_ascii_lowercase();
            if s != "http" && s != "https" {
                return Err(format!(
                    "only http and https links can be opened, not {scheme}:"
                ));
            }
            format!("{s}{}", &t[scheme.len()..])
        }
        None if looks_like_scheme(t) => {
            return Err("only http and https links can be opened".into());
        }
        None => format!("https://{t}"),
    };
    let host = host_of(&url);
    if host.is_empty() || host.starts_with('-') {
        return Err("the link has no web address".into());
    }
    Ok(url)
}

/// "mailto:x", "javascript:…" and "c:\…" have a scheme but no "//".
fn looks_like_scheme(t: &str) -> bool {
    match t.split_once(':') {
        Some((s, rest)) => {
            // "example.com:8080/x" is a host with a port, not a scheme.
            let port = rest
                .split(['/', '?', '#'])
                .next()
                .is_some_and(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()));
            !port
                && !s.is_empty()
                && s.chars()
                    .all(|c| c.is_ascii_alphanumeric() || "+-.".contains(c))
        }
        None => false,
    }
}

/// "example.com" from "https://user@example.com:8080/x?y".
pub fn host_of(url: &str) -> &str {
    let rest = url.split_once("://").map_or(url, |(_, r)| r);
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    let host = authority.rsplit('@').next().unwrap_or("");
    if host.starts_with('[') {
        return host.split(']').next().map_or("", |h| &host[..=h.len()]);
    }
    host.split(':').next().unwrap_or("")
}

/// Short text for messages: "example.com".
pub fn short(url: &str) -> String {
    let h = host_of(url);
    let h = h.strip_prefix("www.").unwrap_or(h);
    if h.is_empty() {
        "a link".into()
    } else {
        h.to_owned()
    }
}

/// Open a link in this computer's default browser. Call with a link from [`normalize`].
pub fn open(url: &str) -> Result<(), String> {
    // Never hand anything but a checked web link to the system.
    let url = normalize(url)?;
    #[cfg(test)]
    {
        OPENED
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .push(url);
        Ok(())
    }
    #[cfg(not(test))]
    {
        launch(&url)
    }
}

/// Links "opened" by tests (they must not start a real browser).
#[cfg(test)]
pub static OPENED: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());

#[cfg(not(test))]
fn launch(url: &str) -> Result<(), String> {
    #[cfg(target_os = "windows")]
    let r = std::process::Command::new("rundll32")
        .args(["url.dll,FileProtocolHandler", url])
        .spawn();
    #[cfg(target_os = "macos")]
    let r = std::process::Command::new("open").arg(url).spawn();
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    let r = std::process::Command::new("xdg-open").arg(url).spawn();
    r.map(crate::commands::reap)
        .map_err(|e| format!("could not start the browser: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adds_https() {
        assert_eq!(
            normalize(" example.com/a?b=1&c=2 ").unwrap(),
            "https://example.com/a?b=1&c=2"
        );
        assert_eq!(
            normalize("localhost:8080/x").unwrap(),
            "https://localhost:8080/x"
        );
    }

    #[test]
    fn keeps_http_and_https() {
        assert_eq!(normalize("http://a.se").unwrap(), "http://a.se");
        assert_eq!(normalize("HTTPS://A.se/X").unwrap(), "https://A.se/X");
    }

    #[test]
    fn refuses_other_schemes() {
        for bad in [
            "file:///etc/passwd",
            "javascript:alert(1)",
            "mailto:a@b.se",
            "ftp://x.se",
            "C:\\Windows\\notepad.exe",
            "",
            "https://",
            "https://-x",
            "a b.se",
            "https://a.se/\nx",
        ] {
            assert!(normalize(bad).is_err(), "{bad:?} should be refused");
        }
    }

    #[test]
    fn hosts() {
        assert_eq!(host_of("https://u:p@www.ex.se:81/x"), "www.ex.se");
        assert_eq!(host_of("http://[::1]:80/"), "[::1]");
        assert_eq!(short("https://www.youtube.com/watch?v=1"), "youtube.com");
    }
}
