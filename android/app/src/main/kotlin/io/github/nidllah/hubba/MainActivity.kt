package io.github.nidllah.hubba

import android.Manifest
import android.app.Activity
import android.app.AlertDialog
import android.content.ClipboardManager
import android.content.Intent
import android.content.pm.PackageManager
import android.net.Uri
import android.net.wifi.WifiManager
import android.os.Build
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import android.text.format.Formatter
import android.view.MotionEvent
import android.view.View
import android.view.WindowInsets
import android.widget.Button
import android.widget.EditText
import android.widget.LinearLayout
import android.widget.ProgressBar
import android.widget.ScrollView
import android.widget.TextView
import org.json.JSONObject

/**
 * A plain screen, only for trying out whether hubba works on a phone. How hubba for
 * Android will look is not decided here.
 */
class MainActivity : Activity() {
    private lateinit var page: LinearLayout
    private lateinit var hearing: WifiManager.MulticastLock
    private var drawn = ""
    private var touching = false

    /** While the person looks, more often than the network service does it by itself. */
    private val main = Handler(Looper.getMainLooper())
    private val search = object : Runnable {
        override fun run() {
            val network = HubbaService.state.optJSONObject("network")
            if (network?.getString("state") == "trusted") ask("rescan")
            main.postDelayed(this, 5_000)
        }
    }

    /** The device "Send files" was pressed on, while the person picks them. */
    private var sendingTo: String? = null

    /** What they picked, until it can be sent, and to which device. */
    private var toSend: Pair<String, List<Uri>>? = null

    /** From another app's share menu, until the person says to which computer. */
    private var sharedFiles = emptyList<Uri>()
    private var sharedText: String? = null

    private var pairing: AlertDialog? = null
    private var pairingShows = ""

