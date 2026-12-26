package com.nostyra.launcher

import android.content.Context
import android.graphics.Canvas
import android.graphics.Paint
import android.graphics.Path
import android.graphics.RectF
import android.graphics.Typeface
import android.view.MotionEvent
import android.view.View
import kotlin.math.min
import kotlin.math.roundToInt

internal class PadButtonView(
    context: Context,
    label: String,
    private val accent: Int,
    private val iconId: Int? = null,
    private val touch: ((MotionEvent) -> Unit)? = null,
) : View(context) {
    private val paint = Paint(Paint.ANTI_ALIAS_FLAG).apply {
        typeface = Typeface.DEFAULT_BOLD
        textAlign = Paint.Align.CENTER
    }
    private val outline = Path()
    private val bounds = RectF()
    private val icon = iconId?.let { context.getDrawable(it)?.mutate() }
    private val labelText = label
    private var shape = PadShape.RECT
    private var unit = resources.displayMetrics.density
    private var hitPad = 0f
    private var fontSize = 16f
    private var labelColor = PadStyle.TEXT
    private var iconColor = PadStyle.ICON
    private var radius = 16f
    private var toolbar = false
    private var pointer = -1
    private val playStationGlyph = iconId in PS_GLYPHS

    var active = false
        set(value) { field = value; invalidate() }

    init {
        contentDescription = label
        if (touch != null) isClickable = true
    }

    fun style(
        shape: PadShape, unit: Float, hitPad: Float = 0f, fontSize: Float = 16f,
        labelColor: Int = PadStyle.TEXT, radius: Float = 16f, toolbar: Boolean = false,
        iconColor: Int = PadStyle.ICON,
    ) {
        this.shape = shape
        this.unit = unit
        this.hitPad = hitPad
        this.fontSize = fontSize
        this.labelColor = labelColor
        this.radius = radius
        this.toolbar = toolbar
        this.iconColor = iconColor
        invalidate()
    }

    override fun drawableStateChanged() {
        super.drawableStateChanged()
        invalidate()
    }

    override fun onDraw(canvas: Canvas) {
        val inset = unit / 2
        if (width <= inset * 2 || height <= (hitPad + inset) * 2) return
        bounds.set(inset, hitPad + inset, width - inset, height - hitPad - inset)
        val rounding = when (shape) {
            PadShape.ROUND, PadShape.PILL -> min(bounds.width(), bounds.height()) / 2
            else -> radius * unit
        }
        if (!toolbar || isPressed) {
            PadStyle.outline(outline, bounds, shape, rounding)
            val fill = when {
                isPressed -> PadStyle.PRESSED
                iconId == R.drawable.ic_game_menu -> PadStyle.CHIP
                else -> PadStyle.CONTROL
            }
            PadStyle.drawSurface(canvas, outline, bounds, paint, unit, fill, if (active) accent else PadStyle.BORDER)
        }
        if (icon != null) {
            val half = if (playStationGlyph) fontSize * unit / 2 else 11 * unit
            icon.setBounds(
                (bounds.centerX() - half).roundToInt(), (bounds.centerY() - half).roundToInt(),
                (bounds.centerX() + half).roundToInt(), (bounds.centerY() + half).roundToInt(),
            )
            if (!playStationGlyph) icon.setTint(if (active) accent else iconColor)
            icon.draw(canvas)
        } else {
            paint.color = labelColor
            paint.textSize = fontSize * unit
            val baseline = bounds.centerY() - (paint.ascent() + paint.descent()) / 2
            if (fontSize == 11f) drawSpacedLabel(canvas, baseline) else {
                canvas.drawText(labelText, bounds.centerX(), baseline, paint)
            }
        }
    }

    private fun drawSpacedLabel(canvas: Canvas, baseline: Float) {
        val text = labelText.uppercase()
        val space = .14f * paint.textSize
        val advance = text.indices.sumOf { paint.measureText(text, it, it + 1).toDouble() }.toFloat()
        var x = bounds.centerX() - (advance + (text.length - 1) * space) / 2
        paint.textAlign = Paint.Align.LEFT
        for (index in text.indices) {
            canvas.drawText(text, index, index + 1, x, baseline, paint)
            x += paint.measureText(text, index, index + 1) + space
        }
        paint.textAlign = Paint.Align.CENTER
    }

    override fun onTouchEvent(event: MotionEvent): Boolean {
        if (touch == null) return super.onTouchEvent(event)
        when (event.actionMasked) {
            MotionEvent.ACTION_DOWN -> {
                if (shape == PadShape.ROUND) {
                    val dx = event.x - width / 2f
                    val dy = event.y - height / 2f
                    val radius = min(width, height) / 2f
                    if (dx * dx + dy * dy > radius * radius) return false
                }
                pointer = event.getPointerId(event.actionIndex)
                isPressed = true
            }
            MotionEvent.ACTION_POINTER_UP -> {
                if (event.getPointerId(event.actionIndex) != pointer) return true
                val release = MotionEvent.obtain(event)
                try {
                    release.action = MotionEvent.ACTION_UP
                    finishTouch(release)
                } finally {
                    release.recycle()
                }
                return true
            }
            MotionEvent.ACTION_UP, MotionEvent.ACTION_CANCEL -> {
                finishTouch(event)
                return true
            }
            else -> return true
        }
        touch.invoke(event)
        return true
    }

    private companion object {
        val PS_GLYPHS = setOf(R.drawable.ic_ps_triangle, R.drawable.ic_ps_square,
            R.drawable.ic_ps_circle, R.drawable.ic_ps_cross)
    }

    private fun finishTouch(event: MotionEvent) {
        if (pointer == -1) return
        pointer = -1
        isPressed = false
        touch?.invoke(event)
    }
}
