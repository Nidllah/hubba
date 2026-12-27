package io.github.nidllah.hubba

import android.animation.Animator
import android.animation.AnimatorListenerAdapter
import android.animation.ValueAnimator
import android.annotation.SuppressLint
import android.content.Context
import android.os.Bundle
import android.view.Gravity
import android.view.HapticFeedbackConstants
import android.view.MotionEvent
import android.view.VelocityTracker
import android.view.View
import android.view.ViewConfiguration
import android.view.ViewGroup
import android.view.accessibility.AccessibilityNodeInfo
import android.view.accessibility.AccessibilityNodeInfo.AccessibilityAction
import android.view.animation.DecelerateInterpolator
import android.widget.FrameLayout
import android.widget.ScrollView
import kotlin.math.abs
import kotlin.math.roundToInt
import kotlin.math.sign

/** What there is beside what a page shows now: -1 is to the left, 1 to the right. */
interface Sideways {
    fun has(by: Int): Boolean

    /** It is [dx] beside its place, under a finger. */
    fun moved(dx: Float)

    /** The finger is gone: on to what is beside it, or back (0). */
    fun go(by: Int)
}

/** A finger that moves sideways, and which way it goes when it is let go. */
private class Finger(private val ui: Ui) {
    private val quick = ui.dp(450)
    private var speed: VelocityTracker? = null
    private var pointer = 0
    var fromX = 0f
        private set
    var fromY = 0f
        private set
    var x = 0f
        private set
    var y = 0f
        private set
    val dx get() = x - fromX
    val dy get() = y - fromY

    fun down(e: MotionEvent) {
        end()
        speed = VelocityTracker.obtain()
        pointer = e.getPointerId(0)
        fromX = e.rawX
        fromY = e.rawY
        x = fromX
        y = fromY
        follow(e)
    }

    /** (On the screen: what it was put on moves along.) False: this finger is gone, others are left. */
    fun follow(e: MotionEvent): Boolean {
        if (e.getPointerId(0) != pointer || e.actionMasked == MotionEvent.ACTION_POINTER_UP && e.actionIndex == 0) return false
        x = e.rawX
        y = e.rawY
        val there = MotionEvent.obtain(e).apply { setLocation(e.rawX, e.rawY) }
        speed?.addMovement(there)
        there.recycle()
        return true
    }

    /** Which way it was thrown, or 0. A busy phone doesn't know the speed, so far is enough too. */
    fun thrown(wide: Int): Int {
        speed?.computeCurrentVelocity(1_000)
        val fast = speed?.xVelocity ?: 0f
        val way = sign(dx).toInt()
        return when {
            abs(fast) > quick -> if (sign(fast).toInt() == way && abs(dx) > ui.dp(24)) way else 0
            else -> if (isFar(wide)) way else 0
        }
    }

    fun isFar(wide: Int) = abs(dx) > wide * FAR

    fun end() {
        speed?.recycle()
        speed = null
    }

    private companion object {
        /** The part of the width after which letting go is enough, without speed. */
        const val FAR = 0.28f
    }
}

/** What a page rolls in. A swipe to the side goes to what is beside it, if there is anything. */
@SuppressLint("ViewConstructor")
class Rolling(ui: Ui) : ScrollView(ui.context) {
    var sideways: () -> Sideways? = { null }

    private val slop = ViewConfiguration.get(ui.context).scaledTouchSlop
    private val finger = Finger(ui)

    /** What moves along with the finger now. */
    private var moving: Sideways? = null

    /** The finger already goes up or down. */
    private var rolls = false

    private fun starts(e: MotionEvent): Boolean {
        if (e.actionMasked == MotionEvent.ACTION_DOWN) {
            finger.down(e)
            rolls = false
            return false
        }
        if (!finger.follow(e)) rolls = true
        if (rolls || e.actionMasked != MotionEvent.ACTION_MOVE) return false
        val (x, y) = abs(finger.dx) to abs(finger.dy)
        if (x > slop && x > y * 1.3f) {
            moving = sideways() ?: return false
            follow()
            return true
        }
        rolls = y > slop
        return false
    }

    /** At the end it gives a little, and no more. */
    private fun follow() {
        val to = moving ?: return
        val dx = finger.dx - sign(finger.dx) * slop
        to.moved(if (to.has(-sign(dx).toInt())) dx else dx / 6)
    }

    override fun onInterceptTouchEvent(e: MotionEvent): Boolean = starts(e) || super.onInterceptTouchEvent(e)

    @SuppressLint("ClickableViewAccessibility") // Nothing here can be pressed.
    override fun onTouchEvent(e: MotionEvent): Boolean {
        if (moving == null) {
            // (A finger beside the cards comes here at once.)
            if (!starts(e)) return super.onTouchEvent(e)
            val stop = MotionEvent.obtain(e).apply { action = MotionEvent.ACTION_CANCEL }
            super.onTouchEvent(stop)
            stop.recycle()
            return true
        }
        val here = finger.follow(e)
        when {
            !here || e.actionMasked == MotionEvent.ACTION_CANCEL -> let(0)
            e.actionMasked == MotionEvent.ACTION_UP -> let(finger.thrown(width))
            else -> follow()
        }
        return true
    }

