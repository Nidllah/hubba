//! A plugin's page, drawn by the plugin through hubba's own UI functions (`ui_*` imports,
//! see `crates/hubba-plugin/ABI.md`).
//!
//! egui itself can't cross into a plugin (its types change between versions), so plugins
//! get a small, stable set of hubba widgets instead. They are immediate mode like egui: the
//! plugin draws its page from scratch on every frame and a button "returns" whether it was
//! clicked. Containers are `ui_begin` … `ui_end` pairs; hubba keeps the open ones on a
//! stack of child `Ui`s, so no `egui::Ui` borrow ever has to be stored.

use hubba_core::egui::{
    self, containers::frame::Prepared, Align, Color32, CursorIcon, Frame, Key, Layout, Margin,
    RichText, Sense, Stroke, StrokeKind, Ui, UiBuilder,
};
use hubba_core::theme::{self, FilledButton, Palette, ThemedText, Tone};
use hubba_core::web_page;
use wasmi::{Caller, Linker};

use crate::limits::{self, charge, cost, units};
use crate::runtime::{read_start, read_str, Host, Res};
use crate::web::Wish;

/// One open container.
pub enum Level {
    Plain(Box<Ui>),
    Card(Box<OpenCard>),
}

/// A card that is being filled, and what will be drawn behind it.
pub struct OpenCard {
    back: theme::Back,
    inside: Prepared,
}

impl Level {
    fn ui(&mut self) -> &mut Ui {
        match self {
            Level::Plain(ui) => ui,
            Level::Card(c) => &mut c.inside.content_ui,
        }
    }

    /// Close this container inside `parent`.
    fn finish(self, parent: &mut Ui) {
        match self {
            Level::Plain(ui) => {
                parent.advance_cursor_after_rect(ui.min_rect());
            }
            Level::Card(c) => {
                let rect = c.inside.end(parent).rect;
                c.back.paint(parent, &theme::palette(parent.ctx()), rect);
            }
        }
    }
}

/// What a frame needs, kept in the plugin's [`Host`] while it draws.
#[derive(Default)]
pub struct FrameState {
    pub stack: Vec<Level>,
    pub last: Option<egui::Response>,
    pub palette: Option<Palette>,
    /// Widgets drawn this frame (0 = the plugin has no page of its own).
    pub widgets: u32,
    /// Where the visible page ends. `None` in Settings, where no web page fits.
    pub bottom: Option<f32>,
}

/// Start a frame: the plugin's widgets go into a child of `ui`.
pub fn begin(host: &mut Host, ui: &mut Ui, bottom: Option<f32>) {
    host.frame.bottom = bottom;
    host.frame.palette = Some(theme::palette(ui.ctx()));
    host.frame.last = None;
    host.frame.widgets = 0;
    host.frame.stack = vec![Level::Plain(Box::new(ui.new_child(UiBuilder::new())))];
}

/// Close everything the plugin left open (also after a crash halfway through a frame).
pub fn end(host: &mut Host, ui: &mut Ui) -> u32 {
    let mut stack = std::mem::take(&mut host.frame.stack);
    while let Some(level) = stack.pop() {
        match stack.last_mut() {
            Some(parent) => level.finish(parent.ui()),
            None => level.finish(ui),
        }
    }
    host.frame.last = None;
    std::mem::take(&mut host.frame.widgets)
}

fn top<'a>(c: &'a mut Caller<'_, Host>) -> Res<(&'a mut Ui, Palette)> {
    charge(c, cost::WIDGET)?;
    let f = &mut c.data_mut().frame;
    let palette = f
        .palette
        .unwrap_or_else(|| Palette::dark(theme::hex(0x5b6cff)));
    f.widgets += 1;
    match f.stack.last_mut() {
        Some(level) => Ok((level.ui(), palette)),
        None => Err(wasmi::Error::new(
            "ui_* can only be used while drawing the page",
        )),
    }
}

