//! The themes' pictures (T-260). hubba paints them itself, as big as the window needs them:
//! they are sharp on any screen, and take no room in the program file.
//!
//! A new theme with glass needs a file here and a line in [`painter`].

mod cabaret;
mod fjord;
mod folio;
mod offset;
mod paint;
mod relay;
mod sorbet;

use image::RgbImage;
use paint::Canvas;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Mutex;

/// Rows painted at a time. Few enough that a picture for a 4K screen takes little memory.
const BAND: u32 = 96;

fn painter(theme: &str) -> Option<fn(&mut Canvas)> {
    Some(match theme {
        "fjord" => fjord::paint,
        "relay" => relay::paint,
        "cabaret" => cabaret::paint,
        "folio" => folio::paint,
        "sorbet" => sorbet::paint,
        "offset" => offset::paint,
        _ => return None,
    })
}

/// How high a picture this wide is.
pub fn height(width: u32) -> u32 {
    (width * 9).div_ceil(16)
}

/// A theme's picture, `width` pixels wide. `None`: it has none, or `wanted` said no while it
/// was being painted.
pub fn paint(theme: &str, width: u32, wanted: impl Fn() -> bool + Sync) -> Option<RgbImage> {
    let painter = painter(theme)?;
    let height = height(width);
    let bands = height.div_ceil(BAND);
    // Leave a core for the window.
    let cores = std::thread::available_parallelism().map_or(1, |n| n.get() as u32);
    let threads = cores.saturating_sub(1).clamp(1, 4).min(bands);
    let mut picture = RgbImage::new(width, height);
    let rows = picture.chunks_mut((width * BAND * 3) as usize);
    let todo = Mutex::new((0..).step_by(BAND as usize).zip(rows));
    let done = AtomicU32::new(0);
    let work = || {
        let mut canvas = Canvas::new((width, height), BAND.min(height));
        while wanted() {
            let Some((start, rows)) = todo.lock().ok().and_then(|mut todo| todo.next()) else {
                return;
            };
            canvas.go_to(start);
            painter(&mut canvas);
            canvas.finish(rows);
            done.fetch_add(1, Ordering::Relaxed);
        }
    };
    std::thread::scope(|s| {
        let others: Vec<_> = (1..threads).map(|_| s.spawn(work)).collect();
        work();
        for other in others {
            // One that failed leaves a hole, and then there is no picture.
            let _ = other.join();
        }
    });
    (done.into_inner() == bands).then_some(picture)
}

#[cfg(test)]
mod tests {
    use super::*;
    use hubba_core::theme::THEMES;

    #[test]
    #[cfg_attr(miri, ignore)] // paints whole pictures
    fn every_theme_with_glass_has_a_picture() {
        for theme in THEMES {
            let picture = paint(theme.id, 320, || true);
            assert_eq!(picture.is_some(), theme.glass.is_some(), "{}", theme.id);
            if let Some(picture) = picture {
                assert_eq!(picture.dimensions(), (320, 180), "{}", theme.id);
            }
        }
    }

    #[test]
    #[cfg_attr(miri, ignore)] // paints whole pictures
    fn the_bands_fit_together() {
        // Soft shades all over: from one row to the next nothing changes much, unless
        // there is an edge in the picture. This column has none.
        let picture = paint("offset", 640, || true).unwrap();
        let rows: Vec<i32> = (0..360)
            .map(|y| picture.get_pixel(20, y)[1].into())
            .collect();
        assert!(
            rows.windows(2).all(|r| (r[0] - r[1]).abs() < 12),
            "{rows:?}"
        );
        // Lines go on across them: painted at once or in parts, a line is as wide.
        assert_eq!(paint("fjord", 640, || true), paint("fjord", 640, || true));
    }

    #[test]
    fn a_picture_nobody_wants_any_more_is_not_painted() {
        assert!(paint("fjord", 640, || false).is_none());
    }
}
