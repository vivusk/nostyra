package com.nostyra.launcher

import android.graphics.RectF
import android.os.SystemClock
import android.view.InputDevice
import android.view.MotionEvent
import android.view.View
import androidx.core.view.children
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith

/** Fingers on the pads of the Nintendo DS and of the consoles with one stick. */
@RunWith(AndroidJUnit4::class)
class NintendoControlsTest {
    private class Fingers(private val screen: View) {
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

    private class Pad(core: String) {
        val controls = GameControls()
        val surface: View
        val screen: GameScreenLayout
        val fingers: Fingers
        private var view = ScreenView.EQUAL

        init {
            val context = dpContext(InstrumentationRegistry.getInstrumentation().targetContext)
            surface = View(context)
            screen = GameScreenLayout(context, surface, padProfile("/cores/libnostyra_$core.so", null), controls::set, {}, {}, {}, {},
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

    private fun onMain(test: () -> Unit) = InstrumentationRegistry.getInstrumentation().runOnMainSync(test)

    /** A phone, a tablet and an unfolded phone, held both ways. */
    private val displays = listOf(393 to 873, 873 to 393, 360 to 640, 640 to 360, 720 to 1152, 1152 to 720, 690 to 829, 829 to 690)

    private fun everyView(check: (Pad, String) -> Unit) = onMain {
        for ((width, height) in displays) for (view in ScreenView.order(width <= height)) {
            val pad = Pad("nostyra_nds")
            pad.show(width, height, view)
            check(pad, "$width x $height $view")
        }
    }

    @Test fun penHitsThePixelUnderTheFingerInEveryView() = everyView { pad, name ->
        val lower = pad.lower()
        for ((x, y) in listOf(0 to 0, 255 to 0, 0 to 191, 255 to 191, 128 to 96, 37 to 150)) {
            pad.fingers.press(0, lower.left + (x + .5f) * lower.width() / 256, lower.top + (y + .5f) * lower.height() / 192)
            assertEquals(name, x to y, pad.controls.pen.next())
            pad.fingers.lift(0)
            pad.controls.pen.cancel()
        }
    }

    @Test fun penAndButtonsWorkAtOnceAndThePenStaysAtTheEdge() = everyView { pad, name ->
        val lower = pad.lower()
        val button = pad.screen.control("A")
        pad.fingers.press(0, lower.centerX(), lower.centerY())
        pad.fingers.press(1, button)
        assertEquals(name, 1 shl 8, pad.controls.buttons())
        assertEquals(name, 128 to 96, pad.controls.pen.next())
        pad.fingers.lift(1)
        assertEquals(name, 0, pad.controls.buttons())
        // Over the other buttons: still the pen, and none of them.
        for (label in listOf("D-pad", "A", "B", "X", "Y", "L", "R")) {
            val other = pad.screen.control(label)
            val x = (other.left + other.right) / 2f
            val y = (other.top + other.bottom) / 2f
            pad.fingers.move(0, x, y)
            assertEquals("$name $label", 0, pad.controls.buttons())
            val (px, py) = pad.controls.pen.next()!!
            assertTrue("$name $label", px == 0 || px == 255 || py == 0 || py == 191)
        }
        pad.fingers.lift(0)
        assertNull(name, pad.controls.pen.next())
        // The other way round: a finger from a button never becomes the pen.
        pad.fingers.press(0, button)
        pad.fingers.move(0, lower.centerX(), lower.centerY())
        assertNull(name, pad.controls.pen.next())
        pad.fingers.lift(0)
        assertEquals(name, 0, pad.controls.buttons())
    }

    @Test fun anotherViewOrRotationLetsGoOfEverything() = onMain {
        val changes = listOf<Pair<String, (Pad) -> Unit>>(
            "size button" to { it.show(873, 393, ScreenView.LOWER_LARGE) },
            "rotation" to { it.show(393, 873, ScreenView.EQUAL) },
        )
        for ((name, change) in changes) {
            val pad = Pad("nostyra_nds")
            pad.show(873, 393, ScreenView.EQUAL)
            val lower = pad.lower()
            pad.controls.set("device:1", 1)
            pad.fingers.press(0, lower.centerX(), lower.centerY())
            pad.fingers.press(1, pad.screen.control("D-pad").left + 5f, pad.screen.control("D-pad").let { (it.top + it.bottom) / 2f })
            pad.fingers.press(2, pad.screen.control("A"))
            assertEquals(name, 1 or (1 shl 6) or (1 shl 8), pad.controls.buttons())
            change(pad)
            assertEquals(name, 1, pad.controls.buttons())
            assertNull(name, pad.controls.pen.next())
            // The fingers are still on the glass, over something else now.
            val face = pad.screen.control("B")
            pad.fingers.move(2, face.left + 20f, face.top + 20f)
            pad.fingers.move(0, pad.lower().centerX(), pad.lower().centerY())
            assertEquals(name, 1, pad.controls.buttons())
            assertNull(name, pad.controls.pen.next())
            for (id in 0..2) pad.fingers.lift(id)
            pad.fingers.press(0, face)
            assertEquals(name, 1 or 1, pad.controls.buttons())
            pad.fingers.lift(0)
        }
    }

    @Test fun nintendo64TakesZTheStickAndACButtonAtOnce() = onMain {
        for ((width, height) in displays) {
            val pad = Pad("nostyra_n64")
            pad.show(width, height, ScreenView.EQUAL)
            val name = "$width x $height"
            val stick = pad.screen.control("Control stick")
            pad.fingers.press(0, pad.screen.control("Z"))
            pad.fingers.press(1, stick)
            pad.fingers.move(1, stick.right - 1f, (stick.top + stick.bottom) / 2f)
            for ((label, bit) in listOf("C up" to 16, "C down" to 17, "C left" to 18, "C right" to 19, "A" to 0, "B" to 1)) {
                pad.fingers.press(2, pad.screen.control(label))
                assertEquals("$name $label", (1 shl 12) or (1 shl bit), pad.controls.buttons())
                assertTrue(name, pad.controls.sticks()[0] > 30_000)
                pad.fingers.lift(2)
            }
            pad.fingers.lift(1)
            assertArrayEquals(name, IntArray(4), pad.controls.sticks())
            assertEquals(name, 1 shl 12, pad.controls.buttons())
            pad.fingers.lift(0)
            assertEquals(name, 0, pad.controls.buttons())
        }
    }

    @Test fun dreamcastTakesATriggerTheStickAndAButtonAtOnce() = takesAShoulderTheStickAndAButtonAtOnce(
        "nostyra_dreamcast", 13, listOf("A" to 0, "X" to 1, "Start" to 3, "B" to 8, "Y" to 9, "L" to 12),
    )

    @Test fun pspTakesAShoulderTheStickAndAButtonAtOnce() = takesAShoulderTheStickAndAButtonAtOnce(
        "nostyra_psp", 11,
        listOf("×" to 0, "□" to 1, "Select" to 2, "Start" to 3, "○" to 8, "△" to 9, "L" to 10),
    )

    @Test fun gameCubeTakesATriggerTheStickAndAButtonAtOnce() = takesAShoulderTheStickAndAButtonAtOnce(
        "nostyra_gamecube", 13,
        listOf("A" to 8, "B" to 0, "X" to 9, "Y" to 1, "Z" to 11, "Start" to 3, "L" to 12),
    )

    @Test fun theCStickIsTheRightOneOfTheGameCube() = onMain {
        for ((width, height) in displays) {
            val pad = Pad("nostyra_gamecube")
            pad.show(width, height, ScreenView.EQUAL)
            val name = "$width x $height"
            val stick = pad.screen.control("C stick")
            pad.fingers.press(0, stick)
            pad.fingers.move(0, stick.right - 1f, (stick.top + stick.bottom) / 2f)
            assertTrue(name, pad.controls.sticks()[2] > 30_000)
            assertEquals(name, 0, pad.controls.sticks()[0])
            assertEquals(name, 0, pad.controls.buttons())
            pad.fingers.lift(0)
            assertArrayEquals(name, IntArray(4), pad.controls.sticks())
        }
    }

    private fun takesAShoulderTheStickAndAButtonAtOnce(
        core: String, right: Int, buttons: List<Pair<String, Int>>,
    ) = onMain {
        for ((width, height) in displays) {
            val pad = Pad(core)
            pad.show(width, height, ScreenView.EQUAL)
            val name = "$width x $height"
            val stick = pad.screen.control("Control stick")
            pad.fingers.press(0, stick)
            pad.fingers.move(0, stick.right - 1f, (stick.top + stick.bottom) / 2f)
            pad.fingers.press(1, pad.screen.control("R"))
            for ((label, bit) in buttons) {
                pad.fingers.press(2, pad.screen.control(label))
                assertEquals("$name $label", (1 shl right) or (1 shl bit), pad.controls.buttons())
                assertTrue(name, pad.controls.sticks()[0] > 30_000)
                pad.fingers.lift(2)
            }
            // A rotation lets go of everything.
            pad.show(height, width, ScreenView.EQUAL)
            assertEquals(name, 0, pad.controls.buttons())
            assertArrayEquals(name, IntArray(4), pad.controls.sticks())
        }
    }

    /** A thumb often lands where it wants to push, and stays there. */
    @Test fun stickFollowsAThumbThatOnlyComesDown() = onMain {
        for (core in listOf("nostyra_n64", "nostyra_dreamcast", "nostyra_psp", "nostyra_gamecube")) for ((width, height) in displays) {
            val pad = Pad(core)
            pad.show(width, height, ScreenView.EQUAL)
            val stick = pad.screen.control("Control stick")
            pad.fingers.press(0, stick.right - 2f, (stick.top + stick.bottom) / 2f)
            assertTrue("$width x $height", pad.controls.sticks()[0] > 30_000)
            assertEquals(0, pad.controls.sticks()[1])
            pad.fingers.lift(0)
            assertArrayEquals(IntArray(4), pad.controls.sticks())
            pad.fingers.press(0, stick)
            assertArrayEquals(IntArray(4), pad.controls.sticks())
            pad.fingers.lift(0)
        }
    }

    /** The system bars belong to the size that decides, on every version of Android. */
    @Test fun arrangementFollowsTheWholeWindowNotTheConfiguration() = onMain {
        val pad = Pad("nostyra_nds")
        for ((width, height) in listOf(829 to 690, 720 to 576)) {
            pad.show(width, height, ScreenView.EQUAL)
            // Without 72 dp of bars it would be wide enough for rails.
            assertTrue(!controlsBelow(PadKind.DS, width, height - 72))
            val toolbar = pad.screen.children.filterIsInstance<GameToolbar>().single()
            assertEquals(View.VISIBLE, toolbar.visibility)
            assertEquals(width / 2f, pad.lower().width(), 2f)
        }
    }

    @Test fun sizeAndMicrophoneAreInTheToolbarOrInTheRails() = onMain {
        val pad = Pad("nostyra_nds")
        val toolbar = pad.screen.children.filterIsInstance<GameToolbar>().single()
        val labels = listOf(PadControl.SCREEN_SIZE.label, PadControl.MIC.label, "Menu")
        fun inToolbar() = toolbar.children.mapNotNull { it.contentDescription?.toString() }.filter { it in labels }.toList()
        for ((width, height) in displays + displays) {
            pad.show(width, height, ScreenView.EQUAL)
            val below = controlsBelow(PadKind.DS, width, height)
            assertEquals(if (below) labels else emptyList<String>(), inToolbar())
            // Rails shrink to 0.85 on low displays, for every system.
            if (!below) for (label in labels) assertTrue(pad.screen.control(label).width >= 44 * .85f - 1)
        }
    }
}
