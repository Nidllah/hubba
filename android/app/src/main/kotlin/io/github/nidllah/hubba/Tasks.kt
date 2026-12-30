package io.github.nidllah.hubba

import android.content.Context
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.graphics.Paint
import android.graphics.Rect
import android.graphics.drawable.ColorDrawable
import android.graphics.drawable.LayerDrawable
import android.text.SpannableStringBuilder
import android.text.TextUtils
import android.text.style.ForegroundColorSpan
import android.view.Gravity
import android.view.View
import android.view.animation.DecelerateInterpolator
import android.widget.EditText
import android.widget.FrameLayout
import android.widget.ImageView
import android.widget.LinearLayout
import android.widget.ScrollView
import android.widget.TextView
import org.json.JSONObject
import kotlin.concurrent.thread
import kotlin.math.abs
import kotlin.math.sign

/** The columns, as hubba calls them and as they are written. */
private val COLUMNS = listOf("todo" to "To do", "in_progress" to "In progress", "done" to "Done")
private val PRIORITIES = listOf("high" to "High", "medium" to "Medium", "low" to "Low")

private fun Ui.priority(name: String) = PRIORITIES.first { it.first == name }.second to color.high.takeIf { name == "high" }

private fun JSONObject.board(): String? = words("board")

/** "3 of 5" steps. */
private fun JSONObject.steps(): String? = optJSONArray("steps_done")?.let { "${it.getInt(0)} of ${it.getInt(1)}" }

/** "Answered", under an AI's question on task [uid]. */
private fun Ui.answered(uid: String, doing: Doing): View {
    fun tell(on: Boolean, done: (String?) -> Unit) = Boards.ask("answered", uid, { put("on", on) }, doing::say, done)
    return text("✓ Answered", size.small, letters = look.name).apply {
        contentDescription = "Answered"
        layoutParams = LinearLayout.LayoutParams(WRAP, WRAP)
        gravity = Gravity.CENTER
        minHeight = dp(44)
        val fill = color.warning and 0xffffff or 0x1a000000
        press(box(fill, look.corner.button, color.warning), look.corner.button) {
            tell(true) { doing.undo("Marked as answered") { tell(false) {} } }
        }
    }.pad(16, 8)
}

private fun picture(icon: Icon, ui: Ui, title: String, text: String, vararg more: View) = with(ui) {
    column(icon(icon, 44, color.muted), heading(title).margins(top = 18), text(text, color = color.muted).margins(top = 8), *more)
        .apply {
            gravity = Gravity.CENTER_HORIZONTAL
            for (i in 1..2) (getChildAt(i) as TextView).gravity = Gravity.CENTER
            pad(20, 70)
        }.wide()
}

/** The second tab: one board at a time, one column at a time. */
class TasksPage(ui: Ui, doing: Doing) : Page(ui, doing) {
    /** The column the person chose. Before that: where the work is. */
    private var column: String? = null
    private var most = MOST
    private var since = 0L

    /** Holds the columns' names, above the cards. */
    private var bar: FrameLayout? = null
    private var names = emptyList<String>()
    private var shown = 0

    /** What was written in the field for a new task, if it was left without adding it. */
    private var new = ""

    override fun opened() {
        since = System.currentTimeMillis()
    }

    override val plus get() = if (Boards.state?.board() != null) "New task" to ::askNew else null

    override fun items(state: JSONObject): List<Item> {
        val boards = Boards.state ?: return emptyList()
        val board = boards.board() ?: return none(state)
        val columns = boards.getJSONObject("columns")
        val counts = COLUMNS.map { (id, _) -> columns.getJSONArray(id).length() }
        val now = column ?: if (counts[1] > 0) "in_progress" else "todo"
        shown = COLUMNS.indexOfFirst { it.first == now }
        names = COLUMNS.mapIndexed { i, (id, name) -> if (id == "done" || counts[i] == 0) name else "$name ${counts[i]}" }
        val cards = columns.list(now)
        return listOfNotNull(
            Item("board", board) { name(board) },
            unsaved(boards),
            Item("columns", listOf(names, now)) {
                FrameLayout(ui.context).also {
                    bar = it
                    drawBar(null)
                    with(ui) { it.wide().margins(bottom = 12) }
                }
            },
            away(),
            Item("hint") {
                with(ui) {
                    muted("Swipe to change column. Hold a task and throw it to the side to move it.", size.caption)
                        .pad(4, 0).margins(bottom = 12)
                }
            }.takeIf { cards.isNotEmpty() && !Thrown.known(ui.context).contains("known") },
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
            Item("room", Chat.offered) { ui.space(if (Chat.offered) 148 else 76) },
        )
    }