    override fun onCreate(saved: Bundle?) {
        super.onCreate(saved)
        sendingTo = saved?.getString("sendingTo")
        page = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            val edge = dp(20)
            setPadding(edge, edge, edge, edge)
        }
        val scroll = ScrollView(this).apply {
            clipToPadding = false
            addView(page)
            setOnApplyWindowInsetsListener { v, insets ->
                if (Build.VERSION.SDK_INT >= 30) {
                    val bars = insets.getInsets(WindowInsets.Type.systemBars() or WindowInsets.Type.displayCutout())
                    v.setPadding(bars.left, bars.top, bars.right, bars.bottom)
                } else {
                    v.onApplyWindowInsets(insets)
                }
                insets
            }
        }
        setContentView(scroll)
        hearing = getSystemService(WifiManager::class.java).createMulticastLock("hubba:find")
            .apply { setReferenceCounted(false) }
        if (Build.VERSION.SDK_INT >= 33 &&
            checkSelfPermission(Manifest.permission.POST_NOTIFICATIONS) != PackageManager.PERMISSION_GRANTED
        ) {
            requestPermissions(arrayOf(Manifest.permission.POST_NOTIFICATIONS), 0)
        }
        if (saved == null) takeShared(intent)
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        takeShared(intent)
    }

    override fun onSaveInstanceState(out: Bundle) {
        super.onSaveInstanceState(out)
        out.putString("sendingTo", sendingTo)
    }

    override fun onStart() {
        super.onStart()
        hearing.acquire()
        HubbaService.onChange = ::draw
        HubbaService.start(this)
        search.run()
        drawn = ""
        draw()
    }

    override fun onStop() {
        HubbaService.onChange = null
        main.removeCallbacks(search)
        HubbaService.leave(picking = sendingTo != null)
        hearing.release()
        super.onStop()
    }

    /** Drawing anew under a finger would lose the press. */
    override fun dispatchTouchEvent(event: MotionEvent): Boolean {
        when (event.actionMasked) {
            MotionEvent.ACTION_DOWN -> touching = true
            MotionEvent.ACTION_UP, MotionEvent.ACTION_CANCEL -> {
                touching = false
                main.post(::draw)
            }
        }
        return super.dispatchTouchEvent(event)
    }

    override fun onDestroy() {
        pairing?.dismiss()
        super.onDestroy()
    }

    @Suppress("DEPRECATION") // The new calls are only there from Android 13.
    private fun takeShared(intent: Intent) {
        when (intent.action) {
            Intent.ACTION_SEND -> {
                sharedFiles = listOfNotNull(intent.getParcelableExtra(Intent.EXTRA_STREAM))
                sharedText = intent.getStringExtra(Intent.EXTRA_TEXT).takeIf { sharedFiles.isEmpty() }
            }

            Intent.ACTION_SEND_MULTIPLE -> {
                sharedFiles = intent.getParcelableArrayListExtra<Uri>(Intent.EXTRA_STREAM).orEmpty()
                sharedText = null
            }
        }
        drawn = ""
        draw()
    }

    @Deprecated("The replacement needs a library")
    override fun onActivityResult(request: Int, result: Int, data: Intent?) {
        val to = sendingTo ?: return
        sendingTo = null
        if (request != PICK || result != RESULT_OK || data == null) return
        val many = data.clipData
        val picked = if (many != null) {
            (0 until many.itemCount).map { many.getItemAt(it).uri }
        } else {
            listOfNotNull(data.data)
        }
        toSend = to to picked
        sendPicked()
    }

    /** hubba may have rested while the person picked: then as soon as the computer is there. */
    private fun sendPicked() {
        val (to, picked) = toSend ?: return
        val there = HubbaService.state.list("devices")
            .any { it.getString("id") == to && it.getBoolean("connected") }
        val service = HubbaService.running ?: return
        if (!there) return
        toSend = null
        service.send(to, picked)
    }

    // --- Drawing -------------------------------------------------------------------------

    private fun draw() {
        sendPicked()
        if (touching) return
        val s = HubbaService.state
        val on = HubbaService.running != null
        showPairing(s)
        // Everything is drawn anew, so only when there is something new.
        val now = "$on $s ${HubbaService.problem} $sharedFiles $sharedText"
        if (now == drawn) return
        drawn = now
        page.removeAllViews()
        title("hubba test")
        if (!on) {
            HubbaService.problem?.let(::note)
            note("hubba is off.")
            button("Turn on") { HubbaService.start(this) }
            return
        }
        val network = s.optJSONObject("network")
        note("This phone is called ${s.optString("name")}.")
        when (network?.getString("state")) {
            null -> note("Connect the phone to the same wifi as your computer.")

            "new", "not_trusted" -> {
                title("Is this your own wifi?")
                note(
                    "hubba hides until you say so. Android doesn't tell hubba which wifi this is, " +
                        "so it asks every time the phone connects. Only say yes at home.",
                )
                val id = network.getString("id")
                button("Yes, it's mine", guarded = true) { ask("trust_network") { put("network", id).put("yes", true) } }
                if (network.getString("state") == "new") {
                    button("No, stay hidden") { ask("trust_network") { put("network", id).put("yes", false) } }
                }
            }

            else -> devices(s)
        }
        transfers(s)
        s.optJSONArray("problems")?.let { p -> (0 until p.length()).forEach { note(p.getString(it)) } }
        s.list("notices").lastOrNull()?.let { note(it.getString("text")) }
    }

    private fun devices(s: JSONObject) {
        val (paired, found) = s.list("devices").partition { it.getBoolean("paired") }
        val sharing = sharedText != null || sharedFiles.isNotEmpty()
        if (sharing) {
            title(if (sharedText != null) "Send the text to" else "Send ${sharedFiles.size} file(s) to")
            val connected = paired.filter { it.getBoolean("connected") }
            if (connected.isEmpty()) note("No computer is connected.")
            for (d in connected) {
                button(d.getString("name")) {
                    val id = d.getString("id")
                    val text = sharedText
                    if (text != null) sendText(id, text) else HubbaService.running?.send(id, sharedFiles)
                    endSharing()
                }
            }
            button("Cancel") { endSharing() }
        }
        title("Paired")
        if (paired.isEmpty()) note("No computers yet.")
        for (d in paired) {
            val connected = d.getBoolean("connected")
            val battery = d.optJSONObject("battery")?.let { ", battery ${it.getInt("percent")} %" }.orEmpty()
            note(d.getString("name") + if (connected) ": connected$battery" else ": not connected")
            val id = d.getString("id")
            if (connected) {
                button("Send files to ${d.getString("name")}") {
                    sendingTo = id
                    @Suppress("DEPRECATION")
                    startActivityForResult(
                        Intent(Intent.ACTION_OPEN_DOCUMENT)
                            .addCategory(Intent.CATEGORY_OPENABLE)
                            .setType("*/*")
                            .putExtra(Intent.EXTRA_ALLOW_MULTIPLE, true),
                        PICK,
                    )
                }
                button("Send what I copied") { sendClipboard(id) }
            }
            button("Unpair ${d.getString("name")}") {
                AlertDialog.Builder(this)
                    .setTitle("Unpair ${d.getString("name")}?")
                    .setPositiveButton("Unpair") { _, _ -> ask("unpair") { put("device", id) } }
                    .setNegativeButton("Cancel", null)
                    .show()
            }
        }
        title(if (paired.isEmpty()) "Found on this wifi" else "Not paired yet")
        if (found.isEmpty()) {
            note(if (paired.isEmpty()) "Looking for computers running hubba…" else "No other computers on this wifi.")
        }
        for (d in found) {
            button("Pair with ${d.getString("name")} (${d.getString("address")})") {
                ask("pair") { put("device", d.getString("id")) }
            }
        }
        val search = s.optJSONObject("search")
        note(
            "Searching all the time. Asked ${search?.optInt("asked") ?: 0} times, " +
                "got ${search?.optInt("answers") ?: 0} answers" +
                (search?.optInt("ignored")?.takeIf { it > 0 }?.let { " and $it from elsewhere" } ?: "") + ".",
        )
        button("Search again") { ask("rescan") }
        button("Connect by address") {
            val address = EditText(this).apply { hint = "192.168.1.20" }
            AlertDialog.Builder(this)
                .setTitle("The computer's address")
                .setMessage("It is on the Devices page in hubba on the computer.")
                .setView(address)
                .setPositiveButton("Connect") { _, _ ->
                    ask("connect_to") { put("address", address.text.toString().trim()) }
                }
                .setNegativeButton("Cancel", null)
                .show()
        }
    }

    private fun transfers(s: JSONObject) {
        val all = s.list("transfers").asReversed().take(10)
        if (all.isEmpty()) return
        title("Files")
        for (t in all) {
            val way = if (t.getBoolean("incoming")) "from" else "to"
            val size = Formatter.formatShortFileSize(this, t.getLong("size"))
            val how = when (t.getString("state")) {
                "running" -> Formatter.formatShortFileSize(this, t.getDouble("speed").toLong()) + "/s"
                "failed" -> "failed: ${t.getString("why")}"
                else -> t.getString("state")
            }
            note("${t.getString("name")} $way ${t.getString("device_name")}, $size, $how")
            if (t.getString("state") == "running") {
                val bar = ProgressBar(this, null, android.R.attr.progressBarStyleHorizontal)
                bar.max = 1000
                bar.progress = (t.getLong("done") * 1000 / t.getLong("size").coerceAtLeast(1)).toInt()
                page.addView(bar)
                button("Stop") {
                    ask("cancel") {
                        put("device", t.getString("device")).put("id", t.getLong("id"))
                            .put("incoming", t.getBoolean("incoming"))
                    }
                }
            }
        }
    }

    /** The question both screens ask while pairing. Only the person answers it. */
    private fun showPairing(s: JSONObject) {
        val d = s.list("devices").firstOrNull { it.getString("pairing") != "" }
        val shows = d?.run { getString("id") + getString("code") + getBoolean("confirmed") }.orEmpty()
        if (shows == pairingShows) return
        pairingShows = shows
        pairing?.dismiss()
        pairing = null
        if (d == null) return
        val id = d.getString("id")
        val name = d.getString("name")
        val code = d.getString("code")
        val ask = AlertDialog.Builder(this).setCancelable(false)
            .setNegativeButton("No") { _, _ -> ask("reject_pair") { put("device", id) } }
        when {
            code.isEmpty() -> ask.setTitle("Pairing with $name").setMessage("Waiting for its code…")

            d.getBoolean("confirmed") ->
                ask.setTitle("Now $name").setMessage("Say on $name too that the code is\n\n$code")

            else -> ask.setTitle("Pair with $name?")
                .setMessage("Only say yes if $name shows this same code:\n\n$code")
                .setPositiveButton("The code matches, pair") { _, _ -> ask("accept_pair") { put("device", id) } }
        }
        pairing = ask.show().also {
            it.findViewById<TextView>(android.R.id.message)?.textSize = 20f
            // Not while another app covers part of the question.
            it.getButton(AlertDialog.BUTTON_POSITIVE)?.filterTouchesWhenObscured = true
        }
    }

    // --- Small things --------------------------------------------------------------------

    private fun ask(what: String, more: JSONObject.() -> Unit = {}) {
        HubbaService.ask(JSONObject().put("t", what).apply(more))
    }

    private fun sendText(device: String, text: String) {
        ask("send_text") { put("device", device).put("text", text) }
        HubbaService.running?.toast("Sent. It is on the computer's clipboard.")
    }

    private fun sendClipboard(device: String) {
        val clip = getSystemService(ClipboardManager::class.java).primaryClip
        val text = clip?.takeIf { it.itemCount > 0 }?.getItemAt(0)?.coerceToText(this)?.toString()
        if (text.isNullOrEmpty()) {
            HubbaService.running?.toast("There is no text on the clipboard.")
        } else {
            sendText(device, text)
        }
    }

    private fun endSharing() {
        sharedFiles = emptyList()
        sharedText = null
        draw()
    }

    private fun title(text: String) {
        page.addView(
            TextView(this).apply {
                this.text = text
                textSize = 20f
                setPadding(0, dp(18), 0, dp(4))
            },
        )
    }

    private fun note(text: String) {
        page.addView(
            TextView(this).apply {
                this.text = text
                textSize = 16f
                setPadding(0, dp(4), 0, dp(4))
            },
        )
    }

    private fun button(text: String, guarded: Boolean = false, press: (View) -> Unit) {
        page.addView(
            Button(this).apply {
                this.text = text
                isAllCaps = false
                filterTouchesWhenObscured = guarded
                setOnClickListener(press)
            },
        )
    }

    private fun dp(n: Int) = (n * resources.displayMetrics.density).toInt()

    companion object {
        private const val PICK = 1
    }
}
