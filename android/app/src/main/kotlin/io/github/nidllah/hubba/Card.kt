package io.github.nidllah.hubba

import android.animation.ValueAnimator
import android.annotation.SuppressLint
import android.content.Context
import android.graphics.drawable.GradientDrawable
import android.view.Gravity
import android.view.MotionEvent
import android.view.VelocityTracker
import android.view.View
import android.view.ViewConfiguration
import android.view.animation.DecelerateInterpolator
import android.widget.EditText
import android.widget.FrameLayout
import android.widget.LinearLayout
import android.widget.ScrollView
import android.widget.TextView
import kotlin.math.abs
import kotlin.math.roundToInt

/**
 * Something opened from the page below it: it comes up over the lower part, is swiped up to
 * take the whole screen, and down to go away. It goes up by itself when the person writes
 * in it, since the keyboard needs the other half.
 */
@SuppressLint("ViewConstructor")
class Card(private val ui: Ui, private val layer: FrameLayout, private val closed: () -> Unit) : FrameLayout(ui.context) {
    private val shape = ui.box(ui.color.lifted, ui.look.corner.sheet, ui.color.line)
    private val title = ui.heading("", ui.look.size.title)
    private val head: View
    private val list = ui.list()
    private val items = Items(list)
    private val scroll = ScrollView(ui.context).apply {
        isVerticalScrollBarEnabled = false
        addView(list)
    }
    private val panel: LinearLayout
    private val hint: View
    private val hintWords: TextView
    private val swiped = ui.context.getSharedPreferences("card", Context.MODE_PRIVATE)
    private var more: () -> Unit = {}

    /** How far down it is: 0 fills the screen, [half] is how it opens, [height] is gone. */
    private var down = 0f
        set(value) {
            field = value.coerceIn(0f, height.toFloat())
            drawDown()
        }
    private val half get() = height * 0.36f

    private enum class At { GONE, HALF, FULL }

    /** Where it is, or is on its way to. */
    private var at = At.GONE
    private var moving: ValueAnimator? = null

    val isOpen get() = at != At.GONE

    init {
        with(ui) {
            val handle = View(context).apply { background = box(color.muted, 3) }
            val grip = FrameLayout(context).apply {
                addView(handle, LayoutParams(dp(44), dp(5), Gravity.CENTER))
                contentDescription = "Make it bigger or smaller"
                press(corner = look.corner.sheet) { go(if (at == At.FULL) At.HALF else At.FULL) }
            }
            head = column(
                grip,
                row(
                    iconButton(Icon.OPENS, "Close") { close() },
                    title.stretch().margins(start = 4),
                    iconButton(Icon.MORE, "More") { more() },
                ).wide(),
            ).pad(8, 0)
            grip.layoutParams.height = dp(26)
            grip.layoutParams.width = FILL
            panel = column(head, scroll).apply {
                background = shape
                clipToOutline = true
                isClickable = true
            }
            scroll.layoutParams = LinearLayout.LayoutParams(FILL, 0, 1f)

            // That there is more below: the text fades, and an arrow points up. The words are
            // only for those who haven't found out yet.
            hintWords = text("Swipe up for the whole task", size.small, color.accent, look.name)
            val arrow = icon(Icon.OPENS, 22, color.accent).apply { rotation = 180f }
            hint = column(arrow, hintWords).apply {
                gravity = Gravity.CENTER_HORIZONTAL
                for (i in 0 until childCount) getChildAt(i).layoutParams = LinearLayout.LayoutParams(WRAP, WRAP)
                val solid = color.lifted
                background = GradientDrawable().apply {
                    orientation = GradientDrawable.Orientation.TOP_BOTTOM
                    setColors(intArrayOf(solid and 0xffffff, solid, solid), floatArrayOf(0f, 0.28f, 1f))
                }
                contentDescription = "Show the whole task"
                setOnClickListener { go(At.FULL) }
                setPadding(0, dp(46), 0, dp(BELOW + 10))
            }
        }
        // (Both go on behind the phone's own buttons.)
        clipChildren = false
        addView(panel, LayoutParams(FILL, FILL))
        addView(hint, LayoutParams(FILL, WRAP, Gravity.BOTTOM).apply { bottomMargin = -ui.dp(BELOW) })
        setOnClickListener { close() }
        contentDescription = "Close"
        viewTreeObserver.addOnGlobalFocusChangeListener { _, now ->
            if (isOpen && now is EditText && now.isInside(panel)) go(At.FULL)
        }
    }

    private fun View.isInside(other: View): Boolean {
        var v: Any? = this
        while (v is View) {
            if (v === other) return true
            v = v.parent
        }
        return false
    }

    // --- What is on it -------------------------------------------------------------------

    fun show(name: String, content: List<Item>, more: () -> Unit) {
        this.more = more
        if (title.text.toString() != name) title.text = name
        items.show(content)
        if (isOpen) return
        at = At.HALF
        stop()
        if (parent == null) {
            layer.addView(this, LayoutParams(FILL, FILL))
            scroll.scrollTo(0, 0)
            hintWords.visibility = if (swiped.getInt("up", 0) < 3) View.VISIBLE else View.GONE
            panel.visibility = View.INVISIBLE
            hint.alpha = 0f
        }
        // (Only now does it know how high it is.)
        post {
            if (panel.visibility != View.VISIBLE) down = height.toFloat()
            panel.visibility = View.VISIBLE
            go(at)
        }
    }

    /** Another thing is on it now. */
    fun toTop() = scroll.scrollTo(0, 0)

    fun close() {
        if (!isOpen) return
        findFocus()?.let {
            it.clearFocus()
            it.hideKeyboard()
        }
        go(At.GONE)
        closed()
    }

