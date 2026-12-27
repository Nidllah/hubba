package io.github.nidllah.hubba

import android.animation.ValueAnimator
import android.text.InputType
import android.view.Gravity
import android.view.View
import android.view.inputmethod.EditorInfo
import android.widget.EditText
import android.widget.ImageView
import android.widget.LinearLayout
import android.widget.TextView
import org.json.JSONObject
import java.io.File
import kotlin.math.roundToInt

/** What the person can do on a page that needs the phone: pick files, open another app… */
interface Doing {
    fun show(page: Page)
    /** On top of the page. [called]: what it says until hubba has looked for it. */
    fun openTask(called: String, uid: String)
    fun closeTask()
    fun pickPictures(to: Device)
    fun takePicture(to: Device)
    fun pickFiles(to: Device)
    fun sendClipboard(to: Device)
    fun open(file: History.Entry)
    fun openLink(address: String)
    /** Whatever the update button does now. */
    fun update()
    /** A question on top of the page. [cancel]: see [Sheet.show]. */
    fun ask(cancel: () -> Unit, content: List<Item>)
    fun closeQuestion()
    fun say(text: String)
    /** Says what was done, with a button to take it back. */
    fun undo(text: String, does: () -> Unit)
    /** Draw again in a moment, though nothing happened. */
    fun soon(inMs: Long)
    fun redraw()
}

/** [title]: over a page that is opened from another one. None: a tab. */
abstract class Page(protected val ui: Ui, protected val doing: Doing, val title: String? = null) {
    /** What is on it now. */
    abstract fun items(state: JSONObject): List<Item>

    open fun opened() {}
    open fun left() {}

    /** What the round + button makes, and that it can now. */
    open val plus: Pair<String, () -> Unit>? = null

    /** What a swipe to the side goes to. None: it does nothing. */
    open val sideways: Sideways? = null

    /** How far down the person was, for when they come back. */
    var scrolled = 0

    protected fun ask(what: String, more: JSONObject.() -> Unit = {}) =
        HubbaService.ask(JSONObject().put("t", what).apply(more))

    /** Says what is missing before anything can work, or null. */
    protected fun trouble(): Item? {
        val problem = HubbaService.problem
        return when {
            problem != null -> notice("problem", Icon.CLOSE, "hubba can't start", problem)

            HubbaService.off -> Item("off") {
                with(ui) {
                    card(
                        heading("hubba is turned off", size.title),
                        muted("Nothing can be sent or received.").margins(top = 4, bottom = 14),
                        button("Turn on", Ui.Tone.MAIN) { HubbaService.turnOn(context) }.wide(),
                    )
                }
            }

            HubbaService.noWifi -> notice(
                "no wifi", Icon.WIFI, "Not on wifi", "Connect the phone to the same wifi as your computer.",
            )

            else -> null
        }
    }

    private fun notice(key: String, icon: Icon, title: String, text: String) = Item(key, title + text) {
        with(ui) {
            card(
                row(
                    icon(icon, 28, color.muted),
                    column(heading(title, size.title), muted(text).margins(top = 2)).stretch(),
                    gap = 14,
                ).wide(),
            ).margins(bottom = 12)
        }
    }

    protected fun computer(d: Device) =
        ui.icon(if (Laptops.has(ui.context, d)) Icon.LAPTOP else Icon.COMPUTER, 28, ui.color.accent)

    /** "Looking…", with something that moves: nobody should have to guess whether it does. */
    protected fun looking(what: String) = with(ui) {
        val lens = icon(Icon.SEARCH, 20, color.accent)
        // (Some people turn all movement off.)
        if (ValueAnimator.areAnimatorsEnabled()) lens.animate().setDuration(600).withEndAction(object : Runnable {
            var there = false
            override fun run() {
                there = !there
                if (lens.isAttachedToWindow) {
                    lens.animate().translationX(if (there) dp(5).toFloat() else 0f)
                        .setDuration(600).withEndAction(this).start()
                }
            }
        }).start()
        row(lens, muted(what).stretch(), gap = 14).pad(14, 12).wide()
    }
}

