package com.nostyra.launcher

import android.graphics.Canvas
import android.graphics.Paint
import android.graphics.Path
import android.graphics.RectF

internal object PadStyle {
    const val SCREEN = 0xff0d0e14.toInt()
    const val CONTROL = 0xff1d1f2b.toInt()
    const val PRESSED = 0xff2a2d3d.toInt()
    const val CHIP = 0xff181a24.toInt()
    const val TEXT = 0xffe9eaf2.toInt()
    const val SOFT_TEXT = 0xffa8aac0.toInt()
    const val ICON = 0xffc9cbe0.toInt()
    const val ARROW = 0xff7d809a.toInt()
    const val BORDER = 0x12ffffff
    const val SHADOW = 0x59000000

    fun outline(path: Path, bounds: RectF, shape: PadShape, radius: Float) {
        val left = if (shape == PadShape.EDGE_LEFT) 0f else radius
        val right = if (shape == PadShape.EDGE_RIGHT) 0f else radius
        path.rewind()
        path.addRoundRect(bounds, floatArrayOf(left, left, right, right, right, right, left, left), Path.Direction.CW)
    }

    fun drawSurface(
        canvas: Canvas, path: Path, bounds: RectF, paint: Paint, unit: Float, fill: Int, border: Int = BORDER,
    ) {
        paint.style = Paint.Style.FILL
        paint.color = fill
        canvas.drawPath(path, paint)
        val save = canvas.save()
        canvas.clipPath(path)
        paint.color = SHADOW
        canvas.drawRect(bounds.left, bounds.bottom - 3 * unit, bounds.right, bounds.bottom, paint)
        canvas.restoreToCount(save)
        paint.style = Paint.Style.STROKE
        paint.strokeWidth = unit
        paint.color = border
        canvas.drawPath(path, paint)
        paint.style = Paint.Style.FILL
    }
}
