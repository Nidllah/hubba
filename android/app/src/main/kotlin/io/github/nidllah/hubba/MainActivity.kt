package io.github.nidllah.hubba

import android.Manifest
import android.annotation.SuppressLint
import android.app.Activity
import android.content.ActivityNotFoundException
import android.content.ClipboardManager
import android.content.Intent
import android.content.pm.PackageManager
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import android.os.ext.SdkExtensions
import android.provider.MediaStore
import android.provider.Settings
import android.view.Gravity
import android.view.View
import android.view.ViewGroup
import android.widget.FrameLayout
import android.widget.ImageView
import android.widget.LinearLayout
import android.widget.ScrollView
import android.widget.TextView
import android.widget.Toast

/** hubba on the phone: two tabs, and the pages that are opened from them. */
class MainActivity : Activity(), Doing {
    private lateinit var ui: Ui
    private lateinit var screen: Screen
    private lateinit var top: FrameLayout
    private lateinit var scroll: ScrollView
    private lateinit var items: Items
    private lateinit var tabs: LinearLayout
    /** At the top of both tabs, when there is a new version. */
    private lateinit var update: TextView
    /** Android's settings were opened to allow it. */
    private var allowing = false
    /** Over the end of the page: the round button, and what can be taken back. */
    private lateinit var low: LinearLayout
    private lateinit var plus: View
    private var undo: View? = null
    /** The open task is on it, and those it was opened from by a link. */
    private lateinit var card: Card
    private val open = ArrayDeque<OpenTask>()
    private lateinit var question: Sheet
    private lateinit var pairing: Sheet
    private lateinit var devices: Page
    private lateinit var tasks: Page
    private lateinit var page: Page

    private val main = Handler(Looper.getMainLooper())
    private val redraw = Runnable { draw() }
    private val changed: () -> Unit = ::draw

    /** The computer the person picks something for, and its name. */
    private var sendingTo: Pair<String, String>? = null
    private var picture: Uri? = null

    /** What they picked, until hubba is awake and the computer is there. */
    private var toSend: Triple<String, String, List<Uri>>? = null

    /** The newest of hubba's own messages that was shown. */
    private var told = System.currentTimeMillis() / 1000

    override fun onCreate(saved: Bundle?) {
        super.onCreate(saved)
        saved?.getString("to")?.let { sendingTo = it to saved.getString("name").orEmpty() }
        picture = saved?.getString("picture")?.let(Uri::parse)
        ui = Ui(this)
        screen = Screen(this, ui)
        devices = DevicesPage(ui, this)
        tasks = TasksPage(ui, this)
        page = if (saved?.getBoolean("tasks") == true) tasks else devices
        with(ui) {
            top = FrameLayout(context).pad(8, 6)
            update = button("", Ui.Tone.MAIN, guarded = true) { update() }.apply {
                textSize = size.small * look.name.scale
                layoutParams = LinearLayout.LayoutParams(WRAP, WRAP)
            }
            val list = list()
            items = Items(list)
            scroll = Rolling(ui).apply {
                sideways = { page.sideways }
                isFillViewport = true
                isVerticalScrollBarEnabled = false
                addView(list)
            }
            tabs = LinearLayout(context).apply { setBackgroundColor(color.bar) }.lineAbove()
            screen.page.addView(top, LinearLayout.LayoutParams(FILL, WRAP))
            plus = icon(Icon.ADD, 28, color.onAccent).apply {
                scaleType = ImageView.ScaleType.CENTER
                importantForAccessibility = View.IMPORTANT_FOR_ACCESSIBILITY_YES
                press(box(color.accent, look.corner.sheet), look.corner.sheet, color.onAccent and 0x33ffffff) {
                    page.plus?.second?.invoke()
                }
                layoutParams = LinearLayout.LayoutParams(dp(58), dp(58)).apply { gravity = Gravity.END }
            }.margins(end = 18, bottom = 18)
            low = column(plus)
            val middle = FrameLayout(context)
            middle.addView(scroll, FrameLayout.LayoutParams(FILL, FILL))
            middle.addView(low, FrameLayout.LayoutParams(FILL, WRAP, Gravity.BOTTOM))
            screen.page.addView(middle, LinearLayout.LayoutParams(FILL, 0, 1f))
            screen.page.addView(tabs, LinearLayout.LayoutParams(FILL, WRAP))
        }
        card = Card(ui, screen.card, ::taskClosed)
        question = Sheet(ui, screen.over)
        pairing = Sheet(ui, screen.over)
        setContentView(screen.root)
        screen.onBack(this, ::back)
        frame()
        saved?.getString("task")?.let { open += OpenTask(ui, this, saved.getString("called").orEmpty(), it) }
    }

