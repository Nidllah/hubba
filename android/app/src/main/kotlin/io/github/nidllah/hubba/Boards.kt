package io.github.nidllah.hubba

import android.os.Handler
import android.os.Looper
import org.json.JSONObject
import java.util.concurrent.Executors
import java.util.concurrent.atomic.AtomicBoolean

/**
 * The task boards. They are kept by hubba's own code (`plugins/tasks/src/phone.rs`, where
 * the texts are described) in the app's folder: so they are there without a computer or
 * wifi, and what is changed then goes across the next time both are there.
 *
 * It works with files, so it all happens on a thread of its own, in the order it was asked.
 */
object Boards {
    private val work = Executors.newSingleThreadExecutor { Thread(it, "hubba-boards") }
    private val main = Handler(Looper.getMainLooper())

    /** One look at everything that arrived is enough, however much did. */
    private val waiting = AtomicBoolean()

    /** None until they are read the first time. Set and read on the main thread. */
    var state: JSONObject? = null
        private set

    /** Take in what arrived, if anything did. */
    fun refresh() {
        if (!waiting.compareAndSet(false, true)) return
        work.execute {
            waiting.set(false)
            read()
        }
    }

    private fun read() {
        val now = JSONObject(Native.tasks(Look.theme) ?: return)
        main.post {
            state = now
            HubbaService.tell()
        }
    }

    /**
     * What the person did. Afterwards [done] gets the task it was about, or [wrong] why it
     * couldn't be done; by then [state] has it.
     */
    fun ask(
        what: String,
        task: String? = null,
        more: JSONObject.() -> Unit = {},
        wrong: (String) -> Unit = {},
        done: (String?) -> Unit = {},
    ) {
        val ask = JSONObject().put("t", what).put("task", task ?: JSONObject.NULL).apply(more).toString()
        work.execute {
            val answer = JSONObject(Native.askTasks(ask))
            read()
            main.post { answer.words("wrong")?.let(wrong) ?: done(answer.words("task")) }
        }
    }
}

/** (Android's own `optString` makes "null" of nothing.) */
fun JSONObject.words(name: String): String? = if (isNull(name)) null else getString(name)
