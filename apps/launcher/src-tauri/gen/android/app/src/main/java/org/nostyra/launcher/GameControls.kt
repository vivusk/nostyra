package org.nostyra.launcher

import android.content.Context
import android.graphics.Canvas
import android.graphics.Color
import android.graphics.Paint
import android.view.MotionEvent
import android.view.View
import kotlin.math.abs

/** The core sees the union of each independent touch or controller source. */
internal class GameControls {
    private val sources = mutableMapOf<String, Int>()
    @Synchronized fun set(source: String, mask: Int) {
        if (mask == 0) sources.remove(source) else sources[source] = mask
    }
    @Synchronized fun setBit(source: String, bit: Int, pressed: Boolean) {
        val old = sources[source] ?: 0
        set(source, if (pressed) old or (1 shl bit) else old and (1 shl bit).inv())
    }
    @Synchronized fun clear() = sources.clear()
    @Synchronized fun buttons(): Int = sources.values.fold(0) { a, b -> a or b }
}

internal fun dpadMask(x: Float, y: Float, width: Int, height: Int): Int {
    if (width <= 0 || height <= 0 || x < 0 || y < 0 || x >= width || y >= height) return 0
    val dx = (x / width - .5f) * 2
    val dy = (y / height - .5f) * 2
    val horizontal = abs(dx)
    val vertical = abs(dy)
    if (maxOf(horizontal, vertical) < .25f) return 0
    var mask = 0
    if (horizontal > vertical / 2) mask = mask or (1 shl if (dx < 0) 6 else 7)
    if (vertical > horizontal / 2) mask = mask or (1 shl if (dy < 0) 4 else 5)
    return mask
}

internal class DpadView(context: Context, private val update: (Int) -> Unit) : View(context) {
    private val paint = Paint(Paint.ANTI_ALIAS_FLAG).apply {
        color = Color.WHITE
        textSize = 20 * resources.displayMetrics.density
        textAlign = Paint.Align.CENTER
    }
    private var pointer = -1
    init { setBackgroundColor(0x88505050.toInt()); contentDescription = "D-pad" }
    override fun onDraw(canvas: Canvas) {
        super.onDraw(canvas)
        canvas.drawText("↑", width / 2f, height * .27f, paint)
        canvas.drawText("↓", width / 2f, height * .9f, paint)
        canvas.drawText("←", width * .2f, height * .6f, paint)
        canvas.drawText("→", width * .8f, height * .6f, paint)
    }
    override fun onTouchEvent(event: MotionEvent): Boolean {
        when (event.actionMasked) {
            MotionEvent.ACTION_DOWN -> pointer = event.getPointerId(0)
            MotionEvent.ACTION_UP, MotionEvent.ACTION_CANCEL -> { pointer = -1; update(0); return true }
            MotionEvent.ACTION_POINTER_UP -> if (event.getPointerId(event.actionIndex) == pointer) {
                pointer = -1; update(0); return true
            }
        }
        val index = event.findPointerIndex(pointer)
        if (index >= 0) update(dpadMask(event.getX(index), event.getY(index), width, height))
        return true
    }
}
