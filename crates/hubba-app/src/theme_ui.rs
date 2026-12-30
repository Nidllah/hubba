//! Settings → Appearance: a small picture of every theme (T-180), and the task board in the
//! two that are picked, with how much each tones down the details (T-192).

use std::path::Path;
use std::sync::mpsc::{self, Receiver, TryRecvError};

use eframe::egui::{self, pos2, vec2, Color32, Rect, RichText, Sense, Stroke, StrokeKind};
use hubba_core::theme::{self, hex, GlassAmount, Palette, Strength, Theme, ThemedText, THEMES};
use hubba_core::JsonStore;

use crate::backgrounds;
use crate::settings::{Settings, ACCENTS};
use crate::theme_preview::ThemePreview;

/// The themes to choose from, dark ones first. One is picked for each mode; the mode hubba
/// is in stays.
pub fn chooser(
    ui: &mut egui::Ui,
    p: &Palette,
    settings: &mut JsonStore<Settings>,
    small: &SmallPictures,
) {
    let mut pick = None;
    for (name, dark) in [("Dark", true), ("Light", false)] {
        ui.label(RichText::new(name).size(p.size.note).bold(p).color(p.muted));
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(GAP, 8.0);
            let size = tile_size(ui.available_width());
            for t in THEMES.iter().filter(|t| t.dark == dark) {
                let on = settings.get().theme_of(dark).id == t.id;
                let picture = small.of(t);
                if tile(ui, p, t, settings.get(), picture, on, size) {
                    pick = Some(*t);
                }
            }
        });
        ui.add_space(6.0);
    }
    if let Some(t) = pick {
        settings.update(|s| s.pick_theme(t));
    }
    let own = |dark| settings.get().theme_of(dark).is_hubbas_own();
    if own(true) || own(false) {
        accents(ui, p, settings);
    }
}

const GAP: f32 = 10.0;

/// Four beside each other, two in a narrow window.
fn tile_size(room: f32) -> egui::Vec2 {
    let columns = if room < 440.0 { 2.0 } else { 4.0 };
    let width = ((room - GAP * (columns - 1.0)) / columns).floor().max(90.0);
    vec2(width, (width * 0.66).round() + 30.0)
}

/// One theme: its picture and its name. True when it was clicked.
fn tile(
    ui: &mut egui::Ui,
    p: &Palette,
    t: &Theme,
    settings: &Settings,
    small: Option<egui::TextureId>,
    on: bool,
    size: egui::Vec2,
) -> bool {
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    resp.widget_info(|| {
        egui::WidgetInfo::selected(egui::Role::RadioButton, ui.is_enabled(), on, t.name)
    });
    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        let hot = resp.hovered() || resp.has_focus();
        let (fill, line) = if on {
            (p.accent.gamma_multiply(0.14), Stroke::new(2.0, p.accent))
        } else if hot {
            (p.chip, Stroke::new(1.0, p.muted))
        } else {
            (Color32::TRANSPARENT, Stroke::NONE)
        };
        painter.rect(rect, p.corner.card, fill, line, StrokeKind::Inside);
        let look = t.palette(hex(settings.accent), settings.strength_of(t.dark));
        let picture = Rect::from_min_max(
            rect.min + vec2(6.0, 6.0),
            pos2(rect.right() - 6.0, rect.bottom() - 28.0),
        );
        match small {
            Some(texture) => {
                let corner = f32::from(p.corner.card).min(6.0);
                let whole = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
                let shape = egui::epaint::RectShape::filled(picture, corner, Color32::WHITE)
                    .with_texture(texture, crop(whole, 16.0 / 9.0, picture.aspect_ratio()));
                painter.add(shape);
                let line = Stroke::new(1.0, p.line);
                painter.rect_stroke(picture, corner, line, StrokeKind::Inside);
            }
            None => miniature(painter, &look, picture, p.line),
        }
        let y = rect.bottom() - 15.0;
        let font = egui::FontId::new(p.size.row, hubba_core::fonts::theme_name(t));
        painter.text(
            pos2(rect.left() + 9.0, y),
            egui::Align2::LEFT_CENTER,
            t.name,
            font,
            p.text,
        );
        if on {
            let c = pos2(rect.right() - 15.0, y);
            painter.circle_filled(c, 7.0, p.accent);
            let tick = [vec2(-3.0, 0.2), vec2(-0.8, 2.4), vec2(3.2, -2.2)];
            painter.add(egui::Shape::line(
                tick.iter().map(|v| c + *v).collect(),
                Stroke::new(1.6, p.on_fill),
            ));
        }
    }
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
        .clicked()
}