/// Text for a widget, paid for (laying it out is the work).
fn shown(c: &mut Caller<'_, Host>, ptr: i32, len: i32) -> Res<String> {
    let text = read_start(c, ptr, len, limits::WIDGET_TEXT)?;
    charge(c, units(text.len()) * cost::TEXT)?;
    Ok(text)
}

fn remember(c: &mut Caller<'_, Host>, r: egui::Response) {
    c.data_mut().frame.last = Some(r);
}

/// Bits of `ui_text`'s style (ABI.md).
mod style {
    pub const STRONG: i32 = 1;
    pub const MUTED: i32 = 2;
    pub const SMALL: i32 = 4;
    pub const MONO: i32 = 8;
    pub const HEADING: i32 = 16;
    pub const WARNING: i32 = 32;
    pub const ACCENT: i32 = 64;
    pub const SUCCESS: i32 = 128;
}

fn rich(text: &str, s: i32, p: &Palette) -> RichText {
    let mut rt = RichText::new(text);
    if s & style::HEADING != 0 {
        rt = rt.size(p.size.section).title(p);
    } else if s & style::SMALL != 0 {
        rt = rt.size(p.size.caption);
    }
    if s & style::STRONG != 0 {
        rt = rt.bold(p);
    }
    if s & style::MONO != 0 {
        rt = rt.monospace();
    }
    let colour = [
        (style::WARNING, p.warning),
        (style::ACCENT, p.accent),
        (style::SUCCESS, p.success),
        (style::MUTED, p.muted),
    ]
    .into_iter()
    .find(|(bit, _)| s & bit != 0);
    if let Some((_, c)) = colour {
        rt = rt.color(c);
    }
    rt
}

/// Black or white text, whichever reads better on `fill`.
pub(crate) fn text_on(fill: Color32) -> Color32 {
    let l = 0.299 * f32::from(fill.r()) + 0.587 * f32::from(fill.g()) + 0.114 * f32::from(fill.b());
    if l > 150.0 {
        Color32::from_rgb(0x16, 0x1a, 0x22)
    } else {
        Color32::WHITE
    }
}

fn rgb(v: i32) -> Option<Color32> {
    u32::try_from(v)
        .ok()
        .filter(|v| *v <= 0xff_ffff)
        .map(theme::hex)
}

/// Kinds of `ui_begin` (ABI.md).
mod kind {
    pub const ROW: i32 = 0;
    pub const CARD: i32 = 1;
    pub const CARD_SELECTED: i32 = 2;
    pub const DISABLED: i32 = 3;
    // 4 (and anything else) = a plain column.
}

