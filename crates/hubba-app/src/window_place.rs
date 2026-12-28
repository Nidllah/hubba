//! The window opens where it was, as big as it was (T-239). Saved in `<data>/window.json`
//! on this computer only, half a second after the person let go of the window: hubba may be
//! ended without a word (an update, the computer shutting down).

use std::path::Path;
use std::time::{Duration, Instant};

use eframe::egui::{self, Pos2, Rect, Vec2, ViewportCommand, ViewportInfo};
use egui_winit::winit;
use hubba_core::JsonStore;
use winit::dpi::PhysicalPosition;
use winit::window::Window;

/// The window's size the first time, and its smallest.
const FIRST: Vec2 = Vec2::new(1280.0, 800.0);
const SMALLEST: Vec2 = Vec2::new(640.0, 480.0);
/// A window that still changes is being dragged, or on its way to being maximized.
const SETTLED: Duration = Duration::from_millis(500);

/// Where the window is, and how big. While it is maximized: where it goes back to.
#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, PartialEq, Debug)]
#[serde(default)]
struct Place {
    /// The corner of its frame, in the screen's own pixels. `None`: never known (Wayland
    /// doesn't tell).
    #[serde(skip_serializing_if = "Option::is_none")]
    corner: Option<[i32; 2]>,
    /// Without its frame, in points: as big on a screen that enlarges more.
    size: [f32; 2],
    maximized: bool,
    /// How much hubba is enlarged (Ctrl and +).
    zoom: f32,
}

impl Default for Place {
    fn default() -> Self {
        Self {
            corner: None,
            size: FIRST.into(),
            maximized: false,
            zoom: 1.0,
        }
    }
}

impl Place {
    /// What can be used of it: the file may have been changed by hand.
    fn checked(self) -> Self {
        let sane = |v: f32, least: f32, first: f32| {
            if v.is_finite() {
                v.clamp(least, 20_000.0)
            } else {
                first
            }
        };
        Self {
            size: [
                sane(self.size[0], SMALLEST.x, FIRST.x),
                sane(self.size[1], SMALLEST.y, FIRST.y),
            ],
            zoom: if self.zoom.is_finite() {
                self.zoom.clamp(0.2, 5.0)
            } else {
                1.0
            },
            ..self
        }
    }

    /// The window as it is now; `self` is what was saved last. `None` while it can't be
    /// told (minimized).
    fn now(self, info: &ViewportInfo, zoom: f32) -> Option<Self> {
        if info.minimized == Some(true) || info.fullscreen == Some(true) {
            return None;
        }
        let scale = info.native_pixels_per_point?;
        let inner = info.inner_rect?;
        if inner.width() < 1.0 || inner.height() < 1.0 {
            return None;
        }
        let outer = info.outer_rect.map(|r| r * (scale * zoom));
        let corner = outer.map(|r| [r.min.x.round() as i32, r.min.y.round() as i32]);
        // A Mac is asked only once (egui would hang there).
        if info.maximized == Some(true) && !cfg!(target_os = "macos") {
            // Maximized on another screen than it was on: it opens there.
            let moved = outer.filter(|now| {
                self.corner
                    .is_none_or(|c| !now.contains(self.on_screen(c, scale).center()))
            });
            let corner = moved.map(|now| {
                let size = Vec2::from(self.size) * scale;
                let min = (now.center() - size / 2.0).max(now.min);
                [min.x.round() as i32, min.y.round() as i32]
            });
            return Some(Self {
                corner: corner.or(self.corner),
                maximized: true,
                zoom,
                ..self
            });
        }
        Some(Self {
            corner,
            // Not a long tail of decimals in the file.
            size: (inner.size() * zoom).round().into(),
            maximized: false,
            zoom,
        })
    }

    fn on_screen(self, corner: [i32; 2], scale: f32) -> Rect {
        let min = Pos2::new(corner[0] as f32, corner[1] as f32);
        Rect::from_min_size(min, Vec2::from(self.size) * scale)
    }
}

/// Where a window of `size` pixels that was at `corner` can be on these screens (the main
/// one first): there, if its title bar can be reached with the mouse. If not, that screen
/// isn't connected any more, and it goes in the middle of the main one.
fn reachable(corner: Pos2, size: Vec2, screens: &[Rect]) -> Option<Pos2> {
    let title = Rect::from_min_size(corner, Vec2::new(size.x, 30.0));
    let seen = |s: &Rect| {
        let part = s.intersect(title);
        part.width() >= 100.0 && part.height() >= 20.0
    };
    if screens.iter().any(seen) {
        return Some(corner);
    }
    let main = screens.first()?;
    Some((main.center() - size / 2.0).max(main.min))
}

