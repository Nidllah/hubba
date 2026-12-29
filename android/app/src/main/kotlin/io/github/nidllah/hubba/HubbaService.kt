package io.github.nidllah.hubba

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.BroadcastReceiver
import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.content.pm.ServiceInfo
import android.net.ConnectivityManager
import android.net.LinkProperties
import android.net.Network
import android.net.NetworkCapabilities
import android.net.NetworkRequest
import android.net.Uri
import android.net.wifi.WifiManager
import android.os.BatteryManager
import android.os.Build
import android.os.Handler
import android.os.IBinder
import android.os.Looper
import android.os.PowerManager
import android.provider.Settings
import android.util.Log
import org.json.JSONArray
import org.json.JSONObject
import java.io.File
import java.net.Inet4Address
import java.util.UUID
import java.util.concurrent.Executors
import java.util.concurrent.atomic.AtomicInteger
import kotlin.concurrent.thread

/**
 * Keeps hubba connected while the app is open, and until what is on its way has come
 * across. Then it rests: nothing runs until the app is opened again.
 */
class HubbaService : Service() {
    private val files = Executors.newSingleThreadExecutor()
    private lateinit var outgoing: Outgoing
    private lateinit var received: Received
    private lateinit var awake: PowerManager.WakeLock
    /** Until it rests: a phone that dozes off first would keep hubba on for hours. */
    private lateinit var leaving: PowerManager.WakeLock
    private lateinit var wifiAwake: WifiManager.WifiLock
    private val networks = LinkedHashMap<Network, LinkProperties>()

    @Volatile
    private var stopping = false

    /** Files being copied to or from the phone's own folders. */
    private val copying = AtomicInteger()

    private fun inFiles(job: () -> Unit) {
        copying.incrementAndGet()
        files.execute {
            try {
                job()
            } finally {
                copying.decrementAndGet()
            }
        }
    }

    /** The app was left. Rest, unless something is still on its way. */
    private val rest = object : Runnable {
        override fun run() {
            val here = state.list("devices").filter { it.getBoolean("connected") }.map { it.getString("id") }
            val moving = state.list("transfers").any {
                when (it.getString("state")) {
                    "running" -> true
                    // For a computer that isn't here it can wait for days: next time, then.
                    "waiting" -> it.getString("device") in here
                    else -> false
                }
            }
            if (moving || copying.get() > 0 || Updates.downloading) {
                main.postDelayed(this, 5_000)
            } else {
                resting = true
                stopSelf()
            }
        }
    }

    override fun onBind(intent: Intent?): IBinder? = null