/** Which computers are laptops: they tell their battery, but only while connected. */
private object Laptops {
    fun has(context: android.content.Context, d: Device): Boolean {
        val kept = context.getSharedPreferences("laptops", android.content.Context.MODE_PRIVATE)
        val known = kept.getBoolean(d.id, false)
        val laptop = if (d.connected) d.battery != null || known else known
        if (laptop != known) kept.edit().putBoolean(d.id, laptop).apply()
        return laptop
    }
}

// ---------------------------------------------------------------------------------------

/** The first page: the computers, what can be sent to them, and what was. */
class DevicesPage(ui: Ui, doing: Doing) : Page(ui, doing) {
    /** The computer the buttons are for, if the person chose one. */
    private var chosen: String? = null
    private var lookingSince = 0L

    override fun opened() {
        lookingSince = System.currentTimeMillis()
    }

    override fun items(state: JSONObject): List<Item> {
        val trouble = trouble()
        val paired = HubbaService.devices().filter { it.paired }.sortedByDescending { it.connected }
        if (paired.isEmpty()) return listOfNotNull(trouble ?: welcome().takeIf { state.length() > 0 })
        val to = paired.firstOrNull { it.id == chosen && it.connected } ?: paired.first()
        return listOfNotNull(trouble) + paired.flatMap { d ->
            listOfNotNull(card(d), tiles(d).takeIf { d.id == to.id })
        } + listOfNotNull(search(paired).takeIf { trouble == null }) + latest(state)
    }

    private fun welcome() = Item("welcome") {
        with(ui) {
            column(
                ImageView(context).apply { setImageBitmap(look.icon) }.also {
                    it.layoutParams = LinearLayout.LayoutParams(dp(84), dp(84))
                },
                heading("Send things to your computer", size.page).margins(top = 26),
                text(
                    "Pictures, files and copied text go straight over your own wifi. " +
                        "Pair this phone with your computer once, and they find each other by themselves.",
                    color = color.muted,
                ).margins(top = 10, bottom = 26),
                button("Find my computer", Ui.Tone.MAIN) { doing.show(AddPage(ui, doing)) }.wide(),
            ).pad(4, 40)
        }
    }

    private fun card(d: Device): Item {
        val how = when {
            !d.connected -> "Not here right now"
            d.battery != null -> "Connected · ${d.battery} %"
            else -> "Connected"
        }
        return Item("card ${d.id}", listOf(d.name, how, d.connected)) {
            with(ui) {
                row(
                    computer(d),
                    column(
                        text(d.name, size.title, letters = look.bold),
                        text(how, size.small, if (d.connected) color.good else color.muted),
                    ).stretch(),
                    gap = 14,
                ).pad(16, 14).press(box(color.card, line = color.line)) {
                    chosen = d.id
                    doing.redraw()
                }.wide().margins(bottom = 12)
            }
        }
    }

    private fun tiles(d: Device) = Item("tiles", listOf(d.id, d.name, d.connected)) {
        fun tile(icon: Icon, name: String, main: Boolean = false, does: (Device) -> Unit) = with(ui) {
            val ink = if (main) color.onAccent else color.text
            column(icon(icon, 26, ink), text(name, color = ink, letters = look.name).margins(top = 8)).apply {
                gravity = Gravity.CENTER
                contentDescription = "Send ${name.lowercase()} to ${d.name}"
                minimumHeight = dp(92)
                for (i in 0 until childCount) getChildAt(i).layoutParams.width = WRAP
                val fill = if (main) color.accent else color.button
                val pressed = if (main) ink and 0x33ffffff else color.pressed
                press(box(fill, line = fill.takeIf { main } ?: color.line), pressed = pressed) {
                    if (d.connected) does(d) else doing.say("${d.name} isn't here right now")
                }
            }
        }
        with(ui) {
            column(
                row(
                    tile(Icon.PICTURE, "Pictures", main = true, doing::pickPictures).stretch(),
                    tile(Icon.CAMERA, "Camera", does = doing::takePicture).stretch(),
                    gap = 12,
                ).wide(),
                row(
                    tile(Icon.FILE, "Files", does = doing::pickFiles).stretch(),
                    tile(Icon.CLIPBOARD, "Clipboard", does = doing::sendClipboard).stretch(),
                    gap = 12,
                ).wide().margins(top = 12),
            ).wide().margins(bottom = 14).apply { alpha = if (d.connected) 1f else 0.45f }
        }
    }

