package io.github.nidllah.hubba

import android.app.Activity
import android.graphics.Color
import android.graphics.drawable.ColorDrawable
import android.os.Build
import android.view.View
import android.view.WindowInsets
import android.view.WindowInsetsController
import android.widget.EditText
import android.widget.FrameLayout
import android.widget.LinearLayout
import android.window.OnBackInvokedDispatcher

/**
 * What every screen of the app has: a page, room for something on top of it, and the edges
 * of the phone (its clock, its camera hole, the keyboard) kept free.
 */
class Screen(activity: Activity, ui: Ui, clear: Boolean = false) {
    val page = LinearLayout(activity).apply { orientation = LinearLayout.VERTICAL }
    /** For the [ChatPanel], over the page and under a task that is opened from it. */
    val chat = FrameLayout(activity).apply { clipToPadding = false }
    /** For a [Card], between the page and what is on top of both. */
    val card = FrameLayout(activity).apply { clipToPadding = false }
    val over = FrameLayout(activity)
    val root = FrameLayout(activity).apply {
        if (!clear) setBackgroundColor(ui.color.page)
        addView(page, FrameLayout.LayoutParams(FILL, FILL))
        addView(chat, FrameLayout.LayoutParams(FILL, FILL))
        addView(card, FrameLayout.LayoutParams(FILL, FILL))
        addView(over, FrameLayout.LayoutParams(FILL, FILL))
    }

    /** At the bottom of the page, if it is there: its colour goes on behind the phone's own buttons. */
    var under: View? = null
        set(value) {
            field?.let { it.setPadding(0, 0, 0, 0) }
            field = value
            root.requestApplyInsets()
        }

    init {
        val window = activity.window
        if (!clear) window.setBackgroundDrawable(ColorDrawable(ui.color.page))
        @Suppress("DEPRECATION") // From Android 15 it is always like this.
        window.apply {
            statusBarColor = Color.TRANSPARENT
            navigationBarColor = Color.TRANSPARENT
            if (Build.VERSION.SDK_INT >= 30) setDecorFitsSystemWindows(false)
        }
        if (Build.VERSION.SDK_INT >= 30) {
            root.setOnApplyWindowInsetsListener { _, insets ->
                val bars = insets.getInsets(WindowInsets.Type.systemBars() or WindowInsets.Type.displayCutout())
                val keyboard = insets.getInsets(WindowInsets.Type.ime()).bottom
                page.setPadding(bars.left, bars.top, bars.right, if (under == null) bars.bottom else 0)
                under?.setPadding(0, 0, 0, bars.bottom)
                // (Only when the person writes on the card itself, not in a question on top of it.)
                val writing = keyboard > bars.bottom && card.findFocus() is EditText
                card.setPadding(bars.left, bars.top, bars.right, if (writing) keyboard else bars.bottom)
                val talking = keyboard > bars.bottom && chat.findFocus() is EditText
                chat.setPadding(bars.left, bars.top, bars.right, if (talking) keyboard else bars.bottom)
                over.setPadding(bars.left, bars.top, bars.right, maxOf(bars.bottom, keyboard))
                WindowInsets.CONSUMED
            }
            val light = WindowInsetsController.APPEARANCE_LIGHT_STATUS_BARS or
                WindowInsetsController.APPEARANCE_LIGHT_NAVIGATION_BARS
            root.post { window.insetsController?.setSystemBarsAppearance(if (ui.look.dark) 0 else light, light) }
        } else {
            root.fitsSystemWindows = true
        }
    }

    /** [back] says whether there was something to go back from. If not, the app closes. */
    fun onBack(activity: Activity, back: () -> Boolean) {
        if (Build.VERSION.SDK_INT < 33) return
        activity.onBackInvokedDispatcher.registerOnBackInvokedCallback(OnBackInvokedDispatcher.PRIORITY_DEFAULT) {
            if (!back()) activity.finish()
        }
    }
}
