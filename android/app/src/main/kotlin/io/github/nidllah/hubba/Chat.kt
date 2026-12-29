package io.github.nidllah.hubba

import android.annotation.SuppressLint
import android.os.SystemClock
import android.text.InputFilter
import android.text.TextUtils
import android.view.Gravity
import android.view.View
import android.view.inputmethod.EditorInfo
import android.widget.FrameLayout
import android.widget.LinearLayout
import android.widget.ScrollView
import android.widget.TextView
import org.json.JSONObject
import kotlin.math.exp

/**
 * The chat with the assistant on one of the person's computers. All of it is kept by hubba's
 * own code (`crates/hubba-core/src/chat/phone.rs`, where the texts are described), also while
 * the app builds its screen again. Only for the main thread.
 */
object Chat {
    var state = JSONObject()
        private set

    /** What is in the field, and not sent yet. */
    var draft = ""

    /** When the model began to wake up, for the bar. */
    var waking = 0L
        private set

    /** The open chat, if there is one. */
    val talk: JSONObject? get() = state.optJSONObject("talk")

    /** A computer lets this phone use its assistant: the round button is there. */
    val offered get() = talk != null || state.words("host") != null

    fun read() {
        val before = talk?.getString("mood")
        state = JSONObject(Native.chat())
        if (talk?.getString("mood") == "waking" && before != "waking") waking = SystemClock.uptimeMillis()
    }

    /** What the person did ([Act] in the Rust code). [wrong] gets why it couldn't be done. */
    fun act(what: String, wrong: (String) -> Unit = {}, more: JSONObject.() -> Unit = {}) {
        val no = Native.askChat(JSONObject().put("t", what).apply(more).toString())
        read()
        HubbaService.tell()
        no?.let(wrong)
    }
}

/** The chat on the screen, over the whole page. */
class ChatPanel(private val ui: Ui, private val doing: Doing, private val layer: FrameLayout) {
    private val title = ui.text("Assistant", ui.look.size.title, letters = ui.look.heading)
    private val mood = ui.text("", ui.look.size.caption)
    private val how = ui.button("How it writes", Ui.Tone.QUIET) { Chat.act("how_it_writes") }
    private val list = ui.list()
    private val items = Items(list)
    private val scroll = ScrollView(ui.context).apply {
        isFillViewport = true
        isVerticalScrollBarEnabled = false
        addView(list)
    }
    private val field = ui.field("Ask or tell hubba…") { send() }
    private val sender = ui.iconButton(Icon.UP, "Send") { send() }
    private val panel: View

    /** How [sender] is drawn. */
    private var canSend: Boolean? = null

    /** The sentence was on it the last time. */
    private var picking = false

    /** How high everything in it was the last time: more is shown by going down to it. */
    private var high = 0

    val isOpen get() = panel.parent != null

    init {
        with(ui) {
            val head = row(
                icon(Icon.CHAT, 22, color.accent).pad(8, 0),
                column(title, mood).stretch().margins(start = 4),
                how,
                iconButton(Icon.CLOSE, "Close the assistant") { close() },
            ).pad(8, 6).wide()
            // Heard when it is done, not at every word.
            title.maxLines = 1
            title.ellipsize = TextUtils.TruncateAt.END
            mood.accessibilityLiveRegion = View.ACCESSIBILITY_LIVE_REGION_POLITE
            field.imeOptions = EditorInfo.IME_ACTION_SEND
            field.changes {
                Chat.draft = it
                drawSend()
            }
            panel = column(
                head,
                scroll,
                row(field.stretch(), sender.margins(start = 8)).lineAbove().pad(12, 10).wide(),
            ).apply { isClickable = true }
            scroll.layoutParams = LinearLayout.LayoutParams(FILL, 0, 1f)
            scroll.lineAbove()
            list.addOnLayoutChangeListener { _, _, top, _, bottom, _, _, _, _ -> grown(bottom - top) }
            scroll.addOnLayoutChangeListener { _, _, top, _, bottom, _, wasTop, _, wasBottom ->
                // The keyboard came: what was said last stays in sight.
                if (bottom - top < wasBottom - wasTop && !picking) toEnd()
            }
        }
    }

    // --- Open and closed -----------------------------------------------------------------

    /** Shows the chat as it is now, or nothing if there is none. */
    fun draw() {
        val talk = Chat.talk ?: return gone()
        if (!isOpen) {
            field.setText(Chat.draft)
            layer.setBackgroundColor(ui.color.page)
            layer.addView(panel, FrameLayout.LayoutParams(FILL, FILL))
            layer.alpha = 0f
            panel.translationY = ui.dp(60).toFloat()
            layer.animate().alpha(1f).setDuration(160).start()
            panel.animate().translationY(0f).setDuration(200).start()
        }
        head(talk)
        val now = talk.optJSONObject("picking")
        list.gravity = if (now == null) Gravity.BOTTOM else Gravity.TOP
        items.show(said(talk) + (now?.let(::sentence) ?: (choices(talk) + below(talk))))
        if (now != null && !picking) {
            // From its first word.
            list.post { list.findViewWithTag<View>(SENTENCE)?.let { scroll.scrollTo(0, it.top - ui.dp(8)) } }
        }
        picking = now != null
    }

