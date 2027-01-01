//! The boards in the sidebar, under Tasks (T-273): a click opens one, from any page. Which
//! ones are listed and in what order is the person's choice ([`crate::view::Menu`]): they
//! drag them, and "Hide under More" puts one in the box that the last row opens.

use hubba_core::egui::{
    self, Align2, CursorIcon, FontId, Id, Popup, Rect, Response, RichText, Sense, Stroke, TextEdit,
};
use hubba_core::theme::{self, Palette};
use hubba_core::time::now_unix;
use hubba_core::{NavListLook, Plugin as _};

use crate::model::Board;
use crate::ui::{board_menu, rename_field, BoardPick};
use crate::waiting::Question;
use crate::TasksPlugin;

const ROW: f32 = 34.0;
/// How far in the rows start, under the plugin's name.
const INDENT: f32 = 17.0;
/// Where a row's text starts, in the row: right under the plugin's name.
pub(crate) const TEXT: f32 = 21.0;
/// The line down along the rows, from where they start.
const LINE: f32 = 9.0;
/// With more boards than this under "more", they can be searched.
const SEARCH_FROM: usize = 6;

/// A board as the list shows it.
struct Entry {
    key: String,
    name: String,
    /// "WEB": what it is called where there is only room for icons.
    prefix: String,
    waiting: usize,
    private: bool,
    open: bool,
}

/// What the person did in the list, done after it is drawn.
enum Act {
    Open(String),
    /// Open the next task that waits on this board.
    Waiting(String),
    Pick(String, BoardPick),
    /// Put a board before another one, or last.
    Move(String, Option<String>),
    /// List a board that was under "more".
    List(String),
    New,
    Trash,
}

fn entries(b: &Board, questions: &[Question], open: Option<&str>, keys: &[String]) -> Vec<Entry> {
    let entry = |key: &String| {
        let d = b.find_board(key)?;
        Some(Entry {
            key: key.clone(),
            waiting: questions.iter().filter(|q| q.board == d.name).count(),
            open: open == Some(d.name.as_str()),
            name: d.name.clone(),
            prefix: d.prefix.clone(),
            private: d.private,
        })
    };
    keys.iter().filter_map(entry).collect()
}

/// Draw the list. Returns whether the Tasks page should be shown.
pub fn show(plugin: &mut TasksPlugin, ui: &mut egui::Ui, look: NavListLook) -> bool {
    plugin.settle_menu();
    let p = theme::palette(ui.ctx());
    let (shown, more) = {
        let menu = &plugin.view.get().menu;
        // The trash has tasks from every board.
        let here = look.on_page && !plugin.ui.safety.trash_open;
        let open = plugin.view.get().board.as_deref().filter(|_| here);
        let all = |keys| entries(plugin.store.get(), &plugin.questions(), open, keys);
        (all(&menu.shown), all(&menu.more))
    };
    let mut act = None;
    if look.icons {
        for e in &shown {
            icon(plugin, ui, &p, e, &mut act);
        }
        more_row(plugin, ui, &p, &more, true, &mut act);
        foot_icons(plugin, ui, &p, look.on_page, &mut act);
    } else {
        rows(plugin, ui, &p, &shown, &more, &mut act);
        foot(plugin, ui, &p, look.on_page, &mut act);
    }
    act.is_some_and(|act| act.run(plugin, look.icons))
}

impl Act {
    /// Returns whether the page should be shown.
    fn run(self, plugin: &mut TasksPlugin, icons: bool) -> bool {
        match self {
            Act::Open(board) => {
                // Like the page's own row: what is open there closes.
                plugin.ui.selected = None;
                plugin.go_to_board(board);
            }
            Act::Waiting(board) => plugin.open_next_question(Some(&board)),
            Act::Pick(board, pick) => {
                let listed = !icons;
                pick.run(plugin, &board, listed);
                return match pick {
                    BoardPick::Hide => false,
                    BoardPick::Rename => !listed,
                    _ => true,
                };
            }
            Act::Move(key, before) => {
                plugin
                    .view
                    .update(|v| v.menu.move_before(&key, before.as_deref()));
                return false;
            }
            Act::List(key) => {
                plugin.view.update(|v| v.menu.show(&key));
                return false;
            }
            Act::New => {
                let first = plugin.board().presets().first().map(|p| p.name.clone());
                plugin.ui.new_board = Some(crate::board_ui::NewBoard::new(first));
            }
            Act::Trash => {
                plugin.go_home();
                plugin.ui.safety.trash_open = true;
            }
        }
        true
    }
}

