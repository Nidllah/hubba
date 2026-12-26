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
import java.util.concurrent.Executors
import kotlin.concurrent.thread

/** Keeps hubba connected, also when the app isn't open, until the person turns it off. */
class HubbaService : Service() {
    private val files = Executors.newSingleThreadExecutor()
    private lateinit var outgoing: Outgoing
    private lateinit var received: Received
    private lateinit var awake: PowerManager.WakeLock
    private lateinit var wifiAwake: WifiManager.WifiLock
    private val networks = LinkedHashMap<Network, LinkProperties>()

    @Volatile
    private var stopping = false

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
            startForeground(1, running("Starting"), ServiceInfo.FOREGROUND_SERVICE_TYPE_CONNECTED_DEVICE)
        } catch (e: IllegalStateException) {
            // Android restarted us at a moment when it doesn't allow this.
            Log.w(TAG, "can't run in the background now", e)
            stopSelf()
            return
        }
        outgoing = Outgoing(this)
        received = Received(this)
        awake = getSystemService(PowerManager::class.java)
            .newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "hubba:files")
            .apply { setReferenceCounted(false) }
        @Suppress("DEPRECATION") // What replaces it only works while the screen is on.
        wifiAwake = getSystemService(WifiManager::class.java)
            .createWifiLock(WifiManager.WIFI_MODE_FULL_HIGH_PERF, "hubba:files")
            .apply { setReferenceCounted(false) }

        val arrivals = received.folder
        arrivals.mkdirs()
        val name = Settings.Global.getString(contentResolver, Settings.Global.DEVICE_NAME)
        val wrong = Native.start(File(filesDir, "hubba").path, arrivals.path, name ?: Build.MODEL)
        if (wrong != null) {
            problem = wrong
            stopSelf()
            return
        }
        problem = null
        files.execute(received::saveLeftovers)
        watchNetworks()
        registerReceiver(power, IntentFilter(Intent.ACTION_BATTERY_CHANGED))
        running = this
        thread(name = "hubba-changes") { follow() }
    }

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        if (intent?.action == STOP) stopSelf()
        return START_STICKY
    }

    override fun onDestroy() {
        stopping = true
        if (running === this) {
            running = null
            unregisterReceiver(power)
            val connectivity = getSystemService(ConnectivityManager::class.java)
            connectivity.unregisterNetworkCallback(networkCallback)
            connectivity.bindProcessToNetwork(null)
            stayAwake(false)
            Native.stop()
            state = JSONObject()
            tell()
        }
        files.shutdown()
        super.onDestroy()
    }

    /** Copy what the person picked (other apps' files can't be read later), then send it. */
    fun send(device: String, picked: List<Uri>) {
        files.execute {
            val copies = picked.mapNotNull(outgoing::copy)
            if (copies.size < picked.size) toast("Couldn't read ${picked.size - copies.size} of the files")
            if (copies.isNotEmpty()) {
                val paths = JSONArray(copies.map { it.path })
                ask(JSONObject().put("t", "send_files").put("device", device).put("files", paths))
            }
        }
    }

    // --- What changes in hubba -----------------------------------------------------------

    private fun follow() {
        var seen = -1L
        while (!stopping) {
            seen = Native.await(seen, 60_000)
            if (stopping) break
            val happened = JSONArray(Native.happened())
            for (i in 0 until happened.length()) handle(happened.getJSONObject(i))
            val now = JSONObject(Native.state())
            main.post {
                if (stopping) return@post
                state = now
                val moving = now.list("transfers").filter { it.getString("state") == "running" }
                stayAwake(moving.isNotEmpty())
                val sending = now.list("transfers")
                    .any { !it.getBoolean("incoming") && it.getString("state") in UNFINISHED }
                if (!sending) files.execute(outgoing::clearOld)
                val text = summary(now)
                if (text != shown) {
                    shown = text
                    getSystemService(NotificationManager::class.java).notify(1, running(text))
                }
                tell()
            }
        }
    }

    private var shown = ""

    private fun handle(what: JSONObject) {
        when (what.getString("t")) {
            "file" -> files.execute {
                received.save(File(what.getString("path")), what.getString("name"), what.getString("from"))
            }

            "clipboard" -> main.post {
                val text = what.getString("text")
                getSystemService(ClipboardManager::class.java)
                    .setPrimaryClip(ClipData.newPlainText("hubba", text))
                toast("Text from your computer is on the clipboard")
            }

            // The notification that is there anyway says it (see summary).
            "network" -> {}
        }
    }

    private fun summary(s: JSONObject): String {
        val network = s.optJSONObject("network") ?: return "Not on wifi"
        val connected = s.list("devices").filter { it.getBoolean("paired") && it.getBoolean("connected") }
        return when {
            network.getString("state") == "new" -> "Hiding: open hubba and say if this wifi is yours"
            network.getString("state") == "not_trusted" -> "Hiding on this wifi"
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
            if (Use.batteryAtStart < 0) Use.batteryAtStart = percent
            Use.batteryNow = percent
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
        private val UNFINISHED = setOf("waiting", "running")
        private val main = Handler(Looper.getMainLooper())

        /** Set and read on the main thread, like everything below. */
        var running: HubbaService? = null
            private set
        var state = JSONObject()
            private set
        var problem: String? = null
            private set

        /** The screen, while it is open: called after every change. */
        var onChange: (() -> Unit)? = null

        private fun tell() = onChange?.invoke()

        fun start(context: Context) {
            context.startForegroundService(Intent(context, HubbaService::class.java))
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
