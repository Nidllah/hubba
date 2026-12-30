package io.github.nidllah.hubba

import android.content.Context
import android.content.res.ColorStateList
import android.graphics.drawable.ColorDrawable
import android.graphics.drawable.Drawable
import android.graphics.drawable.GradientDrawable
import android.graphics.drawable.LayerDrawable
import android.graphics.drawable.RippleDrawable
import android.text.InputType
import android.text.format.DateUtils
import android.view.Gravity
import android.view.View
import android.view.ViewGroup
import android.view.inputmethod.EditorInfo
import android.view.inputmethod.InputMethodManager
import android.widget.EditText
import android.widget.FrameLayout
import android.widget.ImageView
import android.widget.LinearLayout
import android.widget.ScrollView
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
        dress(this, size, letters, color)
    }

    fun dress(
        it: TextView,
        size: Float = look.size.body,
        letters: Look.Letters = look.body,
        color: Int = look.color.text,
    ) {
        it.textSize = size * letters.scale
        it.typeface = letters.face
        it.setTextColor(color)
        it.setLineSpacing(0f, 1.12f)
    }

    fun muted(what: String, size: Float = look.size.small) = text(what, size, color.muted)

    /** Over a part of a page. */
    fun label(what: String) = text(what, size.small, color.muted, look.name).apply {
        isAccessibilityHeading = true
    }

    fun heading(what: String, size: Float = look.size.sheet) =
        text(what, size, color.text, look.heading).apply { isAccessibilityHeading = true }

    /** When it was: "14:05", "yesterday", "12 Dec". */
    fun time(at: Long): String = when {
        DateUtils.isToday(at) -> DateUtils.formatDateTime(context, at, DateUtils.FORMAT_SHOW_TIME)
        DateUtils.isToday(at + DateUtils.DAY_IN_MILLIS) -> "yesterday"
        else -> DateUtils.formatDateTime(context, at, DateUtils.FORMAT_SHOW_DATE or DateUtils.FORMAT_ABBREV_MONTH)
    }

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

    /**
     * A field to write in. [many]: it can hold several lines, and "enter" makes a new one.
     * Otherwise a long text wraps, and "enter" says that it is [done].
     */
    fun field(
        hint: String,
        many: Boolean = false,
        letters: Look.Letters = look.body,
        size: Float = look.size.body,
        done: (() -> Unit)? = null,
    ) = EditText(context).apply {
        this.hint = hint
        dress(this, size, letters)
        setHintTextColor(color.muted)
        background = box(color.field, look.corner.button, color.line)
        inputType = InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_FLAG_CAP_SENTENCES or
            if (many) InputType.TYPE_TEXT_FLAG_MULTI_LINE else 0
        if (!many) {
            setHorizontallyScrolling(false)
            maxLines = 8
            imeOptions = EditorInfo.IME_ACTION_DONE
            setOnEditorActionListener { _, _, _ ->
                done?.invoke()
                true
            }
        }
        pad(14, 13)
        wide()
    }

    /** Ready to write, with the keyboard up. */
    fun write(field: EditText) {
        field.requestFocus()
        field.post {
            context.getSystemService(InputMethodManager::class.java)
                .showSoftInput(field, InputMethodManager.SHOW_IMPLICIT)
        }
    }

    // --- Choosing ------------------------------------------------------------------------

    /** A few things beside each other, one of them chosen. [firstIsStandard]: the others are greyer. */
    fun choices(names: List<String>, chosen: Int, firstIsStandard: Boolean = false, pick: (Int) -> Unit) = row(
        *names.mapIndexed { i, name ->
            val here = i == chosen
            val side = firstIsStandard && i > 0
            val ink = when {
                here -> if (side) color.onSideChosen else color.onChosen
                side -> color.side
                firstIsStandard -> color.text
                else -> color.muted
            }
            text(name, size.small, ink, look.name).apply {
                gravity = Gravity.CENTER
                minHeight = dp(44)
                isSelected = here
                press(if (here) box(if (side) color.sideChosen else color.chosen, look.corner.button) else null, look.corner.button) { pick(i) }
            }.stretch()
        }.toTypedArray(),
    ).apply {
        background = box(color.choices, look.corner.button)
        pad(4)
        wide()
    }

    /** A box that is ticked or not. [says]: what a press does, for those who can't see it. */
    fun tick(on: Boolean, says: String, does: () -> Unit) = FrameLayout(context).apply {
        val square = if (on) box(color.accent, 6) else box(0, 6, color.muted)
        val side = FrameLayout.LayoutParams(dp(22), dp(22), Gravity.CENTER)
        addView(View(context).apply { background = square }, side)
        if (on) addView(icon(Icon.DONE, 16, color.onAccent), FrameLayout.LayoutParams(dp(16), dp(16), Gravity.CENTER))
        contentDescription = says
        press(corner = 24, does = does)
        layoutParams = LinearLayout.LayoutParams(dp(48), dp(48))
    }

    /** Something that is on or off: the whole line can be pressed. */
    fun toggle(what: String, on: Boolean, about: String? = null, does: () -> Unit) = row(
        column(text(what), *listOfNotNull(about?.let { muted(it, size.caption) }).toTypedArray()).stretch(),
        FrameLayout(context).apply {
            background = box(if (on) color.accent else color.unfilled, 14)
            val knob = View(context).apply { background = box(if (on) color.onAccent else color.muted, 10) }
            val side = Gravity.CENTER_VERTICAL or if (on) Gravity.END else Gravity.START
            addView(knob, FrameLayout.LayoutParams(dp(19), dp(19), side).apply { marginStart = dp(4); marginEnd = dp(4) })
            layoutParams = LinearLayout.LayoutParams(dp(46), dp(27))
        },
        gap = 14,
    ).apply {
        minimumHeight = dp(52)
        contentDescription = "$what: ${if (on) "on" else "off"}"
        press(corner = look.corner.button, does = does)
    }.wide()

    /** One line in a list to choose from. */
    fun choice(what: String, about: String? = null, chosen: Boolean = false, tone: Int = color.text, does: () -> Unit) =
        row(
            column(text(what, color = tone), *listOfNotNull(about?.let { muted(it, size.caption) }).toTypedArray()).stretch(),
            *listOfNotNull(icon(Icon.DONE, 20, color.accent).takeIf { chosen }).toTypedArray(),
            gap = 12,
        ).apply {
            minimumHeight = dp(52)
            isSelected = chosen
            press(corner = look.corner.button, does = does)
        }.pad(10, 7).wide()

    // --- What is on every page ------------------------------------------------------------

    /** "hubba", as the theme writes it. */
    fun wordmark(): View {
        val drawn = look.wordmark ?: return heading("hubba", size.page)
        val high = dp(look.wordmarkHeight)
        return FrameLayout(context).apply {
            contentDescription = "hubba"
            val picture = ImageView(context).apply { setImageBitmap(drawn) }
            addView(picture, FrameLayout.LayoutParams(high * drawn.width / drawn.height, high))
            layoutParams = LinearLayout.LayoutParams(WRAP, WRAP)
        }
    }

    /** One of the tabs at the bottom. */
    fun tab(icon: Icon, name: String, here: Boolean, does: () -> Unit): View {
        val ink = if (here) color.accent else color.muted
        return column(icon(icon, 24, ink), text(name, size.caption, ink, look.name)).apply {
            gravity = Gravity.CENTER
            minimumHeight = dp(64)
            contentDescription = name
            isSelected = here
            press(does = does)
            for (i in 0 until childCount) getChildAt(i).layoutParams = LinearLayout.LayoutParams(WRAP, WRAP)
            layoutParams = LinearLayout.LayoutParams(0, WRAP, 1f)
        }
    }

    /** The round button over the end of a page. */
    fun plus(does: () -> Unit) = icon(Icon.ADD, 28, color.onAccent).apply {
        scaleType = ImageView.ScaleType.CENTER
        importantForAccessibility = View.IMPORTANT_FOR_ACCESSIBILITY_YES
        press(box(color.accent, look.corner.sheet), look.corner.sheet, color.onAccent and 0x33ffffff, does)
        layoutParams = LinearLayout.LayoutParams(dp(58), dp(58)).apply { gravity = Gravity.END }
    }.margins(end = 18, bottom = 18)

    /** The other round button, above it: the assistant. */
    fun bubble(does: () -> Unit) = icon(Icon.CHAT, 26, color.accent).apply {
        scaleType = ImageView.ScaleType.CENTER
        contentDescription = "Open the assistant"
        importantForAccessibility = View.IMPORTANT_FOR_ACCESSIBILITY_YES
        press(box(color.card, 29, color.line), 29, does = does)
        elevation = dp(3).toFloat()
        layoutParams = LinearLayout.LayoutParams(dp(58), dp(58)).apply { gravity = Gravity.END }
    }.margins(end = 18, bottom = 14)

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

    /** What a page's [Items] are in. */
    fun list() = column().pad(16, 8).apply {
        // Where the focus goes when a field is left. Otherwise Android gives it to the next one.
        isFocusableInTouchMode = true
        // (A field that is being written in reaches a bit further out than its text.)
        clipToPadding = false
        // (And a card that is thrown leaves its place.)
        clipChildren = false
        defaultFocusHighlightEnabled = false
        importantForAccessibility = View.IMPORTANT_FOR_ACCESSIBILITY_NO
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

    /** With a coloured edge at the start. */
    fun View.edge(color: Int) {
        clipToOutline = true
        foreground = LayerDrawable(arrayOf(ColorDrawable(color))).apply {
            setLayerWidth(0, dp(3))
            setLayerGravity(0, Gravity.START or Gravity.FILL_VERTICAL)
        }
    }

    fun bar() = Bar(this)
}

