package io.github.nidllah.hubba

import android.animation.ValueAnimator
import android.annotation.SuppressLint
import android.app.Activity
import android.content.Context
import android.content.res.Configuration
import android.graphics.Outline
import android.os.Build
import android.view.Gravity
import android.view.MotionEvent
import android.view.View
import android.view.ViewGroup
import android.view.ViewOutlineProvider
import android.view.animation.DecelerateInterpolator
import android.widget.FrameLayout
import android.widget.LinearLayout
import org.json.JSONArray
import org.json.JSONObject
import kotlin.math.abs
import kotlin.math.roundToInt

/**
 * Which theme the app is drawn in. The person picks a dark one and a light one, and which
 * of them is in use follows the phone, unless they say otherwise. It is this phone's own
 * choice: the computers have theirs.
 */
object Themes {
    class Theme(val id: String, val name: String, val dark: Boolean)

    /** The ones from the start. (What shows before the app is drawn has them too: res/values/themes.xml.) */
    const val DARK = "fjord"
    private const val LIGHT = "folio"

    val all: List<Theme> by lazy {
        val all = JSONArray(Native.looks())
        (0 until all.length()).map { all.getJSONObject(it) }
            .map { Theme(it.getString("id"), it.getString("name"), it.getBoolean("dark")) }
    }

    private fun kept(context: Context) = context.getSharedPreferences("themes", Context.MODE_PRIVATE)

    fun name(id: String) = all.first { it.id == id }.name

    fun picked(context: Context, dark: Boolean): String {
        val usual = if (dark) DARK else LIGHT
        val id = kept(context).getString(if (dark) "dark" else "light", usual)
        // (One that is gone from hubba is as if it was never picked.)
        return all.firstOrNull { it.id == id && it.dark == dark }?.id ?: usual
    }

    fun pick(context: Context, theme: Theme) =
        kept(context).edit().putString(if (theme.dark) "dark" else "light", theme.id).apply()

    fun follows(context: Context) = kept(context).getBoolean("follow", true)

    /** Stop following, and nothing changes at that moment: it stays as [isDark] is now. */
    fun follow(context: Context, on: Boolean) =
        kept(context).edit().putBoolean("use dark", isDark(context)).putBoolean("follow", on).apply()

    fun useDark(context: Context, dark: Boolean) = kept(context).edit().putBoolean("use dark", dark).apply()

    fun isDark(context: Context): Boolean {
        if (!follows(context)) return kept(context).getBoolean("use dark", true)
        val mode = context.resources.configuration.uiMode and Configuration.UI_MODE_NIGHT_MASK
        return mode == Configuration.UI_MODE_NIGHT_YES
    }

    fun now(context: Context) = picked(context, isDark(context))

    /** Before anything of a screen is drawn. */
    fun use(activity: Activity) {
        Look.theme = now(activity)
        if (Build.VERSION.SDK_INT < 31) return
        // What Android shows the next time, before the app is there. The usual ones follow the phone.
        val usual = follows(activity) && picked(activity, true) == DARK && picked(activity, false) == LIGHT
        activity.splashScreen.setSplashScreenTheme(if (usual) R.style.App else before(Look.theme))
    }

    private fun before(theme: String) = when (theme) {
        "fjord" -> R.style.Fjord
        "relay" -> R.style.Relay
        "cabaret" -> R.style.Cabaret
        "folio" -> R.style.Folio
        "sorbet" -> R.style.Sorbet
        "offset" -> R.style.Offset
        else -> R.style.App
    }
}

class AppearancePage(ui: Ui, doing: Doing) : SettingsPart(ui, doing, "Appearance") {
    override val key = "appearance"

    override fun items(state: JSONObject): List<Item> {
        val context = ui.context
        val follows = Themes.follows(context)
        val dark = Themes.isDark(context)
        val picked = listOf(true, false).map { it to Themes.picked(context, it) }
        return listOf(
            group("mode", null, listOf(follows, dark)) {
                with(ui) {
                    addView(
                        toggle("Follow the phone's theme", follows, "Dark when the phone is dark, light when it is light.") {
                            Themes.follow(context, !follows)
                            changed()
                        },
                    )
                    if (!follows) {
                        addView(
                            choices(listOf("Dark", "Light"), if (dark) 0 else 1) {
                                Themes.useDark(context, it == 0)
                                changed()
                            }.margins(top = 10),
                        )
                    }
                }
            },
            Item("themes", listOf(picked, dark)) {
                with(ui) {
                    card(*picked.mapIndexed { i, (d, id) -> line(d, id, d == dark).let { if (i > 0) it.lineAbove() else it } }.toTypedArray()).pad(0)
                }
            },
        )
    }

