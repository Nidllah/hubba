//! # Tasks plugin
//!
//! A Jira-style board for coding work: tasks move between **To do**, **In progress**
//! and **Done**, each with a description, priority, tags and a log of notes.
//! Agents can do everything the UI can through the MCP tools in [`TasksPlugin::tools`].
//!
//! Files: `model.rs` (data + rules, no UI), `images.rs` (picture files), `view.rs` (filter + sort on this computer),
//! `ui.rs` (the board), `settings_ui.rs` (tag colours in Settings), this file (glue).

mod conflict_ui;
mod images;
mod model;
mod pictures_ui;
mod safety_ui;
mod settings_ui;
mod sync;
mod ui;
mod view;

use std::sync::Arc;

use hubba_core::sync::SyncHub;

use hubba_core::plugin::args;
use hubba_core::serde_json::{json, Value};
use hubba_core::{JsonStore, Plugin, PluginContext, SearchItem, ToolResult, ToolSpec};

pub use model::{Board, Conflict, Note, Priority, Sort, Status, Task, Version};
pub use sync::Keep;
pub use ui::ONE_COLUMN_BELOW;
pub use view::View;

pub const ID: &str = "tasks";
/// How often an edit being typed is shared with other devices (see
/// [`TasksPlugin::sync_soon`]).
const SYNC_SOON: std::time::Duration = std::time::Duration::from_millis(250);

/// Synced documents for pictures (see [`TasksPlugin::image_sync_tick`]).
const WANTED_DOC: &str = "tasks.images.wanted";
const IMAGE_DOC: &str = "tasks.image.";

pub struct TasksPlugin {
    store: JsonStore<Board>,
    view: JsonStore<View>,
    images: images::Images,
    ui: ui::UiState,
    /// Only in the window: keeps the board the same on paired devices.
    sync: Option<SyncState>,
    /// Prepared search text of every task, for `list_tasks` with a `query` (T-85).
    search: hubba_core::search::SearchIndex,
}

struct SyncState {
    hub: Arc<SyncHub>,
    replica: String,
    /// Store generation we last stamped and published.
    done: Option<u64>,
    /// When [`TasksPlugin::sync_tick`] last ran.
    last: std::time::Instant,
    /// Pictures each other device asked for (by device name).
    wanted_by: std::collections::HashMap<String, Vec<String>>,
}

impl TasksPlugin {
    pub fn new(ctx: &PluginContext) -> Self {
        let sync = ctx.background_services().then(|| {
            let hub = ctx.sync_hub();
            SyncState {
                replica: hub.replica_id(),
                hub,
                done: None,
                last: std::time::Instant::now(),
                wanted_by: std::collections::HashMap::new(),
            }
        });
        Self {
            store: ctx.store(ID, "tasks.json"),
            view: ctx.store(ID, "view.json"),
            images: images::Images::new(ctx.plugin_dir(ID).join("images")),
            ui: ui::UiState::default(),
            sync,
            search: hubba_core::search::SearchIndex::default(),
        }
    }

    pub fn board(&self) -> &Board {
        self.store.get()
    }

    /// Pictures travel separately from the board, only to devices that ask for them:
    /// each device publishes the ids it is missing (`tasks.images.wanted`); a device that
    /// has one offers it as `tasks.image.<id>` (base64 PNG) until nobody wants it any more.
    fn image_sync_tick(&mut self) {
        let Some(s) = &mut self.sync else { return };
        let missing: Vec<String> = self
            .store
            .get()
            .tasks
            .iter()
            .flat_map(model::Task::images)
            .filter(|i| !self.images.has(&i.id))
            .map(|i| i.id.clone())
            .collect();
        // Pictures that arrived. Ones we already have (sent again on a new connection, or
        // asked for by another device) are dropped, so they don't wait in memory.
        for (doc, inc) in s.hub.take_inbox_prefix(IMAGE_DOC) {
            let id = &doc[IMAGE_DOC.len()..];
            if !missing.iter().any(|m| m == id) || self.images.has(id) {
                continue;
            }
            if let Err(e) = self.images.save_synced(id, &inc.data) {
                eprintln!("hubba: picture {id} from {} not saved: {e}", inc.from);
            } else {
                self.ui.external_change = true;
            }
        }
        let missing: Vec<&String> = missing.iter().filter(|i| !self.images.has(i)).collect();
        if let Ok(json) = hubba_core::serde_json::to_string(&missing) {
            s.hub.publish(WANTED_DOC, json);
        }
        // What other devices want from us.
        for inc in s.hub.take_inbox(WANTED_DOC) {
            let list: Vec<String> = hubba_core::serde_json::from_str(&inc.data).unwrap_or_default();
            s.wanted_by.insert(inc.from, list);
        }
        let wanted: std::collections::HashSet<&String> = s.wanted_by.values().flatten().collect();
        for doc in s.hub.published(IMAGE_DOC) {
            if !wanted.contains(&doc[IMAGE_DOC.len()..].to_owned()) {
                s.hub.unpublish(&doc);
            }
        }
        for id in wanted {
            if self.images.has(id) {
                let doc = format!("{IMAGE_DOC}{id}");
                if !s.hub.published(&doc).contains(&doc) {
                    if let Ok(b64) = self.images.base64(id) {
                        s.hub.publish(&doc, b64);
                    }
                }
            }
        }
    }

    /// After an edit in the window, share it now rather than on the next once-a-second
    /// refresh (X7). While typing, at most every [`SYNC_SOON`]: each share copies and
    /// stamps the whole board.
    fn sync_soon(&mut self, ctx: &hubba_core::egui::Context) {
        let Some(s) = &self.sync else { return };
        if s.done == Some(self.store.generation()) {
            return;
        }
        let since = s.last.elapsed();
        if since >= SYNC_SOON {
            self.sync_tick();
        } else {
            ctx.request_repaint_after(SYNC_SOON.saturating_sub(since));
        }
    }

    /// Record local changes, merge what other devices sent, and share the result.
    /// Cheap when nothing changed (called about once a second).
    fn sync_tick(&mut self) {
        let Some(s) = &mut self.sync else { return };
        s.last = std::time::Instant::now();
        let remotes: Vec<Board> = s
            .hub
            .take_inbox(sync::DOC)
            .into_iter()
            .filter_map(|inc| match hubba_core::serde_json::from_str(&inc.data) {
                Ok(b) => Some(b),
                Err(e) => {
                    eprintln!("hubba: tasks from {} could not be read: {e}", inc.from);
                    None
                }
            })
            .collect();
        if remotes.is_empty() && s.done == Some(self.store.generation()) {
            return;
        }
        let me = sync::Me {
            id: s.replica.clone(),
            name: s.hub.device_name(),
        };
        let work = |b: &mut Board| {
            let mut changed = sync::stamp(b, &me);
            for r in &remotes {
                changed |= sync::merge(b, r.clone());
            }
            changed |= sync::stamp(b, &me);
            changed
        };
        // Try on a copy first so the file is only written when something changed.
        let mut probe = self.store.get().clone();
        if work(&mut probe) {
            self.store.update(work);
            self.ui.external_change = true;
        }
        s.done = Some(self.store.generation());
        match hubba_core::serde_json::to_string(self.store.get()) {
            Ok(json) => s.hub.publish(sync::DOC, json),
            Err(e) => eprintln!("hubba: could not share tasks: {e}"),
        }
    }
}

impl TasksPlugin {
    /// The name other devices know this one by ("Desktop"), for "settled on …".
    pub(crate) fn device_name(&self) -> String {
        self.sync
            .as_ref()
            .map_or_else(hubba_core::sync::host_name, |s| s.hub.device_name())
    }

    /// Remove a tag from every task, its colour and this computer's filter.
    /// Returns how many tasks had it.
    fn delete_tag(&mut self, tag: &str) -> usize {
        let n = self.store.update(|b| b.delete_tag(tag));
        if self.view.get().is_filtered_by(tag) {
            self.view.update(|v| {
                v.filter
                    .retain(|t| model::tag_key(t) != model::tag_key(tag));
            });
        }
        n
    }

