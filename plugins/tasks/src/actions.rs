//! What the search bar (Ctrl+K) can do on the board (T-201): a new task, archive Done, and
//! move the open task or change its priority.
//!
//! Everything here can be undone. An action is picked in the search bar but done by the
//! page, the next time it is drawn (see [`run`]), so its "Undo" notice is there too.

use hubba_core::egui;
use hubba_core::SearchAction;

use crate::model::{tag_key, Priority, Status};
use crate::TasksPlugin;

const NEW: &str = "new";
const ARCHIVE_DONE: &str = "archive-done";

fn action(id: String, title: String, place: &str) -> SearchAction {
    SearchAction {
        id,
        title,
        place: place.into(),
        ..SearchAction::default()
    }
}

/// See [`hubba_core::Plugin::actions`]. The open task's own come first.
pub fn list(plugin: &TasksPlugin, on_page: bool) -> Vec<SearchAction> {
    let mut all = Vec::new();
    let b = plugin.board();
    let open = plugin.ui.selected.filter(|_| on_page);
    if let Some(t) = open.and_then(|id| b.get(id)).filter(|t| !t.is_archived()) {
        let key = t.key();
        // Done first: that is where a task is on its way.
        for s in Status::ALL.into_iter().rev().filter(|s| *s != t.status) {
            all.push(action(
                format!("move/{key}/{}", s.as_str()),
                format!("Move {key} to {}", s.label()),
                "Task",
            ));
        }
        let here: Vec<String> = b.boards_of(t).map(|n| tag_key(n)).collect();
        let boards: Vec<_> = b
            .board_list()
            .into_iter()
            .filter(|d| !here.contains(&tag_key(&d.name)))
            .map(|d| {
                action(
                    format!("board/{key}/{}", d.name),
                    format!("Move {key} to {}", d.name),
                    "Board",
                )
            })
            .collect();
        if !boards.is_empty() {
            all.push(SearchAction {
                choices: boards,
                ..action(
                    format!("board/{key}"),
                    format!("Move {key} to another board"),
                    "Task",
                )
            });
        }
        for x in Priority::ALL.into_iter().filter(|x| *x != t.priority) {
            all.push(SearchAction {
                keywords: "priority".into(),
                ..action(
                    format!("priority/{key}/{}", x.as_str()),
                    format!("Set {key} to {}", x.label()),
                    "Task",
                )
            });
        }
        all.push(action(
            format!("archive/{key}"),
            format!("Archive {key}"),
            "Task",
        ));
    }
    let done = shown_in_done(plugin).len();
    if done > 0 {
        // Like the button on the column: with a tag filter on, only what is shown.
        let title = match (plugin.view.get().filter.is_empty(), done) {
            (true, _) => "Archive everything in Done".to_owned(),
            (false, 1) => "Archive the 1 task shown in Done".to_owned(),
            (false, n) => format!("Archive the {n} tasks shown in Done"),
        };
        all.push(action(ARCHIVE_DONE.into(), title, "Board"));
    }
    all.push(action(NEW.into(), "New task".into(), "Board"));
    all
}

fn shown_in_done(plugin: &TasksPlugin) -> Vec<u64> {
    let view = plugin.view.get();
    let sort = view.sort(Status::Done);
    let shown = plugin
        .board()
        .column(Status::Done, sort, &view.shown_tags());
    shown.iter().map(|t| t.id).collect()
}

