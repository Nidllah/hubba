//! Pictures of the person's own behind the page (T-260). hubba keeps a copy of its own in
//! `<data>/backgrounds`, no bigger than it is ever shown, so the file they picked can be
//! moved or deleted afterwards.

use std::io::Cursor;
use std::path::{Path, PathBuf};

use image::codecs::jpeg::JpegEncoder;
use image::{DynamicImage, ImageDecoder, ImageReader};

/// As wide and high as a copy gets. The themes' own pictures are 2560 wide.
const MOST: u32 = 2560;
/// The biggest file hubba opens. While it is read, a picture takes a lot more memory.
const MOST_BYTES: u64 = 60_000_000;
const MOST_SIDE: u32 = 16_000;
/// Smaller than this it would only be a blur.
const LEAST: u32 = 200;

fn folder(data_dir: &Path) -> PathBuf {
    data_dir.join("backgrounds")
}

/// Where the copy called `name` is. `None` when the name is not one of [`add`]'s: the
/// settings file can be changed by hand, and a path there must not lead anywhere else.
pub fn path(data_dir: &Path, name: &str) -> Option<PathBuf> {
    let plain = |c: char| c.is_ascii_alphanumeric() || c == '-';
    let stem = name.strip_suffix(".jpg")?;
    (!stem.is_empty() && stem.chars().all(plain)).then(|| folder(data_dir).join(name))
}

/// Copy a picture into hubba's folder. Returns the copy's name.
pub fn add(data_dir: &Path, theme: &str, file: &Path) -> Result<String, String> {
    let read = |e: std::io::Error| format!("The picture can't be read: {e}");
    if std::fs::metadata(file).map_err(read)?.len() > MOST_BYTES {
        return Err("The picture is too big. Pick one under 60 MB.".to_owned());
    }
    let bytes = std::fs::read(file).map_err(read)?;
    let picture = open(&bytes)?;
    if picture.width().max(picture.height()) < LEAST {
        return Err("The picture is too small for a background.".to_owned());
    }
    let picture = if picture.width().max(picture.height()) > MOST {
        picture.thumbnail(MOST, MOST)
    } else {
        picture
    };
    let mut jpeg = Vec::new();
    JpegEncoder::new_with_quality(&mut jpeg, 88)
        .encode_image(&picture.into_rgb8())
        .map_err(|e| format!("The picture can't be saved: {e}"))?;
    let save = |e: std::io::Error| format!("The picture can't be saved: {e}");
    std::fs::create_dir_all(folder(data_dir)).map_err(save)?;
    // A name of its own each time: that is how an open window sees that it changed.
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis());
    let name = format!("{theme}-{stamp}.jpg");
    std::fs::write(folder(data_dir).join(&name), jpeg).map_err(save)?;
    Ok(name)
}

/// The picture as it is meant to be seen: a phone's photo often lies on its side in the file.
fn open(bytes: &[u8]) -> Result<DynamicImage, String> {
    let no = |_| "That file is not a picture hubba can open. Pick a JPG or a PNG.".to_owned();
    let mut reader = ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .map_err(|e| format!("The picture can't be read: {e}"))?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(MOST_SIDE);
    limits.max_image_height = Some(MOST_SIDE);
    reader.limits(limits);
    let mut decoder = reader.into_decoder().map_err(no)?;
    let turned = decoder.orientation().ok();
    let mut picture = DynamicImage::from_decoder(decoder).map_err(no)?;
    if let Some(turned) = turned {
        picture.apply_orientation(turned);
    }
    Ok(picture)
}

/// Delete a copy that is no longer used.
pub fn remove(data_dir: &Path, name: &str) {
    if let Some(path) = path(data_dir, name) {
        let _ = std::fs::remove_file(path);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("hubba-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn a_picture_is_copied_smaller_and_can_be_removed() {
        let dir = temp("backgrounds");
        let file = dir.join("mine.png");
        image::RgbImage::new(3000, 1000).save(&file).unwrap();
        let name = add(&dir, "fjord", &file).unwrap();
        let copy = path(&dir, &name).unwrap();
        assert_eq!(image::image_dimensions(&copy).unwrap(), (2560, 853));
        remove(&dir, &name);
        assert!(!copy.exists());
        assert!(file.exists(), "the person's own file is left alone");

        std::fs::write(&file, "not a picture").unwrap();
        assert!(add(&dir, "fjord", &file).unwrap_err().contains("JPG"));
        image::RgbImage::new(40, 40).save(&file).unwrap();
        assert!(add(&dir, "fjord", &file).unwrap_err().contains("small"));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_name_never_leads_out_of_the_folder() {
        let dir = Path::new("data");
        assert!(path(dir, "fjord-123.jpg").is_some());
        for name in [
            "../settings.json",
            "../x.jpg",
            "a/b.jpg",
            "a\\b.jpg",
            ".jpg",
            "x.png",
            "",
        ] {
            assert_eq!(path(dir, name), None, "{name}");
        }
    }
}