    /** No computer is here: say that hubba looks, and what may be wrong. */
    private fun search(paired: List<Device>): Item? {
        if (paired.any { it.connected }) return null
        val name = paired.singleOrNull()?.name ?: "your computers"
        val left = lookingSince + PATIENCE - System.currentTimeMillis()
        if (left > 0) {
            doing.soon(left)
            return Item("looking", name) { looking("Looking for $name…") }
        }
        return Item("not found", name) {
            with(ui) {
                column(
                    muted("Can't find $name. Is hubba open there, and on the same wifi as the phone?"),
                    button("Search again") {
                        lookingSince = System.currentTimeMillis()
                        HubbaService.searchNow()
                        doing.redraw()
                    }.wide().margins(top = 12),
                ).pad(4, 4).wide().margins(bottom = 14)
            }
        }
    }

    // --- Latest --------------------------------------------------------------------------

    private fun latest(state: JSONObject): List<Item> {
        val arriving = state.list("transfers")
            .filter { it.getBoolean("incoming") && it.getString("state") in History.UNFINISHED }
        val before = HubbaService.history(ui.context).entries.take(12)
        if (arriving.isEmpty() && before.isEmpty()) return emptyList()
        return listOf(Item("latest") { ui.label("Latest").margins(4, 6, bottom = 6) }) +
            arriving.map { arriving(it) } + before.map { entry(state, it) }
    }

    private fun <T> T.margins(start: Int, top: Int, bottom: Int): T where T : View =
        with(ui) { margins(start = start, top = top, bottom = bottom) }

    private fun arriving(t: JSONObject): Item {
        val from = "From ${t.getString("device_name")}"
        val part = History.part(t)
        return moving("in ${t.getLong("id")}", Icon.FROM, t.getString("name"), from, part) { cancel(t) }
    }

    private fun entry(state: JSONObject, e: History.Entry): Item {
        val way = if (e.incoming) "From ${e.deviceName}" else "To ${e.deviceName}"
        val icon = if (e.incoming) Icon.FROM else Icon.TO
        return when (e.how) {
            History.How.PREPARING -> moving(e.id, icon, e.what, "$way · getting ready", 0f, null)

            History.How.MOVING -> moving(e.id, icon, e.what, way, e.part) {
                state.list("transfers").filter { !it.getBoolean("incoming") && History.batch(it) == e.id }
                    .forEach(::cancel)
            }

            History.How.DONE -> {
                val then = if (e.place != null) "tap to open" else ui.time(e.at)
                Item(e.id, listOf(e.what, then)) {
                    val row = line(icon, e.what, "$way · $then", ui.color.muted)
                    if (e.place == null) row else with(ui) { row.press { doing.open(e) } }
                }
            }

            History.How.FAILED -> Item(e.id, e.why) {
                val why = e.why.ifEmpty { "it didn't get there" }
                line(icon, e.what, "$way · $why", ui.color.warning)
            }
        }
    }

    private fun cancel(t: JSONObject) = ask("cancel") {
        put("device", t.getString("device")).put("id", t.getLong("id")).put("incoming", t.getBoolean("incoming"))
    }

    private fun line(icon: Icon, what: String, about: String, tone: Int, vararg more: View) = with(ui) {
        val words = column(
            text(what).apply {
                maxLines = 1
                ellipsize = android.text.TextUtils.TruncateAt.MIDDLE
            },
            text(about, size.caption, tone),
        )
        row(icon(icon, 20, color.muted), words.stretch(), *more, gap = 12).apply {
            pad(4, 9)
            minimumHeight = dp(54)
        }.wide().lineAbove()
    }

    private fun moving(
        key: String, icon: Icon, what: String, about: String, part: Float, stop: (() -> Unit)?,
    ) = Item(
        key, listOf(what, stop == null),
        update = { v ->
            v.findViewWithTag<TextView>("about").text =
                if (stop == null) about else "$about · ${(part * 100).roundToInt()} %"
            v.findViewWithTag<Bar>("bar").part = part
        },
    ) {
        with(ui) {
            val end = if (stop == null) emptyArray() else arrayOf<View>(iconButton(Icon.CLOSE, "Stop $what", 18, stop))
            val row = line(icon, what, about, color.muted, *end)
            val words = row.getChildAt(1) as LinearLayout
            words.getChildAt(1).tag = "about"
            words.addView(bar().margins(top = 6).apply { tag = "bar" })
            row
        }
    }

