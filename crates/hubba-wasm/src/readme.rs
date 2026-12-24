//! What a plugin's README says it is for: its first lines and up to three pictures, shown
//! beside what the plugin wants before the person installs it.
//!
//! It is somebody's advertisement. So it is plain text, clearly apart from hubba's own words,
//! and everything comes from GitHub: a picture on another server would tell that server who
//! is looking. A README that is missing or broken never stops an install.

use std::time::{Duration, Instant};

use hubba_core::egui::ColorImage;

use crate::clean;
use crate::github::{self, Fetch, Release};

const MOST_TEXT: usize = 700;
const MOST_PICTURES: usize = 3;
const README: u64 = 512 << 10;
const PICTURE: u64 = 5 << 20;
/// Pictures are kept at most this large: twice what the dialog shows, for sharp screens.
const WIDEST: u32 = 960;
const HIGHEST: u32 = 960;
/// No more pictures are started after this.
const PATIENCE: Duration = Duration::from_secs(8);

#[derive(Default)]
pub struct Story {
    /// One paragraph or list item each.
    pub text: Vec<String>,
    pub pictures: Vec<ColorImage>,
}

/// The README as it was when `release` was made.
pub fn fetch(web: &dyn Fetch, release: &Release) -> Story {
    let start = Instant::now();
    let Ok(readme) = github::readme(web, release, README) else {
        return Story::default();
    };
    let (text, paths) = read(&String::from_utf8_lossy(&readme));
    let pictures = paths
        .iter()
        .take_while(|_| start.elapsed() < PATIENCE)
        .filter_map(|p| github::file(web, release, p, PICTURE).ok())
        .filter_map(|bytes| picture(&bytes))
        .collect();
    Story { text, pictures }
}

/// The text before the first section, and the pictures anywhere in it (paths in the
/// repository).
fn read(markdown: &str) -> (Vec<String>, Vec<String>) {
    let (mut text, mut paths) = (vec![String::new()], Vec::new());
    let (mut code, mut comment, mut intro) = (false, false, true);
    for line in markdown.lines() {
        let line = line.trim();
        if line.starts_with("```") || line.starts_with("~~~") {
            code = !code;
            continue;
        }
        comment |= line.starts_with("<!--");
        if code || comment {
            comment &= !line.contains("-->");
            continue;
        }
        let words = without_pictures(line, &mut paths);
        if line.starts_with('#') {
            // The title may come first; the next heading ends the introduction.
            intro &= text.iter().all(String::is_empty);
            continue;
        }
        let item = ["- ", "* ", "+ "]
            .iter()
            .find_map(|mark| words.strip_prefix(mark));
        let words = plain(item.unwrap_or(&words));
        if !intro || line.starts_with('|') || line.starts_with("---") || line.starts_with("===") {
            continue;
        }
        if item.is_some() {
            text.push(format!("• {words}"));
        } else if words.is_empty() {
            text.push(String::new());
        } else if let Some(last) = text.last_mut() {
            if !last.is_empty() {
                last.push(' ');
            }
            last.push_str(&words);
        }
    }
    let mut room = MOST_TEXT;
    let mut short = Vec::new();
    for t in text {
        let t = clean::line(&t, room);
        if t.is_empty() {
            continue;
        }
        room = room.saturating_sub(t.chars().count());
        short.push(t);
        if room == 0 {
            break;
        }
    }
    paths.truncate(MOST_PICTURES);
    (short, paths)
}

/// `line` without its pictures, `![…](path)` and `<img src="path">`, which go to `paths`.
fn without_pictures(line: &str, paths: &mut Vec<String>) -> String {
    let mut add = |path: &str| {
        let path = path.split_whitespace().next().unwrap_or_default();
        if let Some(p) = path_of(path).filter(|p| !paths.contains(p)) {
            paths.push(p);
        }
    };
    let (mut out, mut rest) = (String::new(), line);
    while let Some(at) = rest.find("![") {
        let Some((path, after)) = rest[at..]
            .split_once("](")
            .and_then(|(_, r)| r.split_once(')'))
        else {
            break;
        };
        add(path);
        out.push_str(&rest[..at]);
        rest = after;
    }
    out.push_str(rest);
    // Other tags only say how it looks.
    let (mut words, mut rest) = (String::new(), out.as_str());
    while let Some((before, (tag, after))) = rest
        .split_once('<')
        .and_then(|(b, r)| Some((b, r.split_once('>')?)))
    {
        words.push_str(before);
        if let Some(src) = tag
            .strip_prefix("img ")
            .and_then(|t| t.split_once("src=\""))
            .and_then(|(_, r)| r.split_once('"'))
        {
            add(src.0);
        }
        rest = after;
    }
    words.push_str(rest);
    words.trim().to_owned()
}