/// The middle part of `whole` that has this shape, of a picture with another one.
fn crop(whole: Rect, picture: f32, wanted: f32) -> Rect {
    let part = (wanted / picture).min(1.0);
    let down = (picture / wanted).min(1.0);
    Rect::from_center_size(whole.center(), whole.size() * vec2(part, down))
}

/// hubba as small as a stamp, in the theme's colours: the sidebar and three columns.
fn miniature(painter: &egui::Painter, t: &Palette, rect: Rect, line: Color32) {
    let k = rect.width() / 160.0;
    let round = |r: u8| (f32::from(r) * k / 3.0).min(5.0);
    let frame = (6.0 * k).min(6.0);
    let bar = |x: f32, y: f32, w: f32, h: f32, color: Color32| {
        let r = Rect::from_min_size(rect.min + vec2(x, y) * k, vec2(w, h) * k);
        painter.rect_filled(r, 0.0, color);
    };
    painter.rect_filled(rect, frame, t.bg);
    let side = Rect::from_min_size(rect.min, vec2(30.0 * k, rect.height()));
    let left = egui::CornerRadius {
        nw: frame as u8,
        sw: frame as u8,
        ne: 0,
        se: 0,
    };
    painter.rect_filled(side, left, t.sidebar);
    painter.vline(side.right(), rect.y_range(), Stroke::new(1.0, t.line));
    let logo = Rect::from_min_size(rect.min + vec2(5.0, 7.0) * k, vec2(9.0, 9.0) * k);
    painter.rect_filled(logo, round(t.corner.nav).min(3.0), t.accent);
    bar(5.0, 25.0, 20.0, 4.5, t.accent);
    bar(5.0, 35.0, 20.0, 2.5, t.muted.gamma_multiply(0.6));

    let height = rect.height() / k;
    for column in 0..3u8 {
        let x = 38.0 + 40.0 * f32::from(column);
        let area = Rect::from_min_size(rect.min + vec2(x, 8.0) * k, vec2(35.0, height - 16.0) * k);
        painter.rect_filled(
            area,
            round(t.corner.column),
            t.board.columns[usize::from(column)],
        );
        bar(x + 4.0, 12.0, 14.0, 2.5, t.muted.gamma_multiply(0.8));
        for row in 0..(3 - column) {
            let y = 19.0 + 21.0 * f32::from(row);
            let open = column == 1 && row == 0;
            let card = Rect::from_min_size(rect.min + vec2(x + 3.5, y) * k, vec2(28.0, 17.0) * k);
            let (fill, edge) = if open {
                (t.board.card_selected, t.board.card_selected_line)
            } else {
                (t.board.card, t.board.card_line)
            };
            painter.rect(
                card,
                round(t.corner.card),
                fill,
                Stroke::new(1.0, edge),
                StrokeKind::Inside,
            );
            let title = if open { t.board.open_text } else { t.text };
            bar(x + 7.0, y + 5.0, 12.0, 2.5, title.gamma_multiply(0.85));
            if row == 0 && column < 2 {
                bar(x + 22.0, y + 5.0, 6.0, 2.5, t.high);
            }
        }
    }
    painter.rect_stroke(rect, frame, Stroke::new(1.0, line), StrokeKind::Inside);
}

/// The accent colour, for hubba's own two themes.
fn accents(ui: &mut egui::Ui, p: &Palette, settings: &mut JsonStore<Settings>) {
    let accent = settings.get().accent;
    ui.horizontal(|ui| {
        ui.label(RichText::new("Accent colour").color(p.muted));
        ui.add_space(4.0);
        for (c, name) in ACCENTS {
            let (r, resp) = ui.allocate_exact_size(vec2(24.0, 24.0), Sense::click());
            let on = accent == c;
            let radius = if on || resp.hovered() { 8.5 } else { 7.0 };
            ui.painter().circle_filled(r.center(), radius, hex(c));
            if on {
                ui.painter()
                    .circle_stroke(r.center(), 10.5, Stroke::new(1.5, p.text));
            }
            if resp
                .on_hover_text(name)
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .clicked()
            {
                settings.update(|s| s.accent = c);
            }
        }
    });
}

