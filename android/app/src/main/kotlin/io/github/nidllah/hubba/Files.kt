package io.github.nidllah.hubba

import android.app.Notification
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.ContentResolver
import android.content.ContentValues
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.os.Environment
import android.provider.MediaStore
import android.provider.OpenableColumns
import android.util.Log
import android.webkit.MimeTypeMap
import java.io.File
import java.io.IOException
import java.util.UUID

/** Files on their way out: copies, since hubba reads real files and may need them again. */
class Outgoing(private val context: Context) {
    private val folder = File(context.cacheDir, "outgoing")

    fun copy(from: Uri): File? {
        // Only what another app hands out itself, never a path (into hubba's own files).
        if (from.scheme != ContentResolver.SCHEME_CONTENT) return null
        val place = File(folder, UUID.randomUUID().toString())
        val file = File(place, name(from))
        return try {
            place.mkdirs()
            val input = context.contentResolver.openInputStream(from) ?: return null
            input.use { i -> file.outputStream().use { o -> i.copyTo(o) } }
            file
        } catch (e: IOException) {
            Log.w(HubbaService.TAG, "can't read $from", e)
            place.deleteRecursively()
            null
        } catch (e: SecurityException) {
            Log.w(HubbaService.TAG, "not allowed to read $from", e)
            place.deleteRecursively()
            null
        }
    }

    private fun name(of: Uri): String {
        val asked = context.contentResolver
            .query(of, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)
            ?.use { if (it.moveToFirst()) it.getString(0) else null }
        val name = asked.orEmpty().substringAfterLast('/').trim()
        return if (name.isEmpty() || name.startsWith(".")) "file$name" else name
    }

    /** Nothing is being sent. (One picked a moment ago may not have started yet.) */
    fun clearOld() {
        val before = System.currentTimeMillis() - 60_000
        folder.listFiles()?.filter { it.lastModified() < before }?.forEach { it.deleteRecursively() }
    }
}

/** Files that arrived: from hubba's own folder to the phone's Downloads. */
class Received(private val context: Context) {
    val folder = File(context.filesDir, "arrivals")

    /** Files that came just before the app was closed. (Half ones start with a dot.) */
    fun saveLeftovers() {
        folder.listFiles()?.filter { it.isFile && !it.name.startsWith(".") }
            ?.forEach { save(it, it.name, null) }
    }

    fun save(file: File, name: String, from: String?) {
        if (!file.exists()) return
        val type = MimeTypeMap.getSingleton()
            .getMimeTypeFromExtension(file.extension.lowercase()) ?: "application/octet-stream"
        val files = context.contentResolver
        val values = ContentValues().apply {
            put(MediaStore.Downloads.DISPLAY_NAME, name)
            put(MediaStore.Downloads.MIME_TYPE, type)
            put(MediaStore.Downloads.RELATIVE_PATH, Environment.DIRECTORY_DOWNLOADS + "/hubba")
            put(MediaStore.Downloads.IS_PENDING, 1)
        }
        val place = try {
            files.insert(MediaStore.Downloads.EXTERNAL_CONTENT_URI, values)
        } catch (e: IllegalArgumentException) {
            Log.w(HubbaService.TAG, "no place for $name", e)
            null
        }
        try {
            if (place == null) throw IOException("no place in Downloads")
            val out = files.openOutputStream(place) ?: throw IOException("can't write")
            out.use { o -> file.inputStream().use { it.copyTo(o) } }
            files.update(place, ContentValues().apply { put(MediaStore.Downloads.IS_PENDING, 0) }, null, null)
            file.delete()
            val view = Intent(Intent.ACTION_VIEW).setDataAndType(place, type)
                .addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
            tell(name, "From ${from ?: "your computer"}, in Download/hubba. Tap to open.", view)
        } catch (e: IOException) {
            // The file stays: the next start tries again.
            Log.w(HubbaService.TAG, "can't save $name", e)
            place?.let { files.delete(it, null, null) }
            tell(name, "It arrived but couldn't be put in Downloads. Is the phone full?", null)
        }
    }

    private fun tell(title: String, text: String, open: Intent?) {
        val id = title.hashCode()
        val note = Notification.Builder(context, HubbaService.ARRIVED)
            .setSmallIcon(R.drawable.ic_status)
            .setContentTitle(title)
            .setContentText(text)
            .setAutoCancel(true)
        if (open != null) {
            note.setContentIntent(
                PendingIntent.getActivity(
                    context, id, open, PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
                ),
            )
        }
        context.getSystemService(NotificationManager::class.java).notify("file", id, note.build())
    }
}
