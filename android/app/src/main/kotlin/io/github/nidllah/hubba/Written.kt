package io.github.nidllah.hubba

import android.annotation.SuppressLint
import android.text.Editable
import android.text.SpannableString
import android.text.Spanned
import android.text.TextPaint
import android.text.TextWatcher
import android.text.style.ClickableSpan
import android.view.View
import android.view.inputmethod.InputMethodManager
import android.widget.EditText
import android.widget.FrameLayout
import android.widget.TextView
import org.json.JSONObject

/** Tells [does] what is in the field, every time that changes. */
fun EditText.changes(does: (String) -> Unit) = addTextChangedListener(object : TextWatcher {
    override fun beforeTextChanged(s: CharSequence, start: Int, count: Int, after: Int) = Unit
    override fun onTextChanged(s: CharSequence, start: Int, before: Int, count: Int) = Unit
    override fun afterTextChanged(s: Editable) = does(s.toString())
})

fun View.hideKeyboard() {
    context.getSystemService(InputMethodManager::class.java).hideSoftInputFromWindow(windowToken, 0)
}

/** A text with links in it: to the web, and to other tasks. [open] gets the one that is pressed. */
@SuppressLint("ViewConstructor", "AppCompatCustomView")
class Linked(private val ui: Ui, private val open: (JSONObject) -> Unit) : TextView(ui.context) {
    private var links = emptyList<JSONObject>()
    private var touched = 0f to 0f

    init {
        ui.dress(this)
    }

    fun show(what: String, links: List<JSONObject>) {
        this.links = links
        val words = SpannableString(what)
        for (l in links) {
            val (from, to) = l.getInt("from") to l.getInt("to")
            if (to <= what.length) words.setSpan(Link(l), from, to, Spanned.SPAN_EXCLUSIVE_EXCLUSIVE)
        }
        if (text.toString() != what || links.isNotEmpty()) text = words
    }

    @SuppressLint("ClickableViewAccessibility") // It only looks where; the press is an ordinary one.
    override fun onTouchEvent(e: android.view.MotionEvent): Boolean {
        touched = e.x to e.y
        return super.onTouchEvent(e)
    }

    /** Which letter the finger was at. */
    fun letter(): Int = getOffsetForPosition(touched.first, touched.second)

    /** Opens the link that was pressed, if it was one. */
    fun openPressed(): Boolean {
        val (x, y) = touched
        val drawn = layout ?: return false
        val line = drawn.getLineForVertical((y - totalPaddingTop).toInt())
        if (x - totalPaddingLeft > drawn.getLineRight(line)) return false
        val at = drawn.getOffsetForHorizontal(line, x - totalPaddingLeft)
        val link = links.firstOrNull { at in it.getInt("from") until it.getInt("to") } ?: return false
        open(link)
        return true
    }

    private inner class Link(private val to: JSONObject) : ClickableSpan() {
        override fun onClick(v: View) = open(to)

        override fun updateDrawState(p: TextPaint) {
            p.color = ui.color.accent
            p.isUnderlineText = true
        }
    }
}

/**
 * A text of a task, that becomes a field when it is pressed. It is saved while the person
 * writes, and when they go on to something else: there is nothing to remember to press.
 */
@SuppressLint("ViewConstructor")
class Written(
    private val ui: Ui,
    private val hint: String,
    /** Several lines. If not, it can't be empty: see [emptied]. */
    private val many: Boolean = false,
    private val letters: Look.Letters = ui.look.body,
    private val size: Float = ui.look.size.body,
    open: (JSONObject) -> Unit = {},
    /** The person removed all of it, and left. If nothing is done it stays as it was. */
    private val emptied: () -> Unit = {},
    private val save: (was: String, now: String) -> Unit,
) : FrameLayout(ui.context) {
    private val shown = Linked(ui, open)
    private var field: EditText? = null
    private val later = Runnable { save() }

    /** What it says outside of the field, and what it said when the person began to write. */
    private var known = ""
    private var was = ""

    init {
        with(ui) {
            dress(shown, this@Written.size, letters)
            shown.pad(10, 9).press(corner = look.corner.button) { if (!shown.openPressed()) edit(shown.letter()) }
            wide().margins(start = -6, end = -6)
        }
        addView(shown, LayoutParams(FILL, WRAP))
    }

    fun show(text: String, links: List<JSONObject> = emptyList(), tone: Int = ui.color.text) {
        known = text
        shown.show(text.ifEmpty { hint }, links)
        shown.setTextColor(if (text.isEmpty()) ui.color.muted else tone)
    }

    private fun edit(at: Int) {
        if (field != null) return
        was = known
        val f = ui.field(hint, many, letters, size) {
            clearFocus()
            hideKeyboard()
        }
        field = f
        with(ui) { f.pad(10, 9) }
        f.setText(known)
        f.setSelection(minOf(at, known.length))
        f.changes {
            removeCallbacks(later)
            postDelayed(later, 1_000)
        }
        f.setOnFocusChangeListener { _, here -> if (!here) end() }
        shown.visibility = GONE
        addView(f, LayoutParams(FILL, WRAP))
        ui.write(f)
    }

    private fun now(): String? = field?.text?.toString()
        ?.let { if (many) it else it.trim().replace(Regex("\\s+"), " ") }

    private fun save() {
        val now = now() ?: return
        if (now == was || !many && now.isEmpty()) return
        save(was, now)
        was = now
        // (Until the boards say so themselves.)
        known = now
    }

    private fun end() {
        removeCallbacks(later)
        save()
        val old = field ?: return
        if (!many && now().isNullOrEmpty()) emptied()
        field = null
        shown.show(known.ifEmpty { hint }, emptyList())
        shown.visibility = VISIBLE
        // (Not in the middle of what took the focus away.)
        post { removeView(old) }
        old.visibility = GONE
    }
}
