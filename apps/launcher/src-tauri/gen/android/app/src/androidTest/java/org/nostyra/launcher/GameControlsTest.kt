package org.nostyra.launcher

import android.os.SystemClock
import android.view.MotionEvent
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith

@RunWith(AndroidJUnit4::class)
class GameControlsTest {
    @Test fun sourcesRemainIndependentAcrossDisconnectAndPause() {
        val controls = GameControls()
        controls.setBit("touch:0", 0, true)
        controls.setBit("device:1", 0, true)
        controls.setBit("device:2", 1, true)
        controls.setBit("touch:0", 0, false)
        assertEquals(3, controls.buttons())
        controls.set("device:1", 0)
        assertEquals(2, controls.buttons())
        controls.clear()
        assertEquals(0, controls.buttons())
        controls.setBit("device:2", 1, true)
        assertEquals(2, controls.buttons())
    }

    @Test fun dpadChangesDirectionWhileDragging() {
        val instrumentation = InstrumentationRegistry.getInstrumentation()
        instrumentation.runOnMainSync {
            var buttons = 0
            val pad = DpadView(instrumentation.targetContext) { buttons = it }
            pad.layout(0, 0, 100, 100)
            val downTime = SystemClock.uptimeMillis()
            fun send(action: Int, x: Float, y: Float) {
                val event = MotionEvent.obtain(downTime, SystemClock.uptimeMillis(), action, x, y, 0)
                try {
                    assertTrue(pad.dispatchTouchEvent(event))
                } finally {
                    event.recycle()
                }
            }
            send(MotionEvent.ACTION_DOWN, 5f, 50f)
            assertEquals(1 shl 6, buttons)
            send(MotionEvent.ACTION_MOVE, 5f, 5f)
            assertEquals((1 shl 6) or (1 shl 4), buttons)
            send(MotionEvent.ACTION_MOVE, 50f, 5f)
            assertEquals(1 shl 4, buttons)
            send(MotionEvent.ACTION_MOVE, 120f, 5f)
            assertEquals(0, buttons)
            send(MotionEvent.ACTION_MOVE, 50f, 5f)
            send(MotionEvent.ACTION_CANCEL, 50f, 5f)
            assertEquals(0, buttons)
        }
    }
}
