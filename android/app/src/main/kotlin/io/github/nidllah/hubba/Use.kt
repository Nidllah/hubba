package io.github.nidllah.hubba

import android.net.TrafficStats
import android.os.Process
import android.os.SystemClock

/** What hubba has cost since it was started: the reason to have a test app. */
object Use {
    private val bytesAtStart = bytes()
    var batteryAtStart = -1
    var batteryNow = -1

    private fun bytes(): Long {
        val uid = Process.myUid()
        return TrafficStats.getUidRxBytes(uid) + TrafficStats.getUidTxBytes(uid)
    }

    fun inWords(): String {
        val on = SystemClock.elapsedRealtime() - Process.getStartElapsedRealtime()
        val minutes = on / 60_000
        val cpu = Process.getElapsedCpuTime() / 1000.0
        val data = (bytes() - bytesAtStart) / 1e6
        return "On for ${minutes / 60} h ${minutes % 60} min. " +
            "hubba used %.1f s of processor time and %.1f MB of wifi. ".format(cpu, data) +
            "The whole phone went from $batteryAtStart % to $batteryNow % battery."
    }
}
