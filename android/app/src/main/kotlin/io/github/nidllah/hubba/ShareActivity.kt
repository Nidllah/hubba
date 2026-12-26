package io.github.nidllah.hubba

import android.annotation.SuppressLint
import android.app.Activity
import android.content.Intent
import android.net.Uri
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import android.view.Gravity
import android.widget.TextView
import kotlin.math.roundToInt

/** From another app's share menu: a sheet on top of that app, which goes away by itself. */
class ShareActivity : Activity() {
    private lateinit var ui: Ui
    private lateinit var sheet: Sheet
    private val main = Handler(Looper.getMainLooper())
    private val changed: () -> Unit = ::draw
    private val redraw = Runnable { draw() }

    private var files = emptyList<Uri>()
    private var text: String? = null

    /** The computer the person chose. With only one there is nothing to choose. */
    private var chosen: String? = null
    private var lookingSince = 0L

    /** It was handed over: only once, though the screen is drawn again while that happens. */
    private var handedOver = false

    /** What is being sent, in the history. (Words are there at once, and aren't in it.) */
    private var sent: String? = null
    private var closing = false

    override fun onCreate(saved: Bundle?) {
        super.onCreate(saved)
        take(intent)
        sent = saved?.getString("sent")
        chosen = saved?.getString("chosen")
        handedOver = saved?.getBoolean("handed over") ?: false
        if (files.isEmpty() && text.isNullOrEmpty() || handedOver && sent == null) return finish()
        ui = Ui(this)
        val screen = Screen(this, ui, clear = true)
        sheet = Sheet(ui, screen.over)
        setContentView(screen.root)
        screen.onBack(this) {
            leave()
            true
        }
    }

    override fun onSaveInstanceState(out: Bundle) {
        super.onSaveInstanceState(out)
        out.putString("sent", sent)
        out.putString("chosen", chosen)
        out.putBoolean("handed over", handedOver)
    }

    override fun onStart() {
        super.onStart()
        if (isFinishing) return
        lookingSince = System.currentTimeMillis()
        HubbaService.open(this, changed)
        draw()
    }

    override fun onStop() {
        HubbaService.close(changed, picking = false)
        main.removeCallbacksAndMessages(null)
        super.onStop()
    }

    @SuppressLint("GestureBackNavigation") // Only for Android 12 and older.
    @Deprecated("Newer Android versions ask in another way (Screen.onBack)")
    override fun onBackPressed() = leave()

    @Suppress("DEPRECATION") // The new calls are only there from Android 13.
    private fun take(from: Intent) {
        files = when (from.action) {
            Intent.ACTION_SEND -> listOfNotNull(from.getParcelableExtra(Intent.EXTRA_STREAM))
            Intent.ACTION_SEND_MULTIPLE -> from.getParcelableArrayListExtra<Uri>(Intent.EXTRA_STREAM).orEmpty()
            else -> emptyList()
        }
        if (files.isEmpty()) text = from.getStringExtra(Intent.EXTRA_TEXT)
    }

    /** What is on its way goes on. But the other app's files may only be read while this is open. */
    private fun leave() {
        val entry = sent?.let { HubbaService.history(this).get(it) }
        if (entry?.how != History.How.PREPARING) finish()
    }

    private fun send(to: Device) {
        val service = HubbaService.running ?: return
        if (handedOver) return
        handedOver = true
        val words = text
        if (words == null) {
            sent = service.send(to.id, to.name, files)
            return draw()
        }
        service.sendText(to.id, to.name, words)
        end("It is on the clipboard on ${to.name}")
    }

    /** Everything is done: say so, and go. */
    private fun end(how: String) {
        closing = true
        sheet.show(::finish, listOf(Item("done", how) {
            with(ui) {
                row(icon(Icon.DONE, 28, color.good), heading(how, size.title).stretch(), gap = 14).wide()
            }
        }))
        main.postDelayed(::finish, 1_400)
    }