    override fun onSaveInstanceState(out: Bundle) {
        super.onSaveInstanceState(out)
        out.putString("to", sendingTo?.first)
        out.putString("name", sendingTo?.second)
        out.putString("picture", picture?.toString())
        out.putBoolean("tasks", page === tasks)
        out.putString("task", open.lastOrNull()?.uid)
        out.putString("called", open.lastOrNull()?.key)
    }

    override fun onStart() {
        super.onStart()
        HubbaService.open(this, changed)
        Updates.opened(this)
        if (allowing) {
            allowing = false
            if (packageManager.canRequestPackageInstalls()) {
                question.close()
                update()
            }
        }
        page.opened()
        Boards.refresh()
        // (None: what was written in a note field, when Android closed the app, is a note.)
        open.lastOrNull()?.opened() ?: Boards.ask("open")
        draw()
    }

    override fun onStop() {
        // What is being written is saved.
        currentFocus?.clearFocus()
        page.left()
        HubbaService.close(changed, picking = sendingTo != null)
        main.removeCallbacks(redraw)
        super.onStop()
    }

    // --- Going between the pages ---------------------------------------------------------

    override fun show(page: Page) {
        card.close()
        this.page.left()
        this.page.scrolled = scroll.scrollY
        this.page = if (page is DevicesPage) devices else page
        question.close()
        this.page.opened()
        frame()
        draw()
        scroll.post { scroll.scrollTo(0, this.page.scrolled) }
    }

    override fun openTask(called: String, uid: String) {
        // What was being written is saved.
        currentFocus?.let {
            it.clearFocus()
            it.hideKeyboard()
        }
        open.removeAll { it.uid == uid }
        open += OpenTask(ui, this, called, uid).also { it.opened() }
        card.toTop()
        drawTask()
    }

    override fun closeTask() = card.close()

    private fun taskClosed() {
        open.clear()
        screen.page.importantForAccessibility = View.IMPORTANT_FOR_ACCESSIBILITY_AUTO
        // (What was written in the note field becomes a note.)
        Boards.ask("open")
        undo?.let {
            card.removeView(it)
            low.addView(it)
        }
    }

    private fun drawTask() {
        val task = open.lastOrNull() ?: return
        card.show(task.key, task.items(), task::askMore)
        // Those who hear the screen shouldn't end up under it.
        screen.page.importantForAccessibility = View.IMPORTANT_FOR_ACCESSIBILITY_NO_HIDE_DESCENDANTS
    }

    /** Returns whether there was somewhere to go. */
    private fun back(): Boolean {
        if (pairing.back() || question.back()) return true
        if (open.size > 1) {
            open.removeLast()
            val before = open.removeLast()
            openTask(before.key, before.uid)
            return true
        }
        if (card.isOpen) {
            card.close()
            return true
        }
        if (page === devices) return false
        show(devices)
        return true
    }

    @SuppressLint("GestureBackNavigation") // Only for Android 12 and older.
    @Deprecated("Newer Android versions ask in another way (Screen.onBack)")
    override fun onBackPressed() {
        @Suppress("DEPRECATION")
        if (!back()) super.onBackPressed()
    }