/** How far something has come. */
class Bar(ui: Ui) : View(ui.context) {
    private val done = ui.box(ui.color.accent, 2)
    private val height = ui.dp(4)

    init {
        background = ui.box(ui.color.unfilled, 2)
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

/** Beside each other, and on the next line when there is no more room. */
class Flow(ui: Ui, inside: List<View>, between: Int = 8, lines: Int = 8) : ViewGroup(ui.context) {
    private val gap = ui.dp(between)
    private val under = ui.dp(lines)

    init {
        inside.forEach { addView(it, LayoutParams(WRAP, WRAP)) }
    }

    /** Puts everything in its place, or only looks how high it gets. */
    private fun place(wide: Int, put: Boolean): Int {
        var (x, y, high) = Triple(0, 0, 0)
        for (i in 0 until childCount) {
            val v = getChildAt(i)
            if (x > 0 && x + v.measuredWidth > wide) {
                x = 0
                y += high + under
                high = 0
            }
            if (put) v.layout(x, y, x + v.measuredWidth, y + v.measuredHeight)
            x += v.measuredWidth + gap
            high = maxOf(high, v.measuredHeight)
        }
        return y + high
    }

    override fun onMeasure(wide: Int, high: Int) {
        val room = MeasureSpec.getSize(wide)
        measureChildren(MeasureSpec.makeMeasureSpec(room, MeasureSpec.AT_MOST), MeasureSpec.UNSPECIFIED)
        setMeasuredDimension(room, place(room, put = false))
    }

    override fun onLayout(changed: Boolean, l: Int, t: Int, r: Int, b: Int) {
        place(r - l, put = true)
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
    private val inside = with(ui) { column().pad(20, 22) }
    /** (Rolls when there is more than fits.) */
    private val panel = ScrollView(ui.context).apply {
        background = ui.box(ui.color.card, ui.look.corner.sheet, ui.color.line)
        clipToOutline = true
        isVerticalScrollBarEnabled = false
        isClickable = true
        addView(inside)
    }
    private val items = Items(inside)
    private var cancel: (() -> Unit)? = null

    val isOpen get() = place.parent != null

    init {
        place.setOnClickListener { back() }
        val low = FrameLayout.LayoutParams(FILL, WRAP, Gravity.BOTTOM)
        low.setMargins(ui.dp(10), ui.dp(24), ui.dp(10), ui.dp(10))
        place.addView(panel, low)
    }

    /** [cancel]: what the back button and a press beside it do. None: it stays. */
    fun show(cancel: (() -> Unit)?, content: List<Item>) {
        this.cancel = cancel
        items.show(content)
        if (isOpen) return
        panel.scrollTo(0, 0)
        // The shade is behind the phone's clock and buttons too, where nothing else may be.
        if (over.childCount == 0) {
            over.setBackgroundColor(ui.color.page and 0xffffff or (0xcc shl 24))
            over.alpha = 0f
            over.animate().alpha(1f).setDuration(160).start()
        }
        over.addView(place, FrameLayout.LayoutParams(FILL, FILL))
        panel.translationY = ui.dp(60).toFloat()
        panel.animate().translationY(0f).setDuration(200).start()
    }

    fun close() {
        if (!isOpen) return
        over.removeView(place)
        if (over.childCount == 0) over.background = null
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
