# Changelog

Every version of hubba, newest first. The same notes are on the
[Releases page](https://github.com/Nidllah/hubba/releases) and in the app under
Settings → What's new.

Versions are written `MAJOR.MINOR.<release>`. hubba stays on 0.x until it can do
everything KDE Connect can (that will be 1.0).

<!-- How to write an entry (see AGENTS.md → Releasing): like a game's patch notes.
     Group under "### Features", "### Improvements" and "### Bug fixes" (leave out empty
     groups). One bullet per change, a **short bold name** and then plain sentences about
     what changed for the person using hubba. Bug fixes say what went wrong before and
     that it works now. No task ids (T-12), PR numbers or internal names. The Release
     workflow copies the version's section, as written, into the GitHub release. -->

## Not released yet

### Improvements

- **Clearer Settings:** every group of settings now sits in its own box with an icon and a title, so the sections no longer blend together.
- **New Shortcuts tab:** Settings → Shortcuts has the mouse back/forward buttons (moved from General) and a list of hubba's keyboard shortcuts.

## 0.2.18 (2026-12-10)

### Features

- **Your AI knows how to work with you:** when an AI connects to hubba, it now learns how you two work together. It puts its work on the board as a task, moves it to In progress when it starts, writes a short note at each important step (what it did, found and what's left), writes "Waiting for you:" when it needs you, and moves the task to Done when it's finished. If it starts on a project that has no board yet, it makes one and tells you.
- **Full guide for any AI:** a new AI tool, hubba_guide, gives the AI the whole guide, and the command `hubba guide` shows you exactly what the AI gets to read.
- **Connect other AI apps:** Settings → AI says what Claude gets told, and "Show how to do it by hand" now has the command for other AI apps too, like Cursor, VS Code or Codex.

### Improvements

- **Easier for small AI models:** every AI tool and every field it takes now has a clear description, so even small models know what to do.
- **Patch notes like this one:** release notes are now grouped into Features, Improvements and Bug fixes, written for people using hubba. Settings → What's new shows the groups as small headings, and all older versions got the same treatment.
- **New README:** the README and the guide for plugin authors are rewritten: how to work together with your AI, how to connect it, and how to teach your AI about your own plugin.

## 0.2.17 (2026-12-09)

### Improvements

- **Changes sync almost instantly:** when you edit a task, your other computer shows it almost right away (it used to take up to about 3 seconds). When wifi drops and comes back, your devices find each other again within a second instead of 5 to 10.
- **Faster search:** Ctrl+K now prepares the text of your tasks once and only redoes the ones that changed. That's about 85 % less work per keystroke. AI agents searching through hubba get the same speed-up.
- **Task header stays put:** in a long task, the number, title, Copy for Claude and the close button stay at the top while you scroll.
- **Clearer conflict help:** "Ask an agent to merge" now shows "✓ Prompt copied" and tells you to paste it to your AI. The AI's conflict tools also say clearly when a conflict is already solved (when, where and what was kept).
- **Smaller download:** hubba now asks the operating system for the local time instead of using an old, unmaintained library. You won't notice anything, except the Linux version is about 70 KB smaller.

### Bug fixes

- **The mouse no longer gets stuck after Ctrl+Alt+Del:** while sharing the mouse with another computer, pressing Ctrl+Alt+Del could leave it stuck: clicks only worked in Task Manager and the mouse froze on both computers until hubba was closed. Now Ctrl+Alt+Del always brings the mouse and keyboard home. The same goes for anything else that takes over the screen while the mouse is away, like a Windows permission (UAC) prompt.
- **Half-written notes are never lost:** a note you started typing used to disappear if you closed the task before adding it. Now it's saved while you type and added when you close the task, switch tasks, or start hubba next time (even after a crash).

## 0.2.16 (2026-12-08)

### Features

- **Start hubba when you log in:** turn it on in Settings → General → Window. hubba starts hidden in the tray, so your devices and sync are ready without a window popping up. It's off by default and only applies to the computer you turn it on for. On Steam Deck it only starts in Desktop Mode, never in Game Mode. Uninstalling hubba removes it.

### Improvements

- **Snappier search box:** searching 300 tasks takes 27 % less work and 79 % fewer memory allocations per keystroke.
- **Stronger safety checks:** every change to hubba is now checked for known security holes, licence problems, and whether it makes the app slower, heavier or bigger. Long stress tests also run every night.

### Bug fixes

- **Finding devices on Windows works after a restart:** if hubba started within an hour of the computer starting, automatic discovery of your other devices could stop working. Fixed, which matters now that hubba can start with your computer.
- **Security fix:** the library that reads data from your other devices and from AI agents had three known security holes, one of which let a bad file from another device crash hubba. It's updated.
- **Light/dark icon matches:** in the narrow sidebar, the light/dark icon now shows a moon in dark mode, like the version row does (it showed a sun).

## 0.2.15 (2026-12-08)

### Improvements

- **About 220 MB less memory on Windows:** the window is now drawn with OpenGL instead of Vulkan (in our test, from about 379 MB to 107 MB). Computers without OpenGL, like over Remote Desktop, draw it the old way.
- **Pictures in tasks use far less memory:** thumbnails load small, the full picture only when you click it, and everything is let go when you close the task (it used to be about 15 MB per screenshot). Thumbnails are sharper too.
- **Quieter in the background:** a connection to another device now wakes up once a second instead of 25 times when nothing is happening, and on Windows the clipboard is only read when something was actually copied.

### Bug fixes

- **Memory no longer creeps up over days:** every time your computers lost and regained contact, a copy of a synced picture stayed in memory. Fixed, so hubba can run for days. On Linux, programs started by hubba no longer stay behind as "zombie" processes.
- **A newly paired device shows up right away in Arrange screens** (for example a Steam Deck), without restarting. Commands and links in the ⋯ menu work right after pairing too. If the list is empty while a device is connected, it now tells you which switch to turn on there.
- **The close button works on Steam Deck and other Wayland desktops** (KDE Plasma, GNOME): hubba now hides in the tray like on Linux Mint and Windows. "Quit hubba" always closes it fully within a few seconds.

## 0.2.14 (2026-12-07)

### Features

- **Share your mouse and keyboard across the screen edge:** move the mouse past the edge of your screen and it continues on another device (for example from Windows to a Steam Deck in Desktop Mode, or to Linux Mint), and the keyboard types there. Move back over the same edge to come home. Sending the mouse from Linux comes later. This is the first version and hasn't been tested on real computers yet, so tell us if something acts up.
- **Arrange your devices next to your screens:** Devices → This computer → **Arrange…** at "Screen layout". Drag a device where you want it and it snaps to the nearest screen edge, like in Windows display settings. An AI can do the same for you.
- **The clipboard follows the mouse:** copy on your PC, move the mouse to the Steam Deck and paste there, and the other way around. This works even when automatic clipboard sharing is off.
- **New switch:** "Let my devices control the mouse and keyboard here". Turn it off on a computer that shouldn't be controlled from another one.

## 0.2.13 (2026-12-06)

### Features

- **Ctrl+Z moves cards back:** on the Tasks page, Ctrl+Z undoes your latest card moves (up to 30), whether you dragged them or used the status buttons. A small notice shows what happened, like "T-12 moved back to In progress". A card that someone else changed since (an AI or another computer) is left alone. In a text field Ctrl+Z undoes typing as usual.
- **Mouse side buttons go back and forward** in hubba, like in a web browser: between pages and inside a page (an open task, a device's page). Alt+← and Alt+→ do the same. Pick the buttons in Settings → General → Back and forward.

### Improvements

- **Nicer Tag colours and Theme settings:** hover a tag's name and click it to rename (the pencil is gone). The colour is a small swatch that opens a palette. The list shows a few tags and fades out; the arrow shows them all. Theme is one box, like "● Dark · Indigo ▾".
- **A discreet light/dark switch:** a small icon at the far right of the version row switches between light and dark. Accent colours are in Settings → Appearance.
- **Everything clickable feels clickable:** a hand pointer on hover, a soft background on text buttons, underlined links, and ✕ buttons turn red.
- **Cards are sized by priority:** Low and Medium cards are a bit shorter, so High cards stand out more.
- **Tidier board list:** the board name no longer sits glued to the edge, and "New board…" looks like a text field with "+ Add" next to it.
- **My commands** (Devices → Settings on your computer) now sits under a foldable **Advanced** section, with a small **?** that explains it.
- **New README:** it describes hubba as an empty shell you fill with your own plugins, with Tasks and Devices as the first two, and how you (or an AI) build a plugin.

## 0.2.12 (2026-12-06)

### Features

- **Search one board with @:** type `@hubba` in the search box to only search tasks on the hubba board, like `@hubba login`. The start of the name is enough (`@hub`), and `@hubba` on its own lists the board's tasks.
- **Rename tags:** in Settings → Appearance → Tag colors, rename a tag and every task gets the new name. The tag keeps its colour, a board with the same name is renamed too, and the change syncs to your other computers. If the new name already exists, hubba asks whether to join them.
- **Fold columns or put them aside:** each column has two small arrows in its top right corner. ⌃ folds the column so only the first cards show; › tucks it away as a narrow strip so the other columns get wider (you can still drag cards onto it). Done starts folded, and hubba remembers your choice on each computer.
- **New Devices page:** This computer is at the top and your paired devices below. Click a device to open its settings in a panel from the right, with switches instead of checkboxes. Send files and Send clipboard stay on the card; Lock, Sleep, Restart, Shut down, your own commands and Open link are under ···. Drop files on a device's card to send them there.

### Improvements

- **One board at a time:** Tasks always shows one board, the one you last used on that computer, and "All tasks" is gone. Tasks without a board were moved to "hubba", so nothing was lost. A task can't lose its board by accident, deleting a board moves its tasks to the open one, and new tasks land on the open board, even when an AI creates them.
- **hubba uses almost no power while it just sits open:** the window used to redraw every second to look for changes. Now it only redraws when something actually changed. In our test, idle CPU went from about 3 % to 0.1 %, and changes from an AI or another device still show up within a second.
- **Calmer sidebar:** the number next to Tasks is gone. Devices turns softly green when a device is connected, with a small line under the icon for each one. A pairing request shows as a small orange "!".
- **Quick way to tag settings:** a small ⚙ next to "+ Add" in the task panel takes you straight to your tag colours.
- **Real hubba logo** in the sidebar, with "hubba" in the rounded Nunito font. Clicking it takes you home to Tasks.
- "Share clipboard automatically" is now off by default on new installs (your saved choice doesn't change).

### Bug fixes

- **Connections between computers no longer drop at random on Windows:** now and then the link died with an "Overlapped I/O" error and reconnected, which could interrupt a file transfer. No data was ever lost, and now it doesn't happen.
- **The board no longer jumps when you resize the window:** the sidebar shrinks to icons first, and the board only switches to one column when it's really narrow.

## 0.2.11 (2026-12-06)

### Features

- **Narrow windows work like a phone:** when the window gets narrow, one column shows at a time, with ◀ ▶ and tabs (To do / In progress / Done) at the top. The sidebar shrinks to icons, and the task panel slides in from the right. Cards show at most two rows of tags, the rest become "+N". The window can now be made much narrower than before.

### Improvements

- **Issues on top:** tasks tagged issue or bug are always at the top of a column when sorting by priority.
- **Settings always opens on General**, and "Tag colors" starts folded every time you open Appearance.

### Bug fixes

- **The "ui" tag looks normal on Windows:** short tags were almost round, and Windows drew thin lines through them. Short tags are now always proper pills.

## 0.2.10 (2026-12-06)

### Bug fixes

- **Arrows and icons show on Windows:** arrows in the menus (like "Tasks ⏷"), ✕, ⧉ and others showed up as empty boxes on Windows. hubba now has its own small symbol font built in, so they look the same everywhere.
- **Tags in narrow columns:** a long tag like "Future_plans" no longer breaks one letter per line. It moves to the next row instead, and a tag wider than the whole card ends with … (hover to see the full name).
- **The tag list under "+ Add"** now wraps neatly inside its box instead of growing sideways.

## 0.2.9 (2026-12-06)

### Features

- **Pictures in tasks:** paste a screenshot (Ctrl+V) into a task and click it to see it full size.
- **Several task boards:** click "Tasks: hubba ⏷" at the top to switch board, search, or create a new one. Each board is a tag, and new tasks land on the board you're on.
- **Safe deleting:** everything you delete asks "Are you sure?" first, an "Undo" notice shows for 8 seconds (or press Ctrl+Z), and deleted tasks go to a trash at the bottom of the board menu, where you can restore them for 30 days.
- **Delete tags:** a small ✕ next to each tag in Settings removes it from every task.
- **Copy a card straight away:** hover a task's number (like T-34) and click to copy the task for Claude.
- **Help in the task panel:** a small ? in the bottom right explains the fields (Description, Notes, Tags, Pictures …).

### Improvements

- **Clearer buttons on the board:** "Copy all" and the sorting light up when you hover them.
- **Smarter AI tools:** if an AI misspells a tool's name, it's told so and gets the list of tools, instead of hearing that Tasks is turned off.

### Bug fixes

- **"Restart to finish update" restarts hubba on Linux** again.

## 0.2.8 (2026-12-05)

### Features

- **Open a link on another computer** from the Devices page.
- **Uninstall hubba** from Installed apps, from Settings, or with `hubba uninstall`.
- **"Copy for Claude"** on every task and for a whole column.

### Improvements

- **Settings has a sidebar** with sections, and the tag colours can be folded.
- **"What's new" is shorter:** the first lines show, and "Show all" reveals the rest.
- **Link to GitHub** next to the version number and under Settings → About.
- **Devices:** Lock is the main button for other computers, and the rest is in a menu.
- **Pick tags by clicking** in a task's details.

## 0.2.7 (2026-12-05)

### Features

- **Notifications** when a file or a sent clipboard arrives, with a switch to turn them off.
- **See which hubba version** your other computers run, and whether one of them needs an update.

### Improvements

- **Clearer task board:** coloured tags you can click to filter, sorting per column, faded Done cards, and the whole card follows when you drag it.
- **Updates work on slow internet:** no time limit, resumes where it stopped if the connection breaks, shows a percentage, and retries by itself when the network hiccups.
- **The Settings page scrolls**, so all of "What's new" fits, and Updates is at the top.
- The version you're running shows in the bottom left corner.

## 0.2.6 (2026-12-05)

### Features

- **Connect to Claude** in Settings: Claude can do everything you can do in hubba.
- **Sync tasks** between the computers you choose, with a Refresh button and the network address on the Devices page.
- **Run commands on another computer:** lock, sleep, restart, shut down and your own scripts.
- **hubba keeps running in the tray** when you close the window, and has its own icon.

### Improvements

- New versions come out in batches, with all the changes collected in one set of notes.

## 0.1.5 (2026-12-05)

### Features

- **Tasks sync automatically** between paired computers, and nothing is lost when two edits clash.

## 0.1.4 (2026-12-05)

### Features

- **"What's new" in Settings**, and version numbers like 0.1.4 instead of "build 4".

## Build 3 (2026-12-05)

### Features

- **Devices:** pair computers over wifi, share the clipboard and send files.

## Build 2 (2026-12-05)

### Bug fixes

- **The Linux version starts on older distributions** too, like Linux Mint 22.

## Build 1 (2026-12-05)

### Features

- **The first version:** plugins, search, a task board, an AI connection (MCP) and automatic updates.
