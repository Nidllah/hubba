# Changelog

Every version of hubba, newest first. The same notes are on the
[Releases page](https://github.com/Nidllah/hubba/releases). The app shows the short
version under Settings → What's new.

Versions are written `MAJOR.MINOR.<release>`. hubba stays on 0.x until it can do
everything KDE Connect can (that will be 1.0).

<!-- How to write an entry (see AGENTS.md → Releasing): like a game's patch notes.
     Group under "### Features", "### Improvements" and "### Bug fixes" (leave out empty
     groups). One bullet per change:

       - **Short bold title.** One short sentence about what changed for you.
         - Optional details in plain sentences, as indented sub-bullets.

     The app (Settings → What's new) shows only the title and the short sentence, plus a
     link to the full notes on GitHub. The details are for GitHub. Bug fixes say what went
     wrong before and that it works now. No task ids (T-12), PR numbers or internal names.
     The Release workflow copies the version's section, as written, into the GitHub
     release. `python3 ci/release_notes.py --check` checks the format. -->

## 0.2.46 (2027-01-02)

### Improvements

- **Signs that match the rest of hubba.** Menus and buttons now use thin lines in your theme's colour.
  - The trash, the lock, folders, files, computers, the clipboard and links used to be colourful
    emojis. They are in the same places as before.
  - Emojis you type yourself, and those in the chat, look as they always did.
- **The trash in the sidebar is calmer.** It lights up like the other rows, and no longer turns red under the mouse.

### Bug fixes

- **The lock on private boards always shows.** A long board name could push it out of the sidebar, and now the name is cut instead.

## 0.2.45 (2027-01-01)

### Features

- **Your boards are in the sidebar.** Open any board with one click, from any page.
  - The orange number shows how many questions wait for you on that board.
  - Drag the boards into the order you want. Right-click one and choose "Hide under More" to put it
    away, and "Show in menu" to bring it back.
  - The arrow at Tasks folds the whole list.
  - The row above the board is now only its name. Click it to rename the board.
- **What's new after an update.** This box opens once for each new version.
  - If you skipped versions, their news is in the same list.
  - Tick "Don't show again" to be rid of it, or use the switch in Settings → General.
- **Draw a ring on a picture.** Show your AI what you mean: open a picture on a task and drag around it.
  - "Answer with this" puts a copy with the ring on the task and starts a short answer you can change.
    The original is not touched.
  - "Draw again" or Esc takes the ring away.
- **Search shows what waits for you.** Press Ctrl+K and see open questions from all boards, then the latest changes.
- **Restore only one task.** Pick a task in an older version of a board, and leave the rest as it is.
  - The cards show what would change, like "Status: Done → To do".
  - Undo or Ctrl+Z takes it back. Your AI can do this too.
- **Hear when a task is done.** A soft click when you drop a card in Done, off until you turn it on.
  - The switch is in Settings → Tasks.

### Improvements

- **Search takes you to the right line.** Each find shows the line with your words, and the task opens there.
  - It finds the pages of Settings too. Try "theme" or "shortcuts".
  - It says when there are more finds than it shows.
  - A task from another board shows that board's name. Click it to go there.
- **Write several tasks in a row.** Enter saves the task and you can go on with the next one.
  - Tab starts in the task you opened.
  - Delete task is in the right-click menu. The task goes to the trash and can be undone.
- **Easier to answer your AI.** The Answer button on a question takes you straight to where you write.
  - The old button is now called "Already answered".
  - The finished card shows what you chose and what came of it.
- **A nicer finish.** The line is drawn through the title when a card lands in Done.
  - A thin line, "seen before", shows what was finished since you last looked.
  - In a narrow window, an emptied column links to the card that was just finished.
- **Back and forward go between boards too.** Use the mouse's side buttons or Alt+Left and Alt+Right.
- **Clearer Settings.** Dark and light mode have a tab each, and every page looks the same.
  - What was under About is now in General.
  - All AI apps are in one list that says which are connected.
  - A plugin's settings are right under its row, and "+ Add" takes both GitHub and a file.
- **A calmer Devices page.** Everything a device may do is on that device's own page.
  - hubba asks what a new device may do right after pairing. Everything is off from the start, as
    before.
  - Arrange screens says where to turn it on when a device doesn't let the mouse in.
- **The assistant starts Ollama for you.** Open the chat and hubba starts it in the background and waits.
  - If another Ollama without the model answers, hubba says which one and what to do.
- **Your AI puts pictures in the task.** It is told to add sketches there and to keep descriptions short.
- **Less memory and work.** Resizing the window with a glass theme takes about 35 MB less at most.

### Bug fixes

- **Esc no longer sends half an answer.** What you wrote waits on the task until you come back.
  - Esc in a description now brings the old text back, and Undo brings back what you wrote.
  - Deleting a task no longer sends a half-written note on another open task.
- **A tag could move a task by mistake.** A tag named like a board now asks first and moves nothing by itself.
- **The chat gave up on a slow Ollama.** It looked only for a few seconds, now it waits until Ollama answers.
- **Answered questions in search.** "waiting for you" also found questions you had answered, now only open ones.

## 0.2.44 (2026-12-30)

### Improvements

- **New background pictures in all six themes.** The motifs and colours are the same, but sharp and clean.
  - hubba now paints the picture itself, at the exact size of your window, also at 1440p and 4K.
  - When you resize the window, the picture is painted again once the size has settled.
  - Your own pictures work as before.
- **A smaller program.** The picture files are gone, which makes hubba about 0.6 MB smaller.

### Bug fixes

- **Broken lines and stains in the backgrounds.** The old pictures had faults that showed on big screens.
  - They are replaced by the new ones.

## 0.2.43 (2026-12-30)

### Features

- **Glass in all six themes.** Cards, columns and the sidebar are frosted glass over a picture.
  - Each theme has a picture of its own. hubba dark and hubba light look the same as before.
- **You decide how much glass.** Settings → Appearance has a Background and a Glass slider for each theme.
  - Reset takes a slider back to where it was from the start.
- **Your own picture behind hubba.** Pick one for each theme with "Own picture…".
  - "Theme's picture" brings the old one back.
  - A picture that would make text hard to read is toned down.
- **Your AI can change the look too.** Ask it for more glass, less background or another picture.

### Improvements

- **A smaller menu for boards.** It is only as wide as the names need.
  - The three boards you used last are on top, and an arrow shows the rest.
  - New board and the trash are at the bottom.
- **Small grey text is easier to read.** This goes for the six themes with glass.

### Bug fixes

- **Files stop for good when you unpair.** One could look like it was waiting forever, now it says it stopped.
  - A half file could also be left in the download folder.

## 0.2.42 (2026-12-30)

### Features

- **See when something waits for you.** An orange number at Tasks and on each board counts the questions.
  - Click the number to open the next question.
  - hubba's icon by the clock has an orange dot for as long as something waits.
- **A quiet box when your AI asks something.** It shows up when you are in another program.
  - Click it to open the task. It makes no sound, leaves the keyboard where it is, and stays away
    while a game or a film fills the screen.

### Improvements

- **Each column says what a filter hides.** A button there shows the hidden tasks again.
- **Undo for "Keep this" and "Keep both".** hubba also says what the copy is called.
- **Your whole answer is on the card.** The card used to stop after the letter you picked.
  - For example "B. Keep the words." instead of only "B."
- **Restore says where the task went.** You see which task came back, and on which board it is.
- **One clear choice in the search.** Only the row that Enter opens is filled in.
- **Devices tells you more.** Messages about a device are on its own card, so the buttons stay still.
  - When hubba is hidden on the network, the page no longer asks you to look for computers.
- **Unpairing is complete.** Unpairing a device ends everything with it at once.

### Bug fixes

- **Task numbers in Ctrl+K.** The right task was not always first, now it is.
  - "WEB-12", "web12" and just "12" all work.
  - A number a task had before it moved to another board finds it too, also for your AI.
- **New boards and your AI.** It could get the wrong numbers and tags right after making one.
- **Tasks open at the top.** The next task could open scrolled down, with the question out of sight.
- **The shortcut for a new task.** It did nothing while you were writing in Notes, now it works.
- **Many tags.** The list under Add could hide New tag, now the list scrolls.
- **Very long titles.** They could cover the task or hide Restore in the trash, now they scroll.
- **Paste picture.** It said nothing when there was no picture to paste, now it does.
- **The first board's name.** It is called "hubba" from the start, not only after the first task.
- **New boards in a narrow window.** They now open in To do.
- **Last seen.** It counts from when the device went away.
- **Links that could not be opened.** The link stays in the field, so you can try again.
- **Refresh in a narrow window.** It lay on top of Cancel while you typed an address in Devices.

## 0.2.41 (2026-12-29)

### Features

- **hubba has its own assistant.** A small AI on your own computer that helps you with your boards.
  - It is off from the start. Turn it on under Settings → AI → Show the assistant's button in the
    corner.
  - It needs the free program Ollama and the model qwen3.5:9b, a download of about 7 GB. The
    model takes about 8 GB of graphics memory. Settings says what is missing.
  - Ask about your tasks, or let it create, change and move them. Most of what it changes can be
    undone, and it asks before it deletes something or does something on another device.
  - You pick how it writes: short or in detail, calm or cheerful, and more.
  - Close the chat, and the model leaves your graphics card.
  - A double-click answers only one of the assistant's questions.
- **Chat with it from your other devices.** A laptop or phone can use the assistant on your computer.
  - On the computer with the model, open Devices and tick Assistant for that device under "Who may
    do what on this computer". It is off for every device from the start.
  - The top of the chat says which computer the assistant runs on, when it is another one.
  - The phone needs the newest version of hubba for Android.

### Improvements

- **See when a filter hides tasks.** The board says how many are hidden, with a button that clears it.

## 0.2.40 (2026-12-29)

### Features

- **An Answered button.** One click on the card says that you have answered your AI's question.
  - It takes away "waiting for you". The button is in the open task too, with the whole question.
  - Undo brings the question back. It works on all your devices.
- **Your AI asks better questions.** It has its own way to ask you, one clear question at a time.
  - If it can go on without you, it does, and writes down what it chose. If it can't, it waits
    instead of guessing.
  - Restart your AI app after the update, so that it learns the new way.

### Improvements

- **Write a note at the top.** The field is right above the newest note, so you don't have to scroll.
- **hubba opens where you left it.** The window remembers its size, its place and if it was maximized.
  - It remembers the zoom too (Ctrl and +). If that screen is gone, hubba opens on your main one.

### Bug fixes

- **The task panel keeps its width.** It went back to the usual width when hubba was restarted.
  - Now it stays as wide as you dragged it. Double-click the edge for the usual width.
  - You can drag it in a small window too, where it lies on top of the board.

## 0.2.39 (2026-12-28)

### Features

- **Your AI can shorten its old notes.** Ask it to, and the Notes tab is quick to read again.
  - The whole original moves to AI notes, so nothing is lost. The AI can also undo it.
  - Notes you wrote yourself can't be shortened by an AI.
  - Update hubba on your other devices too: an older version still shows the long notes.

### Improvements

- **Tasks has its own page in Settings.** The switch for the latest note on the cards is there now.
  - It was under Plugins before. What you had chosen stays.

## 0.2.38 (2026-12-28)

### Improvements

- **Notes is clearly the main tab.** AI notes beside it is greyer, so you see at once which one is for you.
  - It stays greyer while it is open too, in every theme.

## 0.2.37 (2026-12-27)

### Features

- **Notes and AI notes.** Short notes for you, the full context for your AI in a tab of its own.
  - Open a task to see the two tabs. The question mark beside them explains the difference.
  - You can read, change and remove the AI's notes. They are found by the search too.
  - Your AI learns to keep the notes for you short and put the details in AI notes.
- **The latest note on every card.** You see what happened last without opening the task.
  - Turn it off in Settings, under Plugins.

### Improvements

- **Notes show who wrote them with a colour.** Yours and the AI's have different edges, in every theme.

### Bug fixes

- **A stranger can't learn your computer's name.** The other device now has to prove who it is first.
  - Before, someone who had taken over a paired device's old address on the network could see
    the name when hubba tried to connect. hubba hung up before anything else was sent.

## 0.2.36 (2026-12-26)

### Improvements

- **The bar between columns is as tall as they are.** Before, it ran down the whole page.
  - The area you can grab follows along, also on an empty board.

### Bug fixes

- **The window stays open on Linux.** After a restart for an update, it could show up and hide again at once.
  - This happened when hubba had been started at login. Now the window shows and stays.
  - Updating to this version is still done by the old one, so the window may hide one last
    time. Click hubba by the clock to bring it back.
- **No blink at login on Linux.** hubba starts quietly by the clock, without showing its window first.

## 0.2.35 (2026-12-26)

### Bug fixes

- **Files never go to the wrong computer.** Drop a file on a computer that is off, and nothing is sent.
  - Before, if one other device was connected, the file was sent to that one instead.
  - Your AI follows the same rule: it gets a clear no if the device isn't connected.
- **The right icon after a theme change on Linux.** The panel showed the icon of the theme you had before.
  - Now it changes to the new theme's icon within a few seconds.
- **The right name after pairing.** A computer you had just renamed could show up with its old name.
  - Before, the new name only showed the next time the two connected.

## 0.2.34 (2026-12-25)

### Features

- **Install a plugin by dropping its file on hubba.** You see what it wants to reach, then press Install.
  - You can also pick the file under Settings → Plugins → Advanced → Choose file….
  - A newer file updates the plugin and keeps its data and your sign-in. You see if it wants to reach
    more than before.
  - hubba tells you if the file is broken, isn't a plugin or needs a newer hubba.
  - On the Devices and Files pages and in an open task, a dropped file means the same as before.
  - All your own plugins now have Remove…, also those you put in the folder by hand.

### Improvements

- **Boards of any size sync.** Before, syncing stopped without a word when a board grew past 3 MB.
  - Update hubba on all your computers. If one has an older version that can't take the board, hubba
    shows a "!" at Devices and says where to update. Nothing is lost, and it catches up afterwards.
  - The board is also packed before it is sent, so there is less to send.
- **A file that was cut off arrives later.** If the other computer goes to sleep while you send, it
  comes when that computer is back, even if you closed hubba.
  - Half-received files are cleaned up after a week.
- **Red means delete.** Orange now only means that something is waiting for you.
- **An empty board says how to start.** You see it in the To do column.
- **What plugins may reach has moved.** You find it under Settings → Plugins instead of Appearance.
- **hubba tells you when it rescued your tasks.** You see which time a damaged file went back to.
- **A plugin's old data is kept.** hubba saves a copy before a new version of the plugin changes it.
- **Your AI is told when hubba isn't open.** Before, it could believe that a file or text had been sent.
- **Easier to read.** Text on orange is dark in hubba dark, and an open task has the same headings all through.

### Bug fixes

- **New plugin versions no longer erase old data.** Data the plugin can't read is put aside.
  - Before, the plugin started empty and saved over it. Plugins you have already built need to be
    built again to get this fix, and then need hubba 0.2.34 or newer.
- **Closing a VPN no longer breaks the rest.** Before, every connection was cut, even over wifi.
- **Old requests from your AI are thrown away.** Before, they could be carried out long after a crash.
  - Devices tells you when it happens.
- **Files sorts numbers the right way.** Now photo 2 comes before photo 10.
- **Devices in the sidebar takes you back.** Before, nothing happened if you were on Networks.
- **Fewer needless questions after a sync.** hubba no longer asks about tags when the answer is given.
- **Web addresses are left alone.** Changing a board's prefix could change task numbers inside links.
- **Plugins can send content with a delete.** Before, it was lost on the way to the web service.

## 0.2.33 (2026-12-25)

### Improvements

- **Smoother typing in tasks.** hubba saves when you pause or leave the field, not on every letter.
  - On a board with 300 tasks it writes 94 % less to the disk while you type.
  - If the computer loses power while you type, you can lose up to the last second of typing.
- **The board is lighter to draw.** It takes about a quarter of the work it did before.
  - You notice it most on slower computers, on battery and on boards with many tasks.
- **You and your AI can write in the same task.** Both texts are kept, and you choose which one to use.
  - Before, what your AI wrote was replaced if you were in the same field.
- **Dialogs fit in small windows.** They get narrower and scroll instead of sticking out.
  - The top of the board also makes room in a narrow window, so nothing lies on top of anything else.
- **Tick boxes, fields and buttons are easier to see.** This goes for every theme.
  - Buttons that can't be pressed yet have text you can read.
- **Tab shows where you are.** A frame follows along when you move with the Tab key, and lists scroll.
- **Tidier menus and lists.** Menus and texts line up, and everything you can click reacts to the mouse.
  - The file list no longer jumps when you change folder.
  - "Back to the board" is also in the trash.
- **Smaller program on Windows.** Parts of the graphics that were never used there are gone.

### Bug fixes

- **A power cut no longer empties a board.** A file is now written in full before it replaces the old one.
  - If a file is damaged anyway, hubba brings back the latest whole version instead of starting empty.
  - Pictures in tasks are saved the same way.
- **Big files can go both ways at once.** Before, two computers sending to each other stood still.
  - It helps as soon as one of the two computers has this version.
- **Big files continue after a lost connection.** Before, files of several GB could start over every time.
  - The same file is no longer saved twice if the connection breaks just as it is done.
  - Files you fetch end up in the folder you chose, even when it takes a long time.
  - Files that are still growing, such as logs, can be sent.
- **Your devices always end up with the same board.** Two rare clashes could leave them different.
  - Changes from another computer are no longer lost if the board's file is locked for a moment.
- **Half-written links no longer crash hubba.** Writing `http://[` in a task was enough.
- **Very tall pictures can be opened.** Before, a picture of a whole long web page could crash hubba.
- **Phone photos are the right way up.** Before, they could end up on their side in a task.
- **Searching for a very long text no longer hangs.** Before, hubba could stop for minutes.
- **No keys get stuck on the other computer.** Before, it could happen when the network was slow.
  - The mouse also stays on the same screen while you drag with the right or middle button.
- **Paired devices stay paired.** Before, a locked file could make hubba forget who it was.
- **You always see when someone controls the computer.** On Linux the bar could end up off the screen.
  - It happened after a screen had been unplugged.
- **A broken plugin can be installed again.** Its data is kept.
- **AI apps and autostart find hubba after an update.** On Linux they could look in the wrong place.
- **Your AI can't put a task on two boards by mistake.** It could happen when it renamed a tag.

## 0.2.32 (2026-12-24)

### Features

- **Web pages inside your own plugins.** A plugin can show a finished web page on its page in hubba.
  - It works like in a browser: you can click, scroll and sign in, and it updates live.
  - hubba asks you before it shows a new address. You can change your mind in Settings.
  - Your sign-in is remembered. The plugin can't read the page or how you sign in, and you can make
    hubba forget the sign-in in Settings.
  - The page can only load things from the addresses you said yes to.
  - On Linux it needs WebKitGTK. If it is missing, hubba shows the command that installs it, such as
    `sudo apt install libwebkit2gtk-4.1-0`.
  - It doesn't work on macOS yet, and the Steam Deck normally lacks what it needs. There you can open
    the page in your browser instead.
  - Plugins that show a web page need hubba 0.2.32 or newer.

### Improvements

- **Clearer guide for building plugins.** It now starts with what a plugin's page can and can't show.
  - The guide your AI reads says the same, so it can pick the right way from the start.

## 0.2.31 (2026-12-24)

### Features

- **Your AI looks after the board by itself.** hubba can add a short text to your AI's own instructions.
  - hubba asks when you connect an AI. Nothing is added until you press "Add it".
  - Is your AI already connected? Tick the box under Settings → AI.
  - Only hubba's own part of the file is changed, and a copy of the file is saved first. Untick the
    box to take the text out again.
  - For Cursor (Grok Build) and Hermes, you copy the text and paste it in yourself.

### Bug fixes

- **Your own plugins no longer lose changes.** You and your AI can now save at the same moment.
  - Before, one could overwrite what the other had just saved.
  - If something can't be saved, your AI is told, instead of believing it worked.
  - Plugins you have already built keep working. Build them again to get this fix. They then need
    hubba 0.2.31 or newer.

## 0.2.30 (2026-12-24)

### Features

- **See when your AI waits for you.** The card gets a coloured edge and shows the question.
  - The top of the column says how many tasks wait. Click there to open them.
  - Write a note to answer, and the mark goes away.
- **Steps in a task.** Write a short checklist in the task and tick things off with one click.
  - The card shows how far it has come, like "3 of 5", with a thin bar.
  - Your AI can add steps when it starts and tick them off as it works.
  - Restart Claude and other AI apps after the update so they can use steps.
  - Two computers can change the same list at the same time without losing a step.
- **Ctrl+K does things.** Type "move done", "new", "archive" or "high" and press Enter.
  - It works on the open task: move it to another column or board, change its priority or archive it.
  - You can also change theme from there, or switch between light and dark.
  - What you do to tasks can be undone with Ctrl+Z. Your own plugins can add their own actions.
- **Links you can click.** Web addresses and task numbers work in descriptions and notes.
  - Hold the mouse over a link to see where it goes before you click.
  - While you are editing a description, use Ctrl+click.
- **Tags and priority in the title.** Type "Photos load slowly #bug !high" when you add a task.
  - You see the finished card before you press Enter.
  - hubba suggests the board's own tags after #.
- **The icon follows your theme.** hubba's icon in the taskbar and by the clock matches the theme you use.
  - On Windows, the icon you pinned to the taskbar and the one in the Start menu change too.
  - An icon you chose yourself for a shortcut is left alone.

### Improvements

- **Cards glide to their new place.** A moved card glows for a moment, also when your AI moved it.
  - If your computer is set to show fewer animations, cards move at once instead.
- **Right-click to move a card.** The menu now changes both column and priority.
- **See what is stuck.** After 3 days in In progress, the card shows how long it has been there.
- **Your AI keeps cards up to date.** hubba reminds it if it forgets to move a card or write a note.
- **Updates are double-checked.** hubba only installs an update that matches the file on GitHub.
  - If it doesn't match, the download is thrown away and you keep the version you have.
- **A clearer guide for building plugins.** It now covers logins, testing and publishing step by step.

### Bug fixes

- **Progress bars show their full length.** The empty part was invisible in several themes.
- **Clear message when a server is off.** Plugins showed a technical error, and now they say what to check.

## 0.2.29 (2026-12-24)

### Features

- **Install plugins from GitHub.** Paste a link under Settings → Plugins and see what it wants before you say yes.
  - You see the start of its README and up to three pictures next to everything it wants to reach.
  - Each plugin has its own Update button. Nothing updates by itself, and hubba asks again if an update wants to reach more than before.
  - Your AI can only use an installed plugin if you allow it. That is off from the start.
  - Remove is in the plugin's ⋯ menu. What the plugin saved is put aside, not deleted.
- **hubba logs in for your plugins.** You give hubba the address and the key, and the plugin never sees the key.
  - The key is only sent to the server you chose, and no AI tool can show or change it.
  - The plugin can still do whatever that key allows on that server, so only log in for plugins you trust.
  - The key is kept in a file on your computer. The file is not encrypted.
- **Your AI can suggest a plugin.** A strip at the top lets you look at it or say no thanks.
  - Only you can install it. If you say no, that plugin isn't suggested again.
- **Archive any task.** Right-click a card in any column and choose Archive.
  - Filter the archive by To do, In progress or Done.
  - Put back returns a task to the column it came from.
  - Only finished tasks are archived by themselves, as before.
- **See a theme before you use it.** Settings → Appearance shows a small board in your dark and your light theme.
  - You can pick a light theme while you stay in the dark one, and the other way around.
  - Quieter details is now set separately for dark and light.

### Improvements

- **Columns follow their tasks.** To do and In progress are now as long as their cards.
  - A long column stops at the bottom of the window and scrolls from there.
  - You can drop a card anywhere below a short column. Done still folds as before.
- **New logos.** Fjord, Folio and hubba light each have their own logo.
- **Livelier own plugins.** They now refresh once a second even when you don't touch the window.

### Bug fixes

- **Tasks are never overwritten.** When you and your AI saved at the same moment, one change could vanish.
  - Now they wait for each other. This covers tasks, notes, moves and settings.
  - Restart Claude and other AI apps after the update, or they keep running the old hubba without this fix.
  - If something can't be saved, your AI is now told so instead of believing it is done.
- **Your text stays in the right task.** It could end up in another one if a paired computer synced just then.
- **Sliders in own plugins keep their value.** Just showing one could change it, for example dim a lamp to 1 %.

## 0.2.28 (2026-12-24)

### Features

- **A sidebar you can resize.** Drag its edge to make it wider or narrower, or all the way in for only icons.
  - Drag it out again or double-click the edge to get the names back.
  - The theme's picture keeps its size and stays centred on its motif.
  - Your AI can change the sidebar for you too.
- **Connect Hermes with one click.** Press Connect next to Hermes under Settings → AI, then restart Hermes.
  - Only hubba's own part of Hermes' settings changes, and the old file is saved as a backup.
- **Your own plugins can listen live.** A plugin can keep a connection open and hear at once when something happens.
  - It only reaches addresses you have said yes to. The connection closes if you change your mind or turn the plugin off.
  - Plugin authors find the new functions in the plugin guide. A plugin that uses them needs this version of hubba.

### Improvements

- **A quieter network sign.** The bottom of the sidebar shows a small wifi or cable symbol instead of a long number.
  - Green, orange or red tells you how things are.
  - Click it to see the status, and to trust the network or stop trusting it.
  - The number is still on the Networks page.
- **Safer plugins.** A plugin that misbehaves can no longer fill the memory or the disk, or freeze the window.
  - It can't take over another plugin's data or permissions either.
  - For plugin authors: a plugin's list of tools must now always be the same. The new limits are in the plugin guide.
- **Off means off.** A plugin you have turned off isn't started at all, and it leaves the memory at once.

### Bug fixes

- **Windows shows your network's name.** It only said "Wifi" or "Cable" before, but now the real name shows.

## 0.2.27 (2026-12-23)

### Features

- **Six new themes.** Pick Fjord, Relay, Cabaret, Folio, Sorbet or Offset under Settings → Appearance.
  - Fjord, Relay and Cabaret are dark. Folio, Sorbet and Offset are light.
  - Each has its own colours, fonts and pictures. Information and buttons stay where they are in every theme.
  - The look you have today is still there, dark and light, and stays on until you pick another.
  - Your AI can change the theme for you too.
- **Quieter details.** Choose how much the new themes tone down small details: a little, medium or a lot.
- **Go back to an older version of a board.** Choose "Older versions…" in the board's ⋯ menu to see the board as it was.
  - Click a time to look around. The cards that would change are marked.
  - Restoring changes only that board, and newer tasks and notes stay. Undo takes it back.
  - A deleted board can be brought back too, if it is in an older version.
  - Your AI can look at older versions, and restore one when you say yes.
- **Move a task to another board.** Right-click a card and choose "Move to board".
  - Undo brings it back with its old number.
  - Your AI can move tasks between boards too.

### Improvements

- **The moon icon remembers your themes.** It switches between the dark and the light theme you used last.
- **Your AI tags every task.** It picks 1 to 3 fitting tags, from the board's own tags first.
- **Tags are changed in Board settings.** Click a tag there to rename it or give it another colour.
  - The gear next to a task's tags takes you there. The tag part of the Settings page is gone.
  - Tag presets are under "+ From a preset" → "Edit presets…".
- **Board names are no longer shown as tags.** They are gone from open tasks and from the tag suggestions.
- **Backup copies take almost no space.** On a big board they went from 92 MB to about 2 MB, and they reach further back.
  - hubba keeps one copy an hour for a day, one a day for two weeks and one a week for eight weeks.
  - The old copies shrink by themselves the next time something on the board changes.

### Bug fixes

- **Settings fit in a small window.** The page was cut off at the right, but now everything shows.
- **New tasks stay on the right board.** A task could end up on the wrong board if another device had just renamed it.
- **Empty columns say the right thing.** They said "No cards with these tags" even without a filter, but not anymore.
- **Backups work after a wrong clock.** A copy dated in the future stopped all new copies, but not anymore.

## 0.2.26 (2026-12-23)

### Features

- **Answer once: do you trust this network?** Your devices don't find each other or sync until you answer on each computer.
  - After this update every computer asks once, also at home. Say yes at home and your devices connect again as before.
  - Your devices need to be on a network that each of them trusts. Until then hubba hides: nobody can see it, and contact with your other devices is paused.
  - The window with the question explains the risks. You can change your mind at any time.
- **hubba hides on networks you don't trust.** A wifi icon in the corner always shows where you stand.
  - Green is a network you trust, orange is a new one and red is one you don't trust. While hubba hides, a strip at the top of every page says so.
  - The new Networks page under Devices lists every network you have been on.
  - Your AI can hide hubba on a network, but only you can say that a network is trusted.
- **An archive for finished tasks.** Tasks that have been in Done for 14 days now move to the board's archive by themselves.
  - Nothing is deleted. Click the "archived" link at the bottom of Done to search the archive, open a task or put it back.
  - The box button above Done archives everything there at once, with Undo. Right-click a card to archive only that one.
  - Pick 7, 14, 30 or 90 days, or never, in Board settings.
  - Your AI can archive tasks, put them back and search the archive too.
- **Connect more AI apps with one click.** Settings → AI now also connects ChatGPT and Codex, Cursor, VS Code, Antigravity and Zed.
  - Your own settings in those apps stay as they are, and hubba keeps a backup of the file it changes.
  - Every card has a Disconnect button, and uninstalling hubba disconnects them all.
- **Choose your own keyboard shortcuts.** Click a row in Settings → Shortcuts and press the new keys.
  - If the keys are already used you see by what, and can take them over. You can always go back to the default.
  - New task and going to Tasks, Devices or Settings can now have keys too.
  - Your AI can show and change shortcuts for you.
- **Drag columns to the size you want.** Drag the edge between two columns on the board to change how wide they are.
  - Drag the bottom edge of a folded column to choose how much of it shows, and scroll to see the rest.
  - Click the top of a column to make it a slim strip, and click the strip to bring it back.
  - Double-click an edge to reset it. Each computer remembers its own sizes.

### Improvements

- **No more Save buttons.** Names and other fields save on Enter or when you click somewhere else.
  - Esc brings back the old text.
- **Unfinished notes are kept.** A note you were writing is added when you leave the task, and Undo puts it back in the field.
- **Drop a picture on an open task.** The picture is added to the task right away.
- **Fewer questions, safer power buttons.** Restart and Shut down now ask first, while deleting a task no longer does.
  - A deleted task can be brought back with Undo or from the Trash.
- **A tidier device menu.** The device's name is at the top, then files and links, and the power commands last.
  - A device's version is only shown when it differs from this computer's.
- **Calmer cards.** Cards no longer repeat the board's own tag, and only bugs have a coloured edge.
- **Much quieter in the background.** hubba now uses almost no processor power while it is hidden in the tray.
  - In our test on Linux it went from about 4 % to 0.1 %.
  - The clipboard is only read when something was copied, except on Linux with Wayland.
- **Less memory while pictures sync.** A newly paired device gets a few pictures at a time instead of all of them at once.
- **Better protection from strangers.** Devices you haven't paired can no longer spam you with pairing requests or overload hubba.
  - After a no, that device can't ask again for 10 minutes. You can always start pairing yourself.
  - hubba warns you when a device that asks has the same name as one you already paired.
- **Your AI knows what came from another device.** Such tasks and notes are marked as information for the AI, not as orders.
- **A warning for plugins that aren't encrypted.** hubba tells you when a plugin wants to use an address that others on the network can read.
  - A server can no longer send a plugin on to an address you haven't allowed.

### Bug fixes

- **Removed devices stop trying to connect.** A device that was off when you removed it kept trying, but now it is told and stops.
- **Removing a device works at once.** A device removed right after pairing could stay trusted for up to a second, but not anymore.
- **Devices come back right after sleep.** They could stay off for up to a minute after the computer woke up, but not anymore.
- **Settings are easier to read.** The first row of tags was hard to read, and the tray choice now only shows where there is a tray.

## 0.2.25 (2026-12-15)

### Features

- **Forget a lost or stolen device.** "Unpair…" now asks whether to just unpair or to forget a lost device on all your devices.
  - Pick "It's lost or stolen" and every one of your devices forgets it, even ones that are off right now. They hear about it when they connect.
  - The device can only come back if you pair it again with the code.

### Improvements

- **Update every computer before pairing.** Older versions of hubba can't pair with this one, so update all your computers first.
  - If one of them is still on an older version, hubba tells you instead of pairing.
  - Devices you already paired keep working as before.
- **Safer pairing.** The pairing code is now 6 digits, and nobody else on your wifi can fake a code that matches.
  - You now confirm on both computers. Before, a yes on one of them was enough.
  - You have two minutes to compare the codes and confirm.
- **A tray dot while you're being controlled.** The hubba icon gets a small purple dot while another device controls this computer.
  - Hover the icon to see which device it is. The dot goes away when control stops.

### Bug fixes

- **Unpairing always reaches the other device.** The other device sometimes missed it and stayed paired, but now it always hears.
  - The same could happen to the last thing a device sent right before its connection closed.

## 0.2.24 (2026-12-14)

### Improvements

- **Every board has its own task numbers.** Each board numbers its tasks with its own prefix, like TFM-1, TFM-2, while hubba keeps T-1, T-2.
  - Pick the prefix when you make a board, in the new Task key field next to its name. A good one is suggested from the name.
  - Boards you already have were moved over by themselves: the hubba board keeps its numbers, other boards start from 1 in the order their tasks were made.
  - Mentions of a task's old number in its board's descriptions and notes now show its new number.
  - Before moving over, hubba keeps a copy of your tasks as they were (tasks.before-board-keys.json next to tasks.json).
  - Moving a task to another board gives it a number on that board.
- **Your AI stays on one board.** AI tools now always work within one board and never show tasks from another board.
  - With more than one board, your AI has to say which board it means, or use a full task number like TFM-3.
  - An old number answers with the task's new number, so nothing gets mixed up.

## 0.2.23 (2026-12-13)

### Features

- **Rename and delete boards.** The ··· next to a board's name renames it or deletes it, with its tasks kept safe in the trash.
  - Deleting shows what goes with the board and only unlocks once you type the board's name.
  - Restore board brings everything back for 30 days, and Ctrl+Z undoes it right away.
- **New board dialog.** "+ New board…" lets you name a board, pick tag presets and choose who works there.
  - Pick one or more tag presets, copy another board's tags, or start with none.
  - Choose "You + AI" or "Private" for each board.
- **Private boards.** A private board is completely hidden from AI: its name, tasks, tags and search results.
  - Only you can make a board private or shared again.
- **Tags per board.** Each board has its own tags, most used first, with the same colour on every board.
  - Settings → Tags has a board picker on top, and tag presets you can edit, rename and create.
- **Arrange all your screens in one place.** "Arrange screens" on the Devices page shows every device's screens, the same on all your devices.
  - Move the laptop next to the PC and the laptop sees it too.
  - You can arrange a device even when it's offline or doesn't allow control, since arranging is just a setting.
- **Choose what each device may do.** A table under This computer lets you allow mouse and keyboard, commands and links per device.
  - New devices get nothing until you tick the boxes. Devices you already paired keep what they could do before.
  - An AI can no longer turn these on for you. Only you can.

### Improvements

- **See when another device is in control.** A bar at the top of the screen names the device controlling this computer, with Stop.
  - Stop takes away that device's control at once. The bar never takes focus, so your typing doesn't end up in it.
  - The same line shows at the top of the Devices page.
- **Clipboard only follows a real mouse crossing.** Your clipboard goes along only when the other device really had the mouse here.

## 0.2.22 (2026-12-13)

### Bug fixes

- **AI tasks land on the right board.** An AI's new task no longer ends up on whichever board you have open.
  - Before, a task an AI created without naming a board was put on the board open in the window, even if it belonged elsewhere.
  - Now the AI names the board. With only one board, it is picked for you; with several, the AI gets the list and tries again.

## 0.2.21 (2026-12-11)

### Features

- **Browse files on your other computers.** Your folders and another computer's side by side: drag files between them to copy.
  - Each side has back, forward and up buttons, and an address bar where you can type or paste a path.
  - Drag the line between the sides to give one more room. hubba remembers it for each device; double-click the line for half and half.
  - Files are always copied: nothing is moved, removed or overwritten. A file with the same name gets a new name.
  - Each computer decides who may look: turn on "Let it browse my files" (and "Let it add files") for a device on its own page. Both are off until you turn them on.
- **Battery on the Devices page.** Every device with a battery shows its level next to its name, with a bolt while it's plugged in.
  - It turns red below 20 % when not plugged in, so you see at a glance which device needs charging.
  - This computer shows its own battery too. A computer without a battery shows nothing.
- **Plugins can go online, with your yes.** A plugin can talk to a web service or your own server, like Home Assistant, once you allow it.
  - A plugin lists the addresses it needs. The first time, its page asks "wants to reach …" with Allow and Don't allow. It can never reach anything else.
  - Change your mind any time under Settings, where each address has its own switch.

### Improvements

- **Copy for Claude speaks English.** The copied prompt is now in English and asks Claude to keep the task's notes updated as it works.

### Bug fixes

- **Linux lets go of the mouse again.** Clicks and keys work on the laptop after the mouse has been over to another device.
  - Before, after sending the mouse and keyboard from Linux to another computer and bringing them back, clicks and keys stopped working on the laptop. Now they are let go properly every time.

## 0.2.20 (2026-12-11)

### Features

- **Share the mouse from Linux too.** Your Linux computer can now send its mouse and keyboard to your other devices.
  - Place a device next to your screens (Devices → This computer → Arrange…) and move the mouse over that edge, just like from Windows. Moving back over the edge, or pressing Ctrl+Alt+Del, brings the mouse and keyboard home.
  - It works in an X11 session, like Linux Mint's Cinnamon. Wayland doesn't let programs follow the mouse, so there your devices can still control the computer, but not the other way round. A Steam Deck only receives.
- **Your AI knows every battery.** Paired devices now share their battery level and charging, so your AI can tell you.
  - Ask your AI "how charged is my Steam Deck?" and it can answer. A computer without a battery simply shows none.
  - The battery on the Devices page comes in a later update. Both devices need this version.
- **Groundwork for browsing other computers.** hubba is getting ready to share chosen folders between your computers, read-only.
  - You can't turn it on yet: the switch and a file browser in the Devices page come in a later update. Then your AI can look in a shared folder on another computer and copy a file over.
  - Nothing is shared until you choose which folders to share and which devices may look, one by one. Other devices can only look and copy, never change or delete anything. Hidden files and hubba's own data are never shared.

## 0.2.19 (2026-12-11)

### Features

- **Your own plugins survive updates.** Put a plugin file in the my-plugins folder and it keeps working after every hubba update.
  - Write one in Rust with the small hubba-plugin crate: it can save data, add tools for your AI, show up in the search bar and draw its own page with hubba's buttons, switches, text fields and cards. The guide and a complete example are in examples/plugins in the hubba repository.
  - `hubba new-plugin` starts one from a working template, and `hubba install-plugin` adds it. hubba picks up a new or changed plugin file within a second, without a restart.
  - Each plugin runs in a sandbox. If one crashes, loops forever or uses too much memory, hubba stops it, says why on its page and starts it again the next time it's used.

### Improvements

- **Clearer Settings.** Every group of settings sits in its own box with an icon and a title.
  - So the sections no longer blend together.
- **New Shortcuts tab.** Settings → Shortcuts lists hubba's keyboard shortcuts.
  - The mouse back/forward buttons moved there from General.
- **Shorter What's new.** Settings → What's new shows a title and one short line per change.
  - The full notes are one click away on GitHub, with "Read the full notes on GitHub →".

## 0.2.18 (2026-12-10)

### Features

- **Your AI knows how to work with you.** It tracks its work on your board and tells you when it needs you.
  - When an AI connects to hubba, it now learns how you two work together. It puts its work on the board as a task, moves it to In progress when it starts, writes a short note at each important step (what it did, found and what's left), writes "Waiting for you:" when it needs you, and moves the task to Done when it's finished.
  - If it starts on a project that has no board yet, it makes one and tells you.
- **Full guide for any AI.** One tool gives any AI the whole hubba guide.
  - The new AI tool hubba_guide gives the AI the whole guide, and the command `hubba guide` shows you exactly what the AI gets to read.
- **Connect other AI apps.** Setup steps for Cursor, VS Code and Codex.
  - Settings → AI says what Claude gets told, and "Show how to do it by hand" now has the command for other AI apps too, like Cursor, VS Code or Codex.

### Improvements

- **Easier for small AI models.** Every tool is clearly described.
  - Every AI tool and every field it takes now has a clear description, so even small models know what to do.
- **Clearer patch notes.** Like these.
  - Release notes are now grouped into Features, Improvements and Bug fixes, written for people using hubba. Settings → What's new shows the groups as small headings, and all older versions got the same treatment.
- **New README.**
  - The README and the guide for plugin authors are rewritten: how to work together with your AI, how to connect it, and how to teach your AI about your own plugin.

## 0.2.17 (2026-12-09)

### Improvements

- **Changes sync almost instantly.** An edit shows on your other computer right away, not after 3 seconds.
  - When wifi drops and comes back, your devices find each other again within a second instead of 5 to 10.
- **Faster search.** Ctrl+K does about 85 % less work per keystroke.
  - Search now prepares the text of your tasks once and only redoes the ones that changed. AI agents searching through hubba get the same speed-up.
- **Task header stays put.** The title and buttons of a long task stay at the top while you scroll.
  - That's the number, the title, Copy for Claude and the close button.
- **Clearer conflict help.** "Ask an agent to merge" now confirms that the prompt was copied.
  - It shows "✓ Prompt copied" and tells you to paste it to your AI. The AI's conflict tools also say clearly when a conflict is already solved (when, where and what was kept).
- **Smaller download.** The Linux version is about 70 KB smaller.
  - hubba now asks the operating system for the local time instead of using an old, unmaintained library. You won't notice anything else.

### Bug fixes

- **The mouse no longer gets stuck after Ctrl+Alt+Del.** It now always brings the mouse and keyboard home.
  - While sharing the mouse with another computer, pressing Ctrl+Alt+Del could leave it stuck: clicks only worked in Task Manager and the mouse froze on both computers until hubba was closed.
  - The same goes for anything else that takes over the screen while the mouse is away, like a Windows permission (UAC) prompt.
- **Half-written notes are never lost.** A note you started typing is saved while you type.
  - It used to disappear if you closed the task before adding it. Now it's added when you close the task, switch tasks, or start hubba next time (even after a crash).

## 0.2.16 (2026-12-08)

### Features

- **Start hubba when you log in.** Turn it on in Settings → General → Window.
  - hubba starts hidden in the tray, so your devices and sync are ready without a window popping up. It's off by default and only applies to the computer you turn it on for.
  - On Steam Deck it only starts in Desktop Mode, never in Game Mode. Uninstalling hubba removes it.

### Improvements

- **Snappier search box.** Each keystroke takes 27 % less work and 79 % fewer memory allocations.
  - Measured while searching 300 tasks.
- **Stronger safety checks.** Every change to hubba is checked for security holes and slowdowns.
  - Every change is checked for known security holes, licence problems, and whether it makes the app slower, heavier or bigger. Long stress tests also run every night.

### Bug fixes

- **Finding devices on Windows works after a restart.** Discovery no longer stops when hubba starts with your computer.
  - If hubba started within an hour of the computer starting, automatic discovery of your other devices could stop working. Fixed, which matters now that hubba can start with your computer.
- **Security fix.** A bad file from another device can no longer crash hubba.
  - The library that reads data from your other devices and from AI agents had three known security holes. It's updated.
- **Light/dark icon matches.** The narrow sidebar now shows a moon in dark mode.
  - It showed a sun, unlike the version row.

## 0.2.15 (2026-12-08)

### Improvements

- **About 220 MB less memory on Windows.** The window is now drawn with OpenGL instead of Vulkan.
  - In our test, memory went from about 379 MB to 107 MB. Computers without OpenGL, like over Remote Desktop, draw it the old way.
- **Pictures in tasks use far less memory.** The full picture only loads when you click it.
  - Thumbnails load small, and everything is let go when you close the task (it used to be about 15 MB per screenshot). Thumbnails are sharper too.
- **Quieter in the background.** An idle connection wakes up once a second instead of 25 times.
  - On Windows the clipboard is only read when something was actually copied.

### Bug fixes

- **Memory no longer creeps up over days.** hubba can now run for days.
  - Every time your computers lost and regained contact, a copy of a synced picture stayed in memory. Fixed.
  - On Linux, programs started by hubba no longer stay behind as "zombie" processes.
- **New devices show up right away in Arrange.** No restart needed after pairing.
  - For example a Steam Deck. Commands and links in the ⋯ menu work right after pairing too. If the list is empty while a device is connected, it now tells you which switch to turn on there.
- **The close button works on Steam Deck.** hubba hides in the tray on Wayland desktops too.
  - Like on Linux Mint and Windows, also on KDE Plasma and GNOME. "Quit hubba" always closes it fully within a few seconds.

## 0.2.14 (2026-12-07)

### Features

- **Share your mouse and keyboard.** Move the mouse past the screen edge and it continues on another device.
  - For example from Windows to a Steam Deck in Desktop Mode, or to Linux Mint, and the keyboard types there. Move back over the same edge to come home.
  - Sending the mouse from Linux comes later. This is the first version and hasn't been tested on real computers yet, so tell us if something acts up.
- **Arrange your devices next to your screens.** Drag them into place, like in Windows display settings.
  - Devices → This computer → **Arrange…** at "Screen layout". Drag a device where you want it and it snaps to the nearest screen edge. An AI can do the same for you.
- **The clipboard follows the mouse.** Copy on one computer, move the mouse and paste on the other.
  - For example from your PC to the Steam Deck, and the other way around. This works even when automatic clipboard sharing is off.
- **New switch.** "Let my devices control the mouse and keyboard here".
  - Turn it off on a computer that shouldn't be controlled from another one.

## 0.2.13 (2026-12-06)

### Features

- **Ctrl+Z moves cards back.** Undo your latest card moves on the Tasks page.
  - Up to 30 moves, whether you dragged them or used the status buttons. A small notice shows what happened, like "T-12 moved back to In progress".
  - A card that someone else changed since (an AI or another computer) is left alone. In a text field Ctrl+Z undoes typing as usual.
- **Mouse side buttons go back and forward.** Like in a web browser, also inside a page.
  - Between pages and inside a page (an open task, a device's page). Alt+← and Alt+→ do the same. Pick the buttons in Settings → General → Back and forward.

### Improvements

- **Nicer Tag colours and Theme settings.** Rename tags by clicking them and pick colours from a palette.
  - Hover a tag's name and click it to rename (the pencil is gone). The colour is a small swatch that opens a palette. The list shows a few tags and fades out; the arrow shows them all. Theme is one box, like "● Dark · Indigo ▾".
- **A discreet light/dark switch.** A small icon at the right of the version row.
  - Accent colours are in Settings → Appearance.
- **Everything clickable feels clickable.** Hover shows a hand pointer, and ✕ buttons turn red.
  - Text buttons get a soft background and links are underlined.
- **Cards are sized by priority.** High cards stand out more.
  - Low and Medium cards are a bit shorter.
- **Tidier board list.** "New board…" looks like a text field with "+ Add" next to it.
  - The board name no longer sits glued to the edge.
- **My commands under Advanced.** It's folded away, with a small **?** that explains it.
  - In Devices → Settings on your computer.
- **New README.** It describes hubba as an empty shell you fill with your own plugins.
  - Tasks and Devices are the first two, and it shows how you (or an AI) build a plugin.

## 0.2.12 (2026-12-06)

### Features

- **Search one board with @.** Type `@hubba login` to only search the hubba board.
  - The start of the name is enough (`@hub`), and `@hubba` on its own lists the board's tasks.
- **Rename tags.** Rename a tag in Settings and every task gets the new name.
  - In Settings → Appearance → Tag colors. The tag keeps its colour, a board with the same name is renamed too, and the change syncs to your other computers. If the new name already exists, hubba asks whether to join them.
- **Fold columns or put them aside.** Two small arrows in each column's corner fold or tuck it away.
  - ⌃ folds the column so only the first cards show; › tucks it away as a narrow strip so the other columns get wider (you can still drag cards onto it). Done starts folded, and hubba remembers your choice on each computer.
- **New Devices page.** This computer on top, your paired devices below.
  - Click a device to open its settings in a panel from the right, with switches instead of checkboxes. Send files and Send clipboard stay on the card; Lock, Sleep, Restart, Shut down, your own commands and Open link are under ···.
  - Drop files on a device's card to send them there.

### Improvements

- **One board at a time.** Tasks shows the board you last used, and "All tasks" is gone.
  - Tasks without a board were moved to "hubba", so nothing was lost. A task can't lose its board by accident, deleting a board moves its tasks to the open one, and new tasks land on the open board, even when an AI creates them.
- **Almost no power while idle.** Idle CPU went from about 3 % to 0.1 %.
  - The window used to redraw every second to look for changes. Now it only redraws when something actually changed, and changes from an AI or another device still show up within a second.
- **Calmer sidebar.** Devices turns softly green when a device is connected.
  - The number next to Tasks is gone. A small line under the Devices icon shows each connected device, and a pairing request shows as a small orange "!".
- **Quick way to tag settings.** A small ⚙ next to "+ Add" in the task panel.
  - It takes you straight to your tag colours.
- **Real hubba logo.** In the sidebar, with "hubba" in the rounded Nunito font.
  - Clicking it takes you home to Tasks.
- **Clipboard sharing starts off.** New installs no longer share the clipboard automatically.
  - Your saved choice doesn't change.

### Bug fixes

- **No more random dropped connections on Windows.** The "Overlapped I/O" error is gone.
  - Now and then the link died and reconnected, which could interrupt a file transfer. No data was ever lost.
- **The board no longer jumps when you resize.** The sidebar shrinks to icons first.
  - The board only switches to one column when it's really narrow.

## 0.2.11 (2026-12-06)

### Features

- **Narrow windows work like a phone.** One column at a time, with tabs at the top.
  - ◀ ▶ and tabs (To do / In progress / Done) switch column. The sidebar shrinks to icons, and the task panel slides in from the right.
  - Cards show at most two rows of tags, the rest become "+N". The window can now be made much narrower than before.

### Improvements

- **Issues on top.** Tasks tagged issue or bug lead a column when sorting by priority.
- **Settings always opens on General.** "Tag colors" starts folded every time you open Appearance.

### Bug fixes

- **The "ui" tag looks normal on Windows.** Short tags are now always proper pills.
  - Short tags were almost round, and Windows drew thin lines through them.

## 0.2.10 (2026-12-06)

### Bug fixes

- **Arrows and icons show on Windows.** hubba now has its own small symbol font built in.
  - Arrows in the menus (like "Tasks ⏷"), ✕, ⧉ and others showed up as empty boxes on Windows. Now they look the same everywhere.
- **Tags in narrow columns.** A long tag moves to the next row instead of breaking per letter.
  - A tag wider than the whole card ends with … (hover to see the full name).
- **The tag list under "+ Add".** It now wraps neatly inside its box instead of growing sideways.

## 0.2.9 (2026-12-06)

### Features

- **Pictures in tasks.** Paste a screenshot (Ctrl+V) into a task and click it to see it full size.
- **Several task boards.** Click "Tasks: hubba ⏷" at the top to switch or create boards.
  - You can search boards too. Each board is a tag, and new tasks land on the board you're on.
- **Safe deleting.** Every delete asks first, can be undone, and goes to a trash for 30 days.
  - "Are you sure?" comes first, then an "Undo" notice shows for 8 seconds (or press Ctrl+Z). Deleted tasks go to a trash at the bottom of the board menu, where you can restore them.
- **Delete tags.** A small ✕ next to each tag in Settings removes it from every task.
- **Copy a card straight away.** Hover a task's number (like T-34) and click to copy it for Claude.
- **Help in the task panel.** A small ? in the bottom right explains the fields.
  - Description, Notes, Tags, Pictures and the rest.

### Improvements

- **Clearer buttons on the board.** "Copy all" and the sorting light up when you hover them.
- **Smarter AI tools.** A misspelled tool name gets a helpful answer.
  - The AI is told so and gets the list of tools, instead of hearing that Tasks is turned off.

### Bug fixes

- **"Restart to finish update" works on Linux.** It restarts hubba again.

## 0.2.8 (2026-12-05)

### Features

- **Open a link on another computer.** From the Devices page.
- **Uninstall hubba.** From Installed apps, from Settings, or with `hubba uninstall`.
- **"Copy for Claude".** On every task and for a whole column.

### Improvements

- **Settings has a sidebar.** With sections, and the tag colours can be folded.
- **"What's new" is shorter.** The first lines show, and "Show all" reveals the rest.
- **Link to GitHub.** Next to the version number and under Settings → About.
- **Devices.** Lock is the main button for other computers, and the rest is in a menu.
- **Pick tags by clicking.** In a task's details.

## 0.2.7 (2026-12-05)

### Features

- **Notifications.** When a file or a sent clipboard arrives, with a switch to turn them off.
- **See which hubba version your other computers run.** And whether one of them needs an update.

### Improvements

- **Clearer task board.** Coloured tags you can click to filter, and sorting per column.
  - Done cards are faded, and the whole card follows when you drag it.
- **Updates work on slow internet.** Downloads resume where they stopped.
  - No time limit, a percentage shows, and it retries by itself when the network hiccups.
- **The Settings page scrolls.** All of "What's new" fits, and Updates is at the top.
- **Version in the corner.** The version you're running shows in the bottom left corner.

## 0.2.6 (2026-12-05)

### Features

- **Connect to Claude.** In Settings: Claude can do everything you can do in hubba.
- **Sync tasks.** Between the computers you choose.
  - With a Refresh button and the network address on the Devices page.
- **Run commands on another computer.** Lock, sleep, restart, shut down and your own scripts.
- **hubba keeps running in the tray.** When you close the window, and it has its own icon.

### Improvements

- **Batched releases.** New versions collect all their changes in one set of notes.

## 0.1.5 (2026-12-05)

### Features

- **Tasks sync automatically.** Between paired computers, and nothing is lost when two edits clash.

## 0.1.4 (2026-12-05)

### Features

- **"What's new" in Settings.** And version numbers like 0.1.4 instead of "build 4".

## Build 3 (2026-12-05)

### Features

- **Devices.** Pair computers over wifi, share the clipboard and send files.

## Build 2 (2026-12-05)

### Bug fixes

- **The Linux version starts on older distributions.** Like Linux Mint 22.

## Build 1 (2026-12-05)

### Features

- **The first version.** Plugins, search, a task board, an AI connection (MCP) and automatic updates.
