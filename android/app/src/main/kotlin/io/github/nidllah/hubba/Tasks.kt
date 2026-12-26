package io.github.nidllah.hubba

import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.graphics.Rect
import android.text.SpannableStringBuilder
import android.text.style.ForegroundColorSpan
import android.view.Gravity
import android.view.View
import android.widget.EditText
import android.widget.FrameLayout
import android.widget.ImageView
import android.widget.LinearLayout
import android.widget.TextView
import org.json.JSONObject
import kotlin.concurrent.thread

/** The columns, as hubba calls them and as they are written. */
private val COLUMNS = listOf("todo" to "To do", "in_progress" to "In progress", "done" to "Done")
private val PRIORITIES = listOf("high" to "High", "medium" to "Medium", "low" to "Low")

private fun Ui.priority(name: String) = PRIORITIES.first { it.first == name }.second to color.high.takeIf { name == "high" }

private fun JSONObject.board(): String? = words("board")

/** "3 of 5" steps. */
private fun JSONObject.steps(): String? = optJSONArray("steps_done")?.let { "${it.getInt(0)} of ${it.getInt(1)}" }

private fun picture(icon: Icon, ui: Ui, title: String, text: String, vararg more: View) = with(ui) {
    column(icon(icon, 44, color.muted), heading(title).margins(top = 18), text(text, color = color.muted).margins(top = 8), *more)
        .apply {
            gravity = Gravity.CENTER_HORIZONTAL
            for (i in 1..2) (getChildAt(i) as TextView).gravity = Gravity.CENTER
            pad(20, 70)
        }.wide()
}

/** The second tab: one board at a time, one column at a time. */
class TasksPage(ui: Ui, doing: Doing, private val open: (key: String, uid: String) -> Unit) : Page(ui, doing) {
    /** The column the person chose. Before that: where the work is. */
    private var column: String? = null
    private var most = MOST
    private var since = 0L

    /** What was written in the field for a new task, if it was left without adding it. */
    private var new = ""

    override fun opened() {
        since = System.currentTimeMillis()
        // No task is open any more. (What was written in its note field becomes a note.)
        Boards.ask("open")
    }

    override val plus get() = if (Boards.state?.board() != null) "New task" to ::askNew else null

    override fun items(state: JSONObject): List<Item> {
        val boards = Boards.state ?: return emptyList()
        val board = boards.board() ?: return none(state)
        val columns = boards.getJSONObject("columns")
        val counts = COLUMNS.map { (id, _) -> columns.getJSONArray(id).length() }
        val now = column ?: if (counts[1] > 0) "in_progress" else "todo"
        val names = COLUMNS.mapIndexed { i, (id, name) -> if (id == "done" || counts[i] == 0) name else "$name ${counts[i]}" }
        val cards = columns.list(now)
        return listOfNotNull(
            Item("board", board) { name(board) },
            unsaved(boards),
            Item("columns", listOf(names, now)) {
                with(ui) {
                    choices(names, COLUMNS.indexOfFirst { it.first == now }) {
                        column = COLUMNS[it].first
                        most = MOST
                        doing.redraw()
                    }.margins(bottom = 12)
                }
            },
            away(state),
        ) + cards.take(most).map { card(it, now) } + listOfNotNull(
            Item("more", cards.size) {
                ui.button("Show ${cards.size - most} more", Ui.Tone.QUIET) {
                    most += MOST
                    doing.redraw()
                }.also { with(ui) { it.wide() } }
            }.takeIf { cards.size > most },
            Item("empty", now) {
                val what = when (now) {
                    "todo" -> "Nothing to do here. Press + to add a task."
                    "in_progress" -> "Nothing is in progress."
                    else -> "Nothing is done yet."
                }
                with(ui) { muted(what).pad(4, 14) }
            }.takeIf { cards.isEmpty() },
            // So the last card can be seen past the round button.
            Item("room") { ui.space(76) },
        )
    }

    private fun name(board: String) = with(ui) {
        row(
            heading(board, size.page).apply { maxLines = 2 },
            icon(Icon.OPENS, 22, color.muted),
            gap = 6,
        ).apply {
            minimumHeight = dp(52)
            contentDescription = "$board. Choose another board"
        }.pad(4, 4).press(corner = look.corner.button, does = ::askBoard).margins(bottom = 8).apply {
            layoutParams.width = WRAP
        }
    }