fn rows(
    plugin: &mut TasksPlugin,
    ui: &mut egui::Ui,
    p: &Palette,
    shown: &[Entry],
    more: &[Entry],
    act: &mut Option<Act>,
) {
    let mut places = Vec::with_capacity(shown.len());
    let mut held = None;
    for e in shown {
        if (plugin.ui.renaming.as_ref()).is_some_and(|r| r.in_list(&e.name)) {
            let (rect, _) = place(ui, Sense::hover());
            places.push(rect);
            rename_field(plugin, ui, p, Some(rect));
            continue;
        }
        let r = board_row(plugin, ui, p, e, act);
        places.push(r.rect);
        if r.dragged() || r.drag_stopped() {
            held = Some((e, r));
        }
    }
    if let Some((e, r)) = held {
        drag(ui, p, shown, &places, e, &r, act);
    }
    more_row(plugin, ui, p, more, false, act);
}

/// Room for a row of the list.
fn place(ui: &mut egui::Ui, sense: Sense) -> (Rect, Response) {
    let (rect, r) = ui.allocate_exact_size(egui::vec2(ui.available_width(), ROW), sense);
    (rect.with_min_x(rect.left() + INDENT), r)
}

/// The part of the line along the rows that is at this one.
fn line(ui: &egui::Ui, p: &Palette, row: Rect) {
    let gap = ui.spacing().item_spacing.y / 2.0;
    let y = row.top() - gap..=row.bottom() + gap;
    let color = theme::soft(p.muted, 0.35);
    ui.painter()
        .vline(row.left() + LINE, y, Stroke::new(1.0, color));
}

/// A row's background and text. Returns where the text ends, and whether all of it fit.
fn paint(
    ui: &egui::Ui,
    p: &Palette,
    row: Rect,
    (text, lock): (&str, bool),
    (on, hot): (bool, bool),
    end: f32,
) -> bool {
    theme::nav_back(ui.painter(), p, row, p.corner.nav.into(), (on, hot), false);
    if !on && !hot {
        line(ui, p, row);
    }
    let color = theme::nav_color(p, on, hot);
    let font = theme::nav_font(p, p.size.nav, on);
    let place = row.with_min_x(row.left() + TEXT);
    let place = place.with_max_x(row.right() - end);
    write_name(ui, place, (text, lock), font, color)
}

/// A name, with a padlock after it if the board is private. Returns whether all of it fit.
fn write_name(
    ui: &egui::Ui,
    place: Rect,
    (name, lock): (&str, bool),
    font: FontId,
    color: egui::Color32,
) -> bool {
    /// From the name to the middle of the padlock, and to its end.
    const LOCK: (f32, f32) = (14.0, 19.0);
    let room = place.width() - if lock { LOCK.1 } else { 0.0 };
    let mut job = egui::text::LayoutJob::simple_singleline(name.to_owned(), font, color);
    job.wrap = egui::text::TextWrapping::truncate_at_width(room);
    let text = ui.painter().layout_job(job);
    let at = place.left_center() - egui::vec2(0.0, text.size().y / 2.0);
    if lock {
        let center = place.left_center() + egui::vec2(text.size().x + LOCK.0, -0.5);
        theme::lock(ui.painter(), center, color);
    }
    let fits = !text.elided;
    ui.painter().galley(at, text, color);
    fits
}

/// For a screen reader, and for tests.
fn named(ui: &egui::Ui, r: &Response, on: bool, name: &str) {
    r.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, ui.is_enabled(), on, name));
}

/// Where the count of what waits is in a row, and how much of the row's end it takes.
fn count_place(p: &Palette, row: Rect, n: usize) -> (egui::Pos2, f32) {
    if n == 0 {
        return (row.right_center(), 8.0);
    }
    let size = theme::waiting_count_size(p, n);
    let center = row.right_center() - egui::vec2(10.0 + size.x / 2.0, 0.0);
    (center, size.x + 16.0)
}