    private companion object {
        /** How long it says that it looks before it says what may be wrong. */
        const val PATIENCE = 12_000L
    }
}

// ---------------------------------------------------------------------------------------

/** Find a computer and pair with it. */
class AddPage(ui: Ui, doing: Doing) : Page(ui, doing, "Add a computer") {
    private var before = emptySet<String>()

    override fun opened() {
        before = paired()
        HubbaService.searchForNew = true
        HubbaService.searchNow()
    }

    override fun left() {
        HubbaService.searchForNew = false
    }

    private fun paired() = HubbaService.devices().filter { it.paired }.map { it.id }.toSet()

    /** The computer that was added just now. */
    fun added(): Device? = HubbaService.devices().firstOrNull { it.paired && it.id !in before }

    override fun items(state: JSONObject): List<Item> {
        trouble()?.let { return listOf(it) }
        val network = state.optJSONObject("network") ?: return emptyList()
        if (network.getString("state") != "trusted") return listOf(question(network.getString("id")))
        val found = HubbaService.devices().filter { !it.paired }
        return listOf(Item("looking") { looking("Looking for computers with hubba open…") }) +
            found.map(::computerFound) + help(state, found.isEmpty())
    }

    /** Only the person can answer it, and only here: hubba shows itself to all on the wifi. */
    private fun question(network: String) = Item("wifi", network) {
        with(ui) {
            column(
                icon(Icon.WIFI, 40, color.accent).apply {
                    layoutParams = LinearLayout.LayoutParams(dp(40), dp(40))
                },
                heading("Is this your own wifi?", size.page).margins(top = 16),
                text(
                    "To find new computers, hubba shows this phone's name to everyone on the wifi. " +
                        "So only say yes at home, or on another wifi you trust.",
                    color = color.muted,
                ).margins(top = 10, bottom = 24),
                button("Yes, it's mine", Ui.Tone.MAIN, guarded = true) {
                    ask("trust_network") { put("network", network).put("yes", true) }
                }.wide(),
                button("Not now", Ui.Tone.QUIET) { doing.show(DevicesPage(ui, doing)) }.wide().margins(top = 6),
            ).pad(4, 24)
        }
    }

    private fun computerFound(d: Device) = Item("found ${d.id}", d.name + d.address) {
        with(ui) {
            row(
                computer(d),
                column(
                    text(d.name, size.title, letters = look.bold),
                    muted(d.address.substringBeforeLast(':')),
                ).stretch(),
                text("Pair", color = color.accent, letters = look.bold),
                gap = 14,
            ).pad(16, 14).press(box(color.card, line = color.line)) {
                ask("pair") { put("device", d.id) }
            }.apply { contentDescription = "Pair with ${d.name}" }.wide().margins(bottom = 12)
        }
    }

    private fun help(state: JSONObject, nothing: Boolean): List<Item> {
        val search = state.optJSONObject("search")
        val asked = search?.optInt("asked") ?: 0
        val answers = search?.optInt("answers") ?: 0
        val elsewhere = search?.optInt("ignored") ?: 0
        return listOf(
            Item("help", nothing) {
                with(ui) {
                    column(
                        label(if (nothing) "Can't see it?" else "Looking for another one?"),
                        muted("Open hubba on the computer, and check that it is on the same wifi as the phone.")
                            .margins(top = 6, bottom = 12),
                        button("Search again") {
                            HubbaService.searchNow()
                            doing.say("Searching again")
                        }.wide(),
                        button("Type its address", Ui.Tone.QUIET) { askAddress() }.wide().margins(top = 6),
                    ).pad(4, 10).wide()
                }
            },
            // Tells what is wrong when nothing is found: no answers at all, or from elsewhere.
            Item("count", update = {
                (it as TextView).text = "Asked ${times(asked, "time")}, got ${times(answers, "answer")}" +
                    if (elsewhere > 0) " and $elsewhere from elsewhere" else ""
            }) { with(ui) { muted("", size.caption).pad(4, 6) } },
        )
    }

    private fun times(n: Int, what: String) = if (n == 1) "1 $what" else "$n ${what}s"

