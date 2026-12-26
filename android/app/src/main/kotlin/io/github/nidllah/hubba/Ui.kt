package io.github.nidllah.hubba

import android.content.Context
import android.content.res.ColorStateList
import android.graphics.drawable.ColorDrawable
import android.graphics.drawable.Drawable
import android.graphics.drawable.GradientDrawable
import android.graphics.drawable.LayerDrawable
import android.graphics.drawable.RippleDrawable
import android.view.Gravity
import android.view.View
import android.view.ViewGroup
import android.widget.FrameLayout
import android.widget.ImageView
import android.widget.LinearLayout
import android.widget.Space
import android.widget.TextView
import kotlin.math.roundToInt

const val FILL = ViewGroup.LayoutParams.MATCH_PARENT
const val WRAP = ViewGroup.LayoutParams.WRAP_CONTENT

/** What the pages are built of, drawn in a [Look]. */
class Ui(val context: Context, val look: Look = Look.now()) {
    val color = look.color
    val size = look.size

    fun dp(n: Number): Int = (n.toFloat() * context.resources.displayMetrics.density).roundToInt()

    // --- Text ----------------------------------------------------------------------------

    fun text(
        what: String,
        size: Float = look.size.body,
        color: Int = look.color.text,
        letters: Look.Letters = look.body,
    ) = TextView(context).apply {
        text = what
        textSize = size * letters.scale
        setTextColor(color)
        typeface = letters.face
        setLineSpacing(0f, 1.12f)
    }

    fun muted(what: String, size: Float = look.size.small) = text(what, size, color.muted)

    /** Over a part of a page. */
    fun label(what: String) = text(what, size.small, color.muted, look.name).apply {
        isAccessibilityHeading = true
    }

    fun heading(what: String, size: Float = look.size.sheet) =
        text(what, size, color.text, look.heading).apply { isAccessibilityHeading = true }

    // --- Shapes --------------------------------------------------------------------------

    fun box(fill: Int, corner: Int = look.corner.card, line: Int? = null) = GradientDrawable().apply {
        setColor(fill)
        cornerRadius = dp(corner).toFloat()
        line?.let { setStroke(dp(1), it) }
    }

    /** The same, and it shows that it is being pressed. */
    private fun pressable(box: Drawable?, corner: Int, pressed: Int = color.pressed) =
        RippleDrawable(ColorStateList.valueOf(pressed), box, box(-1, corner))

    /** A thin line along its top edge, between it and what is above. */
    fun <V : View> V.lineAbove(): V = apply {
        foreground = LayerDrawable(arrayOf(ColorDrawable(color.line))).apply {
            setLayerHeight(0, dp(1))
            setLayerGravity(0, Gravity.TOP)
        }
    }

    fun <V : View> V.press(
        box: Drawable? = null,
        corner: Int = look.corner.card,
        pressed: Int = look.color.pressed,
        does: () -> Unit,
    ): V {
        background = pressable(box, corner, pressed)
        isFocusable = true
        setOnClickListener { does() }
        return this
    }

    fun icon(icon: Icon, side: Number = 24, color: Int = look.color.text) = ImageView(context).apply {
        setImageDrawable(IconPicture(icon, dp(side), color))
        importantForAccessibility = View.IMPORTANT_FOR_ACCESSIBILITY_NO
    }

    /** Only an icon, so [says] tells what it does to those who can't see it. */
    fun iconButton(icon: Icon, says: String, side: Number = 22, does: () -> Unit) =
        icon(icon, side, color.muted).apply {
            scaleType = ImageView.ScaleType.CENTER
            contentDescription = says
            importantForAccessibility = View.IMPORTANT_FOR_ACCESSIBILITY_YES
            press(corner = 24, does = does)
            layoutParams = LinearLayout.LayoutParams(dp(48), dp(48))
        }

    enum class Tone { MAIN, PLAIN, QUIET, DANGER }

    /**
     * [guarded]: doesn't take a press while another app covers part of it. For questions
     * that only the person may answer.
     */
    fun button(what: String, tone: Tone = Tone.PLAIN, guarded: Boolean = false, does: () -> Unit): TextView {
        val (fill, ink) = when (tone) {
            Tone.MAIN -> color.accent to color.onAccent
            Tone.PLAIN -> color.button to color.text
            Tone.QUIET -> null to color.accent
            Tone.DANGER -> color.danger to color.onDanger
        }
        return text(what, size.body, ink, look.name).apply {
            gravity = Gravity.CENTER
            minHeight = dp(48)
            setPadding(dp(18), dp(12), dp(18), dp(12))
            filterTouchesWhenObscured = guarded
            val line = color.line.takeIf { tone == Tone.PLAIN }
            // A light press on a filled button, the theme's own on the others.
            val pressed = if (tone == Tone.MAIN || tone == Tone.DANGER) ink and 0x33ffffff else color.pressed
            press(fill?.let { box(it, look.corner.button, line) }, look.corner.button, pressed, does)
        }
    }

    // --- Places --------------------------------------------------------------------------

    fun column(vararg inside: View) = LinearLayout(context).apply {
        orientation = LinearLayout.VERTICAL
        inside.forEach(::addView)
    }