fn board_row(
    plugin: &TasksPlugin,
    ui: &mut egui::Ui,
    p: &Palette,
    e: &Entry,
    act: &mut Option<Act>,
) -> Response {
    let (rect, r) = place(ui, Sense::hover());
    let r = ui.interact(
        rect,
        r.id.with("row"),
        if r.enabled() {
            Sense::click_and_drag()
        } else {
            Sense::hover()
        },
    );
    named(ui, &r, e.open, &e.name);
    let hot = r.hovered() || r.context_menu_opened();
    let (count, end) = count_place(p, rect, e.waiting);
    let fits = paint(ui, p, rect, (&e.name, e.private), (e.open, hot), end);
    waiting(ui, p, e, count, rect.height(), act);
    let r = if r.dragged() {
        r
    } else {
        r.on_hover_cursor(CursorIcon::PointingHand)
    };
    let r = if fits { r } else { r.on_hover_text(&e.name) };
    clicks(plugin, p, e, &r, act);
    r
}

/// The count of what waits on a board: a button of its own, like the one on Tasks when the
/// list is folded.
fn waiting(
    ui: &egui::Ui,
    p: &Palette,
    e: &Entry,
    center: egui::Pos2,
    high: f32,
    act: &mut Option<Act>,
) {
    if e.waiting == 0 {
        return;
    }
    let size = theme::waiting_count_size(p, e.waiting);
    let click = Rect::from_center_size(center, egui::vec2(size.x + 4.0, high));
    let id = Id::unique(("hubba-tasks-waiting", &e.key));
    if theme::waiting_button(ui, p, id, center, click, e.waiting) {
        *act = Some(Act::Waiting(e.name.clone()));
    }
}

fn clicks(plugin: &TasksPlugin, p: &Palette, e: &Entry, r: &Response, act: &mut Option<Act>) {
    if r.clicked() {
        *act = Some(Act::Open(e.name.clone()));
    }
    let menu = Popup::context_menu(r).show(|ui| board_menu(plugin, ui, p, &e.name, true));
    if let Some(pick) = menu.and_then(|m| m.inner) {
        *act = Some(Act::Pick(e.name.clone(), pick));
    }
}

/// A board being dragged to another place: a line shows where it ends up.
fn drag(
    ui: &egui::Ui,
    p: &Palette,
    shown: &[Entry],
    places: &[Rect],
    e: &Entry,
    r: &Response,
    act: &mut Option<Act>,
) {
    let (Some(at), Some(first), Some(last)) =
        (r.interact_pointer_pos(), places.first(), places.last())
    else {
        return;
    };
    // Far outside the list: it stays where it was.
    if !first
        .union(*last)
        .expand2(egui::vec2(60.0, ROW))
        .contains(at)
    {
        ui.ctx().set_cursor_icon(CursorIcon::NotAllowed);
        return;
    }
    let to = places.iter().filter(|r| r.center().y < at.y).count();
    let from = shown.iter().position(|x| x.key == e.key).unwrap_or(to);
    let moves = to != from && to != from + 1;
    if r.drag_stopped() {
        if moves {
            let before = shown.get(to).map(|x| x.key.clone());
            *act = Some(Act::Move(e.key.clone(), before));
        }
        return;
    }
    ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
    if moves {
        let gap = ui.spacing().item_spacing.y / 2.0;
        let y = (places.get(to)).map_or(last.bottom() + gap, |r| r.top() - gap);
        let bar = Rect::from_x_y_ranges(first.x_range(), y - 1.0..=y + 1.0);
        ui.painter().rect_filled(bar, 1, p.accent);
    }
    // The name follows the mouse.
    let layer = egui::LayerId::new(egui::Order::Tooltip, Id::unique("hubba-tasks-held-board"));
    let painter = ui.ctx().layer_painter(layer);
    let font = p.bold_font(p.size.nav);
    let text = painter.layout_no_wrap(e.name.clone(), font, p.text);
    let card =
        Rect::from_min_size(at + egui::vec2(12.0, -10.0), text.size()).expand2([9.0, 5.0].into());
    let stroke = Stroke::new(1.0, p.accent);
    painter.rect(
        card,
        p.corner.button,
        p.panel,
        stroke,
        egui::StrokeKind::Inside,
    );
    painter.galley(card.min + egui::vec2(9.0, 5.0), text, p.text);
}