    // --- Between the columns -------------------------------------------------------------

    /** [held]: a card is, and would go this way now. Then it shows where cards can go. */
    private fun drawBar(held: Int?) {
        val bar = bar ?: return
        bar.removeAllViews()
        with(ui) {
            if (held == null) {
                bar.addView(choices(names, shown) { change(it - shown) })
                return
            }
            val places = names.mapIndexed { i, name ->
                val by = i - shown
                val lit = by != 0 && by == held
                val (fill, ink) = when {
                    lit -> tone(i) to color.onAccent
                    abs(by) == 1 -> color.chosen to color.onChosen
                    else -> null to color.muted
                }
                val says = when {
                    lit -> "$name ✓"
                    by == -1 -> "← $name"
                    by == 1 -> "$name →"
                    else -> name
                }
                text(says, size.small, ink, look.name).apply {
                    gravity = Gravity.CENTER
                    minHeight = dp(44)
                    background = fill?.let { box(it, look.corner.button) }
                }.stretch()
            }
            bar.addView(row(*places.toTypedArray()).apply { background = box(color.choices, look.corner.button) }.pad(4).wide())
        }
    }

    private fun tone(column: Int) = if (COLUMNS[column].first == "done") ui.color.good else ui.color.accent

    /** To another column: its cards come from the side they are on. */
    private fun change(by: Int) {
        if (by == 0) return
        column = COLUMNS[shown + by].first
        most = MOST
        doing.redraw()
        val bar = bar ?: return
        // The names stay to be seen, however far down the other column was.
        (bar.parent?.parent as? ScrollView)?.let { if (it.scrollY > bar.top) it.scrollTo(0, bar.top) }
        for (v in bar.below()) {
            v.animate().cancel()
            v.translationX = bar.width * sign(by.toFloat())
            v.animate().translationX(0f).setDuration(170).setInterpolator(DecelerateInterpolator()).start()
        }
    }

    override val sideways get() = beside.takeIf { Boards.state?.board() != null }