    private fun changed() {
        doing.redraw()
        doing.dress()
    }

    private fun line(dark: Boolean, id: String, used: Boolean) = with(ui) {
        row(
            stamp(Look.of(id)),
            column(
                text(if (dark) "Dark theme" else "Light theme", letters = look.name),
                muted(Themes.name(id) + if (used) ", in use now" else "", size.caption),
            ).stretch(),
            icon(Icon.GO, 18, color.muted),
            gap = 16,
        ).apply { minimumHeight = dp(76) }.pad(16, 12).press { doing.show(ThemePage(ui, doing, dark)) }.wide()
    }

    /** The app as small as a stamp. */
    private fun stamp(look: Look) = with(ui) {
        fun bar(fill: Int, wide: Int, high: Int, line: Int? = null) = View(context).apply {
            background = box(fill, minOf(look.corner.card / 5, 3), line)
            layoutParams = LinearLayout.LayoutParams(dp(wide), dp(high)).apply { topMargin = dp(3) }
        }
        val c = look.color
        column(bar(c.accent, 12, 5), bar(c.card, 24, 11, c.line), bar(c.card, 24, 11, c.line)).apply {
            background = box(c.page, 6, color.line)
            setPadding(dp(5), dp(4), dp(5), dp(4))
            layoutParams = LinearLayout.LayoutParams(dp(34), dp(50))
        }
    }
}

/** The dark or the light themes, one picture beside the other. */
class ThemePage(ui: Ui, doing: Doing, private val dark: Boolean) :
    Page(ui, doing, if (dark) "Dark theme" else "Light theme") {
    override val key = if (dark) "dark theme" else "light theme"

    private val themes = Themes.all.filter { it.dark == dark }
    private val picked = Themes.picked(ui.context, dark)
    private var shown = themes.indexOfFirst { it.id == picked }
    private val pictures by lazy {
        Pictures(ui, themes.map { it.name to picture(Ui(ui.context, Look.of(it.id))) }, shown, ::chosen)
    }

    override fun items(state: JSONObject): List<Item> {
        val theme = themes[shown]
        return listOf(
            Item("pictures") { pictures },
            Item("name", shown) {
                with(ui) {
                    val dots = themes.indices.map { i ->
                        View(context).apply {
                            background = box(if (i == shown) color.accent else color.muted, 4)
                            if (i != shown) alpha = 0.4f
                            layoutParams = LinearLayout.LayoutParams(dp(8), dp(8))
                        }
                    }
                    column(
                        heading(theme.name, size.title).apply { gravity = Gravity.CENTER }.wide(),
                        row(*dots.toTypedArray(), gap = 8).apply { gravity = Gravity.CENTER }.wide().margins(top = 10, bottom = 16),
                        if (theme.id == picked) {
                            button("Keep ${theme.name}") { back() }.wide()
                        } else {
                            button("Use ${theme.name}", Ui.Tone.MAIN) { use(theme) }.wide()
                        },
                    ).wide().margins(top = 14)
                }
            },
        )
    }

    private fun back() = doing.show(from ?: AppearancePage(ui, doing))

    private fun use(theme: Themes.Theme) {
        Themes.pick(ui.context, theme)
        back()
        doing.dress()
    }

    private fun chosen(one: Int) {
        shown = one
        doing.redraw()
    }

    override val sideways = object : Sideways {
        override fun has(by: Int) = shown + by in themes.indices

        override fun moved(dx: Float) = pictures.moved(dx)

        override fun go(by: Int) {
            pictures.go(shown + by)
            if (by != 0) chosen(shown + by)
        }
    }

    /** The task board in that theme, with the cards it really has. */
    private fun picture(their: Ui): View = with(their) {
        val example = JSONObject(checkNotNull(Native.lookExample(look.id)))
        val counts = example.getJSONArray("counts")
        val cards = TasksPage(their, doing)
        val page = column(
            row(wordmark().stretch().margins(start = 12), iconButton(Icon.SETTINGS, "Settings") {}).pad(8, 6).wide(),
            list().apply {
                addView(
                    row(heading(example.getString("board"), size.page), icon(Icon.OPENS, 22, color.muted), gap = 8)
                        .pad(4, 8).wide(),
                )
                addView(choices(listOf("To do ${counts.getInt(0)}", "In progress ${counts.getInt(1)}", "Done"), 0) {}.margins(bottom = 12))
                example.list("cards").forEach { addView(cards.face(it, done = false).wide().margins(bottom = 10)) }
                layoutParams = LinearLayout.LayoutParams(FILL, 0, 1f)
            },
            LinearLayout(context).apply {
                setBackgroundColor(color.bar)
                addView(tab(Icon.DEVICES, "Devices", here = false) {})
                addView(tab(Icon.TASKS, "Tasks", here = true) {})
            }.lineAbove().wide(),
        ).apply { setBackgroundColor(color.page) }
        FrameLayout(context).apply {
            addView(page, FrameLayout.LayoutParams(FILL, FILL))
            addView(plus {}, FrameLayout.LayoutParams(dp(58), dp(58), Gravity.BOTTOM or Gravity.END).apply { setMargins(0, 0, dp(18), dp(82)) })
        }
    }
}

