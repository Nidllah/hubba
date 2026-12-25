//! Web addresses in text that a person or an AI wrote: where one starts and ends, and
//! which site it really goes to. Only `http` and `https`: text can come from another
//! device or a stranger, and nothing else (`file:`, a program) may be opened from it.

/// Longest address that counts as a link.
pub const MAX_URL: usize = 8 * 1024;

/// The web address `text` starts with, if any: "https://a.se/x" from "https://a.se/x)."
/// Punctuation that ends the sentence around it isn't part of it.
pub fn url_at(text: &str) -> Option<&str> {
    let after = ["https://", "http://"].iter().find_map(|s| {
        text.get(..s.len())?
            .eq_ignore_ascii_case(s)
            .then_some(s.len())
    })?;
    let end = text.find(ends_url).unwrap_or(text.len());
    let mut url = &text[..end];
    while let Some(c) = url.chars().next_back() {
        let count = |x: char| url.matches(x).count();
        let extra = match c {
            '.' | ',' | ';' | ':' | '!' | '?' | '\'' | '*' | '…' | '”' | '’' | '»' => true,
            // "(see https://a.se/x)", but not "https://a.se/x_(y)".
            ')' => count(')') > count('('),
            ']' => count(']') > count('['),
            '}' => count('}') > count('{'),
            _ => false,
        };
        if !extra {
            break;
        }
        url = &url[..url.len() - c.len_utf8()];
    }
    let host = url.get(after..).map_or("", |_| host_of(url));
    let ok = url.len() <= MAX_URL && host.chars().any(char::is_alphanumeric);
    (ok && !host.starts_with('-')).then_some(url)
}

/// Characters no address goes on after: spaces and quotes, `\` (browsers read it as `/`,
/// so the site would not be the one shown), and invisible characters that can make an
/// address look like another one.
fn ends_url(c: char) -> bool {
    c.is_whitespace()
        || c.is_control()
        || matches!(c, '<' | '>' | '"' | '`' | '\\' | '|' | '“')
        || matches!(c, '\u{ad}' | '\u{61c}' | '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}')
        || matches!(c, '\u{2060}'..='\u{206f}' | '\u{feff}' | '\u{fff9}'..='\u{fffb}')
}

/// The site an address goes to: "example.com" from "https://user@example.com:8080/x?y".
pub fn host_of(url: &str) -> &str {
    let rest = url.split_once("://").map_or(url, |(_, r)| r);
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    let host = authority.rsplit('@').next().unwrap_or("");
    if host.starts_with('[') {
        // Without its end it is no address (and must not be cut after it).
        return host.find(']').map_or("", |end| &host[..=end]);
    }
    host.split(':').next().unwrap_or("")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_address_ends_where_the_sentence_goes_on() {
        for (text, url) in [
            ("https://a.se", "https://a.se"),
            ("https://a.se/x?y=1&z=2#q, and", "https://a.se/x?y=1&z=2#q"),
            ("https://a.se/x).", "https://a.se/x"),
            ("https://a.se/x_(y)", "https://a.se/x_(y)"),
            ("https://a.se/x_(y))", "https://a.se/x_(y)"),
            ("HTTP://a.se/å**", "HTTP://a.se/å"),
            ("http://localhost:8080/\nnext", "http://localhost:8080/"),
            ("https://a.se\\@b.se", "https://a.se"),
            ("https://a.se/\u{202e}gnp.exe", "https://a.se/"),
        ] {
            assert_eq!(url_at(text), Some(url), "{text:?}");
        }
    }

    #[test]
    fn only_web_addresses() {
        for bad in [
            "file:///etc/passwd",
            "javascript:alert(1)",
            "ftp://x.se",
            "https://",
            "https://)",
            "https:// a.se",
            "https://-x",
            "https:/a.se",
            "http://[server",
            "http://[server:8080/x",
            "http",
            "å",
            "",
        ] {
            assert_eq!(url_at(bad), None, "{bad:?}");
        }
        assert_eq!(
            url_at(&format!("https://a.se/{}", "x".repeat(MAX_URL))),
            None
        );
    }

    #[test]
    fn hosts() {
        assert_eq!(host_of("https://u:p@www.ex.se:81/x"), "www.ex.se");
        assert_eq!(host_of("https://bank.se@evil.com/"), "evil.com");
        assert_eq!(host_of("http://[::1]:80/"), "[::1]");
        assert_eq!(host_of("http://[::1"), "");
    }
}
