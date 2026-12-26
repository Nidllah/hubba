package io.github.nidllah.hubba

/**
 * hubba's network service, the same code as on the computers (`plugins/devices` through
 * `android/native`). Texts are JSON, described in `plugins/devices/src/phone.rs`.
 */
object Native {
    init {
        System.loadLibrary("hubba")
    }

    /** Returns what went wrong, or null. */
    external fun start(data: String, arrivals: String, name: String): String?

    external fun stop()

    external fun networks(networks: String): String?

    external fun battery(percent: Int, charging: Boolean)

    external fun ask(ask: String): String?

    /** Sleeps until something changed after [seen]. Returns what to pass next time. */
    external fun await(seen: Long, mostMs: Long): Long

    external fun state(): String

    external fun happened(): String

    /** A theme to draw with ([Look]), described in `android/native/src/look.rs`. */
    external fun look(theme: String): String?

    /** A font or a picture of it. */
    external fun lookFile(theme: String, name: String): ByteArray?
}