    private fun close() {
        Chat.draft = ""
        // (The model leaves the graphics card.)
        Chat.act("close")
    }

    private fun gone() {
        if (!isOpen) return
        layer.hideKeyboard()
        layer.animate().cancel()
        layer.removeView(panel)
        layer.background = null
        items.show(emptyList())
        picking = false
        high = 0
    }

    /** Returns whether there was something to go back from. */
    fun back(): Boolean {
        if (!isOpen) return false
        val first = Chat.talk?.optJSONObject("picking")?.getBoolean("first")
        if (first == false) Chat.act("how_it_writes") else close()
        return true
    }

    private fun toEnd() = scroll.post { scroll.scrollTo(0, list.height) }

    private fun grown(now: Int) {
        if (now > high && !picking) toEnd()
        high = now
    }

    // --- Around what is said ---------------------------------------------------------------

    private fun head(talk: JSONObject) {
        val c = ui.color
        val (word, ink) = when (talk.getString("mood")) {
            "waking" -> "Waking up…" to c.muted
            "asleep" -> "Asleep" to c.muted
            "ready" -> "Ready" to c.good
            "thinking" -> "Thinking…" to c.muted
            "asking" -> "Waiting for you" to c.warning
            "off" -> "Off" to c.warning
            else -> "Offline" to c.warning
        }
        // Always: what the person writes goes there.
        val name = "Assistant · ${talk.getString("host")}"
        if (title.text.toString() != name) title.text = name
        if (mood.text.toString() != word) mood.text = word
        mood.setTextColor(ink)
        how.visibility = if (talk.getBoolean("can_pick")) View.VISIBLE else View.GONE
        field.isEnabled = talk.getString("mood") !in listOf("asleep", "asking", "off", "away")
        field.filters = arrayOf(InputFilter.LengthFilter(talk.getInt("longest")))
        drawSend()
    }

    private fun drawSend() {
        val can = Chat.talk?.getBoolean("can_send") == true && field.text.isNotBlank()
        if (canSend == can) return
        canSend = can
        with(ui) {
            sender.setImageDrawable(IconPicture(Icon.UP, dp(22), if (can) color.onAccent else color.muted))
            sender.press(box(if (can) color.accent else color.button, look.corner.button), look.corner.button) { send() }
        }
        sender.isEnabled = can
    }

    private fun send() {
        val text = field.text.toString()
        if (text.isBlank() || Chat.talk?.getBoolean("can_send") != true) return
        field.setText("")
        say(text)
    }

    private fun say(text: String) = Chat.act("say") { put("text", text) }

    // --- What was said ---------------------------------------------------------------------

    private fun said(talk: JSONObject): List<Item> {
        val canUndo = talk.getBoolean("can_undo")
        return talk.list("said").mapIndexed { i, it ->
            val undo = canUndo && it.optBoolean("can_undo")
            Item("said $i", it.toString() + undo) { with(ui) { one(i, it, undo).margins(bottom = 12) } }
        }
    }

    private fun one(number: Int, it: JSONObject, canUndo: Boolean): View = with(ui) {
        when (it.getString("by")) {
            "person" -> text(it.getString("text"), color = color.onChosen).apply {
                background = box(color.chosen)
                maxWidth = dp(290)
                setTextIsSelectable(true)
                pad(13, 9)
                layoutParams = LinearLayout.LayoutParams(WRAP, WRAP).apply { gravity = Gravity.END }
            }

            "assistant" -> column(*it.list("lines").map(::line).toTypedArray()).wide()

            "change" -> change(it, canUndo)

            "question" -> question(number, it)

            else -> text(it.getString("text"), color = color.warning)
        }
    }

    /** A line of an answer. What wraps in a list starts below the words, not below the dot. */
    private fun line(it: JSONObject): View = with(ui) {
        val words = StringBuilder()
        val links = mutableListOf<JSONObject>()
        for (part in it.list("parts")) {
            val from = words.length
            words.append(part.getString("text"))
            if (part.getBoolean("task")) {
                links += JSONObject().put("from", from).put("to", words.length).put("key", part.getString("text"))
            }
        }
        val written = Linked(this) { open(it.getString("key")) }
        written.show(words.toString(), links)
        if (links.isNotEmpty()) written.setOnClickListener { written.openPressed() }
        val mark = it.words("mark") ?: return@with written.margins(bottom = 4)
        val dot = text(mark, color = color.muted)
        row(dot, written.stretch().margins(start = 8)).apply { gravity = Gravity.TOP }.wide().margins(bottom = 4)
    }

