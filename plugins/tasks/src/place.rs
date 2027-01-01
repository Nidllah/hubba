//! Where on the page the person is, for going back and forward (T-71): the board, its
//! archive or older versions or the trash, and the open task.

use hubba_core::Plugin as _;

use crate::model::{tag_key, Task};
use crate::TasksPlugin;

/// What the page shows instead of the board's columns.
const ARCHIVE: &str = "archive";
const VERSIONS: &str = "versions";
const TRASH: &str = "trash";

/// As the window keeps it: `page|task|board`. The board's name comes last because the
/// person may write anything in it.
struct Place<'a> {
    /// Empty: the columns.
    page: &'a str,
    /// The open task's key, or empty.
    task: &'a str,
    /// The board's [`tag_key`]. Empty in the trash, which is the same for every board.
    board: &'a str,
}

impl<'a> Place<'a> {
    fn read(location: &'a str) -> Option<Self> {
        let (page, rest) = location.split_once('|')?;
        let (task, board) = rest.split_once('|')?;
        Some(Self { page, task, board })
    }
}

impl TasksPlugin {
    pub(crate) fn place(&self) -> String {
        let page = if self.ui.safety.trash_open {
            TRASH
        } else if self.ui.archive_open {
            ARCHIVE
        } else if self.ui.versions.is_some() {
            VERSIONS
        } else {
            ""
        };
        let task = self.ui.selected.and_then(|id| self.board().get(id));
        let task = task.map_or_default(Task::key);
        let board = self.view.get().board.as_deref();
        let board = board.filter(|_| page != TRASH).map_or_default(tag_key);
        format!("{page}|{task}|{board}")
    }

    /// Are its board and its task still there?
    pub(crate) fn has_place(&self, location: &str) -> bool {
        let Some(to) = Place::read(location) else {
            return location.is_empty();
        };
        let b = self.board();
        (to.page == TRASH || b.is_board(to.board))
            && (to.task.is_empty() || b.find_key(to.task).is_some())
    }

    pub(crate) fn go_to_place(&mut self, location: &str) {
        let Some(to) = Place::read(location) else {
            return self.go_home();
        };
        let board = self.board().find_board(to.board).map(|d| d.name.clone());
        if let Some(board) = board {
            self.go_to_board(board);
        }
        self.ui.selected = None;
        self.ui.safety.trash_open = to.page == TRASH;
        self.ui.archive_open = to.page == ARCHIVE;
        self.ui.versions = None;
        if to.page == VERSIONS {
            crate::versions_ui::open(self);
        }
        self.ui.selected = self.board().find_key(to.task).map(|t| t.id);
    }
}

#[cfg(test)]
mod tests {
    use hubba_core::serde_json::json;
    use hubba_core::{Plugin, PluginContext};

    use crate::TasksPlugin;

    fn plugin(name: &str) -> TasksPlugin {
        let dir = std::env::temp_dir().join(format!("hubba-place-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut p = TasksPlugin::new(&PluginContext::new(&dir));
        for board in ["Web", "Odd | name"] {
            p.call_tool("create_board", json!({"name": board})).unwrap();
            p.call_tool("create_task", json!({"board": board, "title": "One"}))
                .unwrap();
        }
        p.refresh();
        p
    }

    fn open(p: &TasksPlugin) -> &str {
        p.view.get().board.as_deref().unwrap()
    }

    #[test]
    fn every_place_is_found_again() {
        let mut p = plugin("again");
        let odd = p.board().board_list()[0].name.clone();
        let task = |p: &TasksPlugin, board: &str| {
            let b = p.board();
            let on = |t: &&crate::model::Task| b.boards_of(t).any(|x| x == board);
            b.tasks.iter().find(on).unwrap().id
        };
        let (web_task, odd_task) = (task(&p, "Web"), task(&p, &odd));

        p.go_to_board("Web".into());
        let web = p.location();
        p.ui.selected = Some(web_task);
        let on_web = p.location();
        p.ui.selected = None;
        p.go_to_board(odd.clone());
        let other = p.location();
        // A task of another board, opened from the search.
        p.ui.selected = Some(web_task);
        let searched = p.location();
        p.ui.archive_open = true;
        p.ui.selected = Some(odd_task);
        let archive = p.location();
        p.ui.archive_open = false;
        crate::versions_ui::open(&mut p);
        let versions = p.location();
        p.ui.safety.trash_open = true;
        let trash = p.location();

        let all = [web, on_web, other, searched, archive, versions, trash];
        for from in &all {
            for to in &all {
                p.go_to_location(from);
                assert!(p.has_location(to), "{to}");
                p.go_to_location(to);
                assert_eq!(p.location(), *to, "from {from}");
            }
        }
        p.go_to_location(&all[1]);
        assert_eq!((open(&p), p.ui.selected), ("Web", Some(web_task)));
        p.go_to_location(&all[3]);
        assert_eq!((open(&p), p.ui.selected), (&*odd, Some(web_task)));
        p.go_to_location("");
        assert_eq!(p.ui.selected, None);
    }

    #[test]
    fn a_place_goes_with_its_board_or_task() {
        let mut p = plugin("gone");
        p.go_to_board("Web".into());
        let web = p.location();
        p.ui.selected = p.board().find_key("WEB-1").map(|t| t.id);
        let task = p.location();
        assert!(p.has_location(&web) && p.has_location(&task));
        p.call_tool("delete_task", json!({"id": "WEB-1"})).unwrap();
        assert!(p.has_location(&web) && !p.has_location(&task));
        p.store.update(|b| b.delete_board("Web")).unwrap();
        assert!(!p.has_location(&web));
    }
}
