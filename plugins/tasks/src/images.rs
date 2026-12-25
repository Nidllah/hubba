//! Picture files for tasks: `<data>/plugins/tasks/images/<id>.png`.
//!
//! The board (`tasks.json`) only holds a small [`Image`] entry per picture; the PNG itself
//! is a file here, named after the hash of its bytes, so the same picture is stored once
//! and a file never changes once written. Pictures are kept as PNG (screenshots stay sharp)
//! and made smaller only when a PNG would be over [`MAX_PNG`], so they can be synced.

use std::path::{Path, PathBuf};

use base64::Engine;
use hubba_core::sync::hash64;
use hubba_core::time::now_unix;
use image::imageops::{flip_horizontal_in_place, rotate180, rotate270, rotate90};
use image::metadata::Orientation;
use image::{DynamicImage, ImageDecoder, ImageFormat, ImageReader, RgbaImage};

use crate::model::Image;

/// Largest PNG kept. Synced pictures travel as base64 text in a 3 MB message.
pub const MAX_PNG: usize = 2 * 1024 * 1024;

#[derive(Clone)]
pub struct Images {
    dir: PathBuf,
}

/// Picture ids are 16 lowercase hex characters (a file name we made ourselves).
pub fn valid_id(id: &str) -> bool {
    id.len() == 16 && id.bytes().all(|b| b.is_ascii_hexdigit())
}

impl Images {
    pub fn new(dir: impl Into<PathBuf>) -> Self {
        Self { dir: dir.into() }
    }

    pub fn path(&self, id: &str) -> Option<PathBuf> {
        valid_id(id).then(|| self.dir.join(format!("{id}.png")))
    }

    pub fn has(&self, id: &str) -> bool {
        self.path(id).is_some_and(|p| p.is_file())
    }

    /// The PNG bytes of a picture.
    pub fn read(&self, id: &str) -> Result<Vec<u8>, String> {
        let p = self
            .path(id)
            .ok_or_else(|| format!("bad image id `{id}`"))?;
        std::fs::read(&p).map_err(|e| format!("picture {id} is not on this computer: {e}"))
    }

    /// Save a picture from raw RGBA pixels (what the clipboard gives).
    pub fn save_rgba(&self, w: u32, h: u32, rgba: Vec<u8>) -> Result<Image, String> {
        let img = RgbaImage::from_raw(w, h, rgba).ok_or("the picture's size doesn't add up")?;
        self.save_image(img)
    }

    /// Save a picture from an encoded file (PNG or JPEG), e.g. from an agent.
    pub fn save_encoded(&self, bytes: &[u8]) -> Result<Image, String> {
        let img = upright(bytes).map_err(|e| format!("not a PNG or JPEG picture: {e}"))?;
        self.save_image(img)
    }

    fn save_image(&self, mut img: RgbaImage) -> Result<Image, String> {
        if img.width() == 0 || img.height() == 0 {
            return Err("the picture is empty".into());
        }
        let mut png = encode_png(&img)?;
        // Too big to sync: make it smaller step by step (rare for screenshots).
        while png.len() > MAX_PNG && img.width() > 64 && img.height() > 64 {
            let (w, h) = (img.width() * 3 / 4, img.height() * 3 / 4);
            img = image::imageops::resize(&img, w, h, image::imageops::FilterType::Triangle);
            png = encode_png(&img)?;
        }
        let id = self.save_png(&png)?;
        Ok(Image {
            id,
            w: img.width(),
            h: img.height(),
            at: now_unix(),
            removed: false,
        })
    }

    /// Write PNG bytes under their hash (atomic; does nothing if already there and whole).
    fn save_png(&self, png: &[u8]) -> Result<String, String> {
        let id = format!("{:016x}", hash64(png));
        let path = self.dir.join(format!("{id}.png"));
        if std::fs::read(&path).map_or(true, |there| there != png) {
            write_atomic(&self.dir, &path, png)
                .map_err(|e| format!("could not save the picture: {e}"))?;
        }
        Ok(id)
    }

    /// A picture another device sent (base64 PNG). Kept only if its bytes match `id`.
    pub fn save_synced(&self, id: &str, base64_png: &str) -> Result<(), String> {
        let png = base64::engine::general_purpose::STANDARD
            .decode(base64_png.trim())
            .map_err(|e| e.to_string())?;
        if format!("{:016x}", hash64(&png)) != id {
            return Err("picture doesn't match its id".into());
        }
        self.save_png(&png).map(|_| ())
    }

    /// The picture as base64 text, to send to another device or an agent.
    pub fn base64(&self, id: &str) -> Result<String, String> {
        Ok(base64::engine::general_purpose::STANDARD.encode(self.read(id)?))
    }
}

/// Decode a PNG file into RGBA pixels: (width, height, pixels), made smaller to fit in
/// the given width and height if needed. Slow for big pictures, so the board does it
/// on a background thread.
pub fn decode(path: &Path, (max_w, max_h): (u32, u32)) -> Result<(u32, u32, Vec<u8>), String> {
    let mut img = image::open(path).map_err(|e| e.to_string())?;
    if img.width() > max_w || img.height() > max_h {
        img = img.resize(max_w, max_h, image::imageops::FilterType::Triangle);
    }
    let img = img.into_rgba8();
    Ok((img.width(), img.height(), img.into_raw()))
}

/// Decode a picture file. Photos say which way up they are, as phones store them the way
/// the sensor saw them: turned here, since a PNG doesn't keep that.
fn upright(bytes: &[u8]) -> image::ImageResult<RgbaImage> {
    let mut decoder = ImageReader::new(std::io::Cursor::new(bytes))
        .with_guessed_format()?
        .into_decoder()?;
    let orientation = decoder.orientation()?;
    let img = DynamicImage::from_decoder(decoder)?.into_rgba8();
    Ok(turned(img, orientation))
}