    private fun open(key: String) =
        Boards.ask("find", more = { put("key", key) }, wrong = { doing.say("$key isn't on this phone") }) { uid ->
            uid?.let { doing.openTask(key, it) }
        }

    /** A card for something it changed: what, and Undo. */
    private fun change(it: JSONObject, canUndo: Boolean): View = with(ui) {
        val undone = it.getBoolean("undone")
        val what = it.getString("what").let { if (undone) "Taken back: $it" else it }
        val about = it.words("about")?.let { text(it, letters = look.bold).margins(top = 2) }
        val words = column(
            text(what, size.small, if (undone) color.muted else color.good),
            *listOfNotNull(about).toTypedArray(),
        ).stretch()
        val undo = button("Undo", Ui.Tone.PLAIN) { Chat.act("undo") { put("change", it.getInt("number")) } }
            .takeIf { canUndo }
        val card = row(words, *listOfNotNull(undo).toTypedArray(), gap = 10).pad(14, 10).wide()
        val task = it.words("task").takeIf { !undone }
        if (task == null) {
            card.background = box(color.card, line = color.line)
        } else {
            card.press(box(color.card, line = color.line)) { open(task) }
        }
        card
    }

    /** A question of its own, with two answers until one is given. */
    private fun question(number: Int, it: JSONObject): View = with(ui) {
        fun answer(yes: Boolean) = Chat.act("answer") { put("question", number).put("yes", yes) }
        val (yes, no) = it.getString("yes") to it.getString("no")
        val tone = if (it.getBoolean("danger")) Ui.Tone.DANGER else Ui.Tone.MAIN
        val about = it.getString("about")
        column(
            heading(it.getString("title"), size.title),
            card(text(about)).margins(top = 8),
            if (it.isNull("answer")) {
                row(
                    button(yes, tone, guarded = true) { answer(true) }.stretch(),
                    button(no, guarded = true) { answer(false) }.stretch(),
                    gap = 8,
                ).wide().margins(top = 10)
            } else {
                muted("You said: ${if (it.getBoolean("answer")) yes else no}").margins(top = 8)
            },
        ).wide()
    }

    // --- After it ----------------------------------------------------------------------------

    /** Answers to its question, to press instead of writing. */
    private fun choices(talk: JSONObject): List<Item> {
        val all = talk.list("choices")
        if (all.isEmpty()) return emptyList()
        return listOf(
            Item("choices", all.toString()) {
                with(ui) {
                    val buttons = all.map { c ->
                        button(c.getString("label")) { say(c.getString("say")) }.apply {
                            maxLines = 2
                            ellipsize = TextUtils.TruncateAt.END
                        }
                    }
                    if (all.any { it.getString("label").length > 16 }) {
                        column(*buttons.map { it.wide().margins(bottom = 8) }.toTypedArray()).wide()
                    } else {
                        Flow(this, buttons).wide().margins(bottom = 8)
                    }
                }
            },
        )
    }

    /** How it is doing, when that needs more than a word. */
    private fun below(talk: JSONObject): List<Item> {
        val host = talk.getString("host")
        fun again() = with(ui) {
            button("Try again") { Chat.act("open", doing::say) }.wide().margins(top = 12, bottom = 8)
        }
        val item = when (talk.getString("mood")) {
            "waking" -> Item("waking", host) {
                with(ui) { column(text("Loading the model on $host."), Waking(this).margins(top = 12)).pad(0, 8).wide() }
            }

            "asleep" -> Item("asleep") {
                with(ui) {
                    column(
                        heading("The graphics card is busy", size.title),
                        muted("Something on $host is using most of it, maybe a game. Start the assistant anyway?")
                            .margins(top = 4, bottom = 12),
                        row(
                            button("Start anyway", Ui.Tone.MAIN) { Chat.act("start_anyway") }.stretch(),
                            button("Not now") { close() }.stretch(),
                            gap = 8,
                        ).wide(),
                    ).pad(0, 8).wide()
                }
            }

            "away" -> Item("away", host) {
                with(ui) {
                    column(
                        heading("Can't reach $host", size.title),
                        muted("The assistant runs there. Turn it on, start hubba on it, and try again.").margins(top = 4),
                        again(),
                    ).wide()
                }
            }

            "off" -> Item("off") { again() }

            else -> Item("hello") {
                with(ui) {
                    muted("Ask about your tasks, or say what to add or change. Write in the language you like.", size.body)
                        .pad(0, 8)
                }
            }.takeIf { talk.list("said").isEmpty() && talk.getString("mood") == "ready" }
        }
        return listOfNotNull(item)
    }

