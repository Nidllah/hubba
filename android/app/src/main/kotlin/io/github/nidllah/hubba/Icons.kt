package io.github.nidllah.hubba

import android.graphics.Canvas
import android.graphics.ColorFilter
import android.graphics.Paint
import android.graphics.Path
import android.graphics.PixelFormat
import android.graphics.drawable.Drawable

/** The app's icons: lines on a square of 24 by 24, in whatever colour the theme says. */
enum class Icon(val draw: Path.() -> Unit) {
    PICTURE({
        box(3f, 4f, 21f, 20f, 3f)
        addCircle(8.5f, 9.5f, 1.6f, Path.Direction.CW)
        line(4f, 18f, 9.5f, 13f, 13.5f, 16.5f, 16.5f, 14f, 20.5f, 17.5f)
    }),
    CAMERA({
        moveTo(4f, 8f)
        lineTo(7f, 8f)
        lineTo(9f, 5f)
        lineTo(15f, 5f)
        lineTo(17f, 8f)
        lineTo(20f, 8f)
        quadTo(21f, 8f, 21f, 9f)
        lineTo(21f, 18f)
        quadTo(21f, 20f, 19f, 20f)
        lineTo(5f, 20f)
        quadTo(3f, 20f, 3f, 18f)
        lineTo(3f, 9f)
        quadTo(3f, 8f, 4f, 8f)
        close()
        addCircle(12f, 13.5f, 3.6f, Path.Direction.CW)
    }),
    FILE({
        moveTo(6f, 3f)
        lineTo(14f, 3f)
        lineTo(19f, 8f)
        lineTo(19f, 19f)
        quadTo(19f, 21f, 17f, 21f)
        lineTo(6f, 21f)
        quadTo(4f, 21f, 4f, 19f)
        lineTo(4f, 5f)
        quadTo(4f, 3f, 6f, 3f)
        close()
        line(14f, 3f, 14f, 8f, 19f, 8f)
    }),
    CLIPBOARD({
        box(5f, 4.5f, 19f, 21f, 2.5f)
        line(9f, 4.5f, 9f, 3f, 15f, 3f, 15f, 4.5f)
        line(9f, 11f, 15f, 11f)
        line(9f, 15f, 13f, 15f)
    }),
    COMPUTER({
        box(3f, 4f, 21f, 16f, 2f)
        line(9f, 20f, 15f, 20f)
        line(12f, 16f, 12f, 20f)
    }),
    LAPTOP({
        box(5f, 5f, 19f, 15f, 1.5f)
        line(2.5f, 19f, 21.5f, 19f)
    }),
    DEVICES({
        box(2.5f, 5f, 15.5f, 15f, 1.5f)
        line(6f, 19f, 12f, 19f)
        box(17f, 9f, 22f, 19f, 1.3f)
    }),
    TASKS({
        box(4f, 4f, 20f, 20f, 3.5f)
        line(8.5f, 12.2f, 10.9f, 14.6f, 15.7f, 9.6f)
    }),
    SETTINGS({
        line(4f, 7f, 13f, 7f)
        line(17f, 7f, 20f, 7f)
        line(4f, 17f, 7f, 17f)
        line(11f, 17f, 20f, 17f)
        addCircle(15f, 7f, 2f, Path.Direction.CW)
        addCircle(9f, 17f, 2f, Path.Direction.CW)
    }),
    FROM({
        line(12f, 4f, 12f, 16f)
        line(7f, 11.5f, 12f, 16.5f, 17f, 11.5f)
        line(5f, 20f, 19f, 20f)
    }),
    TO({
        line(12f, 20f, 12f, 8f)
        line(7f, 12.5f, 12f, 7.5f, 17f, 12.5f)
        line(5f, 4f, 19f, 4f)
    }),
    ADD({
        line(12f, 5f, 12f, 19f)
        line(5f, 12f, 19f, 12f)
    }),
    BACK({
        line(19f, 12f, 5f, 12f)
        line(11f, 6f, 5f, 12f, 11f, 18f)
    }),
    /** A painter's palette. */
    APPEARANCE({
        moveTo(12f, 3f)
        cubicTo(7f, 3f, 3f, 7f, 3f, 12f)
        cubicTo(3f, 17f, 7f, 21f, 12f, 21f)
        cubicTo(13.6f, 21f, 14f, 19.8f, 13.4f, 18.7f)
        cubicTo(12.6f, 17.2f, 13.6f, 15.8f, 15.2f, 15.8f)
        lineTo(18f, 15.8f)
        cubicTo(19.7f, 15.8f, 21f, 14.5f, 21f, 12.8f)
        cubicTo(21f, 7f, 17f, 3f, 12f, 3f)
        close()
        addCircle(7.8f, 11f, 0.6f, Path.Direction.CW)
        addCircle(11f, 7.4f, 0.6f, Path.Direction.CW)
        addCircle(15.8f, 8.6f, 0.6f, Path.Direction.CW)
    }),
    /** Opens a page. */
    GO({ line(9f, 5.5f, 15.5f, 12f, 9f, 18.5f) }),
    PHONE({
        box(6.5f, 2.5f, 17.5f, 21.5f, 2.5f)
        line(11f, 18.5f, 13f, 18.5f)
    }),
    /** There is more to choose from below. */
    OPENS({ line(7f, 10f, 12f, 15f, 17f, 10f) }),
    MORE({
        addCircle(12f, 5f, 0.7f, Path.Direction.CW)
        addCircle(12f, 12f, 0.7f, Path.Direction.CW)
        addCircle(12f, 19f, 0.7f, Path.Direction.CW)
    }),
    CLOSE({
        line(6.5f, 6.5f, 17.5f, 17.5f)
        line(17.5f, 6.5f, 6.5f, 17.5f)
    }),
    SEARCH({
        addCircle(10.5f, 10.5f, 6f, Path.Direction.CW)
        line(15f, 15f, 20f, 20f)
    }),
    HELP({
        addCircle(12f, 12f, 9f, Path.Direction.CW)
        moveTo(9.3f, 9.8f)
        cubicTo(9.3f, 6.2f, 14.9f, 6.4f, 14.7f, 9.8f)
        cubicTo(14.6f, 11.6f, 12f, 11.8f, 12f, 13.8f)
        addCircle(12f, 16.7f, 0.4f, Path.Direction.CW)
    }),
    DONE({ line(5f, 12.5f, 10f, 17.5f, 19f, 7.5f) }),
    /** What is said. */
    CHAT({
        moveTo(6f, 4.5f)
        lineTo(18f, 4.5f)
        quadTo(20f, 4.5f, 20f, 6.5f)
        lineTo(20f, 14f)
        quadTo(20f, 16f, 18f, 16f)
        lineTo(10f, 16f)
        lineTo(5.5f, 20f)
        lineTo(5.5f, 16f)
        quadTo(4f, 16f, 4f, 14f)
        lineTo(4f, 6.5f)
        quadTo(4f, 4.5f, 6f, 4.5f)
        close()
    }),
    UP({
        line(12f, 19f, 12f, 5f)
        line(6f, 11f, 12f, 5f, 18f, 11f)
    }),
    WIFI({
        moveTo(3f, 9.5f)
        quadTo(12f, 1.5f, 21f, 9.5f)
        moveTo(6.5f, 13.3f)
        quadTo(12f, 8.5f, 17.5f, 13.3f)
        addCircle(12f, 17.5f, 1.2f, Path.Direction.CW)
    }),
}

