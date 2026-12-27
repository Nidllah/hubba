package io.github.nidllah.hubba

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.pm.PackageInstaller
import android.net.Network
import android.os.Build
import android.os.Handler
import android.os.Looper
import android.os.SystemClock
import android.util.Log
import org.json.JSONArray
import org.json.JSONException
import org.json.JSONObject
import java.io.File
import java.io.FileNotFoundException
import java.io.IOException
import java.net.HttpURLConnection
import java.net.URI
import java.security.MessageDigest
import kotlin.concurrent.thread

/**
 * New versions of the app, from its releases on GitHub (`android-<version>`): the phone's
 * side of what `updater.rs` does on the computers. It looks when the app is open, and only
 * over wifi, like everything else hubba does. The person says when to download and when to
 * install.
 *
 * The file must have the checksum GitHub gives for it. After that Android itself only takes
 * an app signed with the same key as the one that is installed.
 */
object Updates {
    /** [new]: what it brings, a line each. */
    class Version(val name: String, val file: String, val size: Long, val sha256: String?, val new: List<String>)

    sealed interface State {
        data object Unknown : State
        data object Checking : State
        data object Newest : State
        class Available(val version: Version) : State
        class Downloading(val version: Version, val part: Float) : State
        /** Downloaded and checked. */
        class Ready(val version: Version) : State
        /** Android is at it. hubba is closed any moment. */
        class Installing(val version: Version) : State
        /** It wasn't the file GitHub says it is, or GitHub doesn't say. */
        class Refused(val version: Version, val why: String) : State
        class Failed(val why: String) : State
    }

    /** Set and read on the main thread, like everything that isn't a parameter. */
    var state: State = State.Unknown
        private set(value) {
            field = value
            HubbaService.tell()
        }

    val downloading get() = state is State.Downloading

    private val main = Handler(Looper.getMainLooper())
    private var lookAgain = 0L

    /** The one Android is asked to install now. Answers about an older one don't count. */
    private var session = -1

    private fun kept(context: Context) = context.getSharedPreferences("updates", Context.MODE_PRIVATE)

    fun automatic(context: Context) = kept(context).getBoolean("automatic", true)

    fun setAutomatic(context: Context, on: Boolean) {
        kept(context).edit().putBoolean("automatic", on).apply()
        lookAgain = 0
        HubbaService.tell()
    }

    /** The app is open: look for a new version, if that was a while ago. */
    fun look(context: Context) {
        val idle = state is State.Unknown || state is State.Newest || state is State.Failed || state is State.Available
        if (!idle || SystemClock.elapsedRealtime() < lookAgain || HubbaService.wifi == null) return
        if (automatic(context)) check(context)
    }

    fun check(context: Context) {
        if (state is State.Checking || state is State.Downloading || state is State.Installing) return
        lookAgain = SystemClock.elapsedRealtime() + AGAIN_AFTER_FAILING
        val wifi = HubbaService.wifi ?: return run { state = State.Failed(NO_WIFI) }
        val mine = version(context)
        state = State.Checking
        thread(name = "hubba-update") {
            val found = try {
                newest(wifi, mine)?.let { State.Available(it) } ?: State.Newest
            } catch (e: IOException) {
                failed("Couldn't reach GitHub. Check the wifi's internet and try again", e)
            } catch (e: JSONException) {
                failed("GitHub gave an answer hubba doesn't understand", e)
            }
            main.post {
                if (found !is State.Failed) lookAgain = SystemClock.elapsedRealtime() + AGAIN
                state = found
            }
        }
    }