    /** Nothing may get lost without a word. */
    private fun unsaved(boards: JSONObject): Item? {
        val why = boards.words("unsaved") ?: return null
        return Item("unsaved", why) {
            with(ui) {
                card(text("Couldn't save your tasks", letters = look.bold, color = color.warning), muted(why).margins(top = 2))
                    .margins(bottom = 12)
            }
        }
    }

    /** No computer is here: the board can be used all the same. */
    private fun away(state: JSONObject): Item? {
        val devices = HubbaService.devices().filter { it.paired }
        if (devices.any { it.connected }) return null
        val left = since + PATIENCE - System.currentTimeMillis()
        if (left > 0 && !HubbaService.off) {
            doing.soon(left)
            return null
        }
        val why = when {
            HubbaService.off -> "hubba is turned off."
            devices.isEmpty() -> "No computer is paired."
            state.length() > 0 && state.optJSONObject("network") == null -> "Not on wifi."
            else -> "No computer is here right now."
        }
        return Item("away", why) {
            with(ui) { muted("$why What you change is kept, and goes across next time.", size.caption).pad(4, 0).margins(bottom = 12) }
        }
    }

    /** There are no boards here yet. */
    private fun none(state: JSONObject): List<Item> {
        val paired = HubbaService.devices().filter { it.paired }
        if (state.length() > 0 && paired.isEmpty()) {
            return listOf(
                Item("pair") {
                    val find = ui.button("Find my computer", Ui.Tone.MAIN) { doing.show(AddPage(ui, doing)) }
                    with(ui) { find.wide().margins(top = 24) }
                    picture(Icon.TASKS, ui, "Your boards come here", "Pair this phone with a computer that has hubba.", find)
                },
            )
        }
        trouble(state)?.let { return listOf(it) }
        val here = paired.firstOrNull { it.connected }
        val left = since + PATIENCE - System.currentTimeMillis()
        if (left > 0) doing.soon(left)
        return when {
            here == null -> listOf(
                Item("wait") { looking("Your boards come as soon as a computer is here…") },
            )

            left > 0 -> listOf(Item("get") { looking("Getting your boards…") })

            else -> listOf(
                Item("nothing", here.name) {
                    picture(
                        Icon.TASKS, ui, "No boards yet",
                        "Make one in hubba on ${here.name}. If it has boards already, look that “Sync tasks” " +
                            "is on for this phone there, on the Devices page.",
                    )
                },
            )
        }
    }

    private fun card(t: JSONObject, column: String): Item {
        val uid = t.getString("uid")
        return Item("card $uid", t.toString() + column) {
            with(ui) {
                val title = t.getString("title")
                val done = column == "done"
                val facts = SpannableStringBuilder()
                fun fact(what: String, tone: Int? = null) {
                    if (facts.isNotEmpty()) facts.append(" · ")
                    if (tone == null) facts.append(what) else facts.append(what, ForegroundColorSpan(tone), 0)
                }
                fact(t.getString("key"))
                t.steps()?.let { fact(it) }
                priority(t.getString("priority")).let { (name, tone) -> fact(name, tone) }
                if (!t.isNull("days")) fact("${t.getInt("days")} days", color.warning.takeIf { t.getBoolean("long") })
                if (t.getBoolean("conflict")) fact("Two versions", color.warning)
                val words = column(
                    text(title, color = if (done) color.muted else color.text).apply { maxLines = 4 },
                    muted("", size.caption).apply { text = facts }.margins(top = 2),
                )
                t.optJSONObject("waiting")?.let {
                    words.addView(
                        text("${it.getString("who")} asks: ${it.getString("question")}", size.small, color.warning)
                            .apply { maxLines = 3 }.margins(top = 4),
                    )
                }
                row(
                    tick(done, if (done) "Mark “$title” as not done" else "Mark “$title” as done") { move(t, column, done) },
                    words.stretch(),
                ).apply {
                    // (The box is beside the title, however long that is.)
                    gravity = Gravity.TOP
                    words.pad(0, 12)
                    setPadding(dp(2), 0, dp(14), 0)
                    press(box(color.card, line = color.line)) { open(t.getString("key"), uid) }
                }.wide().margins(bottom = 9)
            }
        }
    }