#[expect(clippy::too_many_lines, reason = "one short closure per widget")]
pub fn add_imports(l: &mut Linker<Host>) -> Result<(), wasmi::Error> {
    const M: &str = "hubba";
    l.func_wrap(
        M,
        "ui_text",
        |mut c: Caller<'_, Host>, ptr: i32, len: i32, s: i32| -> Res<()> {
            let text = shown(&mut c, ptr, len)?;
            let (ui, p) = top(&mut c)?;
            let r = ui.add(egui::Label::new(rich(&text, s, &p)).wrap());
            remember(&mut c, r);
            Ok(())
        },
    )?;
    l.func_wrap(
        M,
        "ui_section",
        |mut c: Caller<'_, Host>, ptr: i32, len: i32| -> Res<()> {
            let text = shown(&mut c, ptr, len)?;
            let (ui, p) = top(&mut c)?;
            theme::section_label(ui, &p, &text);
            Ok(())
        },
    )?;
    l.func_wrap(
        M,
        "ui_button",
        |mut c: Caller<'_, Host>, ptr: i32, len: i32, s: i32| -> Res<i32> {
            let text = shown(&mut c, ptr, len)?;
            let (ui, p) = top(&mut c)?;
            let r = match s {
                1 => ui.add(
                    egui::Button::new(RichText::new(&text).color(text_on(p.accent)).bold(&p))
                        .filled(&p, p.accent),
                ),
                2 => theme::text_button(ui, &text, p.size.body, Tone::Quiet),
                3 => theme::text_button(ui, &text, p.size.body, Tone::Link),
                4 => theme::text_button(ui, &text, p.size.body, Tone::Danger),
                5 => theme::text_button(
                    ui,
                    if text.is_empty() { "✕" } else { &text },
                    p.size.body,
                    Tone::Remove,
                ),
                _ => ui.button(&text),
            };
            let r = r.on_hover_cursor(CursorIcon::PointingHand);
            let clicked = r.clicked();
            remember(&mut c, r);
            Ok(i32::from(clicked))
        },
    )?;
    l.func_wrap(
        M,
        "ui_toggle",
        |mut c: Caller<'_, Host>, ptr: i32, len: i32, on: i32| -> Res<i32> {
            let text = shown(&mut c, ptr, len)?;
            let (ui, _) = top(&mut c)?;
            let mut on = on != 0;
            let r = ui
                .horizontal(|ui| {
                    let mut r =
                        theme::toggle(ui, &mut on).on_hover_cursor(CursorIcon::PointingHand);
                    if !text.is_empty() {
                        let label = ui
                            .add(egui::Label::new(&text).sense(Sense::click()))
                            .on_hover_cursor(CursorIcon::PointingHand);
                        if label.clicked() {
                            on = !on;
                            r.mark_changed();
                        }
                        r |= label;
                    }
                    r
                })
                .inner;
            remember(&mut c, r);
            Ok(i32::from(on))
        },
    )?;
    l.func_wrap(
        M,
        "ui_checkbox",
        |mut c: Caller<'_, Host>, ptr: i32, len: i32, on: i32| -> Res<i32> {
            let text = shown(&mut c, ptr, len)?;
            let (ui, _) = top(&mut c)?;
            let mut on = on != 0;
            let r = theme::checkbox(ui, &mut on, &text);
            remember(&mut c, r);
            Ok(i32::from(on))
        },
    )?;
    l.func_wrap(
        M,
        "ui_text_input",
        |mut c: Caller<'_, Host>, hp: i32, hl: i32, vp: i32, vl: i32, flags: i32| -> Res<i32> {
            let hint = shown(&mut c, hp, hl)?;
            let mut value = read_str(&mut c, vp, vl, limits::FIELD_TEXT)?;
            charge(&mut c, units(value.len()) * cost::TEXT)?;
            let (ui, _) = top(&mut c)?;
            let edit = if flags & 1 != 0 {
                egui::TextEdit::multiline(&mut value).desired_rows(3)
            } else {
                egui::TextEdit::singleline(&mut value)
            };
            let r = ui.add(
                edit.hint_text(hint)
                    .password(flags & 2 != 0)
                    .desired_width(ui.available_width().min(480.0)),
            );
            let changed = r.changed();
            remember(&mut c, r);
            Ok(if changed {
                crate::runtime::give(c.data_mut(), value.into_bytes())
            } else {
                -1
            })
        },
    )?;
    l.func_wrap(
        M,
        "ui_slider",
        |mut c: Caller<'_, Host>,
         ptr: i32,
         len: i32,
         v: f64,
         min: f64,
         max: f64,
         step: f64|
         -> Res<f64> {
            let text = shown(&mut c, ptr, len)?;
            let (ui, _) = top(&mut c)?;
            let (lo, hi) = if min <= max { (min, max) } else { (max, min) };
            let mut v = if v.is_finite() { v } else { lo };
            // A value outside the range (a lamp that is off has brightness 0) is shown, not
            // changed: to the plugin a change means that the user moved it.
            let mut s = egui::Slider::new(&mut v, lo..=hi).clamping(egui::SliderClamping::Edits);
            if !text.is_empty() {
                s = s.text(text);
            }
            if step > 0.0 {
                s = s.step_by(step);
            }
            let r = ui.add(s);
            remember(&mut c, r);
            Ok(v)
        },
    )?;
    l.func_wrap(
        M,
        "ui_progress",
        |mut c: Caller<'_, Host>, f: f32, ptr: i32, len: i32| -> Res<()> {
            let text = shown(&mut c, ptr, len)?;
            let (ui, p) = top(&mut c)?;
            let mut bar = egui::ProgressBar::new(if f.is_finite() {
                f.clamp(0.0, 1.0)
            } else {
                0.0
            })
            .desired_width(ui.available_width().min(320.0));
            if !text.is_empty() {
                bar = bar.text(text);
            }
            let r = theme::progress(ui, &p, bar);
            remember(&mut c, r);
            Ok(())
        },
    )?;
    l.func_wrap(
        M,
        "ui_chip",
        |mut c: Caller<'_, Host>, ptr: i32, len: i32, colour: i32, flags: i32| -> Res<i32> {
            let text = shown(&mut c, ptr, len)?;
            let (ui, p) = top(&mut c)?;
            let (fill, fg) = match rgb(colour) {
                Some(f) => (f, text_on(f)),
                None => (p.chip, p.muted),
            };
            let r = Frame::new()
                .fill(fill)
                .corner_radius(p.corner.pill)
                .inner_margin(Margin::symmetric(8, 2))
                .show(ui, |ui| {
                    ui.label(RichText::new(&text).size(p.size.label).color(fg))
                })
                .response;
            let r = if flags & 1 == 0 {
                r
            } else {
                let r = r
                    .interact(Sense::click())
                    .on_hover_cursor(CursorIcon::PointingHand);
                if r.hovered() {
                    ui.painter().rect_stroke(
                        r.rect,
                        p.corner.pill,
                        Stroke::new(1.0, p.accent),
                        StrokeKind::Inside,
                    );
                }
                r
            };
            let clicked = r.clicked();
            remember(&mut c, r);
            Ok(i32::from(clicked))
        },
    )?;
    l.func_wrap(
        M,
        "ui_hyperlink",
        |mut c: Caller<'_, Host>, tp: i32, tl: i32, up: i32, ul: i32| -> Res<()> {
            let text = shown(&mut c, tp, tl)?;
            let url = read_str(&mut c, up, ul, 8192)?;
            if !(url.starts_with("https://") || url.starts_with("http://")) {
                return Err(wasmi::Error::new("ui_hyperlink only opens http(s) links"));
            }
            let (ui, _) = top(&mut c)?;
            let r = ui
                .hyperlink_to(text, url)
                .on_hover_cursor(CursorIcon::PointingHand);
            remember(&mut c, r);
            Ok(())
        },
    )?;
    l.func_wrap(
        M,
        "ui_web",
        |mut c: Caller<'_, Host>, ptr: i32, len: i32, height: f32| -> Res<()> {
            let url = read_str(&mut c, ptr, len, hubba_core::web::MAX_URL)?;
            charge(&mut c, units(url.len()) * cost::TEXT)?;
            let Some(bottom) = c.data().frame.bottom else {
                return Err(wasmi::Error::new(
                    "ui_web can only be used on the plugin's page",
                ));
            };
            let wish = crate::web::wish(c.data_mut(), &url);
            let (ui, p) = top(&mut c)?;
            let no = match wish {
                Wish::Wait => return Ok(()),
                Wish::Page { url, also, data } => {
                    let height = (height > 0.0).then_some(height);
                    if web_page::show(ui, &url, &also, &data, height, bottom) {
                        return Ok(());
                    }
                    "Only one web page can be shown at a time.".to_owned()
                }
                Wish::No(why) => why,
            };
            ui.add(egui::Label::new(RichText::new(no).color(p.warning)).wrap());
            Ok(())
        },
    )?;
    l.func_wrap(M, "ui_separator", |mut c: Caller<'_, Host>| -> Res<()> {
        let (ui, _) = top(&mut c)?;
        ui.separator();
        Ok(())
    })?;
    l.func_wrap(
        M,
        "ui_space",
        |mut c: Caller<'_, Host>, px: f32| -> Res<()> {
            let (ui, _) = top(&mut c)?;
            ui.add_space(if px.is_finite() {
                px.clamp(0.0, 400.0)
            } else {
                0.0
            });
            Ok(())
        },
    )?;
    l.func_wrap(
        M,
        "ui_tooltip",
        |mut c: Caller<'_, Host>, ptr: i32, len: i32| -> Res<()> {
            let text = shown(&mut c, ptr, len)?;
            let f = &mut c.data_mut().frame;
            if let Some(r) = f.last.take() {
                f.last = Some(r.on_hover_text(text));
            }
            Ok(())
        },
    )?;
    l.func_wrap(M, "ui_last", |c: Caller<'_, Host>, what: i32| -> i32 {
        let Some(r) = &c.data().frame.last else {
            return 0;
        };
        i32::from(match what {
            0 => r.hovered(),
            1 => r.clicked(),
            2 => r.changed(),
            3 => r.has_focus(),
            4 => r.lost_focus(),
            5 => r.lost_focus() && r.ctx.input(|i| i.key_pressed(Key::Enter)),
            _ => false,
        })
    })?;
    l.func_wrap(
        M,
        "ui_available_width",
        |mut c: Caller<'_, Host>| -> Res<f32> {
            let f = &mut c.data_mut().frame;
            f.stack
                .last_mut()
                .map(|l| l.ui().available_width())
                .ok_or_else(|| wasmi::Error::new("ui_* can only be used while drawing the page"))
        },
    )?;
    l.func_wrap(
        M,
        "ui_begin",
        |mut c: Caller<'_, Host>, k: i32, width: f32| -> Res<()> {
            let (ui, p) = top(&mut c)?;
            let width = if width.is_finite() && width > 0.0 {
                Some(width.min(ui.available_width().max(1.0)))
            } else {
                None
            };
            let level = match k {
                kind::CARD | kind::CARD_SELECTED => {
                    let back = theme::card(&p, k == kind::CARD_SELECTED).back(ui);
                    let mut prepared = back.frame().begin(ui);
                    let inner = width.map_or(prepared.content_ui.available_width(), |w| w - 26.0);
                    prepared.content_ui.set_width(inner.max(10.0));
                    prepared.content_ui.visuals_mut().extreme_bg_color = p.field_on_panel();
                    Level::Card(Box::new(OpenCard {
                        back,
                        inside: prepared,
                    }))
                }
                _ => {
                    let layout = if k == kind::ROW {
                        Layout::left_to_right(Align::Center).with_main_wrap(true)
                    } else {
                        Layout::top_down(Align::Min)
                    };
                    let mut builder = UiBuilder::new().layout(layout);
                    if k == kind::ROW {
                        // Like `ui.horizontal_wrapped`: start one line high, so items are
                        // centred on the line and not in the whole rest of the page.
                        let free = ui.available_rect_before_wrap();
                        let height = ui.spacing().interact_size.y;
                        builder = builder.max_rect(egui::Rect::from_min_size(
                            free.min,
                            egui::vec2(free.width(), height),
                        ));
                    }
                    let mut child = ui.new_child(builder);
                    if k == kind::DISABLED {
                        child.disable();
                    }
                    if let Some(w) = width {
                        child.set_width(w);
                    }
                    Level::Plain(Box::new(child))
                }
            };
            let f = &mut c.data_mut().frame;
            if f.stack.len() >= 64 {
                return Err(wasmi::Error::new("containers nested too deep"));
            }
            f.stack.push(level);
            Ok(())
        },
    )?;
    l.func_wrap(M, "ui_end", |mut c: Caller<'_, Host>| {
        let f = &mut c.data_mut().frame;
        // The root is closed by hubba; a stray `ui_end` is ignored.
        if f.stack.len() > 1 {
            let level = f.stack.pop().expect("checked");
            level.finish(f.stack.last_mut().expect("checked").ui());
        }
    })?;
    Ok(())
}