/// Do what was picked in the search bar. Called before the page is drawn.
pub fn run(plugin: &mut TasksPlugin, ctx: &egui::Context) {
    let Some(id) = plugin.ui.asked.take() else {
        return;
    };
    let mut parts = id.splitn(3, '/');
    let what = parts.next().unwrap_or_default();
    match what {
        NEW => return crate::ui::start_new_task(ctx),
        ARCHIVE_DONE => {
            let ids = shown_in_done(plugin);
            return crate::safety_ui::archive(plugin, ctx, ids);
        }
        _ => {}
    }
    let (key, to) = (
        parts.next().unwrap_or_default(),
        parts.next().unwrap_or_default(),
    );
    // It may be gone, or have another key, since it was listed.
    let Some(task) = plugin.board().find_key(key).map(|t| t.id) else {
        return crate::safety_ui::notice(plugin, ctx, format!("{key} isn't there any more"));
    };
    match what {
        "move" => {
            if let Some(to) = Status::parse(to) {
                if crate::ui::move_card(plugin, task, to) {
                    crate::safety_ui::card_changed(plugin, ctx);
                }
            }
        }
        "priority" => {
            if let Some(to) = Priority::parse(to) {
                if crate::ui::set_priority(plugin, task, to) {
                    crate::safety_ui::card_changed(plugin, ctx);
                }
            }
        }
        "board" => crate::safety_ui::move_to_board(plugin, ctx, task, to),
        "archive" => crate::safety_ui::archive(plugin, ctx, vec![task]),
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::safety_ui::tests::{frame, plugin};
    use hubba_core::serde_json::json;
    use hubba_core::Plugin;

    fn titles(p: &TasksPlugin, on_page: bool) -> Vec<String> {
        p.actions(on_page).into_iter().map(|a| a.title).collect()
    }

    /// Pick the action with this title, or the choice with it.
    fn pick(p: &mut TasksPlugin, ctx: &egui::Context, title: &str) {
        let all = p.actions(true);
        let picked = all
            .iter()
            .chain(all.iter().flat_map(|a| &a.choices))
            .find(|a| a.title == title)
            .unwrap_or_else(|| panic!("no {title:?} in {all:?}"));
        p.run_action(&picked.id);
        frame(p, ctx, vec![]);
    }

    #[test]
    fn only_what_would_change_something_is_offered() {
        let (dir, mut p) = plugin("actions-list");
        assert_eq!(
            titles(&p, true),
            ["New task"],
            "nothing open, Done is empty"
        );
        p.ui.selected = Some(1);
        assert_eq!(titles(&p, false), ["New task"], "another page is shown");
        let key = p.board().get(1).unwrap().key();
        let on = |t: &str| t.replace("KEY", &key);
        assert_eq!(
            titles(&p, true),
            [
                on("Move KEY to Done"),
                on("Move KEY to In progress"),
                on("Set KEY to High"),
                on("Set KEY to Low"),
                on("Archive KEY"),
                on("New task"),
            ]
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    #[cfg_attr(miri, ignore)] // draws text
    fn picked_actions_are_done_and_can_be_undone() {
        let (dir, mut p) = plugin("actions-run");
        let ctx = egui::Context::default();
        let undo = || {
            vec![egui::Event::Key {
                key: egui::Key::Z,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::COMMAND,
            }]
        };
        hubba_core::shortcuts::Bindings::new(p.shortcuts(), &hubba_core::shortcuts::Saved::new())
            .install(&ctx);
        frame(&mut p, &ctx, vec![]);
        p.ui.selected = Some(1);
        let key = p.board().get(1).unwrap().key();
        let get = |p: &TasksPlugin| {
            let t = p.board().get(1).unwrap();
            (t.status, t.priority, t.is_archived())
        };
        let before = get(&p);

        for (title, after) in [
            ("Move KEY to Done", (Status::Done, before.1, false)),
            ("Set KEY to High", (before.0, Priority::High, false)),
            ("Archive KEY", (before.0, before.1, true)),
        ] {
            pick(&mut p, &ctx, &title.replace("KEY", &key));
            assert_eq!(get(&p), after, "{title}");
            frame(&mut p, &ctx, undo());
            assert_eq!(get(&p), before, "{title}, undone");
        }

        pick(&mut p, &ctx, &format!("Move {key} to Done"));
        pick(&mut p, &ctx, "Archive everything in Done");
        assert!(get(&p).2);
        assert_eq!(titles(&p, true), ["New task"], "archived: nothing to move");
        frame(&mut p, &ctx, undo());
        assert_eq!(get(&p), (Status::Done, before.1, false));

        for name in ["home", "shop"] {
            p.call_tool("create_board", json!({ "name": name }))
                .unwrap();
        }
        pick(&mut p, &ctx, &format!("Move {key} to home"));
        assert_eq!(p.ui.selected, None, "it isn't on this board any more");
        p.ui.selected = Some(1);
        let key = p.board().get(1).unwrap().key();
        assert!(!titles(&p, true).contains(&format!("Move {key} to home")));
        pick(&mut p, &ctx, &format!("Move {key} to shop"));
        let on_shop = |p: &TasksPlugin| {
            let b = p.board();
            b.boards_of(b.get(1).unwrap()).any(|n| n == "shop")
        };
        assert!(on_shop(&p));
        frame(&mut p, &ctx, undo());
        assert!(!on_shop(&p));

        // Gone since it was listed: nothing happens.
        p.run_action("move/T-999/done");
        frame(&mut p, &ctx, vec![]);
        pick(&mut p, &ctx, "New task");
        assert_eq!(p.ui.selected, None);
        assert!(
            ctx.text_edit_focused(),
            "the cursor is in the new task field"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
