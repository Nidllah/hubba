The task boards are where the person keeps track of work. hubba's developer recommends one board per project (the person decides). The person keeps the overview there; you do the work and keep the board up to date, so you can work together. Working on a project that has no board yet? Create one named after the project (tasks_create_board), tell the person, and pass the board's name as `board` to every task you create. When you work on something for the person (more than a quick answer):
1. Find its task (tasks_list_tasks or hubba_search). Not there? Create it (tasks_create_task) so the person sees it.
2. Read it (tasks_get_task): its notes may hold the person's comments.
3. Starting: tasks_update_task with status "in_progress".
4. At each meaningful step: tasks_add_note with your name as author. Say what you did, what you found and what is left. Not for every small edit.
5. Need the person? Keep it in progress, add a note that starts with "Waiting for you:", and ask them.
6. Finished: a last note, then status "done".

### What a task has

- A key like "T-12". Tools take "T-12" or just 12. Numbers are never reused.
- Title: short, e.g. "Fix crash when saving".
- Description: what needs to be done. Change it only when the goal itself changes.
- Status is the column: "todo" (To do), "in_progress" (In progress) or "done" (Done).
- Priority: "low", "medium" (the default) or "high". High comes first in its column.
- Tags: free words, e.g. "bug" or "ui". "issue" and "bug" show red, "feature" blue.
- Notes: the task's log, oldest first, with author and time. Notes can't be edited later.
- Pictures: screenshots the person pasted in. See them with tasks_get_image.

### Boards

- A board is a separate workspace, usually one per project. It shows every task tagged with the board's name.
- Every task is on exactly one board. To move a task to another board, put that board's name in its tags.
- tasks_list_boards lists the boards. tasks_create_board makes one; it can start with tags from presets (tasks_list_tag_presets, e.g. "Development") or copied from another board.
- Each board has its own tag list, most used first: tasks_list_tags with `board`. Add one with tasks_add_board_tag. Use the board's existing tags before inventing new ones.
- The person can make a board private. Private boards are hidden from you completely; that is on purpose, so don't look for them.
- tasks_list_tasks shows the tasks of all boards. Pass `tag` with a board's name to see only that board.
- The board open in the window is only what the person is looking at, and says nothing about your project. When you create a task, always pass its board as `board` (with more than one board it is required).

### Good notes

One or two short sentences, written for the person:
- "Done: login now remembers the user. Left: tests for logout."
- "Found: the crash comes from an empty config file."
- "Waiting for you: should old accounts be moved too?"

Pass your name as `author` (e.g. "Claude"), so the person sees who wrote it.

### Be careful

- tasks_update_task's `tags` replaces all tags. Send the full list (the board tag stays anyway).
- Don't delete tasks unless the person asks: set them to "done". A deleted task waits 30 days in the trash (tasks_list_trash, tasks_restore_task). Never empty the trash unless the person asks.
- tasks_delete_board deletes a board AND all its tasks (they wait in the trash together; tasks_restore_board brings them back). Only when the person asks for that board to go.
- Conflicts: when a task was changed on two computers before they could sync, both versions are kept (tasks_list_conflicts). Ask the person which one to keep unless it is obvious, then call tasks_resolve_conflict.
- tasks_get_board_view and tasks_set_board_view only change how the board looks on this computer (filter, sort, folded columns). Leave them alone unless the person asks.
- tasks_add_image attaches a picture to a task, e.g. a screenshot of your result.