    private fun move(t: JSONObject, from: String, done: Boolean) {
        val uid = t.getString("uid")
        val to = if (done) "todo" else "done"
        Boards.ask("move", uid, { put("to", to) }, doing::say) {
            doing.undo("${t.getString("key")} is ${if (done) "back in To do" else "done"}") {
                Boards.ask("move", uid, { put("to", from) }, doing::say)
            }
        }
    }

    // --- Questions -----------------------------------------------------------------------

    private fun askBoard() {
        val boards = Boards.state ?: return
        val now = boards.board()
        doing.ask(
            cancel = doing::closeQuestion,
            listOf(Item("title") { with(ui) { heading("Boards").margins(start = 10, bottom = 8) } }) +
                boards.list("boards").map { b ->
                    val name = b.getString("name")
                    val (busy, waiting) = b.getInt("in_progress") to b.getInt("waiting")
                    val about = listOfNotNull(
                        "$busy in progress".takeIf { busy > 0 },
                        "$waiting waiting for you".takeIf { waiting > 0 },
                    ).joinToString(" · ").ifEmpty { null }
                    Item("board $name") {
                        ui.choice(name, about, chosen = name == now) {
                            column = null
                            most = MOST
                            Boards.ask("board", more = { put("name", name) }, wrong = doing::say)
                            doing.closeQuestion()
                        }
                    }
                },
        )
    }

    private fun askNew() {
        lateinit var field: EditText
        fun add() {
            val text = field.text.toString()
            if (text.isBlank()) return
            Boards.ask("new", more = { put("text", text) }, wrong = doing::say) {
                new = ""
                column = "todo"
                doing.say("Added")
                doing.redraw()
            }
            doing.closeQuestion()
        }
        field = ui.field("What needs to be done?", done = ::add)
        field.setText(new)
        field.setSelection(new.length)
        field.changes { new = it }
        doing.ask(
            cancel = doing::closeQuestion,
            listOf(
                Item("new") {
                    with(ui) {
                        column(
                            heading("New task").margins(bottom = 12),
                            field,
                            muted("“#name” gives it a tag, “!high” a priority.", size.caption).margins(top = 8),
                            button("Add", Ui.Tone.MAIN, does = ::add).wide().margins(top = 14),
                        ).wide()
                    }
                },
            ),
        )
        ui.write(field)
    }

    private companion object {
        /** How many cards are drawn at first: Done can have hundreds. */
        const val MOST = 60

        /** How long it waits before it says that no computer is here, or has no boards. */
        const val PATIENCE = 10_000L
    }
}

// ---------------------------------------------------------------------------------------