    private fun askAddress() {
        lateinit var field: EditText
        fun connect() {
            val address = field.text.toString().trim()
            if (address.isNotEmpty()) ask("connect_to") { put("address", address) }
            doing.closeQuestion()
        }
        field = ui.field("192.168.1.20", done = ::connect).apply {
            inputType = InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_FLAG_NO_SUGGESTIONS or
                InputType.TYPE_TEXT_VARIATION_URI
            imeOptions = EditorInfo.IME_ACTION_GO
        }
        doing.ask(
            cancel = doing::closeQuestion,
            listOf(
                Item("address") {
                    with(ui) {
                        column(
                            heading("The computer's address"),
                            muted("It is on the Devices page in hubba on the computer.").margins(top = 4, bottom = 14),
                            field,
                            button("Connect", Ui.Tone.MAIN, does = ::connect).wide().margins(top = 14),
                        ).wide()
                    }
                },
            ),
        )
        ui.write(field)
    }
}

// ---------------------------------------------------------------------------------------

class SettingsPage(ui: Ui, doing: Doing) : Page(ui, doing, "Settings") {
    override fun items(state: JSONObject): List<Item> {
        val paired = HubbaService.devices().filter { it.paired }
        return listOf(
            group("computers", "Computers", paired.map { it.name to it.connected }) {
                with(ui) {
                    paired.forEach { d ->
                        addView(
                            row(
                                computer(d), text(d.name).stretch(),
                                button("Unpair", Ui.Tone.QUIET) { askUnpair(d) },
                                gap = 14,
                            ).wide(),
                        )
                    }
                    addView(
                        row(icon(Icon.ADD, 24, color.accent), text("Add a computer", color = color.accent).stretch(), gap = 16)
                            .pad(2, 13).press(corner = look.corner.button) { doing.show(AddPage(ui, doing)) }.wide(),
                    )
                }
            },
            wifi(state.optJSONObject("network")),
            group("phone", "This phone", state.optString("name")) {
                with(ui) {
                    addView(text(state.optString("name").ifEmpty { "Unknown" }))
                    addView(
                        muted("What your computers call it. It is the phone's own name, from Android's settings.")
                            .margins(top = 4),
                    )
                    addView(
                        muted("hubba rests when you leave it, so it uses no battery then.").margins(top = 10),
                    )
                }
            },
            version(),
        )
    }

    private fun version(): Item {
        val now = Updates.state
        val automatic = Updates.automatic(ui.context)
        // (Not how far a download has come: the button at the top of the tabs says that.)
        val looks = listOf(now::class, (now as? Updates.State.Available)?.version?.name, (now as? Updates.State.Failed)?.why, automatic)
        return group("version", "hubba for Android", looks) {
            with(ui) {
                addView(text("Version ${Updates.version(context)}"))
                val says = when (now) {
                    Updates.State.Unknown -> null
                    Updates.State.Checking -> "Looking for a new version…"
                    Updates.State.Newest -> "It is the newest one."
                    is Updates.State.Available -> "Version ${now.version.name} is here."
                    is Updates.State.Downloading -> "Downloading ${now.version.name}…"
                    is Updates.State.Ready -> "Version ${now.version.name} is downloaded. hubba closes while it updates."
                    is Updates.State.Installing -> "Updating to ${now.version.name}…"
                    is Updates.State.Refused -> "Version ${now.version.name} was not installed. ${now.why} You still have the one that works."
                    is Updates.State.Failed -> now.why
                }
                val wrong = now is Updates.State.Refused || now is Updates.State.Failed
                says?.let { addView(text(it, size.small, if (wrong) color.warning else color.muted).margins(top = 4)) }
                (now as? Updates.State.Available)?.version?.new?.forEach { addView(muted("• $it").margins(top = 6)) }
                val does = when (now) {
                    is Updates.State.Available -> "Update to ${now.version.name}"
                    is Updates.State.Ready -> "Restart to update"
                    else -> null
                }
                if (does != null) {
                    addView(button(does, Ui.Tone.MAIN, guarded = true) { doing.update() }.wide().margins(top = 14))
                } else if (now !is Updates.State.Checking && now !is Updates.State.Downloading && now !is Updates.State.Installing) {
                    addView(button("Check for updates") { Updates.check(context) }.wide().margins(top = 14))
                }
                val turn = { Updates.setAutomatic(context, !automatic) }
                addView(
                    row(
                        text("Check for updates automatically").stretch(),
                        tick(automatic, "Check for updates automatically", turn),
                    ).press(corner = look.corner.button, does = turn).wide().margins(top = 8),
                )
                addView(button("See all versions", Ui.Tone.QUIET) { doing.openLink(VERSIONS) }.inCard())
            }
        }
    }

