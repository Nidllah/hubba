package io.github.nidllah.hubba

import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.graphics.Typeface
import android.graphics.fonts.Font
import android.graphics.fonts.FontFamily
import org.json.JSONObject
import java.nio.ByteBuffer

/**
 * A theme: every colour, corner, text size, font and picture the app draws with. They are
 * the desktop's own themes (`crates/hubba-core/src/theme`), so there is one place to
 * change them. Nothing else in the app may write a colour, a corner or a text size.
 */
class Look private constructor(val id: String, look: JSONObject) {
    class Colors(c: JSONObject) {
        val page = c.getInt("page")
        /** The tabs at the bottom. */
        val bar = c.getInt("bar")
        val card = c.getInt("card")
        /** Something opened on top of the page: between it and a card. */
        val lifted = c.getInt("lifted")
        val line = c.getInt("line")
        /** The part of a [Bar] that is still to come. */
        val unfilled = c.getInt("unfilled")
        val text = c.getInt("text")
        val muted = c.getInt("muted")
        val button = c.getInt("button")
        val pressed = c.getInt("pressed")
        val accent = c.getInt("accent")
        val onAccent = c.getInt("on_accent")
        val good = c.getInt("good")
        /** Something waits for the person, or went wrong. */
        val warning = c.getInt("warning")
        /** A task of high priority. */
        val high = c.getInt("high")
        /** Only for what removes something. */
        val danger = c.getInt("danger")
        val onDanger = c.getInt("on_danger")
        val field = c.getInt("field")
        /** Behind a few choices beside each other, and the chosen one. */
        val choices = c.getInt("choices")
        val chosen = c.getInt("chosen")
        val onChosen = c.getInt("on_chosen")
        /** A choice beside the usual one is greyer, also when it is the chosen one. */
        val side = c.getInt("side")
        val sideChosen = c.getInt("side_chosen")
        val onSideChosen = c.getInt("on_side_chosen")
        /** Who wrote a note: an AI or the person. */
        val noteAi = c.getInt("note_ai")
        val noteMine = c.getInt("note_mine")
    }

    /** In dp. */
    class Corners(c: JSONObject) {
        val card = c.getInt("card")
        val button = c.getInt("button")
        val sheet = c.getInt("sheet")
    }

    /** In sp. */
    class Sizes(s: JSONObject) {
        val body = s.getDouble("body").toFloat()
        val title = s.getDouble("title").toFloat()
        val small = s.getDouble("small").toFloat()
        val caption = s.getDouble("caption").toFloat()
        val sheet = s.getDouble("sheet").toFloat()
        val page = s.getDouble("page").toFloat()
        val code = s.getDouble("code").toFloat()
    }

    /** One of the theme's fonts, or the phone's own when it brings none. */
    class Letters(val face: Typeface, val scale: Float)

    val dark = look.getBoolean("dark")
    val color = Colors(look.getJSONObject("color"))
    val corner = Corners(look.getJSONObject("corner"))
    val size = Sizes(look.getJSONObject("size"))

    private val fonts = look.getJSONObject("font")
    val body by lazy { letters("body", 400) }
    /** The name of something on a card or a button. */
    val name by lazy { letters("card", 500) }
    val bold by lazy { letters("bold", 600) }
    val heading by lazy { letters("heading", 700) }

    val wordmark: Bitmap? by lazy { picture("wordmark") }
    /** In dp. */
    val wordmarkHeight = look.optDouble("wordmark_height", 0.0).toFloat()
    val icon: Bitmap? by lazy { picture("icon") }

    private fun letters(name: String, usual: Int): Letters {
        val f = fonts.optJSONObject(name)
        val file = f?.let { Native.lookFile(id, "font/$name") }
            ?: return Letters(Typeface.create(Typeface.DEFAULT, usual, false), 1f)
        val memory = ByteBuffer.allocateDirect(file.size).put(file)
        memory.rewind()
        val font = Font.Builder(memory)
        if (!f.isNull("weight")) font.setFontVariationSettings("'wght' ${f.getDouble("weight")}")
        val face = Typeface.CustomFallbackBuilder(FontFamily.Builder(font.build()).build())
            .setSystemFallback("sans-serif")
            .build()
        return Letters(face, f.getDouble("scale").toFloat())
    }

    private fun picture(name: String): Bitmap? =
        Native.lookFile(id, name)?.let { BitmapFactory.decodeByteArray(it, 0, it.size) }

    companion object {
        /** The theme in use ([Themes]). What is already drawn has to be built again after a change. */
        @Volatile
        var theme = Themes.DARK

        private var now: Look? = null

        fun now(): Look = now?.takeIf { it.id == theme } ?: of(theme).also { now = it }

        /** Another theme than the one in use, to show it. */
        fun of(id: String) = Look(id, JSONObject(checkNotNull(Native.look(id))))
    }
}