/// The previews on the Appearance page: dark, light. Empty while the page isn't open, so
/// their fonts and pictures don't stay in memory.
#[derive(Default)]
pub struct Previews {
    boards: [Option<ThemePreview>; 2],
    small: Option<SmallPictures>,
    /// A picture is being picked, for this theme.
    picking: Option<(&'static Theme, Receiver<Picked>)>,
    /// Why that didn't work.
    trouble: Option<(&'static str, String)>,
}

/// The name of hubba's copy of the picture, `None` if they changed their mind.
type Picked = Result<Option<String>, String>;

/// Each theme's own picture, as big as a stamp.
pub struct SmallPictures(Vec<(&'static str, egui::TextureHandle)>);

impl SmallPictures {
    fn load(ctx: &egui::Context) -> Self {
        let all = THEMES.iter().filter_map(|t| {
            let picture = image::load_from_memory(t.glass.as_ref()?.small).ok()?;
            let picture = picture.into_rgb8();
            let size = [picture.width() as usize, picture.height() as usize];
            let image = egui::ColorImage::from_rgb(size, &picture);
            let texture = ctx.load_texture("theme-small", image, egui::TextureOptions::LINEAR);
            Some((t.id, texture))
        });
        Self(all.collect())
    }

    fn of(&self, theme: &Theme) -> Option<egui::TextureId> {
        let own = self.0.iter().find(|(id, _)| *id == theme.id);
        own.map(|(_, texture)| texture.id())
    }
}

/// How wide the settings are when the previews are beside them.
pub const SETTINGS_W: f32 = 640.0;
pub const BESIDE_GAP: f32 = 22.0;

/// How wide the previews are beside the settings, on a page `room` wide. `None`: there is no
/// room for them there, they go under the themes.
pub fn beside(room: f32) -> Option<f32> {
    let left = room - SETTINGS_W - BESIDE_GAP;
    (left >= 420.0).then_some(left.min(700.0))
}

/// The task board in the dark and the light theme that are picked, each with its own
/// "Quieter details" (T-192). `beside` the settings they are under each other. Under the
/// themes they are side by side, so both are on the screen at the same time.
pub fn previews(
    ui: &mut egui::Ui,
    p: &Palette,
    settings: &mut JsonStore<Settings>,
    previews: &mut Previews,
    data_dir: &Path,
    beside: bool,
) {
    previews.take_picked(settings, data_dir);
    let quieter = MODES.map(|dark| !settings.get().theme_of(dark).is_hubbas_own());
    let about = if quieter.contains(&true) {
        "Quieter details tones down tags, numbers and small tools."
    } else {
        ""
    };
    theme::group(ui, p, "◆", "Preview", about, |ui| {
        if beside || ui.available_width() < 440.0 {
            for (i, dark) in MODES.into_iter().enumerate() {
                if i > 0 {
                    ui.add_space(8.0);
                }
                ui.horizontal(|ui| {
                    ui.set_min_height(44.0);
                    preview_name(ui, p, settings.get(), dark);
                    if quieter[i] {
                        let width = ui.available_width().min(250.0);
                        ui.add_space(ui.available_width() - width);
                        strength(ui, p, settings, dark, width);
                    }
                });
                previews.show(ui, p, settings.get(), data_dir, i);
                previews.amounts(ui, p, settings, data_dir, i);
            }
            return;
        }
        // Row by row, so the two pictures start at the same height.
        ui.columns(2, |uis| {
            for (ui, dark) in uis.iter_mut().zip(MODES) {
                ui.horizontal(|ui| preview_name(ui, p, settings.get(), dark));
            }
        });
        if quieter.contains(&true) {
            ui.columns(2, |uis| {
                for (i, ui) in uis.iter_mut().enumerate().filter(|(i, _)| quieter[*i]) {
                    let width = ui.available_width();
                    strength(ui, p, settings, MODES[i], width);
                }
            });
        }
        ui.columns(2, |uis| {
            for (i, ui) in uis.iter_mut().enumerate() {
                previews.show(ui, p, settings.get(), data_dir, i);
            }
        });
        ui.columns(2, |uis| {
            for (i, ui) in uis.iter_mut().enumerate() {
                previews.amounts(ui, p, settings, data_dir, i);
            }
        });
    });
}

/// Dark first, like the themes above. In the order of [`Previews`].
const MODES: [bool; 2] = [true, false];

impl Previews {
    /// Draw number `i` as wide as there is room.
    fn show(
        &mut self,
        ui: &mut egui::Ui,
        p: &Palette,
        settings: &Settings,
        data_dir: &Path,
        i: usize,
    ) {
        let theme = settings.theme_of(MODES[i]);
        let preview = match &mut self.boards[i] {
            Some(preview) if preview.theme() == theme.id => preview,
            old => old.insert(ThemePreview::new(ui.ctx(), theme)),
        };
        let width = ui.available_width().floor();
        let size = vec2(width, (width * 0.45).round().max(210.0));
        let glass = settings.glass(MODES[i], data_dir);
        preview.show(ui, p, (&settings.palette_of(MODES[i]), glass), size);
    }

    /// The pictures for the tiles, loaded the first time.
    pub fn small(&mut self, ctx: &egui::Context) -> &SmallPictures {
        self.small.get_or_insert_with(|| SmallPictures::load(ctx))
    }

    /// Under preview number `i`: how much of the picture shows, how clear the glass is, and a
    /// picture of one's own (T-260). Nothing for a theme without glass.
    fn amounts(
        &mut self,
        ui: &mut egui::Ui,
        p: &Palette,
        settings: &mut JsonStore<Settings>,
        data_dir: &Path,
        i: usize,
    ) {
        const BUTTON_W: f32 = 116.0;
        const APART: f32 = 18.0;
        let theme = settings.get().theme_of(MODES[i]);
        if theme.glass.is_none() {
            return;
        }
        ui.add_space(4.0);
        let room = ui.available_width();
        // The button beside the sliders, or under them.
        let wide = room >= 440.0;
        let sliders = if wide { room - BUTTON_W - APART } else { room };
        let width = ((sliders - APART) / 2.0).floor();
        let before = settings.get().amount_of(theme);
        let mut now = before;
        let mut done = false;
        let usual = GlassAmount::default();
        ui.push_id(("glass", theme.id), |ui| {
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = APART;
                for (name, ends, value, usual) in [
                    (
                        "Background",
                        ["Hidden", "Full"],
                        &mut now.background,
                        usual.background,
                    ),
                    ("Glass", ["Frosted", "Clear"], &mut now.glass, usual.glass),
                ] {
                    done |= slider(ui, p, width, (name, ends), value, usual);
                }
                if wide {
                    let button = |ui: &mut egui::Ui| {
                        ui.set_width(BUTTON_W);
                        ui.add_space(8.0);
                        self.own_picture(ui, p, settings, data_dir, theme);
                    };
                    ui.vertical(button);
                }
            });
            if !wide {
                ui.horizontal(|ui| self.own_picture(ui, p, settings, data_dir, theme));
            }
        });
        let change = |s: &mut Settings| {
            s.change_look(theme, |look| {
                look.background = Some(now.background);
                look.glass = Some(now.glass);
            });
        };
        if done {
            settings.update(change);
        } else if now != before {
            // Being dragged: not a file written for every step.
            settings.change_unsaved(change);
        }
        if let Some((_, why)) = self.trouble.as_ref().filter(|(id, _)| *id == theme.id) {
            ui.add(egui::Label::new(RichText::new(why).color(p.danger)).wrap());
        }
    }

    /// "Own picture…", and the way back to the theme's.
    fn own_picture(
        &mut self,
        ui: &mut egui::Ui,
        p: &Palette,
        settings: &mut JsonStore<Settings>,
        data_dir: &Path,
        theme: &'static Theme,
    ) {
        let picking = self.picking.is_some();
        let button =
            egui::Button::new("Own picture…").min_size(vec2(ui.available_width().min(116.0), 0.0));
        let button = ui.add_enabled(!picking, button);
        if button
            .on_hover_text("A JPG or PNG behind the page in this theme. hubba keeps a copy of it")
            .clicked()
        {
            self.trouble = None;
            self.picking = Some((theme, pick(ui.ctx(), theme.id, data_dir)));
        }
        let own = settings.get().own_picture(theme).map(str::to_owned);
        if let Some(own) = own {
            let text = "Theme's picture";
            let back = theme::text_button(ui, text, p.size.note, theme::Tone::Link);
            if back
                .on_hover_text("Use the picture that comes with the theme again")
                .clicked()
            {
                settings.update(|s| s.change_look(theme, |look| look.picture = None));
                backgrounds::remove(data_dir, &own);
            }
        }
    }

    fn take_picked(&mut self, settings: &mut JsonStore<Settings>, data_dir: &Path) {
        let Some((theme, told)) = &self.picking else {
            return;
        };
        let theme = *theme;
        let picked = match told.try_recv() {
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => Ok(None),
            Ok(picked) => picked,
        };
        self.picking = None;
        match picked {
            Ok(None) => {}
            Ok(Some(name)) => {
                let old = settings.get().own_picture(theme).map(str::to_owned);
                settings.update(|s| s.change_look(theme, |look| look.picture = Some(name)));
                if let Some(old) = old {
                    backgrounds::remove(data_dir, &old);
                }
            }
            Err(why) => self.trouble = Some((theme.id, why)),
        }
    }
}

/// Let the person pick a picture, and copy it into hubba's folder. The answer comes later.
fn pick(ctx: &egui::Context, theme: &'static str, data_dir: &Path) -> Receiver<Picked> {
    let (tell, told) = mpsc::channel();
    let (ctx, data_dir) = (ctx.clone(), data_dir.to_path_buf());
    let ask = || {
        rfd::FileDialog::new()
            .set_title("Pick a background")
            .add_filter("Picture (JPG, PNG)", &["jpg", "jpeg", "png"])
            .pick_file()
    };
    // As in hubba_wasm::from_file: on Linux the picker is another program and must not be
    // waited for here, elsewhere it belongs to this thread.
    let asked = (!cfg!(target_os = "linux")).then(ask);
    let copy = move || {
        let file = asked.unwrap_or_else(ask);
        let picked = file.map(|f| backgrounds::add(&data_dir, theme, &f));
        let _ = tell.send(picked.transpose());
        ctx.request_repaint();
    };
    let started = std::thread::Builder::new()
        .name("hubba-pick-picture".into())
        .spawn(copy);
    if let Err(e) = started {
        eprintln!("hubba: can't ask for a picture: {e}");
    }
    told
}

/// From 0 to 100, with its name above it, a mark at the `usual` value and a way back to that.
/// True when the value is to be saved: not all the time while it is dragged.
fn slider(
    ui: &mut egui::Ui,
    p: &Palette,
    width: f32,
    (name, ends): (&str, [&str; 2]),
    value: &mut u8,
    usual: u8,
) -> bool {
    const KNOB: f32 = 8.0;
    /// This close to the usual value it is that one.
    const CATCH: u8 = 2;
    let mut done = false;
    ui.push_id(name, |ui| {
        ui.vertical(|ui| {
            ui.set_width(width);
            ui.spacing_mut().item_spacing.y = 0.0;
            ui.spacing_mut().interact_size.y = 22.0;
            let layout = egui::Layout::right_to_left(egui::Align::Center);
            ui.horizontal(|ui| {
                ui.label(RichText::new(name).size(p.size.body).bold(p).color(p.text));
                ui.with_layout(layout, |ui| {
                    if *value == usual {
                        let text = RichText::new("Default").size(p.size.small).color(p.muted);
                        ui.add(egui::Label::new(text).selectable(false));
                    } else if theme::text_button(ui, "⟲ Reset", p.size.small, theme::Tone::Link)
                        .clicked()
                    {
                        *value = usual;
                        done = true;
                    }
                });
            });
            let sense = Sense::click_and_drag();
            let (rect, mut r) = ui.allocate_exact_size(vec2(width, 20.0), sense);
            let rail = rect.x_range().shrink(KNOB);
            let before = *value;
            if let Some(at) = r.interact_pointer_pos() {
                let part = ((at.x - rail.min) / rail.span()).clamp(0.0, 1.0);
                let to = (part * 100.0).round() as u8;
                *value = if to.abs_diff(usual) <= CATCH {
                    usual
                } else {
                    to
                };
            }
            if r.has_focus() {
                let mine = egui::EventFilter {
                    horizontal_arrows: true,
                    ..Default::default()
                };
                ui.memory_mut(|m| m.set_focus_lock_filter(r.id, mine));
                let pressed = |key| ui.input(|i| i.num_presses(key)) as u8 * 5;
                let up = pressed(egui::Key::ArrowRight);
                let down = pressed(egui::Key::ArrowLeft);
                *value = value.saturating_add(up).min(100).saturating_sub(down);
                done |= up + down > 0;
            }
            done |= r.drag_stopped() || r.clicked();
            if *value != before {
                r.mark_changed();
            }
            r.widget_info(|| egui::WidgetInfo::slider(ui.is_enabled(), f64::from(*value), name));

            let at = |v: u8| egui::lerp(rail, f32::from(v) / 100.0);
            let (y, painter) = (rect.center().y, ui.painter());
            let line = |from: f32, to: f32, color| {
                let r = Rect::from_x_y_ranges(from..=to, y - 2.5..=y + 2.5);
                painter.rect_filled(r, 2.5, color);
            };
            line(rect.left(), rect.right(), p.unfilled());
            line(rect.left(), at(*value), p.accent);
            if *value != usual {
                let mark = Stroke::new(1.5, p.muted);
                painter.vline(at(usual), y - 7.0..=y + 7.0, mark);
            }
            let hot = r.hovered() || r.dragged() || r.has_focus();
            let radius = if hot { KNOB } else { KNOB - 1.0 };
            let ring = Stroke::new(if p.dark { 0.0 } else { 1.5 }, p.accent);
            painter.circle(pos2(at(*value), y), radius, Color32::WHITE, ring);
            r.on_hover_cursor(egui::CursorIcon::PointingHand);

            let [low, high] = ends.map(|t| RichText::new(t).size(p.size.small).color(p.muted));
            ui.horizontal(|ui| {
                ui.spacing_mut().interact_size.y = 16.0;
                ui.add(egui::Label::new(low).selectable(false));
                ui.with_layout(layout, |ui| {
                    ui.add(egui::Label::new(high).selectable(false))
                });
            });
        });
    });
    done
}

/// "Dark  Fjord  In use now"
fn preview_name(ui: &mut egui::Ui, p: &Palette, settings: &Settings, dark: bool) {
    let mode = if dark { "Dark" } else { "Light" };
    ui.label(RichText::new(mode).size(p.size.note).bold(p).color(p.muted));
    let name = settings.theme_of(dark).name;
    ui.label(RichText::new(name).size(p.size.row).bold(p).color(p.text));
    if settings.dark == dark {
        let text = RichText::new("In use now").size(p.size.small);
        theme::badge(ui, p, text.color(p.accent), p.accent.gamma_multiply(0.14));
    }
}

/// "Quieter details" for the dark or the light theme.
fn strength(
    ui: &mut egui::Ui,
    p: &Palette,
    settings: &mut JsonStore<Settings>,
    dark: bool,
    width: f32,
) {
    let now = settings.get().strength_of(dark);
    let names = Strength::ALL.map(Strength::name);
    let on = Strength::ALL.iter().position(|s| *s == now).unwrap_or(1);
    ui.push_id(dark, |ui| {
        ui.set_max_width(width);
        if let Some(i) = theme::switch(ui, p, &names, on, p.accent) {
            settings.update(|s| s.set_strength(dark, Strength::ALL[i]));
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn previews_are_beside_the_settings_when_they_fit() {
        // The page's room in the smallest window, a new one, and a maximised one.
        assert_eq!(beside(360.0), None);
        assert_eq!(beside(830.0), None);
        assert_eq!(beside(1440.0), Some(700.0));
        assert_eq!(beside(1100.0), Some(438.0));
    }
}
