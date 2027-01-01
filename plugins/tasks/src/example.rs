//! A made-up board, drawn exactly like the real one: Settings shows what a theme looks like
//! with it (T-192), and so does the phone (`phone::example`). It is only in memory and nothing in it can be clicked.

use hubba_core::egui::{self, Rect};
use hubba_core::theme::Palette;

use crate::model::{tag_key, Board, Note, Priority, Status};
use crate::view::View;
use crate::TasksPlugin;

pub(crate) const BOARD: &str = "Garden app";

/// Title, column, priority, tags.
const TASKS: [(&str, Status, Priority, &[&str]); 8] = [
    (
        "Watering reminder fires twice after midnight",
        Status::Todo,
        Priority::High,
        &["bug", "reminders"],
    ),
    (
        "Let people share a garden with family",
        Status::Todo,
        Priority::High,
        &["feature", "sharing"],
    ),
    (
        "Import plants from a spreadsheet",
        Status::Todo,
        Priority::Medium,
        &["feature", "import"],
    ),
    (
        "Sort plants by next watering day",
        Status::Todo,
        Priority::Low,
        &["feature"],
    ),
    (
        "Weather-aware watering plan",
        Status::InProgress,
        Priority::High,
        &["feature", "weather"],
    ),
    (
        "Photos load slowly in large gardens",
        Status::InProgress,
        Priority::Medium,
        &["bug", "performance"],
    ),
    (
        "Dark mode for the plant page",
        Status::Done,
        Priority::Medium,
        &["design"],
    ),
    (
        "Plant names cut off on small screens",
        Status::Done,
        Priority::High,
        &["bug"],
    ),
];
/// The task with notes, shown as the open one.
const OPEN: &str = "Weather-aware watering plan";

/// The narrowest page all three columns are drawn in. Narrower ones show the first two.
const THREE_COLUMNS: f32 = 780.0;

pub struct ExampleBoard(TasksPlugin);

impl Default for ExampleBoard {
    fn default() -> Self {
        let view = View {
            board: Some(BOARD.to_owned()),
            // Everything in Done was seen: no line there.
            done_seen: [(tag_key(BOARD), i64::MAX)].into(),
            ..View::default()
        };
        let board = garden();
        let open = board.tasks.iter().find(|t| t.title == OPEN).map(|t| t.id);
        let mut plugin = TasksPlugin::fixed(board, view);
        plugin.ui.selected = open;
        Self(plugin)
    }
}

impl ExampleBoard {
    /// Draw it over the whole of `ui`, in the theme that `ui`'s context has.
    pub fn show(&mut self, ui: &mut egui::Ui, p: &Palette) {
        let page = ui.max_rect();
        let all = page.width() >= THREE_COLUMNS;
        let side = if all { 20.0 } else { 14.0 };
        let mut inner = page.shrink2(egui::vec2(side, 14.0));
        if !all {
            // The third one is outside the picture.
            let gap = ui.spacing().item_spacing.x;
            let column = (inner.width() - gap) / 2.0;
            inner = Rect::from_min_size(
                inner.min,
                egui::vec2(column * 3.0 + gap * 2.0, inner.height()),
            );
            ui.set_clip_rect(page.with_max_x(page.right() - side + gap / 2.0));
        }
        // The columns go on below the picture.
        inner.max.y += 40.0;
        ui.scope_builder(egui::UiBuilder::new().max_rect(inner), |ui| {
            crate::ui::example(&mut self.0, ui, p, all);
        });
    }
}

pub(crate) fn garden() -> Board {
    let mut b = Board::default();
    let tags = ["bug", "feature"].map(str::to_owned);
    b.create_board_with(BOARD, &tags, false, Some("GA"))
        .expect("a new board");
    for (title, status, priority, tags) in TASKS {
        let t = b.create(title);
        t.status = status;
        t.priority = priority;
        t.tags = tags.iter().map(|t| (*t).to_owned()).collect();
        t.tags.push(BOARD.to_owned());
        if title == OPEN {
            let now = t.created_at;
            t.notes = ["You", "Claude"]
                .map(|author| Note {
                    author: author.to_owned(),
                    from_device: None,
                    text: String::new(),
                    at: now,
                })
                .into();
        }
        let id = t.id;
        b.give_key(id);
    }
    b
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_garden_has_every_kind_of_card() {
        let b = garden();
        assert_eq!(b.tasks[0].key(), "GA-1");
        for status in Status::ALL {
            let cards = b.column(status, crate::Sort::default_for(status), &[]);
            assert!(cards.len() >= 2, "{status:?}");
        }
        assert!(b.tasks.iter().any(|t| t.title == OPEN));
    }

    #[test]
    #[cfg_attr(miri, ignore)] // draws text
    fn drawing_it_saves_nothing() {
        let mut example = ExampleBoard::default();
        let ctx = egui::Context::default();
        hubba_core::fonts::install(&ctx, &hubba_core::theme::FOLIO.fonts);
        for width in [420.0, 960.0] {
            let input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(width, 440.0),
                )),
                ..Default::default()
            };
            let p = hubba_core::theme::FOLIO
                .palette(egui::Color32::BLUE, hubba_core::theme::Strength::Medium);
            let mut out = ctx.run_ui(input, |ui| {
                p.apply(ui.ctx());
                example.show(ui, &p);
            });
            assert!(!out.shapes.is_empty());
            out.textures_delta.clear(); // egui wants them used
        }
        assert_eq!(example.0.store.generation(), 0);
        assert_eq!(example.0.view.generation(), 0);
    }
}