/// "10 more": the boards that aren't listed, in a box beside the sidebar.
fn more_row(
    plugin: &mut TasksPlugin,
    ui: &mut egui::Ui,
    p: &Palette,
    more: &[Entry],
    icons: bool,
    act: &mut Option<Act>,
) {
    if more.is_empty() {
        return;
    }
    let waits: usize = more.iter().map(|e| e.waiting).sum();
    let on = more.iter().any(|e| e.open);
    let (rect, r) = if icons {
        icon_place(ui, Sense::click())
    } else {
        place(ui, Sense::click())
    };
    let name = format!("{} more", more.len());
    named(ui, &r, on, &name);
    let hot = r.hovered() || Popup::is_id_open(ui.ctx(), Popup::default_response_id(&r));
    // What waits on a board that isn't listed must not go unseen.
    let count = if icons {
        paint_icon(ui, p, rect, &format!("+{}", more.len()), (on, hot));
        icon_count(rect)
    } else {
        let (count, end) = count_place(p, rect, waits);
        paint(ui, p, rect, (&name, false), (on, hot), end);
        count
    };
    if waits > 0 {
        theme::waiting_count(ui.painter(), p, count, waits, 0.0);
    }
    let r = r.on_hover_cursor(CursorIcon::PointingHand);
    let tip = if icons { "More boards" } else { "" };
    let r = if icons && !hot { r } else { tooltip(r, tip) };
    if r.clicked() {
        plugin.ui.board_search.clear();
    }
    let was = act.is_some();
    Popup::menu(&r)
        .align(egui::RectAlign::RIGHT_START)
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
        .show(|ui| {
            more_box(&mut plugin.ui.board_search, ui, p, more, act);
            // After "Show in menu" the person may want to list another one.
            if !was && matches!(act, Some(Act::Open(_) | Act::Waiting(_))) {
                ui.close();
            }
        });
}

fn tooltip(r: Response, tip: &str) -> Response {
    if tip.is_empty() {
        r
    } else {
        r.on_hover_text(tip)
    }
}

fn more_box(
    search: &mut String,
    ui: &mut egui::Ui,
    p: &Palette,
    more: &[Entry],
    act: &mut Option<Act>,
) {
    ui.spacing_mut().item_spacing.y = 2.0;
    ui.set_width(270.0);
    let mut enter = false;
    if more.len() >= SEARCH_FROM {
        let field = TextEdit::singleline(search)
            .hint_text("Find a board…")
            .margin(egui::vec2(8.0, 6.0))
            .desired_width(f32::INFINITY);
        let e = ui.add(field);
        enter = e.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        // Once, when the box opens: then Tab can go on to the rows.
        let asked = e.id.with("focused");
        let open = ui.ctx().cumulative_pass_nr();
        let last = ui.data_mut(|d| std::mem::replace(d.get_temp_mut_or(asked, 0), open));
        if last + 1 < open {
            e.request_focus();
        }
        ui.add_space(4.0);
    }
    let q = search.trim().to_lowercase();
    let found = more.iter().filter(|e| e.name.to_lowercase().contains(&q));
    let mut found: Vec<&Entry> = found.collect();
    found.sort_by_cached_key(|e| (e.waiting == 0, e.name.to_lowercase()));
    if let Some(first) = found.first().filter(|_| enter) {
        *act = Some(Act::Open(first.name.clone()));
    }
    if found.is_empty() {
        let none = RichText::new("No board with that name").color(p.muted);
        ui.label(none.size(p.size.note));
    }
    let high = ui.ctx().content_rect().height();
    egui::ScrollArea::vertical()
        .max_height((high - 120.0).clamp(96.0, 420.0))
        .show(ui, |ui| {
            for e in found {
                more_entry(ui, p, e, act);
            }
            hubba_core::focus::follow(ui);
        });
}

