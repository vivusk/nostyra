package com.nostyra.launcher

import android.graphics.Rect
import android.graphics.RectF
import android.os.SystemClock
import android.view.InputDevice
import android.view.MotionEvent
import android.view.View
import android.widget.Button
import android.widget.FrameLayout
import android.widget.LinearLayout
import androidx.core.view.children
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

    @Test fun changingOrientationReleasesTouchWithoutDroppingPhysicalInput() {
        val controls = GameControls()
        controls.set("touch:dpad", 1 shl 4)
        controls.set("touch:A", 1 shl 8)
        controls.set("device:1", 1 shl 4)
        controls.clearTouch()
        assertEquals(1 shl 4, controls.buttons())
    }

    @Test fun portraitHasSeparateGameAndControllerAreasAndLandscapeRestoresOverlay() {
        val instrumentation = InstrumentationRegistry.getInstrumentation()
        instrumentation.runOnMainSync {
            val context = instrumentation.targetContext
            val surface = View(context)
            val stateActions = mutableListOf<String>()
            var exited = false
            val screen = GameScreenLayout(
                context, surface, { _, _ -> }, { exited = true },
                { stateActions.add("Load") }, { stateActions.add("Pick") }, { stateActions.add("Save") },
                {}, {}
            )
            val pad = screen.children.filterIsInstance<SnesGamepad>().single()
            val stage = screen.children.filterIsInstance<FrameLayout>().single()
            val actions = stage.children.filterIsInstance<LinearLayout>().single()
            val actionSlots = actions.children.filterIsInstance<FrameLayout>().toList()
            val buttons = actionSlots.map { slot -> slot.children.filterIsInstance<Button>().single() }
            val (exit, load, pick, save) = buttons
            assertEquals(listOf("Exit", "Load", "Pick 1", "Save"), buttons.map { it.text.toString() })
            fun assertActionPositions() {
                assertEquals(0, actions.top)
                assertTrue(buttons.all { it.top == exit.top })
                val bounds = actionSlots.zip(buttons).map { (slot, button) ->
                    (slot.left + button.left) to (slot.left + button.right)
                }
                assertTrue(bounds.zipWithNext().all { (a, b) -> a.second <= b.first })
                assertTrue(bounds.first().first < actions.width / 4)
                assertTrue(bounds.last().second > actions.width * 3 / 4)
            }
            fun layout(width: Int, height: Int) {
                screen.measure(
                    View.MeasureSpec.makeMeasureSpec(width, View.MeasureSpec.EXACTLY),
                    View.MeasureSpec.makeMeasureSpec(height, View.MeasureSpec.EXACTLY)
                )
                screen.layout(0, 0, width, height)
            }
            screen.showPortrait(true)
            for ((width, height) in listOf(320 to 560, 360 to 640, 800 to 1200)) {
                layout(width, height)
                assertTrue(surface.height > 0)
                assertEquals(pad.top, surface.height)
                assertEquals(height, pad.bottom)

                assertSnesPositions(pad)
                assertActionPositions()
                if (width == 360) {
                    assertEquals(128, pad.children.filterIsInstance<DpadView>().single().width)
                    assertEquals(54, pad.button("A").width)
                }
            }
            screen.showPortrait(false)
            val overlay = stage.children.filterIsInstance<SnesGamepad>().single()
            overlay.setPadding(64, 0, 0, 0)
            layout(960, 320)
            assertEquals(View.GONE, pad.visibility)
            assertEquals(320, surface.height)
            assertEquals(View.VISIBLE, overlay.visibility)
            assertEquals(960, overlay.width)
            assertEquals(surface.height, overlay.bottom)
            assertEquals(.6f, overlay.alpha, .001f)
            assertEquals(.6f, actions.alpha, .001f)
            assertActionPositions()
            assertTrue(actions.bottom <= overlay.top)
            assertEquals(null, overlay.background)
            assertSnesPositions(overlay)
            assertTrue(overlay.button("L").left in 64 until 124)
            assertTrue(overlay.button("R").right > overlay.width - 60)
            assertTrue(overlay.button("Select").right <= overlay.width / 2)
            assertTrue(overlay.button("Start").left >= overlay.width / 2)
            screen.showPortrait(true)
            layout(320, 560)
            assertEquals(View.VISIBLE, pad.visibility)
            assertEquals(pad.top, surface.height)
            assertEquals(1f, actions.alpha, .001f)
            load.performClick()
            pick.performClick()
            screen.showSlot(5)
            assertEquals("Pick 5", pick.text.toString())
            save.performClick()
            assertEquals(listOf("Load", "Pick", "Save"), stateActions)
            exit.performClick()
            assertTrue(exited)
        }
    }

    private fun SnesGamepad.button(label: String) =
        children.filterIsInstance<Button>().single { it.text == label }

    private fun assertSnesPositions(pad: SnesGamepad) {
        val dpad = pad.children.filterIsInstance<DpadView>().single()
        assertTrue(dpad.left < pad.button("Select").left)
        assertTrue(pad.button("Select").right <= pad.button("Start").left)
        assertTrue(pad.button("L").bottom <= dpad.top)
        assertTrue(pad.button("R").bottom <= pad.button("X").top)
        assertTrue(pad.button("L").right <= pad.button("R").left)
        assertTrue(pad.button("X").bottom <= pad.button("A").top)
        assertTrue(pad.button("Y").right <= pad.button("X").left)
        assertTrue(pad.button("X").right <= pad.button("A").left)
        assertTrue(pad.button("A").bottom <= pad.button("B").top)
        val holdSpeed = pad.button("Hold ▶▶")
        val speed = pad.button("1x")
        assertTrue(speed.right <= pad.button("Select").left)
        assertTrue(holdSpeed.left >= pad.button("Start").right)
        assertTrue(speed.top >= dpad.bottom)
        assertTrue(holdSpeed.top >= pad.button("B").bottom)
        val targets = pad.children.map { view -> Rect().also(view::getHitRect) }.toList()
        assertEquals(11, targets.size)
        targets.forEachIndexed { index, target ->
            assertTrue(targets.drop(index + 1).none { Rect.intersects(target, it) })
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
            val screen = GameScreenLayout(context, View(context), controls::set, {}, {}, {}, {}, {}, {})
            screen.measure(
                View.MeasureSpec.makeMeasureSpec(360, View.MeasureSpec.EXACTLY),
                View.MeasureSpec.makeMeasureSpec(640, View.MeasureSpec.EXACTLY)
            )
            screen.layout(0, 0, 360, 640)
            val pad = screen.children.filterIsInstance<SnesGamepad>().single()
            val dpad = pad.children.filterIsInstance<DpadView>().single()
            val face = pad.children.filterIsInstance<Button>().single { it.text == "A" }
            val points = arrayOf(
                MotionEvent.PointerCoords().apply {
                    x = dpad.left + dpad.width * .2f
                    y = pad.top + dpad.top + dpad.height * .5f
                },
                MotionEvent.PointerCoords().apply {
                    x = face.left + face.width * .5f
                    y = pad.top + face.top + face.height * .5f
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