    /** What is around the page: its top, and the tabs. */
    private fun frame() = with(ui) {
        top.removeAllViews()
        (update.parent as? ViewGroup)?.removeView(update)
        val title = page.title
        top.addView(
            if (title != null) {
                row(iconButton(Icon.BACK, "Back") { back() }, heading(title).margins(start = 6))
            } else {
                row(name().stretch().margins(start = 12), update, iconButton(Icon.SETTINGS, "Settings") { show(SettingsPage(ui, this@MainActivity)) })
            },
            FrameLayout.LayoutParams(FILL, WRAP),
        )
        tabs.visibility = if (title == null) View.VISIBLE else View.GONE
        screen.under = tabs.takeIf { title == null }
        tabs.removeAllViews()
        for ((icon, name, to) in listOf(Triple(Icon.DEVICES, "Devices", devices), Triple(Icon.TASKS, "Tasks", tasks))) {
            val here = to === page
            val ink = if (here) color.accent else color.muted
            val tab = column(icon(icon, 24, ink), text(name, size.caption, ink, look.name)).apply {
                gravity = Gravity.CENTER
                minimumHeight = dp(64)
                contentDescription = name
                isSelected = here
                press { if (!here) show(to) }
                for (i in 0 until childCount) getChildAt(i).layoutParams = LinearLayout.LayoutParams(WRAP, WRAP)
            }
            tabs.addView(tab, LinearLayout.LayoutParams(0, WRAP, 1f))
        }
    }

    /** "hubba", as the theme writes it. */
    private fun name(): View = with(ui) {
        val drawn = look.wordmark ?: return heading("hubba", size.page)
        val high = dp(look.wordmarkHeight)
        FrameLayout(context).apply {
            contentDescription = "hubba"
            val picture = ImageView(context).apply { setImageBitmap(drawn) }
            addView(picture, FrameLayout.LayoutParams(high * drawn.width / drawn.height, high))
            layoutParams = LinearLayout.LayoutParams(WRAP, WRAP)
        }
    }

    // --- Drawing -------------------------------------------------------------------------

    override fun redraw() = draw()

    override fun soon(inMs: Long) {
        main.removeCallbacks(redraw)
        main.postDelayed(redraw, inMs + 20)
    }

    private fun draw() {
        val state = HubbaService.state
        sendPicked()
        tellNews()
        val asks = HubbaService.devices().firstOrNull { it.pairing.isNotEmpty() }
        if (asks != null) pairing.show(cancel = null, pairing(ui, asks)) else pairing.close()
        val added = (page as? AddPage)?.added()
        if (added != null) {
            say("Paired with ${added.name}")
            show(devices)
            askForNotifications()
            return
        }
        items.show(page.items(state))
        drawTask()
        drawUpdate()
        val can = page.plus
        plus.visibility = if (can != null) View.VISIBLE else View.GONE
        plus.contentDescription = can?.first
    }

    // --- A new version of the app ----------------------------------------------------------

    /** Says the same as the button in the desktop's sidebar. */
    private fun drawUpdate() {
        val now = Updates.state
        val says = when (now) {
            is Updates.State.Available -> "Update to ${now.version.name}"
            is Updates.State.Downloading -> "Downloading… ${(now.part * 100).toInt()} %"
            is Updates.State.Ready -> "Restart to update"
            is Updates.State.Installing -> "Updating…"
            is Updates.State.Refused -> "Update not installed"
            else -> null
        }
        update.visibility = if (says == null) View.GONE else View.VISIBLE
        update.isEnabled = now !is Updates.State.Downloading && now !is Updates.State.Installing
        if (update.text.toString() != says.orEmpty()) update.text = says
    }

    override fun update() {
        when (Updates.state) {
            is Updates.State.Available -> if (packageManager.canRequestPackageInstalls()) Updates.download(this) else askToAllow()

            is Updates.State.Ready -> {
                // What is being written is saved.
                currentFocus?.clearFocus()
                say("hubba closes while it updates. Open it again in a moment.")
                Updates.install(this)
            }

            is Updates.State.Refused -> show(SettingsPage(ui, this))

            else -> {}
        }
    }