/// A board in the box: a click opens it, "Show in menu" lists it.
fn more_entry(ui: &mut egui::Ui, p: &Palette, e: &Entry, act: &mut Option<Act>) {
    let size = egui::vec2(ui.available_width(), 30.0);
    let (rect, r) = ui.allocate_exact_size(size, Sense::click());
    named(ui, &r, e.open, &e.name);
    let list_id = r.id.with("list");
    let list = ui.ctx().read_response(list_id);
    let hot = r.hovered() || r.has_focus() || list.is_some_and(|l| l.hovered() || l.has_focus());
    let back = ui.visuals().widgets.hovered.weak_bg_fill;
    if hot || e.open {
        ui.painter().rect_filled(rect, p.corner.button, back);
    }
    let (count, mut end) = count_place(p, rect, e.waiting);
    if hot {
        let font = FontId::proportional(p.size.note);
        let text = "Show in menu".to_owned();
        let text = ui.painter().layout_no_wrap(text, font, p.accent);
        let place = egui::vec2(text.size().x + 12.0, rect.height());
        let right = rect.right() - if e.waiting > 0 { end - 4.0 } else { 2.0 };
        let place = Align2::RIGHT_CENTER.anchor_size(egui::pos2(right, rect.center().y), place);
        end += place.width();
        let l = ui
            .interact(place, list_id, Sense::click())
            .on_hover_cursor(CursorIcon::PointingHand);
        let at = Align2::CENTER_CENTER.anchor_size(place.center(), text.size());
        if l.hovered() {
            let line = Stroke::new(1.0, p.accent);
            ui.painter().hline(at.x_range(), at.bottom(), line);
        }
        ui.painter().galley(at.min, text, p.accent);
        if l.clicked() {
            *act = Some(Act::List(e.key.clone()));
        }
    }
    let color = if hot || e.open { p.text } else { p.nav_text };
    let font = theme::nav_font(p, p.size.nav, e.open);
    let place = rect.with_min_x(rect.left() + 10.0);
    let place = place.with_max_x(rect.right() - end);
    write_name(ui, place, (&e.name, e.private), font, color);
    waiting(ui, p, e, count, rect.height(), act);
    if r.on_hover_cursor(CursorIcon::PointingHand).clicked() {
        *act = Some(Act::Open(e.name.clone()));
    }
}

const NEW_TIP: &str = "Make a new board: a name, tags to start with, and who works on it";

/// "+ New board", and the trash at the end of the row.
fn foot(
    plugin: &TasksPlugin,
    ui: &mut egui::Ui,
    p: &Palette,
    on_page: bool,
    act: &mut Option<Act>,
) {
    /// Its middle is right under the arrow that folds the list.
    const BIN: f32 = 30.0;
    let (rect, r) = place(ui, Sense::hover());
    let new = rect.with_max_x(rect.right() - BIN);
    let r = ui.interact(new, r.id.with("new"), Sense::click());
    named(ui, &r, false, "New board");
    let hot = r.hovered() || r.has_focus();
    theme::nav_back(
        ui.painter(),
        p,
        new,
        p.corner.nav.into(),
        (false, hot),
        false,
    );
    let color = theme::nav_color(p, false, hot);
    let font = theme::nav_font(p, p.size.nav, false);
    let write = |text: &str| {
        let text = text.to_owned();
        ui.painter().layout_no_wrap(text, font.clone(), color)
    };
    let mut text = write("+ New board");
    if text.size().x > new.width() - TEXT {
        // A narrow sidebar, in a theme with wide letters.
        text = write("+ New");
    }
    let at = new.left_center() + egui::vec2(TEXT, -text.size().y / 2.0);
    ui.painter().galley(at, text, color);
    let r = r
        .on_hover_cursor(CursorIcon::PointingHand)
        .on_hover_text(NEW_TIP);
    if r.clicked() {
        *act = Some(Act::New);
    }
    let bin = rect.with_min_x(new.right());
    let r = ui.interact(bin, r.id.with("trash"), Sense::click());
    trash(plugin, ui, p, bin, r, on_page, act);
}

/// The trash is here and not in a board's menu, because it has the tasks of all boards.
fn trash(
    plugin: &TasksPlugin,
    ui: &egui::Ui,
    p: &Palette,
    rect: Rect,
    r: Response,
    on_page: bool,
    act: &mut Option<Act>,
) {
    let n = plugin.store.get().trash_len(now_unix());
    let on = on_page && plugin.ui.safety.trash_open;
    named(ui, &r, on, "Trash");
    let hot = r.hovered() || r.has_focus();
    theme::nav_back(ui.painter(), p, rect, p.corner.nav.into(), (on, hot), false);
    theme::bin(ui.painter(), rect.center(), theme::nav_color(p, on, hot));
    let tip = match n {
        0 => "Trash: empty".to_owned(),
        1 => "Trash: 1 deleted task, kept for 30 days".to_owned(),
        n => format!("Trash: {n} deleted tasks, kept for 30 days"),
    };
    let r = r
        .on_hover_cursor(CursorIcon::PointingHand)
        .on_hover_text(tip);
    if r.clicked() {
        *act = Some(Act::Trash);
    }
}

// The sidebar with only icons.

fn icon_place(ui: &mut egui::Ui, sense: Sense) -> (Rect, Response) {
    ui.allocate_exact_size(egui::vec2(38.0, 30.0), sense)
}