    // --- Moving --------------------------------------------------------------------------

    override fun onSizeChanged(w: Int, h: Int, oldW: Int, oldH: Int) {
        super.onSizeChanged(w, h, oldW, oldH)
        // The keyboard came or went, or the phone was turned.
        if (moving == null && panel.visibility == View.VISIBLE) down = place(at)
    }

    private fun place(at: At) = when (at) {
        At.GONE -> height.toFloat()
        At.HALF -> half
        At.FULL -> 0f
    }

    private fun go(to: At) {
        if (to == At.FULL && at == At.HALF) swiped.edit().putInt("up", swiped.getInt("up", 0) + 1).apply()
        at = to
        stop()
        moving = ValueAnimator.ofFloat(down, place(to)).apply {
            duration = 220
            interpolator = DecelerateInterpolator()
            addUpdateListener { if (moving === it) down = it.animatedValue as Float }
            addListener(object : android.animation.AnimatorListenerAdapter() {
                override fun onAnimationEnd(animation: android.animation.Animator) {
                    // (A stopped one ends too, but isn't there.)
                    if (moving !== animation) return
                    moving = null
                    // It may have got another height on the way.
                    down = place(at)
                    if (at == At.GONE) gone()
                }
            })
        }.also { it.start() }
    }

    /** Where it is now. */
    private fun stop() {
        val old = moving
        moving = null
        old?.cancel()
    }

    private fun gone() {
        layer.removeView(this)
        layer.background = null
        items.show(emptyList())
    }

    private fun drawDown() {
        panel.translationY = down
        val full = if (half > 0) (1 - down / half).coerceIn(0f, 1f) else 0f
        val here = if (height > half) ((height - down) / (height - half)).coerceIn(0f, 1f) else 0f
        shape.cornerRadius = ui.dp(ui.look.corner.sheet) * (1 - full)
        shape.setStroke(if (full == 1f) 0 else ui.dp(1), ui.color.line)
        hint.alpha = if (here < 1f) here else 1 - full
        hint.visibility = if (hint.alpha > 0f) View.VISIBLE else View.INVISIBLE
        // The page below gets dark, and is gone when this has taken all of the screen.
        val dark = (0xcc * here + (0xff - 0xcc) * full).roundToInt()
        layer.setBackgroundColor(between(ui.color.page, ui.color.lifted, full) and 0xffffff or (dark shl 24))
    }

    private fun between(a: Int, b: Int, part: Float) =
        android.animation.ArgbEvaluator().evaluate(part, a, b) as Int

    // --- The finger ----------------------------------------------------------------------

    private val slop = ViewConfiguration.get(ui.context).scaledTouchSlop
    private val quick = ui.dp(500)
    private var fromX = 0f
    private var fromY = 0f
    private var fromDown = 0f
    private var onTop = false
    private var dragging = false
    private var speed: VelocityTracker? = null

    private fun watch(e: MotionEvent) {
        if (e.actionMasked == MotionEvent.ACTION_DOWN) {
            speed?.recycle()
            speed = VelocityTracker.obtain()
            fromX = e.rawX
            fromY = e.rawY
            fromDown = down
            dragging = false
            onTop = e.y < down + head.height
        }
        follow(e)
    }

    /** (On the screen, not on this: it moves along.) */
    private fun follow(e: MotionEvent) {
        val there = MotionEvent.obtain(e).apply { setLocation(e.rawX, e.rawY) }
        speed?.addMovement(there)
        there.recycle()
    }

    /** Its own swipes: what is on it only rolls when it fills the screen. */
    override fun onInterceptTouchEvent(e: MotionEvent): Boolean {
        watch(e)
        if (e.actionMasked != MotionEvent.ACTION_MOVE || !isOpen) return false
        val (x, y) = e.rawX - fromX to e.rawY - fromY
        if (abs(y) < slop || abs(y) < abs(x) || fromDown > height - 1) return false
        val mine = at != At.FULL || y > 0 && (onTop || !scroll.canScrollVertically(-1))
        if (mine) begin(e)
        return mine
    }

    private fun begin(e: MotionEvent) {
        dragging = true
        stop()
        // Counted from where the finger came down: a busy phone tells of a whole swipe at once.
        fromY += if (e.rawY > fromY) slop else -slop
        fromDown = down
        down = fromDown + e.rawY - fromY
    }

    @SuppressLint("ClickableViewAccessibility") // A press goes on to performClick; the rest is swipes.
    override fun onTouchEvent(e: MotionEvent): Boolean {
        if (!dragging) {
            if (e.actionMasked != MotionEvent.ACTION_DOWN) watch(e)
            return super.onTouchEvent(e)
        }
        follow(e)
        when (e.actionMasked) {
            MotionEvent.ACTION_MOVE -> down = fromDown + e.rawY - fromY
            MotionEvent.ACTION_UP, MotionEvent.ACTION_CANCEL -> {
                dragging = false
                speed?.computeCurrentVelocity(1_000)
                val fast = speed?.yVelocity ?: 0f
                val low = down > half + (height - half) / 3
                val to = when {
                    fast < -quick -> At.FULL
                    // From the whole screen one swipe down goes to how it opened, not away.
                    fast > quick -> if (fromDown < half / 2 && !low) At.HALF else At.GONE
                    low -> At.GONE
                    else -> if (down < half / 2) At.FULL else At.HALF
                }
                if (to == At.GONE) close() else go(to)
            }
        }
        return true
    }

    private companion object {
        /** How far it goes on below the phone's own buttons, in dp. */
        const val BELOW = 80
    }
}