pub struct WindowPlace {
    store: JsonStore<Place>,
    /// What isn't saved yet, and since when it is so.
    new: Option<(Place, Instant)>,
    /// Maximize it when it has been shown: a Linux window can't be before.
    maximize: bool,
}

impl WindowPlace {
    pub fn load(data_dir: &Path) -> Self {
        let store = JsonStore::<Place>::open(data_dir.join("window.json")).without_history();
        let maximize = store.get().maximized && cfg!(target_os = "linux");
        Self {
            store,
            new: None,
            maximize,
        }
    }

    fn saved(&self) -> Place {
        self.store.get().checked()
    }

    /// How the window is made.
    pub fn builder(&self, viewport: egui::ViewportBuilder) -> egui::ViewportBuilder {
        let place = self.saved();
        let viewport = viewport
            .with_inner_size(place.size)
            .with_min_inner_size(SMALLEST);
        match place.corner {
            // Only so that Linux lets it have a place of its own: `restore` knows better.
            Some([x, y]) => viewport.with_position([x as f32, y as f32]),
            None => viewport,
        }
    }

    /// Call when the window is made, before it is shown.
    pub fn restore(&self, ctx: &egui::Context, window: &Window) {
        let place = self.saved();
        ctx.set_zoom_factor(place.zoom);
        if let Some([x, y]) = place.corner {
            let screens: Vec<Rect> = window
                .primary_monitor()
                .into_iter()
                .chain(window.available_monitors())
                .map(|m| {
                    let (at, size) = (m.position(), m.size());
                    Rect::from_min_size(
                        Pos2::new(at.x as f32, at.y as f32),
                        Vec2::new(size.width as f32, size.height as f32),
                    )
                })
                .collect();
            let size = Vec2::from(place.size) * window.scale_factor() as f32;
            let at = reachable(Pos2::new(x as f32, y as f32), size, &screens);
            if let Some(at) = at {
                window.set_outer_position(PhysicalPosition::new(at.x, at.y));
                // It may have come to a screen that enlarges things more or less.
                #[cfg(windows)]
                let _ = {
                    let [w, h] = place.size;
                    window.request_inner_size(winit::dpi::LogicalSize::new(w, h))
                };
            }
        }
        if place.maximized && cfg!(windows) {
            egui_winit::set_maximized(window, true);
        }
    }

    /// Every frame the window can be seen in: save what the person did with it.
    pub fn follow(&mut self, ctx: &egui::Context) {
        if std::mem::take(&mut self.maximize) {
            ctx.send_viewport_cmd(ViewportCommand::Maximized(true));
        }
        let zoom = ctx.zoom_factor();
        let saved = self.saved();
        let now = ctx.input(|i| saved.now(i.viewport(), zoom));
        if let Some(wait) = self.saw(now, Instant::now()) {
            ctx.request_repaint_after(wait);
        }
    }

    /// Returns how long until it is time to look again.
    fn saw(&mut self, place: Option<Place>, at: Instant) -> Option<Duration> {
        let place = place?;
        if place == *self.store.get() {
            self.new = None;
            return None;
        }
        let since = match self.new {
            Some((new, since)) if new == place => since,
            _ => at,
        };
        self.new = Some((place, since));
        let left = SETTLED.saturating_sub(at.duration_since(since));
        if left.is_zero() {
            self.save();
            return None;
        }
        Some(left)
    }

    /// Save now: hubba is about to hide or end.
    pub fn save(&mut self) {
        if let Some((place, _)) = self.new.take() {
            self.store.update(|p| *p = place);
        }
    }