fn icon_count(row: Rect) -> egui::Pos2 {
    row.right_top() + egui::vec2(0.0, 4.0)
}

fn paint_icon(ui: &egui::Ui, p: &Palette, rect: Rect, text: &str, (on, hot): (bool, bool)) {
    theme::nav_back(ui.painter(), p, rect, p.corner.nav.into(), (on, hot), false);
    let color = theme::nav_color(p, on, hot);
    // Most are two to four letters; a longer one is made smaller, and then cut.
    let text: String = text.chars().take(5).collect();
    let small = if text.chars().count() > 3 { 0.8 } else { 1.0 };
    let font = theme::nav_font(p, p.size.small * small, on);
    let center = Align2::CENTER_CENTER;
    ui.painter().text(rect.center(), center, text, font, color);
}

fn icon(plugin: &TasksPlugin, ui: &mut egui::Ui, p: &Palette, e: &Entry, act: &mut Option<Act>) {
    let (rect, r) = icon_place(ui, Sense::click());
    named(ui, &r, e.open, &e.name);
    let hot = r.hovered() || r.context_menu_opened();
    paint_icon(ui, p, rect, &e.prefix, (e.open, hot));
    waiting(ui, p, e, icon_count(rect), 16.0, act);
    let r = r
        .on_hover_cursor(CursorIcon::PointingHand)
        .on_hover_text(&e.name);
    clicks(plugin, p, e, &r, act);
}