    /** In line with the text above it. */
    private fun TextView.inCard() = apply {
        gravity = Gravity.START or Gravity.CENTER_VERTICAL
        setPadding(0, ui.dp(10), ui.dp(14), ui.dp(4))
    }

    private fun wifi(network: JSONObject?): Item {
        val how = network?.optString("state")
        return group("wifi", "This wifi", network?.optString("id") + how + HubbaService.waking) {
            with(ui) {
                addView(
                    text(
                        when (how) {
                            null -> if (HubbaService.waking) "One moment…" else "Not on wifi"
                            "trusted" -> "You said it is yours"
                            else -> "Only your own computers can see the phone"
                        },
                    ),
                )
                addView(
                    muted(
                        when (how) {
                            null -> "hubba never uses the mobile network."

                            "trusted" -> "Until the phone leaves it, everyone on it can see the phone's name. " +
                                "Only computers you paired can do anything."

                            else -> "Nobody else on this wifi can tell that hubba is here. " +
                                "It asks you first when you add a computer."
                        },
                    ).margins(top = 4),
                )
                if (how == "trusted") {
                    addView(
                        button("Hide from the others", Ui.Tone.QUIET) {
                            ask("trust_network") { put("network", network.getString("id")).put("yes", false) }
                        }.inCard(),
                    )
                }
            }
        }
    }

    private fun group(key: String, title: String, looks: Any?, fill: LinearLayout.() -> Unit) = Item(key, looks) {
        with(ui) {
            column(label(title).margins(start = 4, bottom = 8), card().apply(fill)).wide().margins(bottom = 20)
        }
    }

    private fun askUnpair(d: Device) = doing.ask(
        cancel = doing::closeQuestion,
        listOf(
            Item("unpair") {
                with(ui) {
                    column(
                        heading("Unpair ${d.name}?"),
                        muted("They can't send anything to each other until you pair them again.")
                            .margins(top = 6, bottom = 18),
                        button("Unpair", Ui.Tone.DANGER) {
                            ask("unpair") { put("device", d.id) }
                            doing.closeQuestion()
                        }.wide(),
                        button("Cancel", Ui.Tone.QUIET, does = doing::closeQuestion).wide().margins(top = 6),
                    ).wide()
                }
            },
        ),
    )

    private companion object {
        const val VERSIONS = "https://github.com/Nidllah/hubba/releases?q=hubba+for+Android&expanded=true"
    }
}

// ---------------------------------------------------------------------------------------

/** The question both screens ask while pairing. Only the person answers it. */
fun pairing(ui: Ui, d: Device): List<Item> = listOf(
    Item("pairing", listOf(d.id, d.name, d.code, d.confirmed)) {
        fun no() = HubbaService.ask(JSONObject().put("t", "reject_pair").put("device", d.id))
        with(ui) {
            val code = text(d.code, size.code, color.accent, look.heading).apply {
                gravity = Gravity.CENTER
                letterSpacing = 0.08f
                contentDescription = "Code ${d.code}"
            }.wide().margins(top = 16, bottom = 16)
            when {
                d.code.isEmpty() -> column(
                    heading("Pairing with ${d.name}"),
                    muted("Waiting for its code…").margins(top = 6, bottom = 18),
                    button("Cancel", Ui.Tone.QUIET, does = ::no).wide(),
                )

                d.confirmed -> column(
                    heading("Now say yes on ${d.name}"),
                    muted("It asks about the same code there.").margins(top = 6),
                    code,
                    button("Cancel", Ui.Tone.QUIET, does = ::no).wide(),
                )

                else -> column(
                    heading("Pair with ${d.name}?"),
                    muted("Only say yes if ${d.name} shows this same code.").margins(top = 6),
                    code,
                    button("The code matches", Ui.Tone.MAIN, guarded = true) {
                        HubbaService.ask(JSONObject().put("t", "accept_pair").put("device", d.id))
                    }.wide(),
                    button("No", Ui.Tone.QUIET, does = ::no).wide().margins(top = 6),
                )
            }.wide()
        }
    },
)