/// A PNG or JPEG file in the repository; anything else is left out.
fn path_of(link: &str) -> Option<String> {
    let path = link.split(['?', '#']).next()?.trim_start_matches("./");
    let path = path.trim_start_matches('/');
    let (_, end) = path.rsplit_once('.')?;
    let kind = ["png", "jpg", "jpeg"]
        .iter()
        .any(|k| end.eq_ignore_ascii_case(k));
    let inside = !path.contains(':')
        && !link.starts_with("//")
        && !path.to_ascii_lowercase().contains("%2e")
        && !path.split('/').any(|p| p == "..");
    (kind && inside).then(|| path.to_owned())
}

/// Text without the signs that make links, bold and code.
fn plain(s: &str) -> String {
    let (mut out, mut rest) = (String::new(), s);
    while let Some((before, after)) = rest.split_once('[') {
        out.push_str(before);
        let link = after
            .split_once("](")
            .and_then(|(name, r)| Some((name, r.split_once(')')?.1)));
        rest = if let Some((name, after)) = link {
            out.push_str(name);
            after
        } else {
            out.push('[');
            after
        };
    }
    out.push_str(rest);
    out.replace("**", "").replace("__", "").replace('`', "")
}

/// Decode and shrink a picture. A broken one is no picture.
fn picture(bytes: &[u8]) -> Option<ColorImage> {
    let decode = || {
        let mut reader = image::ImageReader::new(std::io::Cursor::new(bytes))
            .with_guessed_format()
            .ok()?;
        let mut limits = image::Limits::default();
        limits.max_image_width = Some(8000);
        limits.max_image_height = Some(8000);
        limits.max_alloc = Some(256 << 20);
        reader.limits(limits);
        let mut img = reader.decode().ok()?;
        if img.width() > WIDEST || img.height() > HIGHEST {
            img = img.resize(WIDEST, HIGHEST, image::imageops::FilterType::Triangle);
        }
        let img = img.into_rgba8();
        let size = [img.width() as usize, img.height() as usize];
        // Lines and dots are no pictures (and are often there to count visitors).
        (size[0] >= 32 && size[1] >= 32)
            .then(|| ColorImage::from_rgba_unmultiplied(size, img.as_raw()))
    };
    std::panic::catch_unwind(decode).ok().flatten()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_first_lines_and_the_pictures() {
        let (text, pictures) = read(
            "<!-- hidden -->\n# Lamps ![logo](logo.svg)\n\n\
             [![build](https://ci.example.com/x.png)](https://ci.example.com)\n\
             <p align=\"center\"><img width=\"400\" src=\"docs/one.png\" alt=\"\"></p>\n\n\
             Every **lamp** in your\n[Home Assistant](https://home-assistant.io), in `hubba`.\n\n\
             - Dim them\n* Rooms\n\n```\n# not a heading ![x](no.png)\n```\n\
             ## Install\n\nRun this [now].\n\n![Rooms](./docs/two.JPG \"Rooms\")\n\
             ![far](https://evil.com/a.png) ![up](../../x.png) ![](//evil.com/b.png) ![](docs/one.png)\n",
        );
        assert_eq!(
            text,
            [
                "Every lamp in your Home Assistant, in hubba.",
                "• Dim them",
                "• Rooms"
            ]
        );
        assert_eq!(pictures, ["docs/one.png", "docs/two.JPG"]);
    }

    #[test]
    fn strange_readmes() {
        for odd in [
            "",
            "#",
            "![",
            "<",
            "[](",
            "![](",
            "<img src=\"",
            "```",
            "[a](b",
            "å[ö](ä)<é>",
        ] {
            let _ = read(odd);
        }
        assert_eq!(plain("a [b] c"), "a [b] c");
        // Nothing the person can't see, and no wall of text.
        let (text, _) = read(&format!(
            "Hi\u{202e}\u{200b} there\n\n{}",
            "word ".repeat(1000)
        ));
        assert_eq!(text[0], "Hi there");
        assert!(text.concat().chars().count() < MOST_TEXT + 10);
        assert!(text[1].ends_with('…'));
    }

    #[test]
    fn pictures_are_shrunk_and_broken_ones_left_out() {
        let png = |w, h| {
            let mut out = std::io::Cursor::new(Vec::new());
            let img = image::RgbaImage::from_pixel(w, h, image::Rgba([1, 2, 3, 255]));
            img.write_to(&mut out, image::ImageFormat::Png).unwrap();
            out.into_inner()
        };
        assert_eq!(picture(&png(1920, 960)).unwrap().resolution(), [960, 480]);
        assert!(picture(&png(1, 1)).is_none());
        assert!(picture(&png(9000, 40)).is_none());
        let mut broken = png(100, 100);
        broken.truncate(60);
        assert!(picture(&broken).is_none());
        assert!(picture(b"<svg/>").is_none());
    }
}
