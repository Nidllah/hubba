package io.github.nidllah.hubba

/**
 * hubba's network service and task boards, the same code as on the computers
 * (`plugins/devices` and `plugins/tasks`, through `android/native`). Texts are JSON,
 * described in each one's `src/phone.rs`.
 */
object Native {
    init {
        System.loadLibrary("hubba")
    }

    /** The app's own folder: before anything else. */
    external fun home(data: String)

    /** Returns what went wrong, or null. */
    external fun start(arrivals: String, name: String): String?

    external fun stop()

    external fun networks(networks: String): String?

    external fun battery(percent: Int, charging: Boolean)

    external fun ask(ask: String): String?

    /** Sleeps until something changed after [seen]. Returns what to pass next time. */
    external fun await(seen: Long, mostMs: Long): Long

    external fun state(): String

    external fun happened(): String

    /** The boards ([Boards]), or null if they are as they were. Not on the main thread. */
    external fun tasks(theme: String): String?

    /** Returns `{"task": …}`, or `{"wrong": …}`. Not on the main thread either. */
    external fun askTasks(ask: String): String

    /** What the chat with the assistant shows ([Chat]). */
    external fun chat(): String

    /** What the person did in it. Returns what went wrong, or null. */
    external fun askChat(act: String): String?

    /** The themes there are: `[{"id": …, "name": …, "dark": …}]`. */
    external fun looks(): String

    /** A made-up board in the colours of a theme (`example` in `plugins/tasks/src/phone.rs`). */
    external fun lookExample(theme: String): String?

    /** A theme to draw with ([Look]), described in `android/native/src/look.rs`. */
    external fun look(theme: String): String?

    /** A font or a picture of it. */
    external fun lookFile(theme: String, name: String): ByteArray?
}
