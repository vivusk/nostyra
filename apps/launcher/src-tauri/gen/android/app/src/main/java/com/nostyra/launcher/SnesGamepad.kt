package com.nostyra.launcher

import android.content.Context
import android.content.res.ColorStateList
import android.graphics.Rect
import android.graphics.Typeface
import android.graphics.drawable.GradientDrawable
import android.graphics.drawable.RippleDrawable
import android.view.View
import android.view.ViewGroup
import android.widget.Button
import kotlin.math.roundToInt

internal const val GAME_OVERLAY_OPACITY = .6f

internal class SnesGamepad(
    context: Context,
    private val overlay: Boolean,
    dpad: DpadView,
    gameButton: (PadButton) -> Button,
    holdSpeed: Button,
    pickSpeed: Button,
    extraShoulders: Boolean = false,
) : ViewGroup(context) {
    companion object {
        private const val DESIGN_WIDTH = 360f
        private const val DESIGN_HEIGHT = 304f
        private const val PORTRAIT_MAX_WIDTH_DP = 480f
        private const val OVERLAY_MAX_WIDTH_DP = 360f
    }

    private enum class Column { LEFT, CENTER, RIGHT }

    private data class Position(val bounds: Rect, val column: Column)

    private val positions = mutableListOf<Position>()
    private var scale = 1f

    init {
        if (overlay) {
            alpha = GAME_OVERLAY_OPACITY
        } else {
            setBackgroundColor(0xff191a24.toInt())
        }
        val shoulder = 0xff393c50.toInt()
        val face = 0xff50428f.toInt()
        val faceAccent = 0xff664caa.toInt()
        val center = 0xff333647.toInt()

        place(gameButton(PadButton.L), 14, 12, 98, 48, shoulder, 12, Column.LEFT)
        place(gameButton(PadButton.R), 248, 12, 98, 48, shoulder, 12, Column.RIGHT)
        if (extraShoulders) {
            place(gameButton(PadButton.L2), 120, 12, 48, 48, shoulder, 12, Column.LEFT)
            place(gameButton(PadButton.R2), 192, 12, 48, 48, shoulder, 12, Column.RIGHT)
        }

        addAt(dpad, 14, 70, 128, 128, Column.LEFT)
        place(gameButton(PadButton.X), 237, 66, 54, 54, face, 27, Column.RIGHT)
        place(gameButton(PadButton.Y), 181, 122, 54, 54, face, 27, Column.RIGHT)
        place(gameButton(PadButton.A), 293, 122, 54, 54, faceAccent, 27, Column.RIGHT)
        place(gameButton(PadButton.B), 237, 178, 54, 54, faceAccent, 27, Column.RIGHT)
        place(gameButton(PadButton.SELECT), 124, 199, 55, 48, center, 24)
        place(gameButton(PadButton.START), 181, 199, 55, 48, center, 24)
        place(pickSpeed, 14, 253, 82, 44, center, 12, Column.LEFT)
        place(holdSpeed, 264, 253, 82, 44, center, 12, Column.RIGHT)
    }

    private fun place(
        button: Button,
        x: Int,
        y: Int,
        width: Int,
        height: Int,
        color: Int,
        radius: Int,
        column: Column = Column.CENTER
    ) {
        button.stylePadButton(color, radius, textSizeSp = if (width == height) 17f else 12f)
        addAt(button, x, y, width, height, column)
    }

    private fun addAt(view: View, x: Int, y: Int, width: Int, height: Int, column: Column) {
        positions.add(Position(Rect(x, y, x + width, y + height), column))
        addView(view, LayoutParams(width, height))
    }

    override fun onMeasure(widthMeasureSpec: Int, heightMeasureSpec: Int) {
        val width = MeasureSpec.getSize(widthMeasureSpec)
        val maxWidth = if (overlay) OVERLAY_MAX_WIDTH_DP else PORTRAIT_MAX_WIDTH_DP
        val paddingHeight = paddingTop + paddingBottom
        val availableWidth = (width - paddingLeft - paddingRight).coerceAtLeast(0)
        val contentWidth = minOf(availableWidth.toFloat(), maxWidth * resources.displayMetrics.density)
        val desiredHeight = (contentWidth / DESIGN_WIDTH * DESIGN_HEIGHT).roundToInt()
        val height = resolveSize(desiredHeight + paddingHeight, heightMeasureSpec)
        scale = minOf(contentWidth / DESIGN_WIDTH, (height - paddingHeight).coerceAtLeast(0) / DESIGN_HEIGHT)
        setMeasuredDimension(width, height)
        positions.forEachIndexed { index, (bounds) ->
            val childWidth = scaled(bounds.right) - scaled(bounds.left)
            val childHeight = scaled(bounds.bottom) - scaled(bounds.top)
            getChildAt(index).measure(
                MeasureSpec.makeMeasureSpec(childWidth, MeasureSpec.EXACTLY),
                MeasureSpec.makeMeasureSpec(childHeight, MeasureSpec.EXACTLY)
            )
        }
    }

    override fun onLayout(changed: Boolean, left: Int, top: Int, right: Int, bottom: Int) {
        val designWidth = scaled(DESIGN_WIDTH.toInt())
        val leftOffset = paddingLeft
        val rightOffset = (width - paddingRight - designWidth).coerceAtLeast(leftOffset)
        val centerOffset = ((width - designWidth) / 2).coerceIn(leftOffset, rightOffset)
        positions.forEachIndexed { index, (bounds, column) ->
            val offsetX = when (if (overlay) column else Column.CENTER) {
                Column.LEFT -> leftOffset
                Column.CENTER -> centerOffset
                Column.RIGHT -> rightOffset
            }
            getChildAt(index).layout(
                offsetX + scaled(bounds.left), paddingTop + scaled(bounds.top),
                offsetX + scaled(bounds.right), paddingTop + scaled(bounds.bottom)
            )
        }
    }

    private fun scaled(value: Int) = (value * scale).roundToInt()
}

internal fun Button.stylePadButton(color: Int, radiusDp: Int, textSizeSp: Float = 12f) {
    setTextColor(0xfff5f2ff.toInt())
    textSize = textSizeSp
    typeface = Typeface.DEFAULT_BOLD
    setPadding(0, 0, 0, 0)
    backgroundTintList = null
    val shape = GradientDrawable().apply {
        setColor(color)
        cornerRadius = radiusDp * resources.displayMetrics.density
    }
    background = RippleDrawable(ColorStateList.valueOf(0x50ffffff), shape, null)
}
