package com.nostyra.launcher

import android.content.Context
import android.graphics.Canvas
import android.graphics.Paint
import android.graphics.Path
import android.graphics.RectF
import android.view.MotionEvent
import android.view.View
import kotlin.math.abs

/** The core sees the union of each independent touch or controller source. */
internal class GameControls {
    private val axes = IntArray(4)
    private val sources = mutableMapOf<String, Int>()
    val pen = GamePen()
    @Synchronized fun set(source: String, mask: Int) {
        if (mask == 0) sources.remove(source) else sources[source] = mask
    }
    @Synchronized fun setBit(source: String, bit: Int, pressed: Boolean) {
        val old = sources[source] ?: 0
        set(source, if (pressed) old or (1 shl bit) else old and (1 shl bit).inv())
    }
    @Synchronized fun clear() {
        sources.clear()
        axes.fill(0)
        pen.cancel()
    }
    @Synchronized fun clearTouch() {
        sources.keys.removeAll { it.startsWith("touch:") }
        axes.fill(0)
        pen.cancel()
    }
    @Synchronized fun setTouchStick(right: Boolean, x: Int, y: Int) {
        val index = if (right) 2 else 0
        axes[index] = x
        axes[index + 1] = y
    }
    @Synchronized fun sticks(): IntArray = axes.copyOf()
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

internal class DpadView(
    context: Context,
    private val split: Boolean = false,
    private val update: (Int) -> Unit
) : View(context) {
    private val paint = Paint(Paint.ANTI_ALIAS_FLAG)
    private val outline = Path()
    private val arm = Path()
    private val splitArm = Path()
    private val splitBounds = RectF()
    private val arrow = Path()
    private val bounds = RectF()
    private var pointer = -1
    private var landscape = false

    fun showLandscape(wide: Boolean) {
        if (landscape == wide) return
        landscape = wide
        if (split && width > 0 && height > 0) onSizeChanged(width, height, width, height)
        invalidate()
    }
    private var mask = 0

    init {
        contentDescription = "D-pad"
    }

    override fun onSizeChanged(w: Int, h: Int, oldw: Int, oldh: Int) {
        if (split) {
            val wide = landscape
            val half = w * (if (wide) 20f / 124 else 26f / 156)
            val length = h * (if (wide) 48f / 124 else 60f / 156)
            val radius = w * (if (wide) 9f / 124 else 10f / 156)
            val left = w / 2f - half
            val right = w / 2f + half
            val inset = w / 312f
            splitArm.rewind()
            splitArm.moveTo(left, radius + inset)
            splitArm.quadTo(left, inset, left + radius, inset)
            splitArm.lineTo(right - radius, inset)
            splitArm.quadTo(right, inset, right, radius + inset)
            splitArm.lineTo(right, length * .7f)
            splitArm.lineTo(w / 2f, length)
            splitArm.lineTo(left, length * .7f)
            splitArm.close()
            splitArm.computeBounds(splitBounds, true)
            return
        }
        val radius = w / 13f
        val inset = w / 312f
        outline.rewind()
        outline.addRoundRect(w / 3f, inset, 2 * w / 3f, h - inset, radius, radius, Path.Direction.CW)
        arm.rewind()
        arm.addRoundRect(inset, h / 3f, w - inset, 2 * h / 3f, radius, radius, Path.Direction.CW)
        outline.op(arm, Path.Op.UNION)
        outline.computeBounds(bounds, true)
    }

    override fun onDraw(canvas: Canvas) {
        val w = width.toFloat()
        val h = height.toFloat()
        if (split) {
            val rotations = SPLIT_ARROWS
            for (index in rotations.indices) {
                val (rotation, bit) = rotations[index]
                canvas.save()
                canvas.rotate(rotation, w / 2, h / 2)
                val fill = if (mask and (1 shl bit) != 0) PadStyle.PRESSED else PadStyle.CONTROL
                PadStyle.drawSurface(canvas, splitArm, splitBounds, paint, w / 156f, fill)
                drawArrow(canvas, w / 2, splitBounds.height() * .39f, 0f, bit)
                canvas.restore()
            }
            return
        }
        PadStyle.drawSurface(canvas, outline, bounds, paint, w / 156f, PadStyle.CONTROL)
        canvas.save()
        canvas.clipPath(outline)
        paint.color = PadStyle.PRESSED
        if (mask and (1 shl 4) != 0) canvas.drawRect(w / 3, 0f, 2 * w / 3, h / 3, paint)
        if (mask and (1 shl 5) != 0) canvas.drawRect(w / 3, 2 * h / 3, 2 * w / 3, h, paint)
        if (mask and (1 shl 6) != 0) canvas.drawRect(0f, h / 3, w / 3, 2 * h / 3, paint)
        if (mask and (1 shl 7) != 0) canvas.drawRect(2 * w / 3, h / 3, w, 2 * h / 3, paint)
        canvas.restore()
        paint.color = 0xff161822.toInt()
        canvas.drawCircle(w / 2, h / 2, w * .07f, paint)
        drawArrow(canvas, w / 2, h / 6, 0f, 4)
        drawArrow(canvas, w / 2, h * 5 / 6, 180f, 5)
        drawArrow(canvas, w / 6, h / 2, 270f, 6)
        drawArrow(canvas, w * 5 / 6, h / 2, 90f, 7)
    }

    private fun drawArrow(canvas: Canvas, x: Float, y: Float, rotation: Float, bit: Int) {
        val size = width / 26f
        arrow.rewind()
        arrow.moveTo(x - size, y + size * 2 / 3)
        arrow.lineTo(x, y - size * 2 / 3)
        arrow.lineTo(x + size, y + size * 2 / 3)
        arrow.close()
        paint.color = if (mask and (1 shl bit) != 0) PadStyle.TEXT else PadStyle.ARROW
        canvas.save()
        canvas.rotate(rotation, x, y)
        canvas.drawPath(arrow, paint)
        canvas.restore()
    }

    private companion object {
        val SPLIT_ARROWS = listOf(0f to 4, 180f to 5, 270f to 6, 90f to 7)
    }

    private fun updateMask(nextMask: Int) {
        if (mask != nextMask) invalidate()
        mask = nextMask
        update(mask)
    }

    override fun onTouchEvent(event: MotionEvent): Boolean {
        when (event.actionMasked) {
            MotionEvent.ACTION_DOWN -> pointer = event.getPointerId(0)
            MotionEvent.ACTION_UP, MotionEvent.ACTION_CANCEL -> { pointer = -1; updateMask(0); return true }
            MotionEvent.ACTION_POINTER_UP -> if (event.getPointerId(event.actionIndex) == pointer) {
                pointer = -1; updateMask(0); return true
            }
        }
        val index = event.findPointerIndex(pointer)
        if (index >= 0) updateMask(dpadMask(event.getX(index), event.getY(index), width, height))
        return true
    }
}