    // --- How it writes -------------------------------------------------------------------------

    /** The sentence with gaps to fill in. */
    private fun sentence(it: JSONObject): List<Item> {
        val first = it.getBoolean("first")
        val gaps = it.list("gaps")
        val own = it.getString("own")
        val example = it.getString("example")
        return with(ui) {
            listOf(
                Item(SENTENCE, gaps.toString()) {
                    column(
                        heading(if (first) "How should I write to you?" else "How I write to you", size.title),
                        Flow(this, words(gaps), between = 5, lines = 4).wide().margins(top = 10),
                    ).wide().apply { tag = SENTENCE }
                },
                // (Never built again while it is written in.)
                Item("own") {
                    val write = field("For example: call me captain") { layer.hideKeyboard() }
                    write.setText(own)
                    write.filters = arrayOf(InputFilter.LengthFilter(it.getInt("longest")))
                    write.changes { now -> Chat.act("own") { put("text", now) } }
                    column(muted("One thing in your own words").margins(top = 14, bottom = 6), write).wide()
                },
                Item("save", first) {
                    val save = button("Save", Ui.Tone.MAIN) {
                        layer.hideKeyboard()
                        Chat.act("save")
                    }
                    save.layoutParams = LinearLayout.LayoutParams(WRAP, WRAP)
                    val note = muted("You can change it here at any time.").stretch().takeIf { first }
                    row(save, *listOfNotNull(note).toTypedArray(), gap = 12).wide().margins(top = 14, bottom = 14)
                },
                Item("example", example + own) {
                    val more = muted("+ ${own.trim()}").margins(top = 6).takeIf { own.isNotBlank() }
                    card(
                        muted("So it could sound").margins(bottom = 4),
                        text(example),
                        *listOfNotNull(more).toTypedArray(),
                    ).margins(bottom = 12)
                },
            )
        }
    }

    /** Word by word, so that a line can end anywhere. */
    private fun words(gaps: List<JSONObject>): List<View> = with(ui) {
        fun word(what: String) = text(what).apply {
            minHeight = dp(44)
            gravity = Gravity.CENTER_VERTICAL
        }
        gaps.flatMapIndexed { i, gap ->
            // The comma or full stop after a gap never begins a line.
            val next = gaps.getOrNull(i + 1)?.getString("before") ?: "."
            val after = next.take(1).takeIf { it == "," || it == "." }
            val before = gap.getString("before").trimStart(',').split(" ").filter { it.isNotEmpty() }
            before.map(::word) + row(pick(i, gap), *listOfNotNull(after?.let(::word)).toTypedArray())
        }
    }

    private fun pick(number: Int, gap: JSONObject): View = with(ui) {
        val words = gap.getJSONArray("words").let { listOf(it.getString(0), it.getString(1)) }
        val now = if (gap.getBoolean("pick")) 1 else 0
        row(
            text(words[now], color = color.accent, letters = look.bold),
            icon(Icon.OPENS, 16, color.accent),
            gap = 2,
        ).apply {
            minimumHeight = dp(44)
            contentDescription = "${gap.getString("name")}: ${words[now]}"
            press(box(color.button, look.corner.button, color.line), look.corner.button) { choose(number, gap, words, now) }
        }.pad(10, 0)
    }

    private fun choose(number: Int, gap: JSONObject, words: List<String>, now: Int) = doing.ask(
        cancel = doing::closeQuestion,
        listOf(
            Item("gap $number") {
                with(ui) {
                    column(
                        heading(gap.getString("name")).margins(bottom = 8),
                        *words.mapIndexed { i, word ->
                            choice(word, chosen = i == now) {
                                doing.closeQuestion()
                                Chat.act("pick") { put("gap", number).put("word", i == 1) }
                            }
                        }.toTypedArray(),
                    ).wide()
                }
            },
        ),
    )

    private companion object {
        const val SENTENCE = "sentence"
    }
}

/** Slower and slower, so it never says that the model is there before it is. */
@SuppressLint("ViewConstructor")
private class Waking(ui: Ui) : FrameLayout(ui.context) {
    private val bar = ui.bar()
    private val move = object : Runnable {
        override fun run() {
            val passed = (SystemClock.uptimeMillis() - Chat.waking) / 1_000f
            bar.part = 1 - exp(-2 * passed / WAKES_IN)
            if (isAttachedToWindow) postDelayed(this, 50)
        }
    }

    init {
        addView(bar, LayoutParams(FILL, WRAP))
    }

    override fun onAttachedToWindow() {
        super.onAttachedToWindow()
        move.run()
    }

    override fun onDetachedFromWindow() {
        removeCallbacks(move)
        super.onDetachedFromWindow()
    }

    private companion object {
        /** How long the model normally takes, in seconds. */
        const val WAKES_IN = 5f
    }
}