/** What an open task shows, from its title to its notes. */
class OpenTask(
    private val ui: Ui,
    private val doing: Doing,
    private val uid: String,
    /** Another task, that a text links to. */
    private val open: (key: String, uid: String) -> Unit,
    /** It was put away: back to the board. */
    private val leave: () -> Unit,
) {
    /** hubba has looked for it. */
    private var looked = false

    private val task: JSONObject? get() = Boards.state?.optJSONObject("task")?.takeIf { it.getString("uid") == uid }

    val key: String? get() = task?.getString("key")

    fun opened() = Boards.ask("open", uid, wrong = doing::say) {
        looked = true
        doing.redraw()
    }

    private fun ask(what: String, more: JSONObject.() -> Unit = {}) = Boards.ask(what, uid, more, doing::say)

    /** Puts it away, with a way back. */
    private fun away(what: String, said: String, back: () -> Unit, more: JSONObject.() -> Unit = {}) {
        val key = key ?: "The task"
        Boards.ask(what, uid, more, doing::say) { doing.undo("$key $said", back) }
        leave()
    }

    fun items(): List<Item> {
        val t = task ?: return listOfNotNull(
            Item("gone") { with(ui) { muted("This task isn't there any more.").pad(4, 20) } }.takeIf { looked },
        )
        return listOfNotNull(title(t), status(t), facts(t), waiting(t), conflict(t), description(t)) +
            t.list("pictures").map(::picture) + steps(t) + notes(t)
    }

    private fun link(l: JSONObject) {
        l.words("url")?.let { return doing.openLink(it) }
        l.words("task")?.let { open("", it) }
    }

    private fun write(field: String): (String, String) -> Unit =
        { was, now -> ask("write") { put("field", field).put("was", was).put("now", now) } }

    private fun title(t: JSONObject) = Item(
        "title",
        update = { (it as Written).show(t.getString("title")) },
    ) {
        with(ui) { Written(this, "Title", letters = look.heading, size = size.page, save = write("title")).margins(bottom = 8) }
    }

    private fun status(t: JSONObject): Item {
        val now = COLUMNS.indexOfFirst { it.first == t.getString("status") }
        return Item("status", now) {
            with(ui) {
                choices(COLUMNS.map { it.second }, now) { ask("move") { put("to", COLUMNS[it].first) } }.margins(bottom = 12)
            }
        }
    }

    // --- Tags and priority ---------------------------------------------------------------

    private fun facts(t: JSONObject): Item {
        val tags = t.list("tags")
        val offered = Boards.state?.list("tags").orEmpty()
        val priority = t.getString("priority")
        return Item("facts", listOf(tags.toString(), offered.isEmpty(), priority)) {
            with(ui) {
                fun chip(what: String, ink: Int, fill: Int, line: Int, says: String, does: () -> Unit) =
                    text(what, size.small, ink, look.name).apply {
                        contentDescription = says
                        gravity = Gravity.CENTER
                        minHeight = dp(34)
                        press(box(fill, look.corner.button, line), look.corner.button, does = does)
                    }.pad(11, 5)
                val (name, tone) = priority(priority)
                val some = tags.map {
                    val tag = it.getString("name")
                    chip(tag, it.getInt("text"), it.getInt("fill"), it.getInt("line"), "Tag $tag. Change the tags", ::askTags)
                }
                val none = chip("+ Tag", color.muted, 0, color.line, "Add a tag", ::askTags)
                Flow(
                    this,
                    some + listOfNotNull(none.takeIf { some.isEmpty() && offered.isNotEmpty() }) +
                        chip(name, tone ?: color.muted, 0, color.line, "Priority $name. Change it", ::askPriority),
                ).wide().margins(bottom = 12)
            }
        }
    }

    private fun askPriority() {
        val now = task?.getString("priority") ?: return
        doing.ask(
            cancel = doing::closeQuestion,
            listOf(Item("title") { with(ui) { heading("Priority").margins(start = 10, bottom = 8) } }) +
                PRIORITIES.map { (id, name) ->
                    Item(id) {
                        ui.choice(name, chosen = id == now) {
                            ask("priority") { put("to", id) }
                            doing.closeQuestion()
                        }
                    }
                },
        )
    }

    private fun askTags() {
        val t = task ?: return
        val on = t.list("tags").map { it.getString("name") }.toMutableSet()
        val all = (Boards.state?.list("tags").orEmpty().map { it.getString("name") } + on).distinct()
        fun show(): Unit = doing.ask(
            cancel = doing::closeQuestion,
            listOf(Item("title") { with(ui) { heading("Tags").margins(start = 10, bottom = 8) } }) +
                all.map { name ->
                    val has = name in on
                    Item("tag $name", has) {
                        ui.choice(name, chosen = has) {
                            if (has) on -= name else on += name
                            ask("tag") { put("tag", name).put("on", !has) }
                            show()
                        }
                    }
                } +
                Item("close") { with(ui) { button("Close", Ui.Tone.QUIET, does = doing::closeQuestion).wide().margins(top = 6) } },
        )
        show()
    }

    // --- What it says --------------------------------------------------------------------

    private fun notice(key: String, title: String, text: String) = Item(key, text) {
        with(ui) {
            card(text(title, letters = look.bold, color = color.warning), text(text).margins(top = 3)).margins(bottom = 12)
        }
    }

    private fun waiting(t: JSONObject): Item? = t.optJSONObject("waiting")?.let {
        notice("waiting", "${it.getString("who")} waits for you", it.getString("question"))
    }

    private fun conflict(t: JSONObject): Item? = if (!t.getBoolean("conflict")) null else notice(
        "conflict", "Two versions",
        "This task was changed in two places at once. Nothing is lost: open it on a computer to choose.",
    )

    private fun description(t: JSONObject) = Item(
        "description",
        update = { (it as Written).show(t.getString("description"), t.list("links")) },
    ) {
        with(ui) {
            Written(this, "Describe it…", many = true, open = ::link, save = write("description")).margins(bottom = 12)
        }
    }

    private fun picture(p: JSONObject): Item {
        val file = p.words("file")
        return Item("picture ${p.getString("id")}", file) {
            with(ui) {
                val wide = context.resources.displayMetrics.widthPixels - dp(32)
                val high = (wide.toLong() * p.getInt("h") / p.getInt("w").coerceAtLeast(1)).toInt().coerceIn(dp(48), dp(420))
                val place = FrameLayout(context).apply {
                    background = box(color.field, line = color.line)
                    clipToOutline = true
                    layoutParams = LinearLayout.LayoutParams(FILL, high)
                }
                if (file == null) {
                    val wait = muted("This picture comes from your computer").apply { gravity = Gravity.CENTER }
                    place.addView(wait, FrameLayout.LayoutParams(FILL, FILL))
                } else {
                    val image = ImageView(context).apply { contentDescription = "Picture" }
                    place.addView(image, FrameLayout.LayoutParams(FILL, FILL))
                    thread(name = "hubba-picture") {
                        val read = read(file, wide)
                        image.post { image.setImageBitmap(read) }
                    }
                }
                place.margins(bottom = 12)
            }
        }
    }

    /** No bigger than it is shown: a photo in full is a hundred megabytes. */
    private fun read(file: String, wide: Int): Bitmap? {
        val how = BitmapFactory.Options().apply { inJustDecodeBounds = true }
        BitmapFactory.decodeFile(file, how)
        how.inJustDecodeBounds = false
        how.inSampleSize = (how.outWidth / wide).coerceAtLeast(1)
        return BitmapFactory.decodeFile(file, how)
    }

    // --- Steps ---------------------------------------------------------------------------

    private fun label(key: String, what: String) = Item(key, what) {
        with(ui) { label(what).margins(start = 4, top = 8, bottom = 4) }
    }

    private fun steps(t: JSONObject): List<Item> {
        val steps = t.list("steps").map { s ->
            val (id, text, done) = Triple(s.getString("id"), s.getString("text"), s.getBoolean("done"))
            Item(
                "step $id", done,
                update = {
                    ((it as LinearLayout).getChildAt(1) as Written).show(text, tone = if (done) ui.color.muted else ui.color.text)
                },
            ) {
                with(ui) {
                    val says = if (done) "Mark step “$text” as not done" else "Mark step “$text” as done"
                    row(
                        tick(done, says) { ask("tick_step") { put("step", id).put("done", !done) } }.margins(start = -8),
                        Written(this, "Step", emptied = { removeStep(id) }) { _, now ->
                            ask("rename_step") { put("step", id).put("text", now) }
                        }.stretch(),
                    ).wide()
                }
            }
        }
        val add = Item("add step") {
            with(ui) {
                lateinit var field: EditText
                fun add() {
                    val text = field.text.toString()
                    if (text.isBlank()) return
                    ask("add_step") { put("text", text) }
                    field.setText("")
                }
                field = field("Add a step…", done = ::add)
                // Left without "done": it is a step all the same.
                field.setOnFocusChangeListener { _, here -> if (!here) add() }
                field.margins(top = 4, bottom = 12)
            }
        }
        return listOf(label("steps", "Steps" + (t.steps()?.let { " · $it" } ?: ""))) + steps + add
    }

    private fun removeStep(id: String) {
        fun removed(yes: Boolean, done: (String?) -> Unit) =
            Boards.ask("remove_step", uid, { put("step", id).put("removed", yes) }, doing::say, done)
        removed(true) { doing.undo("The step is removed") { removed(false) {} } }
    }

    // --- Notes ---------------------------------------------------------------------------

    private fun notes(t: JSONObject): List<Item> {
        val notes = t.list("notes").mapIndexed { i, n ->
            val who = n.getString("author").let { if (it == "me") "You" else it }
            Item("note $i", n.toString()) {
                with(ui) {
                    val words = Linked(this, ::link)
                    words.show(n.getString("text"), n.list("links"))
                    if (n.list("links").isNotEmpty()) words.setOnClickListener { words.openPressed() }
                    card(muted("$who · ${time(n.getLong("at") * 1000)}", size.caption).margins(bottom = 3), words)
                        .margins(bottom = 9)
                }
            }
        }
        val asked = !t.isNull("waiting")
        return listOf(label("notes", "Notes")) + notes + Item(
            "write note",
            update = { it.findViewWithTag<EditText>("note").hint = if (asked) "Write your answer…" else "Write a note…" },
        ) { writeNote(t.words("draft").orEmpty()) }
    }

    /** What is in it is kept if the app is left, and is a note once the task is. */
    private fun writeNote(draft: String): View = with(ui) {
        val field = field("", many = true).apply {
            tag = "note"
            minLines = 2
            gravity = Gravity.TOP
            setText(draft)
        }
        var kept = draft
        fun keep() {
            val now = field.text.toString()
            if (now == kept) return
            kept = now
            ask("draft") { put("text", now) }
        }
        val later = Runnable(::keep)
        val add = button("Add note") {
            field.removeCallbacks(later)
            ask("note") { put("text", field.text.toString()) }
            kept = ""
            field.setText("")
            field.clearFocus()
            field.hideKeyboard()
        }.wide().margins(top = 8)
        fun look() {
            val before = add.visibility
            add.visibility = if (field.text.isBlank()) View.GONE else View.VISIBLE
            // Above the keyboard, once it is there.
            if (add.visibility != before) add.post { add.requestRectangleOnScreen(Rect(0, 0, add.width, add.height)) }
        }
        look()
        field.changes {
            look()
            field.removeCallbacks(later)
            field.postDelayed(later, 1_000)
        }
        field.setOnFocusChangeListener { _, here ->
            if (!here) {
                field.removeCallbacks(later)
                keep()
            }
        }
        column(field, add).wide().margins(bottom = 24)
    }

    // --- The menu ------------------------------------------------------------------------

    fun askMore() {
        val t = task ?: return
        val boards = Boards.state?.list("boards").orEmpty().map { it.getString("name") }
        val archived = t.getBoolean("archived")
        fun line(key: String, what: String, tone: Int = ui.color.text, does: () -> Unit) = Item(key) {
            ui.choice(what, tone = tone) {
                doing.closeQuestion()
                does()
            }
        }
        doing.ask(
            cancel = doing::closeQuestion,
            listOfNotNull(
                line("board", "Move to another board") { askBoard(boards, t.board()) }.takeIf { boards.size > 1 },
                if (archived) {
                    line("archive", "Take it out of the archive") { ask("archive") { put("on", false) } }
                } else {
                    line("archive", "Archive") {
                        away("archive", "is in the archive", { ask("archive") { put("on", false) } }) { put("on", true) }
                    }
                },
                line("delete", "Delete", ui.color.warning) { away("delete", "is deleted", { ask("restore") }) },
            ),
        )
    }

    private fun askBoard(boards: List<String>, now: String?) = doing.ask(
        cancel = doing::closeQuestion,
        listOf(Item("title") { with(ui) { heading("Move to").margins(start = 10, bottom = 8) } }) +
            boards.map { name ->
                Item("to $name") {
                    ui.choice(name, chosen = name == now) {
                        doing.closeQuestion()
                        if (name == now) return@choice
                        Boards.ask("to_board", uid, { put("board", name) }, doing::say) {
                            doing.undo("Moved to $name") { now?.let { ask("to_board") { put("board", it) } } }
                        }
                    }
                }
            },
    )
}

/** An open task, on a page of its own. */
class TaskPage(
    ui: Ui,
    doing: Doing,
    /** What it is called until hubba has looked for it. */
    private val called: String,
    private val uid: String,
    override val behind: Page,
) : Page(ui, doing) {
    private val task = OpenTask(
        ui, doing, uid,
        open = { key, other -> doing.show(TaskPage(ui, doing, key, other, this)) },
        leave = { doing.show(behind) },
    )

    override val title get() = task.key ?: called

    override val more = task::askMore

    override fun opened() = task.opened()

    override fun items(state: JSONObject) = task.items()
}