    /// The window was hidden and is asked to show. On Linux it is a new one to the desktop
    /// then, which forgets where it was and that it was maximized.
    pub fn show_again(&mut self, ctx: &egui::Context) {
        if !cfg!(target_os = "linux") {
            return;
        }
        let place = self.saved();
        if let Some([x, y]) = place.corner {
            let at = Pos2::new(x as f32, y as f32) / ctx.pixels_per_point();
            ctx.send_viewport_cmd(ViewportCommand::OuterPosition(at));
        }
        self.maximize = place.maximized;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SCREEN: Rect = Rect {
        min: Pos2::ZERO,
        max: Pos2::new(1920.0, 1080.0),
    };

    fn dir(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("hubba-place-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// A window with its frame at these pixels, on a screen that enlarges `scale` times.
    fn window(x: f32, y: f32, w: f32, h: f32, scale: f32) -> ViewportInfo {
        let outer = Rect::from_min_size(Pos2::new(x, y), Vec2::new(w, h));
        ViewportInfo {
            native_pixels_per_point: Some(scale),
            outer_rect: Some(outer * (1.0 / scale)),
            inner_rect: Some(outer * (1.0 / scale)),
            ..Default::default()
        }
    }

    #[test]
    fn a_moved_window_is_saved_when_it_is_let_go() {
        let dir = dir("moved");
        let mut p = WindowPlace::load(&dir);
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        let see = |p: &mut WindowPlace, info: &ViewportInfo, ms| {
            let now = p.saved().now(info, 1.0);
            p.saw(now, at(ms))
        };
        assert!(see(&mut p, &window(10.0, 20.0, 900.0, 700.0, 1.0), 0).is_some());
        let last = window(-1500.0, 40.0, 1500.0, 900.0, 1.5);
        assert_eq!(see(&mut p, &last, 400), Some(SETTLED), "still moving");
        assert!(see(&mut p, &last, 700).is_some());
        assert_eq!(WindowPlace::load(&dir).saved(), Place::default());
        assert_eq!(see(&mut p, &last, 900), None);

        let back = WindowPlace::load(&dir).saved();
        assert_eq!(back.corner, Some([-1500, 40]));
        assert_eq!(back.size, [1000.0, 600.0]);

        // Ended before half a second had passed.
        see(&mut p, &window(5.0, 6.0, 800.0, 600.0, 1.0), 1000);
        p.save();
        assert_eq!(WindowPlace::load(&dir).saved().corner, Some([5, 6]));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    #[cfg(not(target_os = "macos"))]
    fn a_maximized_window_remembers_what_it_goes_back_to() {
        let before = Place {
            corner: Some([100, 50]),
            size: [1000.0, 700.0],
            ..Place::default()
        };
        let big = |x| ViewportInfo {
            maximized: Some(true),
            ..window(x, 0.0, 1920.0, 1080.0, 1.0)
        };
        let now = before.now(&big(0.0), 1.0).unwrap();
        assert_eq!(
            now,
            Place {
                maximized: true,
                ..before
            }
        );
        let other = before.now(&big(1920.0), 1.0).unwrap();
        assert_eq!(other.corner, Some([2380, 190]), "on the other screen");
        assert_eq!(other.now(&big(1920.0), 1.0), Some(other), "and stays so");
    }

    #[test]
    fn a_minimized_window_changes_nothing() {
        let info = ViewportInfo {
            minimized: Some(true),
            ..window(-32000.0, -32000.0, 160.0, 28.0, 1.0)
        };
        assert_eq!(Place::default().now(&info, 1.0), None);
        assert_eq!(Place::default().now(&ViewportInfo::default(), 1.0), None);
    }

    /// Enlarged with Ctrl and +, egui's points are bigger: the window isn't smaller.
    #[test]
    fn enlarging_hubba_is_remembered_and_leaves_the_size() {
        let mut info = window(0.0, 0.0, 1280.0, 800.0, 1.0);
        info.inner_rect = info.inner_rect.map(|r| r * (1.0 / 1.25));
        info.outer_rect = info.outer_rect.map(|r| r * (1.0 / 1.25));
        let now = Place::default().now(&info, 1.25).unwrap();
        assert_eq!((now.size, now.zoom), ([1280.0, 800.0], 1.25));
    }

    #[test]
    fn a_window_never_opens_where_it_cannot_be_reached() {
        let size = Vec2::new(1000.0, 700.0);
        let other = Rect::from_min_size(Pos2::new(-1920.0, 0.0), SCREEN.size());
        let at = Pos2::new(-1500.0, 100.0);
        assert_eq!(reachable(at, size, &[SCREEN, other]), Some(at));
        let middle = Some(Pos2::new(460.0, 190.0));
        assert_eq!(
            reachable(at, size, &[SCREEN]),
            middle,
            "that screen is gone"
        );
        assert_eq!(reachable(Pos2::new(300.0, -200.0), size, &[SCREEN]), middle);
        // Partly outside is how some people like it (and Windows' own edge is at -8).
        for near in [Pos2::new(-8.0, 0.0), Pos2::new(1700.0, 900.0)] {
            assert_eq!(reachable(near, size, &[SCREEN]), Some(near));
        }
        assert_eq!(reachable(at, size, &[]), None);
    }

    #[test]
    fn a_strange_file_still_gives_a_window() {
        let odd = r#"{"size": [1.0, 1e30], "zoom": 0.0, "corner": [3, 4], "new": true}"#;
        let p: Place = serde_json::from_str(odd).unwrap();
        let p = p.checked();
        assert_eq!(p.size, [SMALLEST.x, 20_000.0]);
        assert!((p.zoom - 0.2).abs() < f32::EPSILON);
    }
}