    /** Android wants the person to allow it once, in its settings. */
    private fun askToAllow() = ask(
        cancel = ::closeQuestion,
        listOf(
            Item("allow") {
                with(ui) {
                    column(
                        heading("Let hubba update itself"),
                        muted("Android wants you to allow it, only this first time. Turn on “Allow from this source”, then go back here.")
                            .margins(top = 6, bottom = 18),
                        button("Open Android's settings", Ui.Tone.MAIN) {
                            allowing = true
                            val here = Uri.parse("package:$packageName")
                            try {
                                startActivity(Intent(Settings.ACTION_MANAGE_UNKNOWN_APP_SOURCES, here))
                            } catch (e: ActivityNotFoundException) {
                                allowing = false
                                say("This phone doesn't let apps update themselves")
                            }
                        }.wide(),
                        button("Not now", Ui.Tone.QUIET, does = ::closeQuestion).wide().margins(top = 6),
                    ).wide()
                }
            },
        ),
    )

    /** What hubba itself wants to say: "PC did not accept the pairing." */
    private fun tellNews() {
        val news = HubbaService.state.list("notices").filter { it.getLong("at") > told }
        told = news.maxOfOrNull { it.getLong("at") } ?: return
        val last = news.last().getString("text")
        // The pages say these in their own way.
        if (!last.startsWith("Paired with") && !last.startsWith("This computer isn't on")) say(last)
    }

    override fun ask(cancel: () -> Unit, content: List<Item>) = question.show(cancel, content)

    override fun closeQuestion() {
        if (question.isOpen) screen.root.hideKeyboard()
        question.close()
    }

    override fun undo(text: String, does: () -> Unit) = with(ui) {
        val bar = row(
            text(text, size.small).stretch(),
            button("Undo", Ui.Tone.QUIET) {
                removeUndo()
                does()
            },
        ).apply {
            background = box(color.button, look.corner.card, color.line)
            isClickable = true
            accessibilityLiveRegion = View.ACCESSIBILITY_LIVE_REGION_POLITE
            setPadding(dp(16), dp(2), dp(4), dp(2))
        }.wide().margins(start = 12, end = 12, bottom = 12)
        removeUndo()
        undo = bar
        // On top of an open task, not under it.
        if (card.isOpen) {
            card.addView(bar, FrameLayout.LayoutParams(FILL, WRAP, Gravity.BOTTOM).apply { setMargins(dp(12), 0, dp(12), dp(12)) })
        } else {
            low.addView(bar)
        }
        bar.postDelayed({ if (undo === bar) removeUndo() }, 7_000)
        Unit
    }

    private fun removeUndo() {
        undo?.let { (it.parent as? ViewGroup)?.removeView(it) }
        undo = null
    }

    override fun say(text: String) = Toast.makeText(this, text, Toast.LENGTH_LONG).show()

    /** To hear of files that arrive. Asked when that can happen, not before. */
    private fun askForNotifications() {
        if (Build.VERSION.SDK_INT >= 33 &&
            checkSelfPermission(Manifest.permission.POST_NOTIFICATIONS) != PackageManager.PERMISSION_GRANTED
        ) {
            requestPermissions(arrayOf(Manifest.permission.POST_NOTIFICATIONS), 0)
        }
    }

    // --- Sending -------------------------------------------------------------------------

    private fun pick(to: Device, how: Int, ask: Intent) {
        sendingTo = to.id to to.name
        try {
            @Suppress("DEPRECATION") // The replacement needs a library.
            startActivityForResult(ask, how)
        } catch (e: ActivityNotFoundException) {
            sendingTo = null
            forgetPicture()
            say("No app on this phone can do that")
        }
    }

    private fun documents(vararg types: String) = Intent(Intent.ACTION_OPEN_DOCUMENT)
        .addCategory(Intent.CATEGORY_OPENABLE)
        .setType(types.singleOrNull() ?: "*/*")
        .putExtra(Intent.EXTRA_MIME_TYPES, types)
        .putExtra(Intent.EXTRA_ALLOW_MULTIPLE, true)