    fun download(context: Context) {
        val version = (state as? State.Available)?.version ?: return
        if (version.sha256 == null) {
            state = State.Refused(version, "GitHub has no checksum for this file, so hubba can't tell if it is right.")
            return
        }
        val wifi = HubbaService.wifi ?: return run { state = State.Failed(NO_WIFI) }
        val file = file(context)
        state = State.Downloading(version, 0f)
        thread(name = "hubba-update") {
            val end = try {
                // It may be there already, from before Android closed the app.
                if (!file.exists() || sha256(file) != version.sha256) {
                    fetch(wifi, version, file) { part -> main.post { if (downloading) state = State.Downloading(version, part) } }
                }
                if (sha256(file) == version.sha256) {
                    State.Ready(version)
                } else {
                    file.delete()
                    State.Refused(version, "The downloaded file was not the same as the one on GitHub, so hubba threw it away.")
                }
            } catch (e: IOException) {
                file.delete()
                failed("The download failed. Check the wifi's internet and try again", e)
            }
            main.post { state = end }
        }
    }

    /**
     * Gives the file to Android, which closes hubba and puts the new one in its place. From
     * Android 12 it doesn't ask once more; before that, and when it wants to, it does.
     */
    fun install(context: Context) {
        val version = (state as? State.Ready)?.version ?: return
        val app = context.applicationContext
        state = State.Installing(version)
        thread(name = "hubba-update") {
            try {
                val installer = app.packageManager.packageInstaller
                // One that was asked about and never answered.
                installer.mySessions.forEach { installer.abandonSession(it.sessionId) }
                val how = PackageInstaller.SessionParams(PackageInstaller.SessionParams.MODE_FULL_INSTALL).apply {
                    setAppPackageName(app.packageName)
                    setSize(version.size)
                    if (Build.VERSION.SDK_INT >= 31) {
                        setRequireUserAction(PackageInstaller.SessionParams.USER_ACTION_NOT_REQUIRED)
                    }
                }
                val id = installer.createSession(how)
                main.post { session = id }
                kept(app).edit().putString("installing", version.name).commit()
                installer.openSession(id).use { s ->
                    s.openWrite("hubba", 0, version.size).use { out ->
                        file(app).inputStream().use { it.copyTo(out) }
                        s.fsync(out)
                    }
                    val answer = Intent(app, UpdateReceiver::class.java).setAction(UpdateReceiver.ANSWER)
                        .putExtra(UpdateReceiver.SESSION, id)
                    // (Android writes its answer in it, so it has to be one that can be changed.)
                    val mutable = if (Build.VERSION.SDK_INT >= 31) PendingIntent.FLAG_MUTABLE else 0
                    s.commit(PendingIntent.getBroadcast(app, id, answer, PendingIntent.FLAG_UPDATE_CURRENT or mutable).intentSender)
                }
            } catch (e: IOException) {
                main.post { state = failed("Couldn't install it", e) }
            } catch (e: SecurityException) {
                main.post { state = failed("Android didn't let hubba install it", e) }
            }
        }
    }