/// `DynamicImage::apply_orientation` would do, but brings code for every kind of pixel.
fn turned(mut img: RgbaImage, orientation: Orientation) -> RgbaImage {
    match orientation {
        Orientation::NoTransforms => img,
        Orientation::Rotate90 => rotate90(&img),
        Orientation::Rotate180 => rotate180(&img),
        Orientation::Rotate270 => rotate270(&img),
        mirrored => {
            flip_horizontal_in_place(&mut img);
            match mirrored {
                Orientation::FlipVertical => rotate180(&img),
                Orientation::Rotate90FlipH => rotate270(&img),
                Orientation::Rotate270FlipH => rotate90(&img),
                _ => img,
            }
        }
    }
}

fn encode_png(img: &RgbaImage) -> Result<Vec<u8>, String> {
    let mut out = std::io::Cursor::new(Vec::new());
    img.write_to(&mut out, ImageFormat::Png)
        .map_err(|e| format!("could not store the picture: {e}"))?;
    Ok(out.into_inner())
}

fn write_atomic(dir: &Path, path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    let tmp = path.with_extension(format!("tmp{}", std::process::id()));
    let mut file = std::fs::File::create(&tmp)?;
    std::io::Write::write_all(&mut file, bytes)?;
    // On the disk before it gets its name: after a power cut it would else be there, but
    // empty, and hubba would never ask another device for it again.
    file.sync_all()?;
    drop(file);
    std::fs::rename(&tmp, path)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("hubba-img-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        d
    }

    #[test]
    fn save_read_and_sync() {
        let d = dir("a");
        let store = Images::new(&d);
        let px: Vec<u8> = (0..4 * 30 * 20).map(|i| (i % 256) as u8).collect();
        let img = store.save_rgba(30, 20, px.clone()).unwrap();
        assert!(valid_id(&img.id));
        assert_eq!((img.w, img.h), (30, 20));
        assert!(store.has(&img.id));
        // Same picture again: same id, one file.
        assert_eq!(store.save_rgba(30, 20, px).unwrap().id, img.id);
        let path = store.path(&img.id).unwrap();
        let (w, h, back) = decode(&path, (30, 20)).unwrap();
        assert_eq!((w, h, back.len()), (30, 20, 30 * 20 * 4));
        // As a thumbnail: smaller, same shape; never made bigger.
        let (w, h, back) = decode(&path, (15, 15)).unwrap();
        assert_eq!((w, h, back.len()), (15, 10, 15 * 10 * 4));
        assert_eq!(decode(&path, (240, 160)).unwrap().0, 30);

        // Another device receives it.
        let other = Images::new(dir("b"));
        let b64 = store.base64(&img.id).unwrap();
        assert!(other.save_synced("0000000000000000", &b64).is_err());
        other.save_synced(&img.id, &b64).unwrap();
        assert_eq!(other.read(&img.id).unwrap(), store.read(&img.id).unwrap());

        // A file a power cut left empty is written again.
        std::fs::write(other.path(&img.id).unwrap(), b"").unwrap();
        other.save_synced(&img.id, &b64).unwrap();
        assert_eq!(other.read(&img.id).unwrap(), store.read(&img.id).unwrap());

        // An agent hands in a PNG file.
        let png = store.read(&img.id).unwrap();
        assert_eq!(other.save_encoded(&png).unwrap().id, img.id);
        assert!(other.save_encoded(b"not a picture").is_err());
        assert!(store.path("../../etc/passwd").is_none());
        let _ = std::fs::remove_dir_all(&d);
    }

    /// A photo taken with the phone upright was saved lying on its side.
    #[test]
    fn a_photo_is_turned_the_right_way_up() {
        let d = dir("photo");
        let mut jpeg = std::io::Cursor::new(Vec::new());
        image::RgbImage::new(40, 20)
            .write_to(&mut jpeg, ImageFormat::Jpeg)
            .unwrap();
        // EXIF, right after the start of the file: orientation 6, "turn it to the right".
        let exif = b"\xff\xe1\x00\x22Exif\0\0MM\0\x2a\0\0\0\x08\0\x01\x01\x12\0\x03\0\0\0\x01\0\x06\0\0\0\0\0\0";
        let mut photo = jpeg.into_inner();
        photo.splice(2..2, exif.iter().copied());
        let img = Images::new(&d).save_encoded(&photo).unwrap();
        assert_eq!((img.w, img.h), (20, 40));
        for way in (1..=8).filter_map(Orientation::from_exif) {
            let img = RgbaImage::from_fn(3, 2, |x, y| image::Rgba([x as u8, y as u8, 0, 9]));
            let mut right = DynamicImage::from(img.clone());
            right.apply_orientation(way);
            assert_eq!(turned(img, way), right.into_rgba8(), "{way:?}");
        }
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn huge_pictures_are_made_smaller() {
        let d = dir("big");
        let store = Images::new(&d);
        // Noise doesn't compress: 1500x1500 is ~9 MB as PNG.
        let mut x: u32 = 1;
        let px: Vec<u8> = (0..1500 * 1500 * 4)
            .map(|_| {
                x ^= x << 13;
                x ^= x >> 17;
                x ^= x << 5;
                x as u8
            })
            .collect();
        let img = store.save_rgba(1500, 1500, px).unwrap();
        assert!(img.w < 1500);
        assert!(store.read(&img.id).unwrap().len() <= MAX_PNG);
        let _ = std::fs::remove_dir_all(&d);
    }
}
