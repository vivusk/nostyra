package com.nostyra.launcher

import android.content.Context
import android.graphics.Canvas
import android.graphics.Paint
import android.graphics.Typeface
import android.os.Handler
import android.os.Looper
import android.view.MotionEvent
import android.view.View
import android.view.ViewConfiguration
import kotlin.math.hypot

internal const val STICK_MAX = 32767
private const val DEAD_ZONE = .08f

internal fun stickVector(dx: Float, dy: Float, radius: Float): Pair<Int, Int> {
    if (radius <= 0f) return 0 to 0
    val distance = hypot(dx, dy)
    val fraction = distance / radius
    if (fraction <= DEAD_ZONE) return 0 to 0
    val adjusted = (fraction.coerceAtMost(1f) - DEAD_ZONE) / (1f - DEAD_ZONE)
    val scale = adjusted * STICK_MAX / distance
    return (dx * scale).toInt() to (dy * scale).toInt()
}

internal class AnalogStickView(
    context: Context,
    private val label: String,
    private val onMove: (Int, Int) -> Unit,
    /** Null: this stick is no button. */
    private val onClick: ((Boolean) -> Unit)?,
    private val labelColor: Int = PadStyle.ARROW,
) : View(context) {
    private val paint = Paint(Paint.ANTI_ALIAS_FLAG).apply {
        typeface = Typeface.DEFAULT_BOLD
        textAlign = Paint.Align.CENTER
    }
    private val handler = Handler(Looper.getMainLooper())
    private val releaseClick = Runnable { onClick?.invoke(false) }
    private val touchSlop = ViewConfiguration.get(context).scaledTouchSlop
    private val tapTimeout = ViewConfiguration.getTapTimeout() + 150L
    private var pointer = -1
    private var downTime = 0L
    private var downX = 0f
    private var downY = 0f
    private var dragged = false
    private var x = 0
    private var y = 0
    private var wide = false

    init {
        contentDescription = when (label) {
            "L3" -> "Left stick, press for L3"
            "R3" -> "Right stick, press for R3"
            "C" -> "C stick"
            "Tilt" -> "Tilt the Remote"
            else -> "Control stick"
        }
        if (onClick != null) setOnClickListener {
            if (!isEnabled) return@setOnClickListener
            handler.removeCallbacks(releaseClick)
            onClick.invoke(true)
            handler.postDelayed(releaseClick, 100L)
        }
        isEnabled = false
    }

    override fun setEnabled(enabled: Boolean) {
        super.setEnabled(enabled)
        alpha = if (enabled) 1f else .35f
        if (!enabled) reset()
    }

    fun showLandscape(wide: Boolean) {
        this.wide = wide
        invalidate()
    }

    fun reset() {
        pointer = -1
        update(0, 0)
        handler.removeCallbacks(releaseClick)
        onClick?.invoke(false)
    }

    override fun onDetachedFromWindow() {
        reset()
        super.onDetachedFromWindow()
    }

    override fun onDraw(canvas: Canvas) {
        val unit = width / if (wide) 84f else 104f
        val base = minOf(width, height) / 2f
        val knob = (if (wide) 25f else 31f) * unit
        val cx = width / 2f
        val cy = height / 2f
        circle(canvas, cx, cy, base, 0x0fffffff)
        circle(canvas, cx, cy, base - unit, 0xff14161f.toInt())
        val travel = (base - knob - unit) / STICK_MAX
        val knobX = cx + x * travel
        val knobY = cy + y * travel
        circle(canvas, knobX, knobY, knob, 0x1affffff)
        circle(canvas, knobX, knobY, knob - unit, 0xff2d3043.toInt())
        circle(canvas, knobX, knobY, knob - (if (wide) 6f else 7f) * unit, 0xff262938.toInt())
        paint.color = labelColor
        paint.textSize = (if (wide) 10f else 11f) * unit
        canvas.drawText(label, knobX, knobY - (paint.ascent() + paint.descent()) / 2, paint)
    }

    private fun circle(canvas: Canvas, x: Float, y: Float, radius: Float, color: Int) {
        paint.color = color
        canvas.drawCircle(x, y, radius, paint)
    }

    override fun onTouchEvent(event: MotionEvent): Boolean {
        if (!isEnabled) return false
        val centerX = width / 2f
        val centerY = height / 2f
        val radius = minOf(centerX, centerY)
        when (event.actionMasked) {
            MotionEvent.ACTION_DOWN -> {
                if (hypot(event.x - centerX, event.y - centerY) > radius) return false
                pointer = event.getPointerId(0)
                downX = event.x
                downY = event.y
                downTime = event.eventTime
                // Without a click there is no tap to wait for.
                dragged = onClick == null
                if (dragged) point(event.x - centerX, event.y - centerY, radius)
            }
            MotionEvent.ACTION_MOVE -> {
                val index = event.findPointerIndex(pointer)
                if (index >= 0) {
                    for (history in 0 until event.historySize) {
                        trackDrag(event.getHistoricalX(index, history), event.getHistoricalY(index, history))
                    }
                    val px = event.getX(index)
                    val py = event.getY(index)
                    trackDrag(px, py)
                    if (dragged) point(px - centerX, py - centerY, radius)
                }
            }
            MotionEvent.ACTION_UP, MotionEvent.ACTION_POINTER_UP -> {
                val index = event.actionIndex
                if (event.getPointerId(index) == pointer) {
                    trackDrag(event.getX(index), event.getY(index))
                    pointer = -1
                    update(0, 0)
                    val cancelled = event.flags and MotionEvent.FLAG_CANCELED != 0
                    if (!cancelled && !dragged && event.eventTime - downTime <= tapTimeout) performClick()
                }
            }
            MotionEvent.ACTION_CANCEL -> reset()
        }
        return true
    }

    private fun trackDrag(x: Float, y: Float) {
        if (hypot(x - downX, y - downY) > touchSlop) dragged = true
    }

    private fun point(dx: Float, dy: Float, radius: Float) {
        val (x, y) = stickVector(dx, dy, radius)
        update(x, y)
    }

    private fun update(x: Int, y: Int) {
        this.x = x
        this.y = y
        onMove(x, y)
        invalidate()
    }
}