    override fun onCreate() {
        super.onCreate()
        val notes = getSystemService(NotificationManager::class.java)
        notes.createNotificationChannel(
            NotificationChannel(RUNNING, "hubba is on", NotificationManager.IMPORTANCE_LOW),
        )
        notes.createNotificationChannel(
            NotificationChannel(ARRIVED, "Received", NotificationManager.IMPORTANCE_DEFAULT),
        )
        try {
            startForeground(1, running(STARTING), ServiceInfo.FOREGROUND_SERVICE_TYPE_CONNECTED_DEVICE)
        } catch (e: IllegalStateException) {
            // Android restarted us at a moment when it doesn't allow this.
            Log.w(TAG, "can't run in the background now", e)
            stopSelf()
            return
        }
        outgoing = Outgoing(this)
        received = Received(this)
        val power = getSystemService(PowerManager::class.java)
        awake = power.newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "hubba:files")
            .apply { setReferenceCounted(false) }
        leaving = power.newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "hubba:leaving")
            .apply { setReferenceCounted(false) }
        @Suppress("DEPRECATION") // What replaces it only works while the screen is on.
        wifiAwake = getSystemService(WifiManager::class.java)
            .createWifiLock(WifiManager.WIFI_MODE_FULL_HIGH_PERF, "hubba:files")
            .apply { setReferenceCounted(false) }

        val arrivals = received.folder
        arrivals.mkdirs()
        val name = Settings.Global.getString(contentResolver, Settings.Global.DEVICE_NAME)
        home(this)
        val wrong = Native.start(arrivals.path, name ?: Build.MODEL)
        if (wrong != null) {
            problem = wrong
            stopSelf()
            return
        }
        problem = null
        val old = history(this)
        inFiles { received.saveLeftovers { main.post { old.add(it) } } }
        watchNetworks()
        registerReceiver(this.power, IntentFilter(Intent.ACTION_BATTERY_CHANGED))
        running = this
        main.postDelayed(settle, SETTLING)
        thread(name = "hubba-changes") { follow() }
    }

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        if (intent?.action == STOP) {
            off = true
            stopSelf()
        }
        return START_NOT_STICKY
    }

    override fun onDestroy() {
        stopping = true
        main.removeCallbacks(rest)
        main.removeCallbacks(settle)
        if (running === this) {
            running = null
            settled = false
            unregisterReceiver(power)
            val connectivity = getSystemService(ConnectivityManager::class.java)
            connectivity.unregisterNetworkCallback(networkCallback)
            connectivity.bindProcessToNetwork(null)
            stayAwake(false)
            if (leaving.isHeld) leaving.release()
            Native.stop()
            state = JSONObject()
            tell()
        }
        files.shutdown()
        super.onDestroy()
    }

    /**
     * Copy what the person picked (other apps' files can't be read later), then send it.
     * Returns its number in the history.
     */
    fun send(device: String, name: String, picked: List<Uri>): String {
        val history = history(this)
        val entry = History.Entry(
            id = UUID.randomUUID().toString(), incoming = false, what = outgoing.describe(picked),
            device = device, deviceName = name, at = System.currentTimeMillis(),
            how = History.How.PREPARING, files = picked.size,
        )
        history.add(entry)
        tell()
        inFiles {
            val copies = picked.mapIndexedNotNull { i, from -> outgoing.copy(from, entry.id, i) }
            main.post {
                history.changed(entry) {
                    files = copies.size
                    if (copies.isEmpty()) {
                        how = History.How.FAILED
                        why = "hubba wasn't allowed to read it"
                    }
                }
                val lost = picked.size - copies.size
                if (lost > 0 && copies.isNotEmpty()) toast("Couldn't read $lost of the ${picked.size} files")
                tell()
            }
            if (copies.isNotEmpty()) {
                val paths = JSONArray(copies.map { it.path })
                ask(JSONObject().put("t", "send_files").put("device", device).put("files", paths))
            }
        }
        return entry.id
    }

    /** Put [text] on the computer's clipboard. */
    fun sendText(device: String, name: String, text: String) {
        ask(JSONObject().put("t", "send_text").put("device", device).put("text", text))
        history(this).add(
            History.Entry(
                id = UUID.randomUUID().toString(), incoming = false, what = "Copied text",
                device = device, deviceName = name, at = System.currentTimeMillis(), how = History.How.DONE,
            ),
        )
        tell()
    }

    // --- What changes in hubba -----------------------------------------------------------

    private fun follow() {
        var seen = -1L
        while (!stopping) {
            seen = Native.await(seen, 60_000)
            if (stopping) break
            Boards.refresh()
            val happened = JSONArray(Native.happened())
            for (i in 0 until happened.length()) handle(happened.getJSONObject(i))
            val now = JSONObject(Native.state())
            main.post {
                if (stopping) return@post
                state = now
                Chat.read()
                if (now.optJSONObject("network") != null) settled = true
                history(this).follow(now.list("transfers"))
                val moving = now.list("transfers").filter { it.getString("state") == "running" }
                stayAwake(moving.isNotEmpty())
                val sending = now.list("transfers")
                    .any { !it.getBoolean("incoming") && it.getString("state") in History.UNFINISHED }
                if (wasSending && !sending && !stopping) inFiles(outgoing::clearOld)
                wasSending = sending
                changed()
            }
        }
    }

    /** The notification and the screens show what is so now. */
    private fun changed() {
        val text = summary(state)
        if (text != shown) {
            shown = text
            getSystemService(NotificationManager::class.java).notify(1, running(text))
        }
        tell()
    }

    private var shown = ""

    /** (At first: some may be left from last time.) */
    private var wasSending = true

    private fun handle(what: JSONObject) {
        when (what.getString("t")) {
            "file" -> inFiles {
                val from = what.getString("from")
                val entry = received.save(File(what.getString("path")), what.getString("name"), from, null)
                main.post {
                    entry?.let(history(this)::add)
                    tell()
                }
            }

            "clipboard" -> main.post {
                val text = what.getString("text")
                getSystemService(ClipboardManager::class.java)
                    .setPrimaryClip(ClipData.newPlainText("hubba", text))
                toast("Text from your computer is on the clipboard")
            }
        }
    }

    private fun summary(s: JSONObject): String {
        s.optJSONObject("network") ?: return if (waking) STARTING else "Not on wifi"
        val connected = s.list("devices").filter { it.getBoolean("paired") && it.getBoolean("connected") }
        return when {
            connected.isEmpty() -> "No computer connected"
            else -> "Connected to " + connected.joinToString { it.getString("name") }
        }
    }

    private fun running(text: String): Notification {
        val open = PendingIntent.getActivity(
            this, 0, Intent(this, MainActivity::class.java), PendingIntent.FLAG_IMMUTABLE,
        )
        val stop = PendingIntent.getService(
            this, 0, Intent(this, HubbaService::class.java).setAction(STOP), PendingIntent.FLAG_IMMUTABLE,
        )
        return Notification.Builder(this, RUNNING)
            .setSmallIcon(R.drawable.ic_status)
            .setContentTitle("hubba")
            .setContentText(text)
            .setContentIntent(open)
            .setOngoing(true)
            .addAction(Notification.Action.Builder(null, "Turn off", stop).build())
            .build()
    }

    /** The phone may not doze off in the middle of a file. */
    private fun stayAwake(on: Boolean) {
        if (on) {
            // (Asked for again as long as the file moves; the limit is for when it stops.)
            awake.acquire(60_000)
            wifiAwake.acquire()
        } else {
            if (awake.isHeld) awake.release()
            if (wifiAwake.isHeld) wifiAwake.release()
        }
    }

    // --- What only Android knows ---------------------------------------------------------

    private val power = object : BroadcastReceiver() {
        override fun onReceive(context: Context, intent: Intent) {
            val level = intent.getIntExtra(BatteryManager.EXTRA_LEVEL, -1)
            val scale = intent.getIntExtra(BatteryManager.EXTRA_SCALE, 100)
            if (level < 0 || scale <= 0) return
            val percent = level * 100 / scale
            Native.battery(percent, intent.getIntExtra(BatteryManager.EXTRA_PLUGGED, 0) != 0)
        }
    }

    private val networkCallback = object : ConnectivityManager.NetworkCallback() {
        override fun onLinkPropertiesChanged(network: Network, properties: LinkProperties) {
            networks[network] = properties
            networksChanged()
        }

        override fun onLost(network: Network) {
            networks.remove(network)
            networksChanged()
        }
    }

    /** No wifi has turned up since hubba started, so there is none. */
    private val settle = Runnable {
        settled = true
        changed()
    }

    private fun watchNetworks() {
        val local = NetworkRequest.Builder()
            .addTransportType(NetworkCapabilities.TRANSPORT_WIFI)
            .addTransportType(NetworkCapabilities.TRANSPORT_ETHERNET)
            .build()
        getSystemService(ConnectivityManager::class.java)
            .registerNetworkCallback(local, networkCallback, main)
        networksChanged()
    }

    private fun networksChanged() {
        val connectivity = getSystemService(ConnectivityManager::class.java)
        // Everything hubba does goes over the wifi, never over the mobile network, also
        // when the phone would rather use that (a wifi without internet).
        connectivity.bindProcessToNetwork(networks.keys.lastOrNull())
        // A connection's number starts over when the phone does.
        val boot = Settings.Global.getInt(contentResolver, Settings.Global.BOOT_COUNT, 0)
        val list = JSONArray()
        for ((network, p) in networks) {
            val router = p.routes.firstOrNull {
                it.isDefaultRoute && it.gateway is Inet4Address && it.gateway?.isAnyLocalAddress == false
            } ?: continue
            val cable = connectivity.getNetworkCapabilities(network)
                ?.hasTransport(NetworkCapabilities.TRANSPORT_ETHERNET) == true
            list.put(
                JSONObject()
                    .put("adapter", p.interfaceName ?: continue)
                    .put("router", router.gateway?.hostAddress)
                    .put("connection", "$boot:${network.networkHandle}")
                    .put("kind", if (cable) "cable" else "wifi"),
            )
        }
        Native.networks(list.toString())?.let { Log.w(TAG, "networks: $it") }
    }

    companion object {
        const val TAG = "hubba"
        const val ARRIVED = "arrived"
        private const val RUNNING = "running"
        private const val STOP = "stop"
        private const val STARTING = "Starting"
        /** Finding out which wifi the phone is on takes a moment, in milliseconds. */
        private const val SETTLING = 2_000L
        private val main = Handler(Looper.getMainLooper())

        /** Set and read on the main thread, like everything below. */
        var running: HubbaService? = null
            private set
        var state = JSONObject()
            private set
        var problem: String? = null
            private set

        /** hubba has had the time to find the wifi, if there is one. */
        private var settled = false

        /** It has just started, and doesn't know yet whether there is a wifi. */
        val waking get() = problem == null && !settled

        /** What everything hubba does goes over. */
        val wifi: Network? get() = running?.networks?.keys?.lastOrNull()

        /** There is no wifi. Not said while [waking]: it would be wrong most of the time. */
        val noWifi get() = settled && state.length() > 0 && state.optJSONObject("network") == null

        private var history: History? = null

        fun history(context: Context): History =
            history ?: History(context.applicationContext.filesDir).also { history = it }

        /** The screens that are open: called after every change. */
        private val screens = mutableListOf<() -> Unit>()

        fun tell() = screens.toList().forEach { it() }

        /** Where hubba keeps everything: its settings, the boards. */
        private fun home(context: Context) = Native.home(File(context.filesDir, "hubba").path)

        /** hubba starts, if it rested, and [screen] hears of every change. */
        fun open(context: Context, screen: () -> Unit) {
            home(context)
            screens += screen
            off = false
            start(context)
            if (screens.size > 1) return
            val hear = hearing ?: context.applicationContext.getSystemService(WifiManager::class.java)
                .createMulticastLock("hubba:find").apply { setReferenceCounted(false) }
            hearing = hear
            hear.acquire()
            search.run()
        }

        /** The person had turned it off, in the notification. */
        fun turnOn(context: Context) {
            off = false
            start(context)
        }

        /** They did, and it stays off until they say otherwise or open the app again. */
        var off = false
            private set

        /** Without it Android keeps "here I am" from computers to itself, to save power. */
        private var hearing: WifiManager.MulticastLock? = null

        /** See [leave]. */
        fun close(screen: () -> Unit, picking: Boolean) {
            screens -= screen
            if (screens.isNotEmpty()) return
            main.removeCallbacks(search)
            hearing?.release()
            leave(picking)
        }

        /**
         * While the person looks and a computer isn't here yet, or they want a new one:
         * more often than the network service looks for it by itself. And for a new version of
         * the app, now and then.
         */
        private val search = object : Runnable {
            override fun run() {
                running?.let(Updates::look)
                if (searchForNew || devices().any { it.paired && !it.connected }) searchNow()
                main.postDelayed(this, 5_000)
            }
        }

        /** The person is adding a computer. */
        var searchForNew = false

        fun searchNow() {
            if (running != null && state.optJSONObject("network") != null) ask(JSONObject().put("t", "rescan"))
        }

        fun devices(): List<Device> = state.list("devices").map(::Device)

        private var resting = false

        /** The app is open. */
        private fun start(context: Context) {
            running?.let {
                main.removeCallbacks(it.rest)
                if (it.leaving.isHeld) it.leaving.release()
            }
            if (running != null && !resting) return
            resting = false
            context.startForegroundService(Intent(context, HubbaService::class.java))
        }

        /**
         * The app isn't open any more. It may only have been for a moment, or to pick a
         * file, which can take longer ([picking]).
         */
        private fun leave(picking: Boolean) {
            val it = running ?: return
            main.removeCallbacks(it.rest)
            main.postDelayed(it.rest, if (picking) 600_000 else 60_000)
            if (!picking) it.leaving.acquire(70_000)
        }

        fun ask(what: JSONObject) {
            Native.ask(what.toString())?.let { Log.w(TAG, "ask: $it") }
        }
    }

    fun toast(text: String) {
        main.post { android.widget.Toast.makeText(this, text, android.widget.Toast.LENGTH_LONG).show() }
    }
}

fun JSONObject.list(name: String): List<JSONObject> {
    val a = optJSONArray(name) ?: return emptyList()
    return (0 until a.length()).map(a::getJSONObject)
}

/** A computer, as hubba tells of it (`phone::device` in the Rust code). */
class Device(d: JSONObject) {
    val id: String = d.getString("id")
    val name: String = d.getString("name")
    val paired = d.getBoolean("paired")
    val connected = d.getBoolean("connected")
    val address: String = d.optString("address")
    /** "outgoing" or "incoming" while pairing, otherwise empty. */
    val pairing: String = d.getString("pairing")
    /** What both screens show then. Empty until it is known. */
    val code: String = d.getString("code")
    /** The person said here that the codes match. */
    val confirmed = d.getBoolean("confirmed")
    /** Of a laptop, in percent. */
    val battery: Int? = d.optJSONObject("battery")?.getInt("percent")
}