    private fun draw() {
        if (closing || isFinishing) return
        val entry = sent?.let { HubbaService.history(this).get(it) }
        if (entry != null) return showSending(entry)
        val state = HubbaService.state
        val paired = HubbaService.devices().filter { it.paired }
        val to = if (paired.size == 1) paired[0] else paired.firstOrNull { it.id == chosen }
        when {
            // It is just waking up.
            state.length() == 0 && HubbaService.problem == null -> looking("One moment…")

            HubbaService.problem != null -> say("hubba can't start", HubbaService.problem.orEmpty())

            state.optJSONObject("network") == null ->
                say("Not on wifi", "Connect the phone to the same wifi as your computer.")

            paired.isEmpty() -> say("No computer yet", "Open hubba and pair the phone with your computer first.") {
                startActivity(Intent(this, MainActivity::class.java))
                finish()
            }

            to == null -> choose(paired)

            to.connected -> send(to)

            else -> wait(to)
        }
    }

    private fun showSending(e: History.Entry) = when (e.how) {
        History.How.DONE -> end("Sent to ${e.deviceName}")

        History.How.FAILED -> say("It didn't get to ${e.deviceName}", e.why.ifEmpty { "Try again." })

        else -> sheet.show(::leave, listOf(
            Item("sending", e.how == History.How.PREPARING, update = { v ->
                v.findViewWithTag<Bar>("bar").part = e.part
                v.findViewWithTag<TextView>("about").text =
                    if (e.how == History.How.PREPARING) "Getting ready…" else "${(e.part * 100).roundToInt()} %"
            }) {
                with(ui) {
                    column(
                        heading("Sending to ${e.deviceName}", size.title),
                        row(text(e.what).stretch(), muted("").apply { tag = "about" }, gap = 12).wide()
                            .margins(top = 8, bottom = 10),
                        bar().apply { tag = "bar" },
                    ).wide().apply {
                        if (e.how == History.How.MOVING) {
                            addView(button("Continue in the background", Ui.Tone.QUIET, does = ::finish).wide().margins(top = 12))
                        }
                    }
                }
            },
        ))
    }

    private fun choose(paired: List<Device>) = sheet.show(::finish, listOf(
        Item("choose", paired.map { it.name to it.connected }) {
            with(ui) {
                column(heading("Send to", size.title).margins(bottom = 12)).wide().apply {
                    for (d in paired.sortedByDescending { it.connected }) {
                        val how = if (d.connected) "Connected" else "Not here right now"
                        addView(
                            row(
                                icon(Icon.COMPUTER, 26, color.accent),
                                column(
                                    text(d.name, letters = look.bold),
                                    text(how, size.small, if (d.connected) color.good else color.muted),
                                ).stretch(),
                                gap = 14,
                            ).pad(14, 11).press(box(color.button, line = color.line)) {
                                chosen = d.id
                                lookingSince = System.currentTimeMillis()
                                draw()
                            }.wide().margins(bottom = 10),
                        )
                    }
                }
            }
        },
    ))

    private fun wait(to: Device) {
        val left = lookingSince + 12_000 - System.currentTimeMillis()
        if (left <= 0) {
            return say(
                "Can't find ${to.name}", "Is hubba open there, and on the same wifi as the phone?", "Search again",
            ) {
                lookingSince = System.currentTimeMillis()
                HubbaService.searchNow()
                draw()
            }
        }
        main.removeCallbacks(redraw)
        main.postDelayed(redraw, left + 20)
        looking("Looking for ${to.name}…")
    }

    private fun looking(what: String) = sheet.show(::finish, listOf(Item("looking", what) {
        with(ui) {
            row(icon(Icon.SEARCH, 24, color.accent), heading(what, size.title).stretch(), gap = 14).wide()
        }
    }))

    private fun say(title: String, why: String, does: String = "Open hubba", action: (() -> Unit)? = null) =
        sheet.show(::finish, listOf(Item("say", title + why) {
            with(ui) {
                column(
                    heading(title, size.title),
                    muted(why).margins(top = 4, bottom = 14),
                ).wide().apply {
                    action?.let { addView(button(does, Ui.Tone.MAIN, does = it).wide()) }
                    addView(button("Close", Ui.Tone.QUIET, does = ::finish).wide().margins(top = 6).apply { gravity = Gravity.CENTER })
                }
            }
        }))
}