    /** What Android says about it. If all went well nobody hears it: this hubba is gone. */
    fun answered(context: Context, answer: Intent) {
        val version = (state as? State.Installing)?.version ?: return
        if (answer.getIntExtra(UpdateReceiver.SESSION, -1) != session) return
        when (val how = answer.getIntExtra(PackageInstaller.EXTRA_STATUS, PackageInstaller.STATUS_FAILURE)) {
            PackageInstaller.STATUS_SUCCESS -> {}

            PackageInstaller.STATUS_PENDING_USER_ACTION -> {
                // If the person goes somewhere else instead of answering, the button is still there.
                state = State.Ready(version)
                val question = if (Build.VERSION.SDK_INT >= 33) {
                    answer.getParcelableExtra(Intent.EXTRA_INTENT, Intent::class.java)
                } else {
                    @Suppress("DEPRECATION")
                    answer.getParcelableExtra(Intent.EXTRA_INTENT)
                }
                question?.let { context.startActivity(it.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)) }
            }

            // The person said no.
            PackageInstaller.STATUS_FAILURE_ABORTED -> state = State.Ready(version)

            else -> {
                Log.w(HubbaService.TAG, "not installed: $how ${answer.getStringExtra(PackageInstaller.EXTRA_STATUS_MESSAGE)}")
                state = State.Failed(
                    when (how) {
                        PackageInstaller.STATUS_FAILURE_STORAGE -> "There is no room for it on the phone."
                        PackageInstaller.STATUS_FAILURE_CONFLICT ->
                            "Android says it isn't from the same maker as the hubba you have, so it wasn't installed."
                        PackageInstaller.STATUS_FAILURE_BLOCKED -> "The phone doesn't allow it to be installed."
                        else -> "Android couldn't install it."
                    },
                )
            }
        }
    }

    /** This is the new version, and Android has just put it here. */
    fun installed(context: Context) {
        file(context).delete()
        val was = kept(context).getString("installing", null)
        kept(context).edit().remove("installing").apply()
        // (Installed in some other way: whoever did that knows.)
        if (was != version(context)) return
        val notes = context.getSystemService(NotificationManager::class.java)
        notes.createNotificationChannel(NotificationChannel(CHANNEL, "Updates", NotificationManager.IMPORTANCE_HIGH))
        val open = PendingIntent.getActivity(
            context, 0, Intent(context, MainActivity::class.java), PendingIntent.FLAG_IMMUTABLE,
        )
        notes.notify(
            CHANNEL, 0,
            Notification.Builder(context, CHANNEL)
                .setSmallIcon(R.drawable.ic_status)
                .setContentTitle("hubba is updated")
                .setContentText("You have version $was now. Tap to open it.")
                .setContentIntent(open)
                .setAutoCancel(true)
                .build(),
        )
    }

    /** The app was opened: that notification has done its work. */
    fun opened(context: Context) = context.getSystemService(NotificationManager::class.java).cancel(CHANNEL, 0)

    fun version(context: Context): String =
        context.packageManager.getPackageInfo(context.packageName, 0).versionName.orEmpty()

    private fun file(context: Context) = File(context.cacheDir, "update.apk")

    private fun failed(what: String, e: Exception): State.Failed {
        Log.w(HubbaService.TAG, what, e)
        return State.Failed("$what.")
    }

    // --- GitHub (not on the main thread) ---------------------------------------------------

    /** The newest version, if it is newer than [mine]. */
    private fun newest(wifi: Network, mine: String): Version? {
        // By their tags: in the list of releases they are among the desktop's, further down each time.
        val tags = JSONArray(read(wifi, "git/matching-refs/tags/android-"))
        val name = (0 until tags.length())
            .map { tags.getJSONObject(it).getString("ref").removePrefix("refs/tags/android-") }
            .filter { numbers(it) != null }
            .maxWithOrNull(::compare) ?: return null
        if (compare(name, mine) <= 0) return null
        val release = try {
            JSONObject(read(wifi, "releases/tags/android-$name"))
        } catch (e: FileNotFoundException) {
            Log.w(HubbaService.TAG, "$name was taken back", e)
            return null
        }
        val file = release.list("assets").firstOrNull { it.getString("name") == "hubba-android.apk" } ?: return null
        return Version(
            name, file.getString("browser_download_url"), file.getLong("size"),
            file.words("digest")?.let(::checksum), whatIsNew(release.words("body").orEmpty()),
        )
    }

    /** A wifi that was connected a moment ago often fails the first time. */
    private fun read(wifi: Network, what: String): String {
        for (wait in listOf(1_000L, 3_000L)) {
            try {
                return readOnce(wifi, what)
            } catch (e: FileNotFoundException) {
                throw e
            } catch (e: IOException) {
                Log.w(HubbaService.TAG, "asking GitHub again in a moment", e)
                Thread.sleep(wait)
            }
        }
        return readOnce(wifi, what)
    }

    private fun readOnce(wifi: Network, what: String): String {
        val c = connect(wifi, "${BuildConfig.GITHUB}/repos/Nidllah/hubba/$what")
        try {
            return c.inputStream.use { it.readBytes().decodeToString() }
        } finally {
            c.disconnect()
        }
    }

    private fun connect(wifi: Network, address: String) = (wifi.openConnection(URI(address).toURL()) as HttpURLConnection).apply {
        connectTimeout = 20_000
        readTimeout = 30_000
        setRequestProperty("User-Agent", "hubba-updater")
    }

    /** All of it, going on where it stopped when the wifi drops. */
    private fun fetch(wifi: Network, version: Version, to: File, progress: (Float) -> Unit) {
        to.delete()
        var done = 0L
        var told = 0L
        var failures = 0
        while (done < version.size) {
            try {
                val c = connect(wifi, version.file)
                c.setRequestProperty("Accept-Encoding", "identity")
                if (done > 0) c.setRequestProperty("Range", "bytes=$done-")
                try {
                    c.inputStream.use { from ->
                        // (Otherwise it sends the whole file again.)
                        val goesOn = c.responseCode == HttpURLConnection.HTTP_PARTIAL
                        if (!goesOn) done = 0
                        java.io.FileOutputStream(to, goesOn).use { out ->
                            val some = ByteArray(64 * 1024)
                            while (true) {
                                val n = from.read(some)
                                if (n < 0) break
                                done += n
                                if (done > version.size) throw FileNotFoundException("longer than GitHub says")
                                out.write(some, 0, n)
                                val now = SystemClock.elapsedRealtime()
                                if (now - told > 250) {
                                    told = now
                                    progress(done.toFloat() / version.size)
                                }
                            }
                        }
                    }
                } finally {
                    c.disconnect()
                }
                if (done < version.size) throw IOException("it stopped after $done")
            } catch (e: FileNotFoundException) {
                // It isn't there, so it doesn't help to ask again.
                throw e
            } catch (e: IOException) {
                if (++failures > 5) throw e
                Log.w(HubbaService.TAG, "the download goes on in a moment", e)
                Thread.sleep(2_000)
            }
        }
    }

    // --- What GitHub's answers mean --------------------------------------------------------

    /** "0.10.2" as numbers, or null for anything else ("test-3"). */
    private fun numbers(version: String): List<Int>? =
        version.split('.').map { it.toIntOrNull() ?: return null }.takeIf { it.size == 3 }

    fun compare(a: String, b: String): Int {
        val (x, y) = (numbers(a) ?: listOf(0, 0, 0)) to (numbers(b) ?: listOf(0, 0, 0))
        return x.zip(y).map { (m, n) -> m.compareTo(n) }.firstOrNull { it != 0 } ?: 0
    }

    private fun checksum(digest: String): String? =
        digest.removePrefix("sha256:").lowercase().takeIf { Regex("[0-9a-f]{64}").matches(it) && digest.startsWith("sha256:") }

    /** The points of the release notes, without Markdown's marks. */
    fun whatIsNew(notes: String): List<String> {
        val points = mutableListOf<String>()
        var inPoint = false
        for (line in notes.lines()) {
            when {
                line.startsWith("- ") -> points += line.drop(2).trim()
                inPoint && line.startsWith("  ") -> points[points.size - 1] += " " + line.trim()
            }
            inPoint = line.startsWith("- ") || inPoint && line.startsWith("  ")
        }
        return points.map { it.replace("**", "").replace("`", "") }
    }

    private fun sha256(file: File): String {
        val sum = MessageDigest.getInstance("SHA-256")
        file.inputStream().use { from ->
            val some = ByteArray(64 * 1024)
            while (true) {
                val n = from.read(some)
                if (n < 0) break
                sum.update(some, 0, n)
            }
        }
        return sum.digest().joinToString("") { "%02x".format(it) }
    }

    private const val CHANNEL = "updates"
    private const val NO_WIFI = "hubba only looks for updates on wifi. Connect to one and try again."
    /** As often as on the computers, in milliseconds. */
    private const val AGAIN = 6 * 60 * 60_000L
    private const val AGAIN_AFTER_FAILING = 60_000L
}

/** Hears from Android how the update went, and in the new version that it is there. */
class UpdateReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        when (intent.action) {
            ANSWER -> Updates.answered(context, intent)
            Intent.ACTION_MY_PACKAGE_REPLACED -> Updates.installed(context)
        }
    }

    companion object {
        const val ANSWER = "io.github.nidllah.hubba.INSTALL_ANSWER"
        const val SESSION = "session"
    }
}
