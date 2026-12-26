package io.github.nidllah.hubba

import android.content.Context
import android.net.Uri
import android.util.Log
import org.json.JSONArray
import org.json.JSONException
import org.json.JSONObject
import java.io.File
import java.io.IOException

/** What was sent and received lately ("Latest"), kept in a small file. On the main thread only. */
class History(folder: File) {
    enum class How { PREPARING, MOVING, DONE, FAILED }

    /** Files picked together are one entry. */
    class Entry(
        /** For what is being sent: the name of its folder (see [Outgoing]). */
        val id: String,
        val incoming: Boolean,
        /** "Tickets.pdf", "3 pictures". */
        val what: String,
        val device: String,
        val deviceName: String,
        val at: Long,
        var how: How,
        var files: Int = 1,
        /** A file that came: where it is, to open it. */
        val place: Uri? = null,
        val type: String? = null,
        var why: String = "",
    ) {
        /** The files that are there, by their number in hubba. */
        val there = mutableSetOf<Long>()
        /** From 0 to 1, while it moves. */
        var part = 0f

        /** What can be told of it later. */
        internal fun save() = JSONObject()
            .put("id", id).put("incoming", incoming).put("what", what)
            .put("device", device).put("device_name", deviceName).put("at", at)
            .put("how", how.name).put("files", files).put("place", place?.toString())
            .put("type", type).put("why", why).put("there", JSONArray(there))
    }

    private val file = File(folder, "history.json")
    private val all = ArrayDeque<Entry>()

    /** Newest first. */
    val entries: List<Entry> get() = all

    init {
        try {
            if (file.exists()) {
                val saved = JSONArray(file.readText())
                for (i in 0 until saved.length()) all += read(saved.getJSONObject(i))
            }
        } catch (e: IOException) {
            Log.w(HubbaService.TAG, "can't read the history", e)
        } catch (e: JSONException) {
            Log.w(HubbaService.TAG, "the history is damaged", e)
        } catch (e: IllegalArgumentException) {
            Log.w(HubbaService.TAG, "the history is from another version", e)
        }
        // The app was closed before they were copied: they never left the other app.
        all.filter { it.how == How.PREPARING }.forEach {
            it.how = How.FAILED
            it.why = "hubba was closed"
        }
    }

    private fun read(e: JSONObject) = Entry(
        id = e.getString("id"),
        incoming = e.getBoolean("incoming"),
        what = e.getString("what"),
        device = e.getString("device"),
        deviceName = e.getString("device_name"),
        at = e.getLong("at"),
        how = How.valueOf(e.getString("how")),
        files = e.getInt("files"),
        place = e.optString("place").takeIf { it.isNotEmpty() }?.let(Uri::parse),
        type = e.optString("type").takeIf { it.isNotEmpty() },
        why = e.optString("why"),
    ).apply {
        val done = e.getJSONArray("there")
        for (i in 0 until done.length()) there += done.getLong(i)
    }

    fun add(entry: Entry) {
        all.removeAll { it.id == entry.id }
        all.addFirst(entry)
        while (all.size > MOST) all.removeLast()
        save()
    }

    fun get(id: String) = all.firstOrNull { it.id == id }

    fun changed(entry: Entry, change: Entry.() -> Unit) {
        entry.change()
        save()
    }

    /** How the files on their way are doing, from hubba's list of them. */
    fun follow(transfers: List<JSONObject>) {
        var changed = false
        val out = transfers.filter { !it.getBoolean("incoming") }.groupBy { batch(it) }
        for (e in all) {
            if (e.incoming || (e.how != How.MOVING && e.how != How.PREPARING)) continue
            val now = out[e.id].orEmpty()
            // Not handed over yet.
            if (now.isEmpty() && e.how == How.PREPARING) continue
            val before = e.there.size
            now.filter { it.getString("state") == "done" }.mapTo(e.there) { it.getLong("id") }
            changed = changed || e.there.size != before || e.how != How.MOVING
            e.how = How.MOVING
            val moving = now.filter { it.getString("state") in UNFINISHED }
            if (moving.isNotEmpty()) {
                val each = moving.sumOf { part(it).toDouble() }
                e.part = ((e.there.size + each) / e.files.coerceAtLeast(1)).toFloat()
                continue
            }
            changed = true
            if (e.there.size >= e.files) {
                e.how = How.DONE
            } else {
                e.how = How.FAILED
                e.why = now.firstOrNull { it.getString("state") == "failed" }?.getString("why").orEmpty()
                if (now.any { it.getString("state") == "cancelled" }) e.why = "Stopped"
            }
        }
        if (changed) save()
    }

    private fun save() {
        val text = JSONArray(all.map { it.save() }).toString()
        try {
            val half = File(file.path + ".new")
            half.writeText(text)
            if (!half.renameTo(file)) throw IOException("can't replace it")
        } catch (e: IOException) {
            Log.w(HubbaService.TAG, "can't save the history", e)
        }
    }

    companion object {
        private const val MOST = 30
        val UNFINISHED = setOf("waiting", "running")

        /** Which files were picked together: the folder above theirs in [Outgoing]. */
        fun batch(transfer: JSONObject): String =
            File(transfer.optString("path")).parentFile?.parentFile?.name.orEmpty()

        fun part(transfer: JSONObject): Float =
            transfer.getLong("done").toFloat() / transfer.getLong("size").coerceAtLeast(1)
    }
}