    /// T-59: there is no "all tasks" view. One board is always open (the last one used
    /// on this computer, else the first), and every task is on a board: a task without
    /// one (old data, a removed board, an older version on another device) gets the open
    /// board's tag. Cheap when nothing needs doing; runs on every refresh.
    pub(crate) fn settle_boards(&mut self) {
        let open = self.view.get().board.clone();
        let b = self.board();
        let valid = open
            .as_deref()
            .and_then(|n| b.find_board(n))
            .map(|d| d.name.clone());
        if b.tasks.iter().any(|t| b.boards_of(t).next().is_none()) {
            self.store.update(|b| b.home_tasks(valid.as_deref()));
        }
        let first = || self.board().board_list().first().map(|d| d.name.clone());
        let want = valid.or_else(first);
        if want != open {
            self.view.update(|v| v.board = want);
        }
    }

    /// Rename a tag everywhere (see [`Board::rename_tag`]) and in this computer's
    /// filter and open board, so the view keeps showing the same tasks.
    pub(crate) fn rename_tag(&mut self, old: &str, new: &str) -> Result<model::RenamedTag, String> {
        let r = self.store.update(|b| b.rename_tag(old, new))?;
        let (ok, nk) = (model::tag_key(old), model::tag_key(&r.name));
        let v = self.view.get();
        let open = v.board.as_deref().is_some_and(|b| model::tag_key(b) == ok);
        if open || v.is_filtered_by(old) {
            self.view.update(|v| {
                if open {
                    v.board = Some(r.name.clone());
                }
                let mut seen = false;
                v.filter.retain_mut(|t| {
                    let k = model::tag_key(t);
                    if k != ok && k != nk {
                        return true;
                    }
                    let first = !seen;
                    seen = true;
                    t.clone_from(&r.name);
                    first
                });
            });
        }
        Ok(r)
    }
}

/// How a task looks to an agent: the stored fields plus its human key ("T-12").
fn task_json(t: &Task) -> Value {
    let mut v = hubba_core::serde_json::to_value(t).unwrap_or_default();
    v["key"] = json!(t.key());
    // Sync bookkeeping is noise for agents.
    if let Some(o) = v.as_object_mut() {
        o.remove("clocks");
        o.remove("uid");
        o.remove("images");
    }
    let pics: Vec<Value> = t
        .images()
        .map(|i| json!({"image": i.id, "width": i.w, "height": i.h, "added_at": i.at}))
        .collect();
    if !pics.is_empty() {
        v["images"] = json!(pics);
    }
    v
}

/// `{"todo": true, "done": false}` under `key`: a true/false per column.
fn column_flags(a: &Value, key: &str) -> Result<Vec<(Status, bool)>, String> {
    let mut out = Vec::new();
    if let Some(o) = a.get(key).and_then(Value::as_object) {
        for (col, v) in o {
            let status = Status::parse(col).ok_or_else(|| format!("unknown column `{col}`"))?;
            let c = v
                .as_bool()
                .ok_or_else(|| format!("`{key}.{col}` must be true or false"))?;
            out.push((status, c));
        }
    }
    Ok(out)
}

fn view_json(v: &View) -> Value {
    let sort: hubba_core::serde_json::Map<String, Value> = Status::ALL
        .iter()
        .map(|s| (s.as_str().to_owned(), json!(v.sort(*s).as_str())))
        .collect();
    let collapsed: hubba_core::serde_json::Map<String, Value> = Status::ALL
        .iter()
        .map(|s| (s.as_str().to_owned(), json!(v.collapsed(*s))))
        .collect();
    let aside: hubba_core::serde_json::Map<String, Value> = Status::ALL
        .iter()
        .map(|s| (s.as_str().to_owned(), json!(v.is_aside(*s))))
        .collect();
    json!({ "board": v.board, "filter": v.filter, "sort": sort, "collapsed": collapsed, "aside": aside })
}

/// How many settled conflicts `list_conflicts` shows.
const RECENTLY_SETTLED: usize = 10;

/// resolve_conflict's `id`: a task ("T-12", 12) or a conflict's own id from
/// list_conflicts (`conflict_id`), either works.
fn conflict_task_arg(b: &Board, a: &Value) -> Result<u64, String> {
    if let Some(Value::String(s)) = a.get("id") {
        let s = s.trim();
        if let Some(c) = b.conflicts.iter().find(|c| c.id == s) {
            return b
                .by_uid(&c.task)
                .map(|t| t.id)
                .ok_or_else(|| format!("the task of conflict `{s}` was deleted"));
        }
    }
    id_arg(a)
}

/// A task id that isn't there: say where to look, so the agent can fix its call.
fn no_task(id: u64) -> String {
    format!("no task T-{id} (list_tasks shows the tasks, list_trash the deleted ones)")
}

fn id_arg(a: &Value) -> Result<u64, String> {
    match a.get("id") {
        Some(Value::Number(n)) => n
            .as_u64()
            .ok_or_else(|| "`id` must be a positive number".into()),
        Some(Value::String(s)) => model::parse_id(s).ok_or_else(|| format!("bad task id `{s}`")),
        _ => Err("missing `id` (e.g. \"T-12\" or 12)".into()),
    }
}

/// The board an agent's new task goes on (`create_task`), as the board's own name.
/// `board` names it; otherwise a board's name in `tags`; otherwise the only board.
/// With several boards and none named it is an error listing them, never the board
/// open in the window. With no boards yet, `None`: the first refresh makes one.
fn new_task_board(
    b: &Board,
    asked: Option<&str>,
    tags: &[String],
) -> Result<Option<String>, String> {
    let names = || {
        let v: Vec<String> = b
            .board_list()
            .iter()
            .map(|d| format!("\"{}\"", d.name))
            .collect();
        v.join(", ")
    };
    if let Some(name) = asked {
        let d = b.find_board(name).ok_or_else(|| {
            format!(
                "there is no board called “{name}”. The boards: {}. Make one with create_board if the work belongs to a new project.",
                names()
            )
        })?;
        // A different board in `tags` too: ask rather than pick one.
        if let Some(other) = tags
            .iter()
            .find(|x| b.is_board(x) && model::tag_key(x) != model::tag_key(&d.name))
        {
            return Err(format!(
                "`board` is “{}” but `tags` names the board “{other}”: a task is on one board",
                d.name
            ));
        }
        return Ok(Some(d.name.clone()));
    }
    let in_tags: Vec<&String> = tags.iter().filter(|x| b.is_board(x)).collect();
    match in_tags.as_slice() {
        [one] => return Ok(b.find_board(one).map(|d| d.name.clone())),
        [_, _, ..] => return Err("`tags` names more than one board: a task is on one board. Pass the right one as `board`".into()),
        [] => {}
    }
    match b.board_list().as_slice() {
        [] => Ok(None),
        [only] => Ok(Some(only.name.clone())),
        _ => Err(format!(
            "say which board the task goes on: pass `board`, one of {} (see list_boards). The board open in the window is only what the person is looking at.",
            names()
        )),
    }
}

fn apply_fields(t: &mut Task, a: &Value) -> Result<(), String> {
    if let Some(title) = args::str(a, "title") {
        if title.trim().is_empty() {
            return Err("title can't be empty".into());
        }
        t.title = title.trim().into();
    }
    if let Some(d) = args::str(a, "description") {
        t.description = d.into();
    }
    if let Some(s) = args::str(a, "status") {
        t.status = Status::parse(s).ok_or_else(|| format!("unknown status `{s}`"))?;
    }
    if let Some(p) = args::str(a, "priority") {
        t.priority = Priority::parse(p).ok_or_else(|| format!("unknown priority `{p}`"))?;
    }
    if let Some(tags) = args::string_list(a, "tags") {
        t.tags = tags;
    }
    t.touch();
    Ok(())
}