private fun Path.box(left: Float, top: Float, right: Float, bottom: Float, corner: Float) =
    addRoundRect(left, top, right, bottom, corner, corner, Path.Direction.CW)

/** Through these points (x, y, x, y…). */
private fun Path.line(vararg at: Float) {
    moveTo(at[0], at[1])
    for (i in 2 until at.size step 2) lineTo(at[i], at[i + 1])
}

class IconPicture(icon: Icon, private val side: Int, color: Int) : Drawable() {
    private val shape = Path().apply(icon.draw)
    private val paint = Paint(Paint.ANTI_ALIAS_FLAG).apply {
        this.color = color
        style = Paint.Style.STROKE
        strokeWidth = 1.8f
        strokeCap = Paint.Cap.ROUND
        strokeJoin = Paint.Join.ROUND
    }

    override fun draw(canvas: Canvas) {
        val saved = canvas.save()
        canvas.translate(bounds.left.toFloat(), bounds.top.toFloat())
        canvas.scale(bounds.width() / 24f, bounds.height() / 24f)
        canvas.drawPath(shape, paint)
        canvas.restoreToCount(saved)
    }

    override fun getIntrinsicWidth() = side

    override fun getIntrinsicHeight() = side

    override fun setAlpha(alpha: Int) {
        paint.alpha = alpha
    }

    override fun setColorFilter(filter: ColorFilter?) {
        paint.colorFilter = filter
    }

    @Deprecated("Android still asks for it")
    override fun getOpacity() = PixelFormat.TRANSLUCENT
}