/** Big pictures beside each other. The one in the middle is chosen, those beside it look in. */
@SuppressLint("ViewConstructor")
private class Pictures(private val ui: Ui, pages: List<Pair<String, View>>, first: Int, chosen: (Int) -> Unit) :
    FrameLayout(ui.context) {
    private val high: Int
    private val wide: Int
    private val step: Float

    /** Which one is in the middle: 0.5 is between the first two. */
    private var at = first.toFloat()
        set(value) {
            field = value
            place()
        }

    /** Where it is, or is on its way to. */
    private var to = first
    private var moving: ValueAnimator? = null

    init {
        // As big as there is room for with the name and the button below it.
        val room = ui.context.resources.configuration.screenHeightDp - 330
        high = ui.dp(room.coerceIn(260, 600))
        wide = (high * WIDE / HIGH).roundToInt()
        step = wide * 0.9f + ui.dp(14)
        clipChildren = false
        pages.forEachIndexed { i, (name, page) ->
            val small = Small(ui, page, high / ui.dp(HIGH).toFloat())
            small.contentDescription = name
            small.setOnClickListener {
                if (i != to) {
                    go(i)
                    chosen(i)
                }
            }
            addView(small, LayoutParams(wide, high, Gravity.CENTER_HORIZONTAL))
        }
        layoutParams = LinearLayout.LayoutParams(FILL, high)
        place()
    }

    private fun place() {
        for (i in 0 until childCount) {
            val away = i - at
            val part = minOf(abs(away), 1f)
            getChildAt(i).apply {
                translationX = away * step
                scaleX = 1f - 0.1f * part
                scaleY = scaleX
                alpha = 1f - 0.45f * part
            }
        }
    }

    fun moved(dx: Float) {
        moving?.cancel()
        at = to - dx / step
    }

    fun go(next: Int) {
        moving?.cancel()
        to = next
        moving = ValueAnimator.ofFloat(at, next.toFloat()).apply {
            duration = 220
            interpolator = DecelerateInterpolator()
            addUpdateListener { at = it.animatedValue as Float }
            start()
        }
    }

    private companion object {
        /** The phone in the picture, in dp. */
        const val WIDE = 384f
        const val HIGH = 740f
    }
}

/** A whole page, made smaller. Nothing on it can be pressed, only all of it. */
@SuppressLint("ViewConstructor")
private class Small(ui: Ui, private val page: View, private val scale: Float) : ViewGroup(ui.context) {
    init {
        val round = ui.dp(20).toFloat()
        page.pivotX = 0f
        page.pivotY = 0f
        page.scaleX = scale
        page.scaleY = scale
        page.importantForAccessibility = IMPORTANT_FOR_ACCESSIBILITY_NO_HIDE_DESCENDANTS
        addView(page)
        foreground = ui.box(0, 20, ui.color.line)
        clipToOutline = true
        outlineProvider = object : ViewOutlineProvider() {
            override fun getOutline(view: View, outline: Outline) = outline.setRoundRect(0, 0, view.width, view.height, round)
        }
    }

    override fun onInterceptTouchEvent(e: MotionEvent) = true

    override fun onMeasure(wide: Int, high: Int) {
        val (w, h) = MeasureSpec.getSize(wide) to MeasureSpec.getSize(high)
        setMeasuredDimension(w, h)
        fun whole(part: Int) = MeasureSpec.makeMeasureSpec((part / scale).roundToInt(), MeasureSpec.EXACTLY)
        page.measure(whole(w), whole(h))
    }

    override fun onLayout(changed: Boolean, l: Int, t: Int, r: Int, b: Int) =
        page.layout(0, 0, page.measuredWidth, page.measuredHeight)
}
