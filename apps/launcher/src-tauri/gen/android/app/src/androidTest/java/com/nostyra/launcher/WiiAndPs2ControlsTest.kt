package com.nostyra.launcher

import androidx.core.view.children
import androidx.test.ext.junit.runners.AndroidJUnit4
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith

/** Fingers on the pads of a Wii Remote, held in each way, and of the PlayStation 2. */
@RunWith(AndroidJUnit4::class)
class WiiAndPs2ControlsTest {
    private fun everyDisplay(grip: WiiGrip, check: (Pad, String) -> Unit) = onMain {
        for ((width, height) in displays) {
            val pad = Pad("nostyra_gamecube", "Wii", grip)
            pad.show(width, height, ScreenView.EQUAL)
            check(pad, "$grip $width x $height")
        }
    }

    private fun Pad.pointer() = screen.children.filterIsInstance<PenView>().singleOrNull()

    /** What a tap on this control presses. */
    private fun Pad.tap(label: String): Int {
        fingers.press(5, screen.control(label))
        val pressed = controls.buttons()
        fingers.lift(5)
        assertEquals(label, 0, controls.buttons())
        return pressed
    }

    @Test fun aFingerPointsAnywhereOnTheWidePicture() {
        for (grip in listOf(WiiGrip.NUNCHUK, WiiGrip.REMOTE)) everyDisplay(grip) { pad, name ->
            val view = pad.pointer()!!
            assertEquals(name, 16f / 9f, view.width.toFloat() / view.height, .03f)
            assertTrue(name, view.left >= pad.surface.left && view.right <= pad.surface.right)
            assertTrue(name, view.top >= pad.surface.top && view.bottom <= pad.surface.bottom)
            pad.fingers.press(0, view)
            val (x, y) = pad.controls.pen.next()!!
            assertEquals(name, 320f, picturePixel(x, 640).toFloat(), 2f)
            assertEquals(name, 240f, picturePixel(y, 480).toFloat(), 2f)
            // Pointing, shaking and a button at once.
            pad.fingers.press(1, pad.screen.control("Shake the Remote"))
            pad.fingers.press(2, pad.screen.control("B"))
            assertEquals(name, (1 shl 13) or 1, pad.controls.buttons())
            // Beside the picture: still pointing, at its edge.
            pad.fingers.move(0, -50f, (view.top + view.bottom) / 2f)
            assertEquals(name, 0, picturePixel(pad.controls.pen.next()!!.first, 640))
            for (id in 0..2) pad.fingers.lift(id)
            assertNull(name, pad.controls.pen.next())
        }
    }

    @Test fun onlyAPointingRemoteHasAPointer() {
        for (grip in listOf(WiiGrip.SIDEWAYS, WiiGrip.GAMECUBE_PAD)) everyDisplay(grip) { pad, name ->
            assertNull(name, pad.pointer())
        }
        onMain { assertNull(Pad("nostyra_gamecube", "GC", WiiGrip.REMOTE).pointer()) }
    }

    @Test fun buttonsAreWhereTheCoreLooksForThem() {
        val upright = listOf("A" to 8, "B" to 0, "1" to 3, "2" to 2, "−" to 10, "+" to 11, "Home" to 15, "Shake the Remote" to 13)
        val bits = mapOf(
            WiiGrip.NUNCHUK to upright + listOf("C" to 9, "Z" to 1, "Shake the Nunchuk" to 12),
            WiiGrip.REMOTE to upright,
            WiiGrip.SIDEWAYS to listOf("A" to 9, "B" to 1, "1" to 0, "2" to 8, "−" to 2, "+" to 3, "Home" to 15),
        )
        for ((grip, buttons) in bits) everyDisplay(grip) { pad, name ->
            for ((label, bit) in buttons) {
                assertEquals("$name $label", 1 shl bit, pad.tap(label))
            }
        }
    }

    @Test fun theSticksOfARemoteAreNoButtons() {
        for ((grip, label, first) in listOf(
            Triple(WiiGrip.NUNCHUK, "Control stick", 0), Triple(WiiGrip.SIDEWAYS, "Tilt the Remote", 2),
        )) everyDisplay(grip) { pad, name ->
            val stick = pad.screen.control(label)
            pad.fingers.press(0, stick.right - 2f, (stick.top + stick.bottom) / 2f)
            assertTrue(name, pad.controls.sticks()[first] > 30_000)
            assertEquals(name, 0, pad.controls.sticks()[2 - first])
            pad.fingers.lift(0)
            assertArrayEquals(name, IntArray(4), pad.controls.sticks())
            assertEquals(name, 0, pad.controls.buttons())
        }
    }

    @Test fun thePlayStation2HasBothSticksWithoutASwitch() = onMain {
        for ((width, height) in displays) {
            val pad = Pad("nostyra_ps2", "PS2")
            pad.show(width, height, ScreenView.EQUAL)
            val name = "$width x $height"
            // What the switch of a PS1 says must not matter here.
            pad.screen.showAnalog(false)
            for ((label, first) in listOf("Left stick, press for L3" to 0, "Right stick, press for R3" to 2)) {
                val stick = pad.screen.control(label)
                assertTrue(name, stick.isEnabled && stick.alpha == 1f)
                pad.fingers.press(0, stick)
                pad.fingers.move(0, stick.right - 1f, (stick.top + stick.bottom) / 2f)
                assertTrue(name, pad.controls.sticks()[first] > 30_000)
                pad.fingers.lift(0)
            }
            for ((label, bit) in listOf("×" to 0, "□" to 1, "○" to 8, "△" to 9, "L1" to 10, "R1" to 11, "L2" to 12, "R2" to 13)) {
                assertEquals("$name $label", 1 shl bit, pad.tap(label))
            }
            assertNull(name, control(pad.screen, "Analog mode"))
        }
    }
}