impl Plugin for TasksPlugin {
    fn id(&self) -> &'static str {
        ID
    }

    fn name(&self) -> &'static str {
        "Tasks"
    }

    fn description(&self) -> &'static str {
        "Jira-style board for coding tasks: To do, In progress, Done, with notes."
    }

    fn icon(&self) -> &'static str {
        "☑"
    }

    fn refresh(&mut self) {
        self.view.reload_if_changed();
        if self.store.reload_if_changed() {
            self.ui.external_change = true;
        }
        self.sync_tick();
        self.image_sync_tick();
        self.settle_boards();
    }

    fn search_revision(&self) -> Option<u64> {
        // Every save and every reload of tasks.json bumps it; the items come only from it.
        Some(self.store.generation())
    }

    fn search_items(&self) -> Vec<SearchItem> {
        self.board()
            .tasks
            .iter()
            .map(|t| SearchItem {
                id: t.id.to_string(),
                title: t.title.clone(),
                subtitle: format!("{} · {}", t.key(), t.status.label()),
                keywords: format!(
                    "{} {} {}",
                    t.tags.join(" "),
                    t.description,
                    t.notes
                        .iter()
                        .map(|n| n.text.as_str())
                        .collect::<Vec<_>>()
                        .join(" ")
                ),
                // "@hubba" in the search finds only tasks on that board.
                scopes: self.board().boards_of(t).cloned().collect(),
            })
            .collect()
    }

    fn open_item(&mut self, item_id: &str) {
        if let Ok(id) = item_id.parse() {
            self.ui.selected = Some(id);
        }
    }

    fn go_home(&mut self) {
        self.ui.selected = None;
    }

    fn location(&self) -> String {
        self.ui.selected.map_or_default(|id| id.to_string())
    }

    fn agent_guide(&self) -> &'static str {
        include_str!("../AGENT_GUIDE.md")
    }

    fn tools(&self) -> Vec<ToolSpec> {
        let status = json!({"type": "string", "enum": ["todo", "in_progress", "done"],
            "description": "The column: todo (To do), in_progress (In progress) or done (Done)"});
        let priority = json!({"type": "string", "enum": ["low", "medium", "high"],
            "description": "high comes first in its column; default medium"});
        let id =
            json!({"type": ["string", "integer"], "description": "Task id, e.g. \"T-12\" or 12"});
        let tags = json!({"type": "array", "items": {"type": "string"},
            "description": "All the task's tags: its board's name (see list_boards) plus any others, e.g. [\"myproject\", \"bug\"]"});
        let title =
            json!({"type": "string", "description": "Short, e.g. \"Fix crash when saving\""});
        let description =
            json!({"type": "string", "description": "What needs to be done, and why"});
        let tag = json!({"type": "string", "description": "Tag name, e.g. \"bug\""});
        let board = json!({"type": "string", "description": "Board name, e.g. \"myproject\" (see list_boards)"});
        let image = json!({"type": "string", "description": "Picture id from get_task's `images`"});
        vec![
            ToolSpec::new(
                "list_tasks",
                "List tasks (without notes) from all boards. Pass `tag` with a board's name to see one board. Optionally filter by status, more tags, or a fuzzy text query.",
                json!({"type": "object", "properties": {
                    "status": status, "tag": {"type": "string", "description": "Only tasks with this tag, e.g. a board's name"},
                    "tags": {"type": "array", "items": {"type": "string"}, "description": "Only tasks that have all of these tags"},
                    "query": {"type": "string", "description": "Fuzzy search, word order doesn't matter"}
                }}),
            ),
            ToolSpec::new(
                "get_task",
                "Get one task with its full description and note log. Read it before you start on a task: the notes may hold the person's comments.",
                json!({"type": "object", "properties": {"id": id}, "required": ["id"]}),
            ),
            ToolSpec::new(
                "create_task",
                "Create a task, so the person sees the work on their board. Pass `board`: the project's board (see list_boards; create_board if the project has none). It is required when there is more than one board, and never guessed from the board open in the window. Starts in `todo` unless a status is given.",
                json!({"type": "object", "properties": {
                    "title": title, "description": description,
                    "status": status, "priority": priority, "tags": tags,
                    "board": {"type": "string", "description": "The board the task goes on, e.g. \"myproject\" (a name from list_boards). Required when there is more than one board"}
                }, "required": ["title"]}),
            ),
            ToolSpec::new(
                "update_task",
                "Change fields of a task. Only the fields you pass are changed. Move it between columns with `status`: \"in_progress\" when you start, \"done\" when it is finished. `tags` replaces all its tags, so send the full list. Board tags are locked: a new board tag moves the task to that board, and its last board tag stays even if left out of `tags`.",
                json!({"type": "object", "properties": {
                    "id": id, "title": title, "description": description,
                    "status": status, "priority": priority, "tags": tags
                }, "required": ["id"]}),
            ),
            ToolSpec::new(
                "add_note",
                "Add a note to a task's log, so the person can follow your work: what you did, what you found, what is left. Write one at each meaningful step, not for every small change. If you need the person, start it with \"Waiting for you:\". Notes are shown with author and time and can't be edited later.",
                json!({"type": "object", "properties": {
                    "id": id, "text": {"type": "string", "description": "One or two short sentences, e.g. \"Done: login works. Left: tests.\""},
                    "author": {"type": "string", "description": "Your name as the person should see it, e.g. \"Claude\". Default: \"agent\""}
                }, "required": ["id", "text"]}),
            ),
            ToolSpec::new(
                "list_conflicts",
                "Tasks that were changed on two devices before they could sync. The newest change is in use; each conflict shows both versions (value, device name, unix time). field \"deleted\" means one device deleted the task while another changed it. Answer with resolve_conflict. Also lists recently_settled ones (when, on which device, what was kept), so an empty list can be told apart from \"already settled\".",
                json!({"type": "object", "properties": {}}),
            ),
            ToolSpec::new(
                "resolve_conflict",
                "Settle all open conflicts of a task. id: the task key (\"T-12\"), or a conflict_id from list_conflicts. If it was already settled (e.g. by the person) the result says so with already_settled: true. keep: \"current\" (the version in use; for a delete conflict, keep the task), \"other\" (switch to the other version; for a delete conflict, delete the task), or \"both\" (the other version becomes a new task). To merge the two by hand, call update_task with the merged text first, then resolve with \"current\".",
                json!({"type": "object", "properties": {
                    "id": id,
                    "keep": {"type": "string", "enum": ["current", "other", "both"]}
                }, "required": ["id", "keep"]}),
            ),
            ToolSpec::new(
                "list_tags",
                "Every tag used on the board with how many tasks have it and its colour (custom = picked by the person; otherwise automatic: issue/bug red, feature blue). Also returns the colours you can pick.",
                json!({"type": "object", "properties": {}}),
            ),
            ToolSpec::new(
                "set_tag_color",
                "Change the colour of a tag on the board (synced to paired devices). color: a name from list_tags' `colors`, \"#rrggbb\", or \"auto\" to go back to the automatic colour.",
                json!({"type": "object", "properties": {
                    "tag": tag, "color": {"type": "string", "description": "A colour name from list_tags, \"#rrggbb\" or \"auto\""}
                }, "required": ["tag", "color"]}),
            ),
            ToolSpec::new(
                "delete_tag",
                "Delete a tag from hubba: it is removed from every task (synced to paired devices) and its colour is forgotten. Returns how many tasks had it. A board's tag can't be deleted (see rename_board, delete_board).",
                json!({"type": "object", "properties": {"tag": tag}, "required": ["tag"]}),
            ),
            ToolSpec::new(
                "rename_tag",
                "Rename a tag on every task, e.g. to fix spelling or capitals (\"hubba\" → \"Hubba\"). It keeps its colour, and a board with that name is renamed with it (synced to paired devices). If new_name is already a tag, the two are joined into one. Returns how many tasks had it and whether it was joined (merged).",
                json!({"type": "object", "properties": {
                    "tag": tag, "new_name": {"type": "string", "description": "The tag's new name"}
                }, "required": ["tag", "new_name"]}),
            ),
            ToolSpec::new(
                "get_board_view",
                "How the board is shown on this computer: the open task board (one is always open), the tag filter (only cards with all these tags are shown) each column's sort order and which columns are folded (collapsed: only the first cards show, fading out) or set aside (aside: a slim strip with just the name and count).",
                json!({"type": "object", "properties": {}}),
            ),
            ToolSpec::new(
                "set_board_view",
                "Change how the board is shown on this computer. board: which task board is open (a name from list_boards). filter: tags a card must all have to be shown ([] shows everything). sort: per column (todo, in_progress, done), one of priority (issues first, then high priority first), recent (last changed first), oldest (created first), finished (most recently moved into the column first; the default for done). collapsed: per column, true folds it (shows the first few cards, fading out), false opens it; done is folded by default. aside: per column, true shrinks it to a slim strip with its name and count (the other columns get wider), false brings it back. Only what you pass changes.",
                json!({"type": "object", "properties": {
                    "board": {"type": "string", "description": "The board to open (a name from list_boards)"},
                    "filter": {"type": "array", "items": {"type": "string"}, "description": "Tags a card must all have to be shown; [] shows everything"},
                    "sort": {"type": "object", "description": "Per column: priority, recent, oldest or finished", "properties": {
                        "todo": {"type": "string"}, "in_progress": {"type": "string"}, "done": {"type": "string"}
                    }},
                    "collapsed": {"type": "object", "description": "Per column: true folds it, false opens it", "properties": {
                        "todo": {"type": "boolean"}, "in_progress": {"type": "boolean"}, "done": {"type": "boolean"}
                    }},
                    "aside": {"type": "object", "description": "Per column: true shrinks it to a slim strip, false brings it back", "properties": {
                        "todo": {"type": "boolean"}, "in_progress": {"type": "boolean"}, "done": {"type": "boolean"}
                    }}
                }}),
            ),
            ToolSpec::new(
                "copy_for_claude",
                "The text the board's \"Copy for Claude\" buttons put on the clipboard: a ready prompt asking Claude to work on the task(s), with key, title and description, and to keep the board updated (In progress, short notes with add_note, \"Waiting for you:\" when blocked, Done). Pass ids for specific tasks, or status for a whole column (shown in the board's order and tag filter). Returns the text; it does not touch the clipboard.",
                json!({"type": "object", "properties": {
                    "ids": {"type": "array", "items": {"type": ["string", "integer"]}, "description": "Task ids, e.g. [\"T-12\", 13]"},
                    "status": status
                }}),
            ),
            ToolSpec::new(
                "get_image",
                "See the pictures on a task (e.g. screenshots of a bug the person pasted in). Returns the pictures themselves. Pass `image` (an id from get_task's `images`) for one picture; without it you get all of the task's pictures.",
                json!({"type": "object", "properties": {
                    "id": id, "image": image
                }, "required": ["id"]}),
            ),
            ToolSpec::new(
                "add_image",
                "Attach a picture (PNG or JPEG) to a task, like pasting a screenshot into it. Give either `path` (a file on this computer) or `data_base64`. Very big pictures are made smaller.",
                json!({"type": "object", "properties": {
                    "id": id, "path": {"type": "string", "description": "Full path of a PNG or JPEG file on this computer"},
                    "data_base64": {"type": "string", "description": "The picture itself, base64 (instead of path)"}
                }, "required": ["id"]}),
            ),
            ToolSpec::new(
                "remove_image",
                "Remove a picture from a task (`image` is an id from get_task's `images`).",
                json!({"type": "object", "properties": {
                    "id": id, "image": image
                }, "required": ["id", "image"]}),
            ),
            ToolSpec::new(
                "list_boards",
                "The task boards (separate workspaces, e.g. one per project) with how many tasks each has, and which one is open on this computer. A board shows the tasks tagged with its name. Every task is on a board: one board tag, locked to it. To move a task, give it the other board's tag (its old board tag goes by itself); a task's last board tag can't be taken away.",
                json!({"type": "object", "properties": {}}),
            ),
            ToolSpec::new(
                "create_board",
                "Make a new task board, e.g. for a new project (one board per project is recommended). Its name is also the tag its tasks get. Tell the person you made it.",
                json!({"type": "object", "properties": {"name": {"type": "string", "description": "Short, e.g. the project's name"}}, "required": ["name"]}),
            ),
            ToolSpec::new(
                "rename_board",
                "Rename a task board; the tag on all its tasks is renamed with it.",
                json!({"type": "object", "properties": {
                    "name": board, "new_name": {"type": "string", "description": "The board's new name"}
                }, "required": ["name", "new_name"]}),
            ),
            ToolSpec::new(
                "delete_board",
                "Delete a task board AND all its tasks: they go to the trash together, and restore_board brings them all back for 30 days. A big step: only do this when the person asks for this board to be deleted. The last board can't be deleted.",
                json!({"type": "object", "properties": {"name": board}, "required": ["name"]}),
            ),
            ToolSpec::new(
                "restore_board",
                "Bring a deleted board back from the trash with all the tasks that were deleted with it (see list_trash's `boards`).",
                json!({"type": "object", "properties": {"name": {"type": "string", "description": "The deleted board's name, from list_trash's `boards`"}}, "required": ["name"]}),
            ),
            ToolSpec::new(
                "help",
                "Short explanations of a task's parts (description, notes, tags, priority, pictures, copy for Claude): the same text the task panel's ? shows.",
                json!({"type": "object", "properties": {}}),
            ),
            ToolSpec::new(
                "delete_task",
                "Delete a task: it moves to the trash, where it can be restored for 30 days (restore_task). Prefer setting status to `done` unless asked to delete.",
                json!({"type": "object", "properties": {"id": id}, "required": ["id"]}),
            ),
            ToolSpec::new(
                "list_trash",
                "What can still be restored (deleted in the last 30 days), newest first, with when it was deleted (unix seconds): `trash` = deleted tasks (restore_task), `boards` = deleted boards with the tasks that went with them (restore_board brings a board back with its tasks).",
                json!({"type": "object", "properties": {}}),
            ),
            ToolSpec::new(
                "restore_task",
                "Bring a task back from the trash, exactly as it was (same number, tags, notes and pictures).",
                json!({"type": "object", "properties": {"id": id}, "required": ["id"]}),
            ),
            ToolSpec::new(
                "empty_trash",
                "Empty the trash so its tasks and boards can no longer be restored. Only do this when the person asks for it.",
                json!({"type": "object", "properties": {}}),
            ),
        ]
    }

    fn call_tool(&mut self, name: &str, a: Value) -> ToolResult {
        self.store.reload_if_changed();
        match name {
            "list_tasks" => {
                let status = match args::str(&a, "status") {
                    Some(s) => {
                        Some(Status::parse(s).ok_or_else(|| format!("unknown status `{s}`"))?)
                    }
                    None => None,
                };
                let tag = args::str(&a, "tag").map(hubba_core::search::normalize);
                let all_tags = args::string_list(&a, "tags").unwrap_or_default();
                let matcher = args::str(&a, "query")
                    .map(hubba_core::search::Matcher::new)
                    .filter(|m| !m.is_empty());
                if matcher.is_some() {
                    let mut index = std::mem::take(&mut self.search);
                    index.refresh(self.search_revision(), || self.search_items());
                    self.search = index;
                }
                // One score per task, in board order (the index is built from it).
                let scores: Box<dyn Iterator<Item = Option<i32>>> = match &matcher {
                    Some(m) => Box::new(self.search.scores(m)),
                    None => Box::new(std::iter::repeat(Some(0))),
                };
                let list: Vec<Value> = self
                    .board()
                    .tasks
                    .iter()
                    .zip(scores)
                    .filter(|(_, score)| score.is_some())
                    .filter(|(t, _)| status.is_none_or(|s| t.status == s))
                    .filter(|(t, _)| {
                        tag.as_ref().is_none_or(|g| {
                            t.tags
                                .iter()
                                .any(|x| hubba_core::search::normalize(x) == *g)
                        })
                    })
                    .filter(|(t, _)| t.has_tags(&all_tags))
                    .map(|(t, _)| {
                        json!({
                            "key": t.key(), "id": t.id, "title": t.title,
                            "status": t.status.as_str(), "priority": t.priority.as_str(),
                            "tags": t.tags, "notes": t.notes.len(), "updated_at": t.updated_at
                        })
                    })
                    .collect();
                Ok(json!({ "tasks": list }))
            }
            "get_task" => {
                let id = id_arg(&a)?;
                self.board()
                    .get(id)
                    .map(task_json)
                    .ok_or_else(|| no_task(id))
            }
            "get_image" => {
                let id = id_arg(&a)?;
                let t = self.board().get(id).ok_or_else(|| no_task(id))?;
                let one = args::str(&a, "image");
                let pics: Vec<&model::Image> = t
                    .images()
                    .filter(|i| one.is_none_or(|x| x == i.id))
                    .collect();
                if pics.is_empty() {
                    return Err(match one {
                        Some(x) => format!("{} has no picture `{x}`", t.key()),
                        None => format!("{} has no pictures", t.key()),
                    });
                }
                let mut list = Vec::new();
                let mut data = Vec::new();
                for i in pics {
                    data.push(
                        json!({"data": self.images.base64(&i.id)?, "mime_type": "image/png"}),
                    );
                    list.push(json!({"image": i.id, "width": i.w, "height": i.h}));
                }
                Ok(json!({"key": t.key(), "images": list, "mcp_images": data}))
            }
            "add_image" => {
                let id = id_arg(&a)?;
                if self.board().get(id).is_none() {
                    return Err(no_task(id));
                }
                let bytes = match (args::str(&a, "path"), args::str(&a, "data_base64")) {
                    (Some(p), _) => std::fs::read(p).map_err(|e| format!("can't read {p}: {e}"))?,
                    (None, Some(b)) => {
                        use base64::Engine;
                        base64::engine::general_purpose::STANDARD
                            .decode(b.trim())
                            .map_err(|e| format!("`data_base64` is not base64: {e}"))?
                    }
                    (None, None) => return Err("give `path` or `data_base64`".into()),
                };
                let img = self.images.save_encoded(&bytes)?;
                self.store.update(|b| {
                    let t = b.get_mut(id).ok_or_else(|| no_task(id))?;
                    t.add_image(img);
                    Ok(task_json(t))
                })
            }
            "remove_image" => {
                let id = id_arg(&a)?;
                let image = args::required_str(&a, "image")?.to_owned();
                self.store.update(|b| {
                    let t = b.get_mut(id).ok_or_else(|| no_task(id))?;
                    if !t.remove_image(&image) {
                        return Err(format!("{} has no picture `{image}`", t.key()));
                    }
                    Ok(task_json(t))
                })
            }
            "create_task" => {
                let title = args::required_str(&a, "title")?.to_owned();
                if title.trim().is_empty() {
                    return Err("title can't be empty".into());
                }
                // Check the arguments before anything is saved.
                apply_fields(Board::default().create("probe"), &a)?;
                let asked = args::str(&a, "board").map(str::to_owned);
                let tags = args::string_list(&a, "tags").unwrap_or_default();
                self.store.update(|b| {
                    // Never the board that happens to be open in the window: that is
                    // only what the person is looking at (an agent's task once landed
                    // on another project's board that way).
                    let home = new_task_board(b, asked.as_deref(), &tags)?;
                    let id = b.create(&title).id;
                    apply_fields(b.get_mut(id).expect("just made"), &a)?;
                    let t = b.get_mut(id).expect("just made");
                    if let Some(home) = home {
                        t.tags
                            .retain(|x| model::tag_key(x) != model::tag_key(&home));
                        t.tags.insert(0, home);
                    }
                    Ok(task_json(t))
                })
            }
            "update_task" => {
                let id = id_arg(&a)?;
                self.store.update(|b| {
                    let t = b.get_mut(id).ok_or_else(|| no_task(id))?;
                    let old = t.tags.clone();
                    apply_fields(t, &a)?;
                    // The board tag is locked to the board (T-59): see board_locked_tags.
                    let new = std::mem::take(&mut b.get_mut(id).expect("found").tags);
                    let tags = b.board_locked_tags(&old, new);
                    let t = b.get_mut(id).expect("found");
                    t.tags = tags;
                    Ok(task_json(t))
                })
            }
            "add_note" => {
                let id = id_arg(&a)?;
                let text = args::required_str(&a, "text")?.trim().to_owned();
                let author = args::str(&a, "author").unwrap_or("agent").to_owned();
                self.store.update(|b| {
                    let t = b.get_mut(id).ok_or_else(|| no_task(id))?;
                    t.notes.push(Note {
                        at: hubba_core::time::now_unix(),
                        author,
                        text,
                    });
                    t.touch();
                    Ok(task_json(t))
                })
            }
            "list_conflicts" => {
                let b = self.board();
                let list: Vec<Value> = b
                    .open_conflicts(None)
                    .filter_map(|c| {
                        let t = b.by_uid(&c.task)?;
                        Some(json!({
                            "key": t.key(), "id": t.id, "conflict_id": c.id, "title": t.title,
                            "field": c.field, "current": c.versions[0], "other": c.versions[1],
                        }))
                    })
                    .collect();
                // Settled ones too (newest first), so "already settled" can be told apart
                // from "the other device's change hasn't arrived yet".
                let settled: Vec<Value> = b
                    .conflicts
                    .iter()
                    .rev()
                    .filter(|c| c.resolved)
                    .take(RECENTLY_SETTLED)
                    .map(|c| {
                        let t = b.by_uid(&c.task);
                        json!({
                            "key": t.map(Task::key), "title": t.map(|t| &t.title),
                            "conflict_id": c.id, "field": c.field,
                            "settled_at": c.outcome.as_ref().map(|o| o.at),
                            "settled_by": c.outcome.as_ref().map(|o| &o.name),
                            "outcome": c.outcome.as_ref().map_or(
                                if t.is_none() { "The task was deleted." } else { "Settled (no details: before 0.2.17)." },
                                |o| o.how.as_str(),
                            ),
                        })
                    })
                    .collect();
                let note = if list.is_empty() {
                    "No open conflicts. If you expected one, the other device's change may not \
                     have arrived yet (both devices must be on and connected), or it was already \
                     settled: see recently_settled."
                } else {
                    "Settle each with resolve_conflict (id = the task key, e.g. \"T-12\")."
                };
                Ok(json!({ "conflicts": list, "recently_settled": settled, "note": note }))
            }
            "resolve_conflict" => {
                let id = conflict_task_arg(self.board(), &a)?;
                let keep = args::required_str(&a, "keep")?;
                let keep = Keep::parse(keep).ok_or_else(|| {
                    format!("`keep` must be current, other or both, not `{keep}`")
                })?;
                let b = self.board();
                if let Some(t) = b.get(id) {
                    if !b.has_conflict(t) {
                        // Already settled (e.g. by the person, while the agent worked):
                        // say so instead of failing, so the agent doesn't retry.
                        let last = b
                            .conflicts
                            .iter()
                            .rev()
                            .find(|c| c.task == t.uid && c.resolved);
                        return match last {
                            Some(c) => Ok(json!({
                                "result": format!("{} has no open conflict: it was already settled{}.", t.key(),
                                    c.outcome.as_ref().map_or_default(|o| format!(
                                        " on {} at {} ({})", o.name,
                                        hubba_core::time::local_datetime(o.at), o.how))),
                                "already_settled": true,
                            })),
                            None => Err(format!(
                                "{} has no conflict. If the other device's change hasn't arrived \
                                 yet, wait until both devices are connected and call list_conflicts again.",
                                t.key()
                            )),
                        };
                    }
                }
                self.store
                    .update(|b| sync::resolve(b, id, keep, "an agent"))
                    .map(|msg| json!({ "result": msg }))
            }
            "list_tags" => {
                let tags: Vec<Value> = self
                    .board()
                    .tags()
                    .into_iter()
                    .map(|t| {
                        json!({
                            "tag": t.name, "tasks": t.count,
                            "color": model::color_name(t.color), "custom": t.custom
                        })
                    })
                    .collect();
                let colors: Vec<&str> = model::TAG_COLORS.iter().map(|(n, _)| *n).collect();
                Ok(json!({ "tags": tags, "colors": colors }))
            }
            "set_tag_color" => {
                let tag = args::required_str(&a, "tag")?.to_owned();
                if model::tag_key(&tag).is_empty() {
                    return Err("`tag` can't be empty".into());
                }
                let color = model::parse_color(args::required_str(&a, "color")?)?;
                let c = self.store.update(|b| {
                    b.set_tag_color(&tag, color);
                    b.tag_color(&tag)
                });
                Ok(json!({ "tag": tag, "color": model::color_name(c), "custom": color.is_some() }))
            }
            "delete_tag" => {
                let tag = args::required_str(&a, "tag")?.to_owned();
                if model::tag_key(&tag).is_empty() {
                    return Err("`tag` can't be empty".into());
                }
                if self.board().is_board(&tag) {
                    return Err(format!(
                        "`{tag}` is a board: rename it with rename_board, or delete the board and its tasks with delete_board"
                    ));
                }
                let n = self.delete_tag(&tag);
                Ok(json!({ "tag": tag, "removed_from_tasks": n }))
            }
            "rename_tag" => {
                let tag = args::required_str(&a, "tag")?.to_owned();
                let new = args::required_str(&a, "new_name")?.to_owned();
                let r = self.rename_tag(&tag, &new)?;
                Ok(json!({ "tag": r.name, "tasks": r.tasks, "merged": r.merged }))
            }
            "list_boards" => {
                let b = self.board();
                let list: Vec<Value> = b
                    .board_list()
                    .into_iter()
                    .map(|d| {
                        let n = b
                            .tasks
                            .iter()
                            .filter(|t| t.has_tags(std::slice::from_ref(&d.name)))
                            .count();
                        json!({"name": d.name, "tasks": n})
                    })
                    .collect();
                Ok(json!({ "boards": list, "open": self.view.get().board }))
            }
            "create_board" => {
                let name = args::required_str(&a, "name")?.to_owned();
                let n = self.store.update(|b| b.create_board(&name))?;
                Ok(json!({ "board": n }))
            }
            "rename_board" => {
                let old = args::required_str(&a, "name")?.to_owned();
                let new = args::required_str(&a, "new_name")?.to_owned();
                let n = self.store.update(|b| b.rename_board(&old, &new))?;
                if self
                    .view
                    .get()
                    .board
                    .as_deref()
                    .is_some_and(|c| model::tag_key(c) == model::tag_key(&old))
                {
                    self.view.update(|v| v.board = Some(n.clone()));
                }
                Ok(json!({ "board": n }))
            }
            "delete_board" => {
                let name = args::required_str(&a, "name")?.to_owned();
                let n = self.store.update(|b| b.delete_board(&name))?;
                Ok(json!({ "deleted": name, "tasks_to_trash": n, "restore_with": "restore_board" }))
            }
            "restore_board" => {
                let name = args::required_str(&a, "name")?.to_owned();
                let (name, n) = self.store.update(|b| b.restore_deleted_board(&name))?;
                Ok(json!({ "restored": name, "tasks": n }))
            }
            "help" => Ok(json!({
                "help": model::TASK_HELP
                    .iter()
                    .map(|(h, t)| json!({"part": h, "means": t}))
                    .collect::<Vec<_>>()
            })),
            "get_board_view" => Ok(view_json(self.view.get())),
            "set_board_view" => {
                let filter = match a.get("filter") {
                    None | Some(Value::Null) => None,
                    Some(_) => Some(
                        args::string_list(&a, "filter").ok_or("`filter` must be a list of tags")?,
                    ),
                };
                let mut sorts = Vec::new();
                if let Some(o) = a.get("sort").and_then(Value::as_object) {
                    for (col, v) in o {
                        let status =
                            Status::parse(col).ok_or_else(|| format!("unknown column `{col}`"))?;
                        let v = v.as_str().unwrap_or_default();
                        let sort = Sort::parse(v).ok_or_else(|| format!("unknown sort `{v}`"))?;
                        sorts.push((status, sort));
                    }
                }
                let folds = column_flags(&a, "collapsed")?;
                let asides = column_flags(&a, "aside")?;
                let board = match a.get("board") {
                    None => None,
                    Some(Value::String(s)) => Some(Some(
                        self.board()
                            .find_board(s)
                            .ok_or_else(|| format!("no board called `{s}` (see list_boards)"))?
                            .name
                            .clone(),
                    )),
                    Some(_) => {
                        return Err("`board` must be a board name (see list_boards); \
                                    one board is always open, there is no all-tasks view"
                            .into())
                    }
                };
                let v = self.view.update(|v| {
                    if let Some(f) = filter {
                        v.filter = f;
                    }
                    if let Some(b) = board {
                        v.board = b;
                    }
                    for (s, sort) in sorts {
                        v.set_sort(s, sort);
                    }
                    for (s, c) in folds {
                        v.set_collapsed(s, c);
                    }
                    for (s, c) in asides {
                        v.set_aside(s, c);
                    }
                    v.clone()
                });
                Ok(view_json(&v))
            }
            "copy_for_claude" => {
                let board = self.board();
                let tasks: Vec<&Task> = if let Some(ids) = a.get("ids").and_then(Value::as_array) {
                    ids.iter()
                        .map(|v| {
                            let id = id_arg(&json!({ "id": v }))?;
                            board.get(id).ok_or_else(|| no_task(id))
                        })
                        .collect::<Result<_, String>>()?
                } else if let Some(s) = args::str(&a, "status") {
                    let s = Status::parse(s).ok_or_else(|| format!("unknown status `{s}`"))?;
                    let v = self.view.get();
                    board.column(s, v.sort(s), &v.shown_tags())
                } else {
                    return Err("pass `ids` or `status`".into());
                };
                if tasks.is_empty() {
                    return Err("no tasks to copy".into());
                }
                Ok(json!({ "text": model::claude_prompt(&tasks), "tasks": tasks.len() }))
            }
            "delete_task" => {
                let id = id_arg(&a)?;
                self.store
                    .update(|b| b.remove(id))
                    .map(|t| json!({ "deleted": t.key(), "restore_with": "restore_task" }))
                    .ok_or_else(|| no_task(id))
            }
            "list_trash" => {
                let now = hubba_core::time::now_unix();
                let list: Vec<Value> = self
                    .board()
                    .trash(now)
                    .into_iter()
                    .map(|t| {
                        json!({
                            "id": t.key(),
                            "title": t.title,
                            "tags": t.tags,
                            "status": t.status,
                            "deleted_at": model::deleted_at(t),
                        })
                    })
                    .collect();
                let boards: Vec<Value> = self
                    .board()
                    .deleted_boards(now)
                    .into_iter()
                    .map(|d| {
                        json!({
                            "name": d.name,
                            "tasks": d.tasks.iter().map(|t| json!({"id": t.key(), "title": t.title})).collect::<Vec<_>>(),
                            "deleted_at": d.at,
                        })
                    })
                    .collect();
                Ok(json!({ "trash": list, "boards": boards, "days_kept": model::TRASH_DAYS }))
            }
            "restore_task" => {
                let id = id_arg(&a)?;
                if let Some(t) = self.board().deleted.iter().find(|t| t.id == id) {
                    if let Some(board) = self.board().deleted_with_board(t) {
                        return Err(format!(
                            "T-{id} was deleted with the board “{board}”: it comes back with the board (restore_board)"
                        ));
                    }
                }
                self.store
                    .update(|b| b.restore(id).map(model::Task::key))
                    .map(|k| json!({ "restored": k }))
                    .ok_or_else(|| format!("T-{id} is not in the trash"))
            }
            "empty_trash" => {
                let n = self.store.update(model::Board::empty_trash);
                Ok(json!({ "emptied": n }))
            }
            _ => Err(format!("unknown tool: {name}")),
        }
    }

    fn ui(&mut self, ui: &mut hubba_core::egui::Ui) {
        ui::show(self, ui);
        self.sync_soon(ui.ctx());
    }

    fn has_settings(&self) -> bool {
        true
    }

    fn settings_title(&self) -> &'static str {
        "Tag colours"
    }

    fn settings_ui(&mut self, ui: &mut hubba_core::egui::Ui) {
        settings_ui::show(self, ui);
        self.sync_soon(ui.ctx());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// X7: an agent following the copied prompt finds the conflict, can name it by task
    /// key or conflict id, and is told plainly when it was already settled.
    #[test]
    fn conflicts_through_agent_tools() {
        let dir = std::env::temp_dir().join(format!("hubba-conflicts-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut p = TasksPlugin::new(&PluginContext::new(&dir));
        p.call_tool("create_task", json!({"title": "Here"}))
            .unwrap();
        p.store.update(|b| {
            let t = b.get_mut(1).unwrap();
            t.uid = "u1".into();
            let v = |value: &str, name: &str| model::Version {
                value: json!(value),
                at: 1,
                name: name.into(),
            };
            b.conflicts.push(model::Conflict {
                id: "c1".into(),
                task: "u1".into(),
                field: "title".into(),
                versions: [v("Here", "Desktop"), v("There", "Laptop")],
                resolved: false,
                outcome: None,
            });
        });
        // The prompt only names tools that exist.
        let prompt = conflict_ui::agent_prompt(p.board().get(1).unwrap());
        let names: Vec<String> = p
            .tools()
            .into_iter()
            .map(|t| format!("tasks_{}", t.name))
            .collect();
        for tool in [
            "tasks_list_conflicts",
            "tasks_update_task",
            "tasks_resolve_conflict",
        ] {
            assert!(
                prompt.contains(tool) && names.iter().any(|n| n == tool),
                "{tool}"
            );
        }
        assert!(prompt.contains("\"T-1\""), "{prompt}");

        let l = p.call_tool("list_conflicts", json!({})).unwrap();
        assert_eq!(l["conflicts"][0]["key"], "T-1");
        assert_eq!(l["conflicts"][0]["conflict_id"], "c1");
        assert_eq!(l["recently_settled"], json!([]));
        // By the conflict's own id works as well as by "T-1".
        let r = p
            .call_tool("resolve_conflict", json!({"id": "c1", "keep": "other"}))
            .unwrap();
        assert!(
            r["result"].as_str().unwrap().contains("other version"),
            "{r}"
        );
        assert_eq!(p.board().get(1).unwrap().title, "There");
        // Asking again (the person already chose in the window) is not an error.
        let again = p
            .call_tool("resolve_conflict", json!({"id": "T-1", "keep": "current"}))
            .unwrap();
        assert_eq!(again["already_settled"], true);
        assert!(
            again["result"].as_str().unwrap().contains("an agent"),
            "{again}"
        );
        let l = p.call_tool("list_conflicts", json!({})).unwrap();
        assert_eq!(l["conflicts"], json!([]));
        assert_eq!(l["recently_settled"][0]["key"], "T-1");
        assert_eq!(l["recently_settled"][0]["settled_by"], "an agent");
        // A task that never had a conflict says what to do.
        p.call_tool("create_task", json!({"title": "Calm"}))
            .unwrap();
        let e = p
            .call_tool("resolve_conflict", json!({"id": "T-2", "keep": "current"}))
            .unwrap_err();
        assert!(e.contains("hasn't arrived"), "{e}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn boards_through_agent_tools() {
        let dir = std::env::temp_dir().join(format!("hubba-boards-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut p = TasksPlugin::new(&PluginContext::new(&dir));
        p.call_tool("create_task", json!({"title": "A", "tags": ["issue"]}))
            .unwrap();
        // T-59: an old task without a board gets one ("hubba", made for it) and the
        // board opens: there is no "all tasks".
        p.refresh();
        assert_eq!(p.board().get(1).unwrap().tags, ["issue", "hubba"]);
        assert_eq!(p.view.get().board.as_deref(), Some("hubba"));
        p.call_tool("create_board", json!({"name": "home"}))
            .unwrap();
        // With two boards an agent must say which one: never the one open in the
        // window (an agent's task once landed on another project's board that way).
        p.call_tool("set_board_view", json!({"board": "home"}))
            .unwrap();
        let e = p
            .call_tool("create_task", json!({"title": "B"}))
            .unwrap_err();
        assert!(e.contains("\"home\", \"hubba\""), "{e}");
        assert_eq!(p.board().tasks.len(), 1, "nothing made");
        let e = p
            .call_tool("create_task", json!({"title": "B", "board": "work"}))
            .unwrap_err();
        assert!(e.contains("no board called “work”"), "{e}");
        let e = p
            .call_tool(
                "create_task",
                json!({"title": "B", "board": "hubba", "tags": ["home"]}),
            )
            .unwrap_err();
        assert!(e.contains("one board"), "{e}");
        assert_eq!(p.board().tasks.len(), 1, "nothing made");
        // `board` (any case, stored as the board's own name), or a board in `tags`.
        p.call_tool(
            "create_task",
            json!({"title": "B", "board": "HUBBA", "tags": ["hubba"]}),
        )
        .unwrap();
        p.call_tool("create_task", json!({"title": "C", "tags": ["HOME"]}))
            .unwrap();
        p.call_tool("set_board_view", json!({"board": "hubba"}))
            .unwrap();
        assert_eq!(p.board().get(2).unwrap().tags, ["hubba"]);
        assert_eq!(p.board().get(3).unwrap().tags, ["home"]);
        let l = p.call_tool("list_boards", json!({})).unwrap();
        assert_eq!(
            l["boards"],
            json!([{"name": "home", "tasks": 1}, {"name": "hubba", "tasks": 2}])
        );
        // A new board tag moves a task; its last board tag can't be taken away.
        p.call_tool("update_task", json!({"id": 2, "tags": ["hubba", "home"]}))
            .unwrap();
        assert_eq!(p.board().get(2).unwrap().tags, ["home"]);
        p.call_tool("update_task", json!({"id": 2, "tags": []}))
            .unwrap();
        assert_eq!(p.board().get(2).unwrap().tags, ["home"]);
        // "@home" in the search keeps only that board's tasks.
        let m = hubba_core::search::Matcher::new("@home");
        let hits: Vec<String> = p
            .search_items()
            .into_iter()
            .filter(|i| m.score_item(i).is_some())
            .map(|i| i.id)
            .collect();
        assert_eq!(hits, ["2", "3"]);
        p.call_tool("set_board_view", json!({"board": "HOME"}))
            .unwrap();
        let c = p
            .call_tool("copy_for_claude", json!({"status": "todo"}))
            .unwrap();
        let text = c.to_string();
        assert!(text.contains("T-3") && !text.contains("T-1"), "{text}");
        assert!(p
            .call_tool("set_board_view", json!({"board": "nope"}))
            .is_err());
        assert!(p
            .call_tool("set_board_view", json!({"board": null}))
            .is_err());
        p.call_tool("rename_board", json!({"name": "home", "new_name": "app"}))
            .unwrap();
        assert_eq!(p.view.get().board.as_deref(), Some("app"));
        let r = p
            .call_tool("rename_tag", json!({"tag": "app", "new_name": "App"}))
            .unwrap();
        assert_eq!(r, json!({"tag": "App", "tasks": 2, "merged": false}));
        assert_eq!(p.view.get().board.as_deref(), Some("App"));
        // Deleting the open board: it and its tasks go to the trash together, the other
        // board opens, and restore_board brings it all back. The last board can't go.
        let r = p.call_tool("delete_board", json!({"name": "app"})).unwrap();
        assert_eq!(r["tasks_to_trash"], 2);
        p.refresh();
        assert_eq!(p.view.get().board.as_deref(), Some("hubba"));
        assert_eq!(p.board().tasks.len(), 1);
        let trash = p.call_tool("list_trash", json!({})).unwrap();
        assert_eq!(trash["boards"][0]["name"], "App");
        assert_eq!(trash["boards"][0]["tasks"].as_array().unwrap().len(), 2);
        assert!(trash["trash"].as_array().unwrap().is_empty());
        let e = p.call_tool("restore_task", json!({"id": 3})).unwrap_err();
        assert!(e.contains("restore_board"), "{e}");
        assert!(p
            .call_tool("delete_board", json!({"name": "hubba"}))
            .is_err());
        p.call_tool("restore_board", json!({"name": "app"}))
            .unwrap();
        assert_eq!(p.board().tasks.len(), 3);
        assert_eq!(p.board().get(3).unwrap().tags, ["App"]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Two computers: a picture added on A reaches B (only because B asks for it), and A
    /// stops offering it once B has it.
    #[test]
    fn pictures_reach_the_other_device() {
        let root = std::env::temp_dir().join(format!("hubba-pics-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let ca = PluginContext::new(root.join("a")).with_background_services(true);
        let cb = PluginContext::new(root.join("b")).with_background_services(true);
        let (mut a, mut b) = (TasksPlugin::new(&ca), TasksPlugin::new(&cb));
        // What the devices plugin does: hand each published document to the other side.
        let carry = |from: &PluginContext, to: &PluginContext, name: &str| {
            for d in from.sync_hub().shared_docs() {
                to.sync_hub().deliver(&d.doc, name, d.data.to_string());
            }
        };
        a.call_tool("create_task", json!({"title": "Bug"})).unwrap();
        let png = images::Images::new(root.join("x"))
            .save_rgba(4, 4, vec![200; 64])
            .unwrap();
        let file = root.join("x").join(format!("{}.png", png.id));
        a.call_tool("add_image", json!({"id": 1, "path": file}))
            .unwrap();
        for _ in 0..4 {
            a.refresh();
            carry(&ca, &cb, "A");
            b.refresh();
            carry(&cb, &ca, "B");
        }
        assert_eq!(b.board().get(1).unwrap().images().count(), 1);
        assert!(b.images.has(&png.id), "the picture file arrived");
        let got = b.call_tool("get_image", json!({"id": "T-1"})).unwrap();
        assert_eq!(got["mcp_images"][0]["mime_type"], "image/png");
        assert!(
            ca.sync_hub().published(IMAGE_DOC).is_empty(),
            "nobody wants it any more"
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn agent_tools_round_trip() {
        let dir = std::env::temp_dir().join(format!("hubba-tasks-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let ctx = PluginContext::new(&dir);
        let mut p = TasksPlugin::new(&ctx);

        let t = p
            .call_tool(
                "create_task",
                json!({"title": "Larm för kattlåda", "tags": ["HA"], "priority": "high"}),
            )
            .unwrap();
        assert_eq!(t["key"], "T-1");
        p.call_tool("update_task", json!({"id": "T-1", "status": "in progress"}))
            .unwrap();
        p.call_tool("add_note", json!({"id": 1, "text": "Sensor works"}))
            .unwrap();

        let list = p
            .call_tool("list_tasks", json!({"query": "låda katt"}))
            .unwrap();
        assert_eq!(list["tasks"].as_array().unwrap().len(), 1);
        let list = p
            .call_tool("list_tasks", json!({"status": "done"}))
            .unwrap();
        assert_eq!(list["tasks"].as_array().unwrap().len(), 0);

        // A second instance (like the MCP server next to the open window) sees the same data.
        let p2 = TasksPlugin::new(&ctx);
        let task = p2.board().get(1).unwrap();
        assert_eq!(task.status, Status::InProgress);
        assert_eq!(task.notes[0].author, "agent");

        assert!(p.call_tool("update_task", json!({"id": 99})).is_err());
        // Tags, colours and the board view.
        let tags = p.call_tool("list_tags", json!({})).unwrap();
        assert_eq!(tags["tags"][0]["tag"], "HA");
        assert_eq!(tags["tags"][0]["custom"], false);
        let c = p
            .call_tool("set_tag_color", json!({"tag": "ha", "color": "pink"}))
            .unwrap();
        assert_eq!(c["color"], "pink");
        assert!(p
            .call_tool("set_tag_color", json!({"tag": "ha", "color": "plaid"}))
            .is_err());
        let v = p
            .call_tool(
                "set_board_view",
                json!({"filter": ["HA"], "sort": {"done": "oldest"}}),
            )
            .unwrap();
        assert_eq!(v["sort"]["done"], "oldest");
        assert_eq!(v["sort"]["todo"], "priority");
        assert_eq!(v["collapsed"]["done"], true);
        let v = p
            .call_tool(
                "set_board_view",
                json!({"collapsed": {"done": false, "todo": true}}),
            )
            .unwrap();
        assert_eq!(
            v["collapsed"],
            json!({"todo": true, "in_progress": false, "done": false})
        );
        let v = p
            .call_tool("set_board_view", json!({"aside": {"done": true}}))
            .unwrap();
        assert_eq!(v["aside"]["done"], true);
        assert_eq!(v["aside"]["todo"], false);
        assert!(p
            .call_tool("set_board_view", json!({"aside": {"done": "yes"}}))
            .is_err());
        let v = p.call_tool("get_board_view", json!({})).unwrap();
        assert_eq!(v["filter"], json!(["HA"]));
        assert!(p
            .call_tool("set_board_view", json!({"sort": {"todo": "random"}}))
            .is_err());
        let list = p
            .call_tool("list_tasks", json!({"tags": ["ha", "nope"]}))
            .unwrap();
        assert_eq!(list["tasks"].as_array().unwrap().len(), 0);

        let c = p
            .call_tool("copy_for_claude", json!({"ids": ["T-1"]}))
            .unwrap();
        assert!(c["text"]
            .as_str()
            .unwrap()
            .starts_with("Work on hubba task T-1"));
        assert!(p
            .call_tool("copy_for_claude", json!({"ids": [99]}))
            .is_err());

        p.call_tool("delete_task", json!({"id": "T-1"})).unwrap();
        assert!(p.board().tasks.is_empty());
        // Deleted tasks go to the trash and can come back.
        let trash = p.call_tool("list_trash", json!({})).unwrap();
        assert_eq!(trash["trash"][0]["id"], "T-1");
        p.call_tool("restore_task", json!({"id": "T-1"})).unwrap();
        assert_eq!(p.board().tasks.len(), 1);
        assert!(p.call_tool("restore_task", json!({"id": "T-1"})).is_err());
        p.call_tool("delete_task", json!({"id": "T-1"})).unwrap();
        let r = p.call_tool("empty_trash", json!({})).unwrap();
        assert_eq!(r["emptied"], 1);
        assert!(p.call_tool("restore_task", json!({"id": "T-1"})).is_err());
        assert_eq!(p.board().deleted.len(), 1, "kept so the deletion syncs");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
