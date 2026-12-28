package com.nostyra.launcher

import android.graphics.RectF
import android.os.SystemClock
import android.view.InputDevice
import android.view.MotionEvent
import android.view.View
import androidx.test.platform.app.InstrumentationRegistry

internal fun onMain(test: () -> Unit) = InstrumentationRegistry.getInstrumentation().runOnMainSync(test)

/** A phone, a tablet and an unfolded phone, held both ways. */
internal val displays = listOf(393 to 873, 873 to 393, 360 to 640, 640 to 360, 720 to 1152, 1152 to 720, 690 to 829, 829 to 690)

/** Fingers on a screen, each with a number. */
internal class Fingers(private val screen: View) {
    private val at = sortedMapOf<Int, Pair<Float, Float>>()
    private val downTime = SystemClock.uptimeMillis()

    fun press(id: Int, x: Float, y: Float) {
        at[id] = x to y
        send(if (at.size == 1) MotionEvent.ACTION_DOWN else MotionEvent.ACTION_POINTER_DOWN, id)
    }

    fun press(id: Int, view: View) = press(id, (view.left + view.right) / 2f, (view.top + view.bottom) / 2f)

    fun move(id: Int, x: Float, y: Float) {
        at[id] = x to y
        send(MotionEvent.ACTION_MOVE, id)
    }

    fun lift(id: Int) {
        send(if (at.size == 1) MotionEvent.ACTION_UP else MotionEvent.ACTION_POINTER_UP, id)
        at.remove(id)
    }

    private fun send(action: Int, id: Int) {
        val index = if (action == MotionEvent.ACTION_MOVE) 0 else at.keys.indexOf(id)
        val pointers = at.keys.map { MotionEvent.PointerProperties().apply { this.id = it } }.toTypedArray()
        val points = at.values.map { (px, py) ->
            MotionEvent.PointerCoords().apply { x = px; y = py; pressure = 1f; size = 1f }
        }.toTypedArray()
        val event = MotionEvent.obtain(
            downTime, SystemClock.uptimeMillis(), action or (index shl MotionEvent.ACTION_POINTER_INDEX_SHIFT),
            at.size, pointers, points, 0, 0, 1f, 1f, 0, 0, InputDevice.SOURCE_TOUCHSCREEN, 0,
        )
        try {
            screen.dispatchTouchEvent(event)
        } finally {
            event.recycle()
        }
    }
}

/** The game screen without a game. */
internal class Pad(core: String, label: String? = null, grip: WiiGrip = WiiGrip.NUNCHUK) {
    val controls = GameControls()
    val surface: View
    val screen: GameScreenLayout
    val fingers: Fingers
    private var view = ScreenView.EQUAL

    init {
        val context = dpContext(InstrumentationRegistry.getInstrumentation().targetContext)
        surface = View(context)
        screen = GameScreenLayout(context, surface, padProfile("/cores/libnostyra_$core.so", label, grip), controls::set, {}, {}, {}, {},
            setStick = controls::setTouchStick, chosenView = { view }, onRearranged = controls::clearTouch,
            pen = { controls.pen })
        fingers = Fingers(screen)
    }

    fun show(width: Int, height: Int, view: ScreenView) {
        this.view = view
        // As the size button does; a rotation only comes with another size.
        screen.rearrange()
        screen.layoutAt(width, height)
    }

    /** The lower screen as it is drawn. */
    fun lower() = RectF(screen.screens[1]).apply { offset(surface.left.toFloat(), surface.top.toFloat()) }
}