    /** A swipe to the left goes on to the right. */
    private fun let(way: Int) {
        val to = moving ?: return
        moving = null
        rolls = true
        finger.end()
        to.go(if (to.has(-way)) -way else 0)
    }
}

/**
 * A card that can be held and thrown to what is beside it. A press goes to the card, a
 * swipe without holding to what it is in.
 */
@SuppressLint("ViewConstructor")
class Thrown(private val ui: Ui, private val card: View, private val to: Map<Int, To>, private val doing: Doing) :
    FrameLayout(ui.context) {
    /** A place it can be thrown to, in the colour of the place. */
    class To(val name: String, val says: String, val color: Int)

    interface Doing {
        /** It is held, and would go this way now (0: back). Null: it isn't held any more. */
        fun held(card: View, by: Int?)

        fun thrown(card: Thrown, by: Int)
    }

    private val slop = ViewConfiguration.get(ui.context).scaledTouchSlop
    private val finger = Finger(ui)
    private val behind = FrameLayout(ui.context).apply { visibility = INVISIBLE }
    private val lift = Runnable { lift() }
    private var pressed = false
    private var held = false
    private var way = 0
    private var moving: ValueAnimator? = null

    /** Thrown, but not told yet. */
    private var leaving: Int? = null

    /** How much of its height is left while it goes away. */
    private var high = 1f
        set(value) {
            field = value
            requestLayout()
        }

    init {
        clipChildren = false
        clipToPadding = false
        setPadding(0, 0, 0, ui.dp(11))
        addView(behind, LayoutParams(FILL, FILL))
        addView(card, LayoutParams(FILL, WRAP))
        // For those who can't throw: the same things in the menu of a screen reader.
        card.accessibilityDelegate = object : AccessibilityDelegate() {
            override fun onInitializeAccessibilityNodeInfo(host: View, info: AccessibilityNodeInfo) {
                super.onInitializeAccessibilityNodeInfo(host, info)
                for ((by, place) in to) info.addAction(AccessibilityAction(ACTION + by, place.says))
            }

            override fun performAccessibilityAction(host: View, action: Int, args: Bundle?): Boolean {
                val by = to.keys.firstOrNull { ACTION + it == action } ?: return super.performAccessibilityAction(host, action, args)
                doing.thrown(this@Thrown, by)
                return true
            }
        }
    }

    override fun onMeasure(wide: Int, high: Int) {
        super.onMeasure(wide, high)
        if (this.high < 1f) setMeasuredDimension(measuredWidth, (measuredHeight * this.high).roundToInt())
    }

    // --- The finger ----------------------------------------------------------------------

    override fun dispatchTouchEvent(e: MotionEvent): Boolean {
        if (leaving != null) return true
        if (e.actionMasked == MotionEvent.ACTION_DOWN) {
            finger.down(e)
            pressed = true
            // What it is in may only take the finger once it is sure that this isn't holding.
            parent.requestDisallowInterceptTouchEvent(true)
            postDelayed(lift, HOLD)
            return super.dispatchTouchEvent(e)
        }
        val here = finger.follow(e)
        if (pressed && !held) {
            val gone = !here || abs(finger.dx) > slop || abs(finger.dy) > slop
            if (gone && here && e.actionMasked == MotionEvent.ACTION_MOVE && rested(e)) {
                lift()
            } else if (gone || e.actionMasked == MotionEvent.ACTION_UP || e.actionMasked == MotionEvent.ACTION_CANCEL) {
                pressed = false
                removeCallbacks(lift)
                parent.requestDisallowInterceptTouchEvent(false)
            }
        }
        if (!held) return super.dispatchTouchEvent(e)
        when {
            !here || e.actionMasked == MotionEvent.ACTION_CANCEL -> let(0)

            e.actionMasked == MotionEvent.ACTION_UP -> {
                val still = abs(finger.dx) < slop && abs(finger.dy) < slop
                let(finger.thrown(width))
                // A slow press is a press.
                if (still && e.eventTime - e.downTime < SLOW) card.performClick()
            }

            else -> follow()
        }
        return true
    }

    /** A busy phone tells late of a finger that did hold still first. */
    private fun rested(e: MotionEvent): Boolean {
        val (x, y) = e.rawX - e.x to e.rawY - e.y
        val first = (0 until e.historySize).firstOrNull {
            abs(e.getHistoricalX(it) + x - finger.fromX) > slop || abs(e.getHistoricalY(it) + y - finger.fromY) > slop
        }
        return (first?.let(e::getHistoricalEventTime) ?: e.eventTime) - e.downTime >= HOLD
    }

    private fun lift() {
        removeCallbacks(lift)
        if (!pressed || held || !isAttachedToWindow) return
        held = true
        stop()
        // It isn't being pressed any more.
        val now = android.os.SystemClock.uptimeMillis()
        val stop = MotionEvent.obtain(now, now, MotionEvent.ACTION_CANCEL, 0f, 0f, 0)
        super.dispatchTouchEvent(stop)
        stop.recycle()
        performHapticFeedback(HapticFeedbackConstants.LONG_PRESS)
        translationZ = ui.dp(12).toFloat()
        card.animate().scaleX(1.03f).scaleY(1.03f).setDuration(120).start()
        card.foreground = ui.box(0, line = ui.color.accent)
        way = 0
        doing.held(this, 0)
    }

    private fun follow() {
        val by = sign(finger.dx).toInt()
        val can = by in to
        // Where it can't go it gives a little, and no more.
        move(if (can) finger.dx else finger.dx / 6)
        val now = if (can && finger.isFar(width)) by else 0
        if (now == way) return
        way = now
        if (now != 0) performHapticFeedback(HapticFeedbackConstants.CLOCK_TICK)
        doing.held(this, now)
    }

    private fun move(x: Float) {
        card.translationX = x
        card.rotation = (x / width.coerceAtLeast(1) * 9).coerceIn(-5f, 5f)
        val place = to[sign(x).toInt()]
        behind.visibility = if (place == null) INVISIBLE else VISIBLE
        if (place == null || behind.tag == place) return
        // In the room it leaves: where it will be.
        behind.tag = place
        behind.background = ui.box(place.color and 0xffffff or (0x3c shl 24))
        behind.removeAllViews()
        val name = ui.text(place.name, color = place.color, letters = ui.look.bold)
        val side = if (x > 0) Gravity.LEFT else Gravity.RIGHT
        behind.addView(name, LayoutParams(WRAP, WRAP, side or Gravity.CENTER_VERTICAL).apply { setMargins(ui.dp(18), 0, ui.dp(18), 0) })
    }

    private fun let(thrown: Int) {
        held = false
        pressed = false
        finger.end()
        parent.requestDisallowInterceptTouchEvent(false)
        doing.held(this, null)
        card.foreground = null
        if (thrown !in to) return back()
        leaving = thrown
        val from = card.translationX
        val away = (width + ui.dp(60)) * thrown.toFloat()
        card.animate().scaleX(1f).scaleY(1f).setDuration(120).start()
        run(260, {
            move(from + (away - from) * (it / 0.6f).coerceAtMost(1f))
            val left = ((1 - it) / 0.5f).coerceIn(0f, 1f)
            behind.alpha = left
            high = left
        }) { tell() }
    }

    private fun tell() {
        val by = leaving ?: return
        leaving = null
        doing.thrown(this, by)
    }

    /** To its place: it was let go, or couldn't be moved after all. */
    fun back() {
        behind.alpha = 1f
        if (high < 1f) high = 1f
        val from = card.translationX
        card.animate().scaleX(1f).scaleY(1f).setDuration(160).start()
        run(180, { move(from * (1 - it)) }) { translationZ = 0f }
    }

    private fun run(ms: Long, draw: (Float) -> Unit, end: () -> Unit) {
        stop()
        moving = ValueAnimator.ofFloat(0f, 1f).apply {
            duration = ms
            interpolator = DecelerateInterpolator()
            addUpdateListener { if (moving === it) draw(it.animatedValue as Float) }
            addListener(object : AnimatorListenerAdapter() {
                override fun onAnimationEnd(animation: Animator) {
                    // (A stopped one ends too, but isn't there.)
                    if (moving !== animation) return
                    moving = null
                    draw(1f)
                    end()
                }
            })
        }.also { it.start() }
    }

    private fun stop() {
        val old = moving
        moving = null
        old?.cancel()
    }

    /** The board changed under the finger, or another page is shown. */
    override fun onDetachedFromWindow() {
        super.onDetachedFromWindow()
        removeCallbacks(lift)
        pressed = false
        stop()
        if (held) {
            held = false
            doing.held(this, null)
        }
        // What was thrown is moved all the same.
        tell()
        card.foreground = null
        card.scaleX = 1f
        card.scaleY = 1f
        translationZ = 0f
        behind.alpha = 1f
        if (high < 1f) high = 1f
        move(0f)
    }

    companion object {
        /** How long it is held before it can be thrown: short, for those with many to move. */
        const val HOLD = 250L

        /** What is let go before this, without having moved, was a press. */
        private const val SLOW = 500L

        /** (Any number that Android doesn't use itself.) */
        private const val ACTION = 0x00ff0010

        /** Whether the person has thrown a card yet. */
        fun known(context: Context) = context.getSharedPreferences("thrown", Context.MODE_PRIVATE)
    }
}

/** Those after it in the same place. */
fun View.below(): List<View> {
    val all = parent as? ViewGroup ?: return emptyList()
    return (all.indexOfChild(this) + 1 until all.childCount).map(all::getChildAt)
}
