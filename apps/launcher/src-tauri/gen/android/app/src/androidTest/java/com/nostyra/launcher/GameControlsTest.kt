package com.nostyra.launcher

import android.graphics.RectF
import android.os.SystemClock
import android.view.InputDevice
import android.view.MotionEvent
import android.view.View
import android.content.Context
import android.content.res.Configuration
import android.widget.TextView
import androidx.core.view.children
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import org.junit.Assert.assertArrayEquals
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

    @Test fun changingOrientationReleasesTouchWithoutDroppingPhysicalInput() {
        val controls = GameControls()
        controls.set("touch:dpad", 1 shl 4)
        controls.set("touch:A", 1 shl 8)
        controls.set("device:1", 1 shl 4)
        controls.setTouchStick(false, 100, -100)
        controls.setTouchStick(true, 200, -200)
        assertArrayEquals(intArrayOf(100, -100, 200, -200), controls.sticks())
        controls.clearTouch()
        assertArrayEquals(IntArray(4), controls.sticks())
        assertEquals(1 shl 4, controls.buttons())
    }

    @Test fun portraitAndLandscapeKeepTouchControlsOutsideTheGame() {
        val instrumentation = InstrumentationRegistry.getInstrumentation()
        instrumentation.runOnMainSync {
            val context = dpContext(instrumentation.targetContext)
            val surface = View(context)
            val actions = mutableListOf<String>()
            val screen = GameScreenLayout(context, surface, padProfile(null, "SNES"), { _, _ -> },
                { actions.add("save") }, { actions.add("load") }, { actions.add("menu") }, {})
            val toolbar = screen.children.filterIsInstance<GameToolbar>().single()
            val dpad = screen.control("D-pad")
            val fast = screen.control("Fast-forward, off")
            for ((width, height) in listOf(390 to 844, 360 to 640)) {
                screen.layoutAt(width, height)
                assertTrue(kotlin.math.abs(surface.width - surface.height * 4f / 3f) <= 1.4f)
                assertTrue(toolbar.top >= surface.bottom)
                val pad = screen.children.filter { it !== surface && it !== toolbar && it.visibility == View.VISIBLE }
                assertTrue(pad.all { it.top >= toolbar.bottom })
            }
            toolbar.children.single { it.contentDescription == "Quick save" }.performClick()
            toolbar.children.single { it.contentDescription == "Quick load" }.performClick()
            toolbar.children.single { it.contentDescription == "Menu" }.performClick()
            assertEquals(listOf("save", "load", "menu"), actions)
            assertTrue(fast !is TextView)
            screen.hold(false)
            screen.layoutAt(844, 390)
            assertEquals(listOf(162, 0, 682, 390), listOf(surface.left, surface.top, surface.right, surface.bottom))
            assertEquals(View.GONE, toolbar.visibility)
            for (label in listOf("D-pad", "L", "Select", "Menu")) assertTrue(screen.control(label).right <= 162)
            for (label in listOf("R", "X", "A", "B", "Y", "Start", "Fast-forward, off")) {
                assertTrue(screen.control(label).left >= 682)
            }
            assertTrue(screen.control("D-pad") === dpad)
            assertTrue(screen.control("Fast-forward, off") === fast)
        }
    }

    @Test fun playStationPadsStayOutsideGameAndOnlyAcceptAnalogInDualShockMode() {
        val instrumentation = InstrumentationRegistry.getInstrumentation()
        val controls = GameControls()
        instrumentation.runOnMainSync {
            val context = dpContext(instrumentation.targetContext)
            val surface = View(context)
            var analog = false
            val screen = GameScreenLayout(
                context, surface, padProfile("/cores/libnostyra_pcsx-rearmed.so", "PS1"),
                controls::set, {}, {}, {}, {}, setStick = controls::setTouchStick,
                toggleAnalog = { analog = !analog },
            )
            val toolbar = screen.children.filterIsInstance<GameToolbar>().single()
            val left = screen.control("Left stick, press for L3")
            val analogChip = (toolbar.getChildAt(0) as android.widget.LinearLayout)
                .children.single { it.contentDescription == "Analog mode, off" }
            for (portrait in listOf(true, false)) {
                screen.hold(portrait)
                screen.layoutAt(if (portrait) 390 else 844, if (portrait) 844 else 390)
                val leftLabels = listOf("L1", "L2", "D-pad", "Left stick, press for L3", "Select")
                val rightLabels = listOf(
                    "R1", "R2", "△", "□", "○", "×", "Right stick, press for R3", "Start", "Fast-forward, off",
                )
                for (label in leftLabels + rightLabels) {
                    val control = screen.control(label)
                    assertTrue(control.top >= 0 && control.bottom <= screen.height)
                    assertTrue(control.left >= 0 && control.right <= screen.width)
                    assertTrue(if (portrait) {
                        control.top >= toolbar.bottom
                    } else if (label in leftLabels) {
                        control.right <= surface.left
                    } else {
                        control.left >= surface.right
                    })
                }
            }
            screen.hold(true)
            screen.layoutAt(390, 844)
            val down = SystemClock.uptimeMillis()
            fun send(action: Int, dx: Float = 0f, time: Long = down) {
                val event = MotionEvent.obtain(down, time, action, left.width / 2f + dx, left.height / 2f, 0)
                try {
                    left.dispatchTouchEvent(event)
                } finally {
                    event.recycle()
                }
            }
            assertEquals(.35f, left.alpha)
            send(MotionEvent.ACTION_DOWN)
            send(MotionEvent.ACTION_MOVE, left.width / 2f - 1)
            send(MotionEvent.ACTION_UP)
            assertArrayEquals(IntArray(4), controls.sticks())
            assertEquals(0, controls.buttons())

            analogChip.performClick()
            assertTrue(analog)
            screen.showAnalog(analog)
            assertEquals("Analog mode, on", analogChip.contentDescription)
            assertEquals(1f, left.alpha)
            send(MotionEvent.ACTION_DOWN)
            send(MotionEvent.ACTION_MOVE, left.width / 2f - 1)
            assertTrue(controls.sticks()[0] > 30_000)
            send(MotionEvent.ACTION_UP)
            assertArrayEquals(IntArray(4), controls.sticks())
            assertEquals(0, controls.buttons())

            send(MotionEvent.ACTION_DOWN)
            send(MotionEvent.ACTION_UP, time = down + 40)
            assertEquals(1 shl 14, controls.buttons())
        }
        SystemClock.sleep(150)
        instrumentation.runOnMainSync { assertEquals(0, controls.buttons()) }
    }

    @Test fun roundButtonDoesNotConsumeTouchesOutsideItsCircle() {
        val instrumentation = InstrumentationRegistry.getInstrumentation()
        instrumentation.runOnMainSync {
            val context = dpContext(instrumentation.targetContext)
            val controls = GameControls()
            val screen = GameScreenLayout(context, View(context), padProfile(null, null), controls::set, {}, {}, {}, {})
            screen.layoutAt(390, 844)
            val face = screen.control("X")
            val down = SystemClock.uptimeMillis()
            val event = MotionEvent.obtain(down, down, MotionEvent.ACTION_DOWN, face.left + 1f, face.top + 1f, 0)
            try {
                assertTrue(!screen.dispatchTouchEvent(event))
                assertEquals(0, controls.buttons())
            } finally {
                event.recycle()
            }
        }
    }

    @Test fun landscapeFrameFillsHeightAndKeepsItsAspectRatio() {
        assertEquals(RectF(100f, 0f, 700f, 400f), gameFrameBounds(240, 160, 800, 400, fillHeight = true))
        assertEquals(RectF(-40f, 0f, 440f, 320f), gameFrameBounds(240, 160, 400, 320, fillHeight = true))
        assertEquals(RectF(0f, 220f, 300f, 420f), gameFrameBounds(240, 160, 300, 640, fillHeight = false))
    }

    @Test fun playbackRatesHaveExpectedFrameIntervals() {
        assertEquals(
            listOf(40_000_000L, 20_000_000L, 10_000_000L, 4_000_000L, 2_000_000L, 0L),
            PlaybackSpeed.entries.map { it.frameIntervalNanos(50.0) }
        )
    }

    @Test fun frameClockKeepsTheDeadlineAfterOversleepAndResetsOnSpeedChange() {
        val clock = GameFrameClock()
        val ms = 1_000_000L
        assertEquals(8 * ms, clock.waitNanos(100 * ms, 102 * ms, 10 * ms))
        assertEquals(6 * ms, clock.waitNanos(112 * ms, 114 * ms, 10 * ms))
        assertEquals(0L, clock.waitNanos(120 * ms, 120 * ms, 0))
        assertEquals(18 * ms, clock.waitNanos(130 * ms, 132 * ms, 20 * ms))
        assertEquals(17 * ms, clock.waitNanos(250 * ms, 253 * ms, 20 * ms))
    }

    @Test fun frameClockBatchesShortSleepsAtHighSpeed() {
        val clock = GameFrameClock()
        val ms = 1_000_000L
        for (tick in 0L..2L) {
            assertEquals(0L, clock.waitNanos((100 + tick) * ms, (101 + tick) * ms, 2 * ms))
        }
        assertEquals(4 * ms, clock.waitNanos(103 * ms, 104 * ms, 2 * ms))
    }

    @Test fun portraitDpadAndFaceButtonCanBeHeldTogether() {
        val instrumentation = InstrumentationRegistry.getInstrumentation()
        instrumentation.runOnMainSync {
            val context = instrumentation.targetContext
            val controls = GameControls()
            val screen = GameScreenLayout(dpContext(context), View(context), padProfile(null, null),
                controls::set, {}, {}, {}, {})
            screen.layoutAt(360, 640)
            val dpad = screen.control("D-pad")
            val face = screen.control("A")
            val points = arrayOf(
                MotionEvent.PointerCoords().apply {
                    x = dpad.left + dpad.width * .2f
                    y = dpad.top + dpad.height * .5f
                },
                MotionEvent.PointerCoords().apply {
                    x = face.left + face.width * .5f
                    y = face.top + face.height * .5f
                }
            )
            val pointers = Array(2) { index -> MotionEvent.PointerProperties().apply { id = index } }
            val downTime = SystemClock.uptimeMillis()
            fun send(action: Int, count: Int) {
                val event = MotionEvent.obtain(
                    downTime, SystemClock.uptimeMillis(), action, count, pointers, points,
                    0, 0, 1f, 1f, 0, 0, InputDevice.SOURCE_TOUCHSCREEN, 0
                )
                try {
                    assertTrue(screen.dispatchTouchEvent(event))
                } finally {
                    event.recycle()
                }
            }
            send(MotionEvent.ACTION_DOWN, 1)
            assertEquals(1 shl 6, controls.buttons())
            send(MotionEvent.ACTION_POINTER_DOWN or (1 shl MotionEvent.ACTION_POINTER_INDEX_SHIFT), 2)
            assertEquals((1 shl 6) or (1 shl 8), controls.buttons())
            send(MotionEvent.ACTION_POINTER_UP or (1 shl MotionEvent.ACTION_POINTER_INDEX_SHIFT), 2)
            assertEquals(1 shl 6, controls.buttons())
            send(MotionEvent.ACTION_UP, 1)
            assertEquals(0, controls.buttons())

            // Two fingers can be assigned to one view. Its original finger owns the press.
            points[0].x = points[1].x
            points[0].y = points[1].y
            send(MotionEvent.ACTION_DOWN, 1)
            send(MotionEvent.ACTION_POINTER_DOWN or (1 shl MotionEvent.ACTION_POINTER_INDEX_SHIFT), 2)
            assertEquals(1 shl 8, controls.buttons())
            send(MotionEvent.ACTION_POINTER_UP, 2)
            assertEquals(0, controls.buttons())
            pointers[0].id = 1
            send(MotionEvent.ACTION_UP, 1)
            pointers[0].id = 0

            send(MotionEvent.ACTION_DOWN, 1)
            screen.hold(false)
            assertEquals(0, controls.buttons())
        }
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

internal fun dpContext(context: Context) = context.createConfigurationContext(
    Configuration(context.resources.configuration).apply { densityDpi = 160 },
)

internal fun GameScreenLayout.hold(portrait: Boolean, view: ScreenView = ScreenView.EQUAL) =
    arrange(Arrangement(portrait, below = portrait, view))

internal fun GameScreenLayout.layoutAt(width: Int, height: Int) {
    measure(View.MeasureSpec.makeMeasureSpec(width, View.MeasureSpec.EXACTLY),
        View.MeasureSpec.makeMeasureSpec(height, View.MeasureSpec.EXACTLY))
    layout(0, 0, width, height)
}

internal fun GameScreenLayout.control(label: String) = children.single { it.contentDescription == label }