    /** Beside each other, [gap] dp apart, in the middle of the row's height. */
    fun row(vararg inside: View, gap: Int = 0) = LinearLayout(context).apply {
        orientation = LinearLayout.HORIZONTAL
        gravity = Gravity.CENTER_VERTICAL
        inside.forEachIndexed { i, v ->
            addView(v)
            if (i > 0 && gap > 0) v.margins(start = gap)
        }
    }

    fun space(high: Int) = Space(context).apply {
        layoutParams = LinearLayout.LayoutParams(FILL, dp(high))
    }

    /** Takes the room that is left in its row or column. */
    fun <V : View> V.stretch(): V = apply {
        val sideways = layoutParams?.height ?: WRAP
        layoutParams = LinearLayout.LayoutParams(0, sideways, 1f)
    }

    fun <V : View> V.wide(): V = apply {
        val at = layoutParams as? LinearLayout.LayoutParams ?: LinearLayout.LayoutParams(FILL, WRAP)
        at.width = FILL
        layoutParams = at
    }

    /** In dp. Those left out stay as they are. */
    fun <V : View> V.margins(start: Int? = null, top: Int? = null, end: Int? = null, bottom: Int? = null): V = apply {
        val at = layoutParams as? ViewGroup.MarginLayoutParams ?: LinearLayout.LayoutParams(FILL, WRAP)
        start?.let { at.marginStart = dp(it) }
        top?.let { at.topMargin = dp(it) }
        end?.let { at.marginEnd = dp(it) }
        bottom?.let { at.bottomMargin = dp(it) }
        layoutParams = at
    }

    fun <V : View> V.pad(sides: Int, high: Int = sides): V = apply { setPadding(dp(sides), dp(high), dp(sides), dp(high)) }

    fun card(vararg inside: View) = column(*inside).apply {
        background = box(color.card, line = color.line)
        pad(14)
        wide()
    }

    fun bar() = Bar(this)
}

/** How far something has come. */
class Bar(ui: Ui) : View(ui.context) {
    private val done = ui.box(ui.color.accent, 2)
    private val height = ui.dp(4)

    init {
        background = ui.box(ui.color.line, 2)
        minimumHeight = height
    }

    /** From 0 to 1. */
    var part = 0f
        set(value) {
            field = value.coerceIn(0f, 1f)
            invalidate()
        }

    override fun onMeasure(wide: Int, high: Int) = setMeasuredDimension(MeasureSpec.getSize(wide), height)

    override fun onDraw(canvas: android.graphics.Canvas) {
        done.setBounds(0, 0, (width * part).roundToInt(), getHeight())
        done.draw(canvas)
    }
}

/**
 * One thing on a page. It is only built again when [looks] changes: so nothing flickers,
 * and nothing disappears under a finger. [update] is for what changes all the time.
 */
class Item(
    val key: String,
    val looks: Any? = Unit,
    val update: ((View) -> Unit)? = null,
    val build: () -> View,
)

/** Shows a list of [Item]s below each other. */
class Items(val into: LinearLayout) {
    private class Shown(val item: Item, val view: View)

    private var shown = emptyMap<String, Shown>()

    fun show(items: List<Item>) {
        val before = shown
        shown = items.associate { item ->
            val old = before[item.key]?.takeIf { it.item.looks == item.looks }
            item.key to Shown(item, old?.view ?: item.build())
        }
        val views = shown.values.map { it.view }
        val stay = views.toSet()
        for (i in into.childCount - 1 downTo 0) {
            if (into.getChildAt(i) !in stay) into.removeViewAt(i)
        }
        views.forEachIndexed { i, view ->
            if (into.getChildAt(i) !== view) {
                into.removeView(view)
                into.addView(view, i)
            }
        }
        for (s in shown.values) s.item.update?.invoke(s.view)
    }
}

/** Something on top of the page, from the bottom: a question, or what is going on. */
class Sheet(private val ui: Ui, private val over: FrameLayout) {
    private val place = FrameLayout(ui.context)
    private val panel = with(ui) {
        column().apply {
            background = box(color.card, look.corner.sheet, color.line)
            pad(20, 22)
            isClickable = true
        }
    }
    private val items = Items(panel)
    private var cancel: (() -> Unit)? = null

    val isOpen get() = place.parent != null

    init {
        val shade = View(ui.context).apply {
            setBackgroundColor(ui.color.page and 0xffffff or (0xcc shl 24))
            setOnClickListener { back() }
        }
        place.addView(shade, FrameLayout.LayoutParams(FILL, FILL))
        val low = FrameLayout.LayoutParams(FILL, WRAP, Gravity.BOTTOM)
        low.setMargins(ui.dp(10), ui.dp(24), ui.dp(10), ui.dp(10))
        place.addView(panel, low)
    }

    /** [cancel]: what the back button and a press beside it do. None: it stays. */
    fun show(cancel: (() -> Unit)?, content: List<Item>) {
        this.cancel = cancel
        items.show(content)
        if (isOpen) return
        over.addView(place, FrameLayout.LayoutParams(FILL, FILL))
        place.alpha = 0f
        panel.translationY = ui.dp(60).toFloat()
        place.animate().alpha(1f).setDuration(160).start()
        panel.animate().translationY(0f).setDuration(200).start()
    }

    fun close() {
        if (!isOpen) return
        over.removeView(place)
        cancel = null
        items.show(emptyList())
    }

    /** Returns whether there was something to go back from. */
    fun back(): Boolean {
        if (!isOpen) return false
        cancel?.invoke()
        return true
    }
}