    override fun pickPictures(to: Device) {
        // Android's own picture picker needs no permission, but older phones don't have it.
        val hasPicker = Build.VERSION.SDK_INT >= 33 ||
            Build.VERSION.SDK_INT >= 30 && SdkExtensions.getExtensionVersion(Build.VERSION_CODES.R) >= 2
        val ask = if (hasPicker) {
            Intent(MediaStore.ACTION_PICK_IMAGES)
                .putExtra(MediaStore.EXTRA_PICK_IMAGES_MAX, MediaStore.getPickImagesMaxLimit())
        } else {
            documents("image/*", "video/*")
        }
        pick(to, PICK, ask)
    }

    override fun pickFiles(to: Device) = pick(to, PICK, documents("*/*"))

    override fun takePicture(to: Device) {
        val place = Camera.place(this) ?: return say("There is no room for a picture")
        picture = place
        val both = Intent.FLAG_GRANT_READ_URI_PERMISSION or Intent.FLAG_GRANT_WRITE_URI_PERMISSION
        pick(to, PHOTO, Intent(MediaStore.ACTION_IMAGE_CAPTURE).putExtra(MediaStore.EXTRA_OUTPUT, place).addFlags(both))
    }

    private fun forgetPicture() {
        picture?.let { Camera.forget(this, it) }
        picture = null
    }

    @Deprecated("The replacement needs a library")
    override fun onActivityResult(request: Int, result: Int, data: Intent?) {
        val (to, name) = sendingTo ?: return
        sendingTo = null
        val picked = when (request) {
            PHOTO -> if (result == RESULT_OK) {
                listOfNotNull(picture).also { picture = null }
            } else {
                emptyList<Uri>().also { forgetPicture() }
            }

            else -> if (result == RESULT_OK) data?.let(::uris).orEmpty() else emptyList()
        }
        if (picked.isEmpty()) return
        toSend = Triple(to, name, picked)
        sendPicked()
    }

    /** hubba may have rested while the person picked: then as soon as the computer is there. */
    private fun sendPicked() {
        val (to, name, picked) = toSend ?: return
        val service = HubbaService.running ?: return
        if (HubbaService.devices().none { it.id == to && it.connected }) return
        toSend = null
        service.send(to, name, picked)
    }

    override fun sendClipboard(to: Device) {
        val clip = getSystemService(ClipboardManager::class.java).primaryClip?.takeIf { it.itemCount > 0 }
        val first = clip?.getItemAt(0)
        val file = first?.uri?.takeIf { first.text == null }
        val text = first?.coerceToText(this)?.toString()
        when {
            // A copied picture.
            file != null -> HubbaService.running?.send(to.id, to.name, listOf(file))

            text.isNullOrEmpty() -> say("There is nothing on the clipboard")

            else -> {
                HubbaService.running?.sendText(to.id, to.name, text)
                say("It is on the clipboard on ${to.name}")
            }
        }
    }

    override fun open(file: History.Entry) {
        try {
            startActivity(open(file.place ?: return, file.type))
        } catch (e: ActivityNotFoundException) {
            say("No app on this phone can open it. It is in Download/hubba.")
        } catch (e: SecurityException) {
            say("It isn't there any more")
        }
    }

    override fun openLink(address: String) {
        try {
            startActivity(Intent(Intent.ACTION_VIEW, Uri.parse(address)))
        } catch (e: ActivityNotFoundException) {
            say("There is no browser on this phone")
        }
    }

    private companion object {
        const val PICK = 1
        const val PHOTO = 2
    }
}

/** The files another app gives in an answer. */
fun uris(data: Intent): List<Uri> {
    val many = data.clipData ?: return listOfNotNull(data.data)
    return (0 until many.itemCount).mapNotNull { many.getItemAt(it).uri }
}