fn foot_icons(
    plugin: &TasksPlugin,
    ui: &mut egui::Ui,
    p: &Palette,
    on_page: bool,
    act: &mut Option<Act>,
) {
    let (rect, r) = icon_place(ui, Sense::click());
    named(ui, &r, false, "New board");
    paint_icon(ui, p, rect, "+", (false, r.hovered() || r.has_focus()));
    let r = r
        .on_hover_cursor(CursorIcon::PointingHand)
        .on_hover_text("New board");
    if r.clicked() {
        *act = Some(Act::New);
    }
    let (rect, r) = icon_place(ui, Sense::click());
    trash(plugin, ui, p, rect, r, on_page, act);
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{pos2, vec2, Event, Key, PointerButton, Pos2};
    use hubba_core::serde_json::json;
    use hubba_core::{edit, PluginContext};

    /// hubba's sidebar with the boards in it, and beside it the Tasks page or another one.
    struct Window {
        p: TasksPlugin,
        ctx: egui::Context,
        dir: std::path::PathBuf,
        /// The Tasks page is shown.
        on_page: bool,
        icons: bool,
    }

    impl Window {
        fn new(name: &str, boards: usize) -> Self {
            let dir = std::env::temp_dir().join(format!("hubba-nav-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            let mut p = TasksPlugin::new(&PluginContext::new(&dir));
            for b in ["Ada", "Bea", "Cia", "Dan", "Eva", "Fia", "Gun"]
                .iter()
                .take(boards)
            {
                p.call_tool("create_board", json!({"name": b})).unwrap();
                let task = json!({"title": format!("{b}'s"), "board": b});
                p.call_tool("create_task", task).unwrap();
            }
            p.call_tool("set_board_view", json!({"board": "Ada"}))
                .unwrap();
            p.refresh();
            let ctx = egui::Context::default();
            edit::install(&ctx);
            let mut w = Self {
                p,
                ctx,
                dir,
                on_page: true,
                icons: false,
            };
            w.frame(vec![]);
            w.frame(vec![]);
            w
        }

        fn frame(&mut self, events: Vec<Event>) {
            let input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1300.0, 900.0))),
                events,
                ..Default::default()
            };
            let (p, on_page, icons) = (&mut self.p, &mut self.on_page, self.icons);
            let mut full = self.ctx.run_ui(input, |ui| {
                egui::Panel::left("side")
                    .exact_size(220.0)
                    .frame(egui::Frame::NONE)
                    .show(ui, |ui| {
                        ui.spacing_mut().item_spacing.y = 0.0;
                        let look = NavListLook {
                            icons,
                            on_page: *on_page,
                        };
                        *on_page |= p.nav_list_ui(ui, look);
                    });
                if *on_page {
                    p.ui(ui);
                }
                edit::end_frame(ui.ctx());
            });
            full.textures_delta.clear();
        }

        /// The middle of a row, the first one 0.
        fn row(i: usize) -> Pos2 {
            pos2(90.0, ROW * (i as f32 + 0.5))
        }

        fn button(&mut self, pos: Pos2, button: PointerButton, pressed: bool) {
            self.frame(vec![Event::PointerButton {
                pos,
                button,
                pressed,
                modifiers: egui::Modifiers::NONE,
            }]);
        }

        fn click_with(&mut self, pos: Pos2, button: PointerButton) {
            self.frame(vec![Event::PointerMoved(pos)]);
            self.button(pos, button, true);
            self.button(pos, button, false);
            self.frame(vec![]);
            self.frame(vec![]);
        }

        fn click(&mut self, pos: Pos2) {
            self.click_with(pos, PointerButton::Primary);
        }

        fn write(&mut self, text: &str) {
            self.frame(vec![Event::Text(text.into())]);
        }

        fn key(&mut self, key: Key) {
            self.frame(vec![Event::Key {
                key,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }]);
            self.frame(vec![]);
        }

        fn open(&self) -> &str {
            self.p.view.get().board.as_deref().unwrap()
        }

        fn listed(&self) -> String {
            self.p.view.get().menu.shown.join(" ")
        }
    }

    impl Drop for Window {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    #[test]
    #[cfg_attr(miri, ignore)] // draws text
    fn a_click_opens_a_board_from_any_page() {
        let mut w = Window::new("open", 3);
        w.p.ui.selected = Some(1);
        w.click(Window::row(1));
        assert_eq!(w.open(), "Bea");
        assert_eq!(w.p.ui.selected, None, "a task on the other board closes");
        w.on_page = false;
        w.click(Window::row(2));
        assert_eq!(w.open(), "Cia");
        assert!(w.on_page, "Tasks is shown");
        // The open board's own row leads back to its cards.
        w.p.ui.archive_open = true;
        w.click(Window::row(2));
        assert!(!w.p.ui.archive_open);
        // "+ New board", and the trash at the end of its row.
        w.on_page = false;
        w.click(Window::row(3));
        assert!(w.on_page && w.p.ui.new_board.is_some());
        w.p.ui.new_board = None;
        w.click(pos2(203.0, Window::row(3).y));
        assert!(w.p.ui.safety.trash_open);
        // With icons only, the same rows.
        w.icons = true;
        w.click(pos2(18.0, 15.0));
        assert_eq!(w.open(), "Ada");
        assert!(!w.p.ui.safety.trash_open);
    }

    #[test]
    #[cfg_attr(miri, ignore)] // draws text
    fn a_new_name_is_saved_before_going_back() {
        let mut w = Window::new("leave", 2);
        BoardPick::Rename.run(&mut w.p, "Ada", false);
        w.frame(vec![]);
        w.frame(vec![]);
        w.write("Zoe");
        // The mouse's back button, pressed on the field itself.
        let field = w.ctx.memory(egui::Memory::focused).unwrap();
        let field = w.ctx.read_response(field).unwrap().rect.center();
        w.frame(vec![Event::PointerMoved(field)]);
        w.button(field, PointerButton::Extra1, true);
        assert!(!edit::leave(&w.ctx));
        w.button(field, PointerButton::Extra1, false);
        assert_eq!(w.open(), "Ada");
        assert!(!edit::leave(&w.ctx), "it saves in the next frame");
        w.frame(vec![]);
        assert_eq!(w.open(), "Zoe");
        assert!(edit::leave(&w.ctx));
    }

    #[test]
    #[cfg_attr(miri, ignore)] // draws text
    fn boards_keep_the_order_they_are_dragged_to() {
        let mut w = Window::new("drag", 4);
        let hold = |w: &mut Window, from: Pos2, to: Pos2| {
            w.frame(vec![Event::PointerMoved(from)]);
            w.button(from, PointerButton::Primary, true);
            w.frame(vec![Event::PointerMoved(from.lerp(to, 0.5))]);
            w.frame(vec![Event::PointerMoved(to)]);
            w.button(to, PointerButton::Primary, false);
            w.frame(vec![]);
        };
        hold(&mut w, Window::row(3), pos2(90.0, ROW + 4.0));
        assert_eq!(w.listed(), "ada dan bea cia");
        hold(&mut w, Window::row(0), pos2(90.0, ROW * 4.0 - 2.0));
        assert_eq!(w.listed(), "dan bea cia ada");
        // Let go over the page: nothing moves. Nor does a short pull.
        hold(&mut w, Window::row(0), pos2(700.0, 400.0));
        hold(&mut w, Window::row(1), Window::row(1) + vec2(0.0, 10.0));
        assert_eq!(w.listed(), "dan bea cia ada");
        assert_eq!(w.open(), "Ada", "dragging opens nothing");
    }

    #[test]
    #[cfg_attr(miri, ignore)] // draws text
    fn a_board_is_hidden_under_more_and_brought_back() {
        let mut w = Window::new("more", 7);
        assert_eq!(w.listed(), "ada bea cia dan eva");
        let act = |w: &mut Window, board: &str, pick| {
            Act::Pick(board.into(), pick).run(&mut w.p, false);
            w.frame(vec![]);
        };
        act(&mut w, "Bea", BoardPick::Hide);
        assert_eq!(w.listed(), "ada cia dan eva");
        // "3 more": a click opens the box, one in it the board, and the box closes.
        w.click(Window::row(4));
        assert!(Popup::is_any_open(&w.ctx));
        w.click(pos2(260.0, Window::row(4).y + 5.0));
        assert_eq!(w.open(), "Bea");
        assert!(!Popup::is_any_open(&w.ctx));
        assert_eq!(w.listed(), "ada cia dan eva", "opening it doesn't list it");
        // "Show in menu" is at the end of the row under the mouse.
        w.click(Window::row(4));
        let end = pos2(440.0, Window::row(4).y + 5.0);
        w.frame(vec![Event::PointerMoved(end)]);
        w.frame(vec![]);
        w.click(end);
        assert_eq!(w.listed(), "ada cia dan eva bea");
        assert_eq!(w.p.board().tasks.len(), 7);
    }

    #[test]
    #[cfg_attr(miri, ignore)] // draws text
    fn a_board_is_renamed_in_its_row() {
        let mut w = Window::new("rename", 3);
        // The first row of the menu a right-click opens.
        w.on_page = false;
        let at = Window::row(1);
        w.click_with(at, PointerButton::Secondary);
        w.click(at + vec2(30.0, 20.0));
        assert!(w.p.ui.renaming.is_some());
        assert!(!w.on_page, "it stays where it is");
        w.write("Work");
        w.key(Key::Enter);
        assert!(
            w.p.board().find_board("Work").is_some(),
            "the old name was marked"
        );
        assert_eq!(w.listed(), "ada work cia", "at the same place");
        // Esc puts the name back, a click elsewhere saves.
        let rename = |w: &mut Window| {
            Act::Pick("Work".into(), BoardPick::Rename).run(&mut w.p, false);
            w.frame(vec![]);
            w.frame(vec![]);
        };
        rename(&mut w);
        w.write("Nope");
        w.key(Key::Escape);
        assert!(w.p.ui.renaming.is_none());
        assert_eq!(w.listed(), "ada work cia");
        // A name that is taken: the field stays.
        rename(&mut w);
        w.write("Cia");
        w.key(Key::Enter);
        assert!(w.p.ui.renaming.is_some());
        w.key(Key::Escape);
        rename(&mut w);
        w.write("Play");
        w.click(pos2(600.0, 500.0));
        assert_eq!(w.listed(), "ada play cia");
    }

    #[test]
    #[cfg_attr(miri, ignore)] // draws text
    fn the_title_is_renamed_where_it_stands() {
        let mut w = Window::new("title", 2);
        let title = pos2(260.0, 40.0);
        w.click(title);
        assert!(w.p.ui.renaming.is_some());
        w.write("Nope");
        w.key(Key::Escape);
        assert_eq!(w.open(), "Ada");
        w.click(title);
        w.write("Garden");
        w.key(Key::Enter);
        assert_eq!(w.open(), "Garden");
        assert_eq!(w.listed(), "garden bea");
        w.click(title);
        w.write("Patio");
        w.click(pos2(700.0, 800.0));
        assert_eq!(w.open(), "Patio");
    }

    #[test]
    fn a_count_leads_to_what_waits_on_that_board() {
        let mut w = Window::new("waiting", 3);
        for id in ["ADA-1", "CIA-1"] {
            w.p.call_tool(
                "ask_person",
                json!({"id": id, "question": "Should old accounts be moved too?"}),
            )
            .unwrap();
        }
        assert!(Act::Waiting("Cia".into()).run(&mut w.p, false));
        assert_eq!(w.open(), "Cia");
        let open = w.p.ui.selected.and_then(|id| w.p.board().get(id));
        assert_eq!(open.unwrap().key(), "CIA-1");
    }
}