    private val beside = object : Sideways {
        override fun has(by: Int) = shown + by in COLUMNS.indices

        override fun moved(dx: Float) {
            for (v in bar?.below().orEmpty()) {
                v.animate().cancel()
                v.translationX = dx
            }
        }

        override fun go(by: Int) {
            if (by != 0) return change(by)
            for (v in bar?.below().orEmpty()) v.animate().translationX(0f).setDuration(170).start()
        }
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
    private fun away(): Item? {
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
            HubbaService.noWifi -> "Not on wifi."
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
        trouble()?.let { return listOf(it) }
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

    // --- A card --------------------------------------------------------------------------

    private fun card(t: JSONObject, column: String): Item {
        val uid = t.getString("uid")
        return Item("card $uid", t.toString() + column + CardNotes.on(ui.context)) {
            val at = COLUMNS.indexOfFirst { it.first == column }
            val to = listOf(-1, 1).filter { at + it in COLUMNS.indices }.associateWith {
                val name = COLUMNS[at + it].second
                Thrown.To(name, "Move to $name", tone(at + it))
            }
            Thrown(ui, face(t, column == "done"), to, throwing(t, at))
        }
    }

    /** The same as on a computer: number and priority, title, the latest note, tags. (Also in the picture of a theme.) */
    fun face(t: JSONObject, done: Boolean): View = with(ui) {
        val facts = SpannableStringBuilder(t.getString("key"))
        fun fact(what: String, tone: Int? = null) {
            facts.append(" · ")
            if (tone == null) facts.append(what) else facts.append(what, ForegroundColorSpan(tone), 0)
        }
        t.steps()?.let { fact("$it steps") }
        if (!t.isNull("days")) fact("${t.getInt("days")} days", color.warning.takeIf { t.getBoolean("long") })
        if (t.getBoolean("conflict")) fact("Two versions", color.warning)
        val (priority, tone) = priority(t.getString("priority"))
        val title = text(t.getString("title"), color = if (done) color.muted else color.text, letters = look.bold).apply {
            maxLines = 4
            ellipsize = TextUtils.TruncateAt.END
            if (done) paintFlags = paintFlags or Paint.STRIKE_THRU_TEXT_FLAG
        }
        val inside = listOfNotNull(
            row(
                muted("", size.caption).apply { text = facts }.stretch(),
                text(priority, size.caption, tone?.takeIf { !done } ?: color.muted),
                gap = 10,
            ).wide(),
            title.margins(top = 4),
            t.words("news")?.takeIf { CardNotes.on(context) }?.let {
                muted(it).apply {
                    maxLines = 2
                    ellipsize = TextUtils.TruncateAt.END
                }.margins(top = 4)
            },
            t.list("tags").takeIf { it.isNotEmpty() }?.let { tags ->
                Flow(this, tags.map { chip(it) }).apply { if (done) alpha = 0.6f }.wide().margins(top = 9)
            },
            t.optJSONObject("waiting")?.let {
                text("${it.getString("who")} asks: ${it.getString("question")}", size.small, color.warning)
                    .apply { maxLines = 3 }.margins(top = 8)
            },
            t.optJSONObject("waiting")?.let { answered(t.getString("uid"), doing).margins(top = 9) },
        )
        val box = box(color.card, line = color.line)
        // (Follows the round corners.)
        val edged = if (t.isNull("edge")) box else LayerDrawable(arrayOf(box, ColorDrawable(t.getInt("edge")))).apply {
            setLayerWidth(1, dp(4))
            setLayerGravity(1, Gravity.LEFT or Gravity.FILL_VERTICAL)
        }
        column(*inside.toTypedArray()).pad(16, 13).press(edged) { doing.openTask(t.getString("key"), t.getString("uid")) }.apply {
            clipToOutline = true
            elevation = dp(3).toFloat()
        }
    }

    private fun Ui.chip(t: JSONObject) = text(t.getString("name"), size.caption, t.getInt("text"), look.name).apply {
        background = box(t.getInt("fill"), 7, t.getInt("line"))
        maxLines = 1
    }.pad(9, 3)

    private fun throwing(t: JSONObject, at: Int) = object : Thrown.Doing {
        override fun held(card: View, by: Int?) {
            drawBar(by)
            for (v in bar?.below().orEmpty()) {
                if (v !== card) v.animate().alpha(if (by == null) 1f else 0.35f).setDuration(120).start()
            }
        }

        override fun thrown(card: Thrown, by: Int) = move(t, at, at + by) { card.back() }
    }

    private fun move(t: JSONObject, from: Int, to: Int, failed: () -> Unit) {
        val uid = t.getString("uid")
        val (id, name) = COLUMNS[to]
        Thrown.known(ui.context).edit().putBoolean("known", true).apply()
        fun wrong(why: String) {
            doing.say(why)
            failed()
        }
        Boards.ask("move", uid, { put("to", id) }, ::wrong) {
            doing.undo("${t.getString("key")} is ${if (id == "todo") "in To do" else name.lowercase()}") {
                Boards.ask("move", uid, { put("to", COLUMNS[from].first) }, doing::say)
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

/** Whether a card shows the first sentence of its task's latest note. */
object CardNotes {
    private fun kept(context: Context) = context.getSharedPreferences("tasks", Context.MODE_PRIVATE)

    fun on(context: Context) = kept(context).getBoolean("card notes", true)

    fun set(context: Context, on: Boolean) = kept(context).edit().putBoolean("card notes", on).apply()
}

/** What an open task shows, from its title to its notes. */
class OpenTask(
    private val ui: Ui,
    private val doing: Doing,
    private val called: String,
    val uid: String,
) {
    /** hubba has looked for it. */
    private var looked = false

    private val task: JSONObject? get() = Boards.state?.optJSONObject("task")?.takeIf { it.getString("uid") == uid }

    val key: String get() = task?.getString("key") ?: called

    fun opened() = Boards.ask("open", uid, wrong = doing::say) {
        looked = true
        doing.redraw()
    }

    private fun ask(what: String, more: JSONObject.() -> Unit = {}) = Boards.ask(what, uid, more, doing::say)

    /** Puts it away, with a way back. */
    private fun away(what: String, said: String, back: () -> Unit, more: JSONObject.() -> Unit = {}) {
        val key = key
        Boards.ask(what, uid, more, doing::say) { doing.undo("$key $said", back) }
        doing.closeTask()
    }

    /** (Named after the task: nothing on it may be used for the next one that opens.) */
    fun items(): List<Item> = parts().map { Item("$uid ${it.key}", it.looks, it.update, it.build) }

    private fun parts(): List<Item> {
        val t = task ?: return listOfNotNull(
            Item("gone") { with(ui) { muted("This task isn't there any more.").pad(4, 20) } }.takeIf { looked },
        )
        return listOfNotNull(title(t), status(t), facts(t), waiting(t), conflict(t), description(t)) +
            t.list("pictures").map(::picture) + steps(t) + notes(t)
    }

    private fun link(l: JSONObject) {
        l.words("url")?.let { return doing.openLink(it) }
        l.words("task")?.let { doing.openTask("", it) }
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

    private fun notice(key: String, title: String, text: String, more: (Ui.() -> View)? = null) = Item(key, text) {
        with(ui) {
            val inside = listOfNotNull(
                text(title, letters = look.bold, color = color.warning),
                text(text).margins(top = 3),
                more?.invoke(this)?.margins(top = 10),
            )
            card(*inside.toTypedArray()).margins(bottom = 12)
        }
    }

    private fun waiting(t: JSONObject): Item? = t.optJSONObject("waiting")?.let {
        notice("waiting", "${it.getString("who")} waits for you", it.getString("question")) { answered(uid, doing) }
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

    /** The tab with what an AI needs to know is the one that shows. */
    private var forAi = false

    private fun notes(t: JSONObject): List<Item> {
        val (notes, aiNotes) = t.list("notes") to t.list("ai_notes")
        fun counted(what: String, n: Int) = if (n == 0) what else "$what ($n)"
        val names = listOf(counted("Notes", notes.size), counted("AI notes", aiNotes.size))
        val tabs = Item("notes", names to forAi) {
            with(ui) {
                row(
                    choices(names, if (forAi) 1 else 0, firstIsStandard = true) {
                        forAi = it == 1
                        doing.redraw()
                    }.stretch(),
                    iconButton(Icon.HELP, "What are AI notes?") { explainNotes(t) },
                    gap = 4,
                ).wide().margins(top = 8, bottom = 10)
            }
        }
        if (forAi) {
            val none = Item("no ai notes") {
                with(ui) { muted("Nothing here yet. Your AI writes here what it needs to carry on.").pad(4, 8) }
            }
            return listOf(tabs) + aiNotes.mapIndexed { i, n -> note("ai note $i", n) }.ifEmpty { listOf(none) }
        }
        val asked = !t.isNull("waiting")
        // On top, right above the newest note, as on the computer.
        val write = Item(
            "write note",
            update = { it.findViewWithTag<EditText>("note").hint = if (asked) "Write your answer…" else "Write a note…" },
        ) { writeNote(t.words("draft").orEmpty()) }
        return listOf(tabs, write) + notes.mapIndexed { i, n -> note("note $i", n) }
    }

    /** One of either kind: those for an AI have a title. */
    private fun note(key: String, n: JSONObject) = Item(key, n.toString()) {
        with(ui) {
            val mine = n.getString("author") == "me"
            val tone = if (mine) color.noteMine else color.noteAi
            val words = Linked(this, ::link)
            words.show(n.getString("text"), n.list("links"))
            if (n.list("links").isNotEmpty()) words.setOnClickListener { words.openPressed() }
            val by = row(
                text(if (mine) "You" else n.getString("author"), size.caption, tone, look.name),
                muted(" · ${time(n.getLong("at") * 1000)}", size.caption),
            ).margins(bottom = 3)
            val title = n.words("title")?.let { text(it, size.body, letters = look.bold).margins(bottom = 2) }
            card(*listOfNotNull(title, by, words).toTypedArray()).margins(bottom = 9).apply { edge(tone) }
        }
    }

    private fun explainNotes(t: JSONObject) {
        val texts = t.getJSONArray("help")
        doing.ask(
            cancel = doing::closeQuestion,
            listOf("Notes", "AI notes").mapIndexed { i, name ->
                Item(name) {
                    with(ui) { column(heading(name), text(texts.getString(i)).margins(top = 4)).wide().margins(bottom = 16) }
                }
            } + Item("ok") { with(ui) { button("OK", does = doing::closeQuestion).wide() } },
        )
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
        column(field, add).wide().margins(bottom = 14)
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
