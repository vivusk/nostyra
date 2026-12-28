package com.nostyra.launcher

import android.annotation.SuppressLint
import android.content.Context
import android.view.MotionEvent
import android.view.View

/** Lies over what a finger can touch: [columns] by [rows]. The first finger is the pen until it lifts, wherever it goes. */
@SuppressLint("ViewConstructor", "ClickableViewAccessibility")
internal class PenView(
    context: Context, name: String, private val columns: Int, private val rows: Int, private val pen: () -> GamePen,
) : View(context) {
    private var pointer = -1

    init {
        contentDescription = name
    }

    override fun onTouchEvent(event: MotionEvent): Boolean {
        when (event.actionMasked) {
            MotionEvent.ACTION_DOWN -> pointer = event.getPointerId(0)
            MotionEvent.ACTION_UP -> return lift()
            MotionEvent.ACTION_POINTER_UP -> if (event.getPointerId(event.actionIndex) == pointer) return lift()
            MotionEvent.ACTION_CANCEL -> {
                pointer = -1
                pen().cancel()
                return true
            }
        }
        val index = event.findPointerIndex(pointer)
        if (index >= 0) pen().touch(penPixel(event.getX(index), event.getY(index), width, height, columns, rows))
        return true
    }

    private fun lift(): Boolean {
        if (pointer != -1) pen().lift()
        pointer = -1
        return true
    }
}
