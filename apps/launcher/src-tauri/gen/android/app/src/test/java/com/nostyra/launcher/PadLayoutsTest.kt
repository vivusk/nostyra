package com.nostyra.launcher

import kotlin.math.hypot
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class PadLayoutsTest {
    @Test fun allLayoutsKeepTargetsInTheirZonesAndAvoidOverlap() {
        for (kind in PadKind.entries) for (portrait in listOf(true, false)) for (view in ScreenView.order(portrait)) {
            val places = padLayout(kind, portrait, view)
            assertEquals(places.size, places.map { it.control }.distinct().size)
            val width = if (portrait) PORTRAIT_WIDTH else RAIL_WIDTH
            val height = when {
                !portrait -> RAIL_HEIGHT
                kind != PadKind.DS -> PORTRAIT_HEIGHT
                else -> if (view == ScreenView.FULL) DUAL_FULL_HEIGHT else DUAL_PORTRAIT_HEIGHT
            }
            for ((index, place) in places.withIndex()) {
                val box = place.hitBox()
                val minHeight = if (kind in listOf(PadKind.PS1, PadKind.PS2) && portrait &&
                    place.control in listOf(PadControl.SELECT, PadControl.START)) 40 else 44
                assertTrue("$kind $portrait ${place.control}", box.width >= 44 && box.height >= minHeight)
                assertTrue(box.left >= 0 && box.top >= 0 && box.right <= width && box.bottom <= height)
                for (other in places.drop(index + 1).filter { it.zone == place.zone }) {
                    assertTrue("$kind $portrait ${place.control} overlaps ${other.control}", !overlap(place, other))
                }
            }
        }
    }

    /** `pad_actions` and `pad_labels` of crates/system-catalog, in short words. */
    @Test fun simplePadsHaveTheButtonsOfTheirConsoleAndNoOthers() {
        val pads = mapOf(
            PadKind.TWO_BUTTONS to mapOf(0 to "B", 8 to "A", 2 to "Select", 3 to "Start"),
            PadKind.GBA to mapOf(0 to "B", 8 to "A", 10 to "L", 11 to "R", 2 to "Select", 3 to "Start"),
            PadKind.SNES to mapOf(
                0 to "B", 1 to "Y", 8 to "A", 9 to "X", 10 to "L", 11 to "R", 2 to "Select", 3 to "Start",
            ),
            PadKind.MEGA_DRIVE to mapOf(
                1 to "A", 0 to "B", 8 to "C", 10 to "X", 9 to "Y", 11 to "Z", 2 to "Mode", 3 to "Start",
            ),
            PadKind.MASTER_SYSTEM to mapOf(0 to "1", 8 to "2", 3 to "Pause"),
            PadKind.GAME_GEAR to mapOf(0 to "1", 8 to "2", 3 to "Start"),
            PadKind.ATARI_2600 to mapOf(
                0 to "Fire", 2 to "Select", 3 to "Reset", 10 to "Left A", 12 to "Left B", 11 to "Right A",
                13 to "Right B", 14 to "Colour", 15 to "B/W",
            ),
            PadKind.ATARI_7800 to mapOf(
                0 to "1", 8 to "2", 9 to "Reset", 2 to "Select", 3 to "Pause", 10 to "Left diff", 11 to "Right diff",
            ),
            PadKind.LYNX to mapOf(0 to "B", 8 to "A", 10 to "Option 1", 11 to "Option 2", 3 to "Pause"),
        )
        for ((kind, buttons) in pads) for (portrait in listOf(true, false)) {
            val controls = padLayout(kind, portrait).map { it.control }
            assertEquals("$kind", buttons, controls.filter { it.bit != null }.associate { it.bit!! to it.label(kind) })
            assertTrue(PadControl.DPAD in controls && PadControl.FAST_FORWARD in controls)
        }
    }

    @Test fun nintendoPadsHaveEveryButtonOfTheirConsole() {
        fun bits(kind: PadKind, portrait: Boolean, view: ScreenView = ScreenView.EQUAL) =
            padLayout(kind, portrait, view).mapNotNull { it.control.bit }.sorted()
        val microphone = 14
        for (view in listOf(ScreenView.EQUAL, ScreenView.FULL)) {
            assertEquals(listOf(0, 1, 2, 3, 8, 9, 10, 11), bits(PadKind.DS, true, view))
        }
        assertEquals(listOf(0, 1, 2, 3, 8, 9, 10, 11, microphone), bits(PadKind.DS, false))
        for (portrait in listOf(true, false)) {
            // A, B, Start, L, R, Z and the C buttons above a RetroPad.
            assertEquals(listOf(0, 1, 3, 10, 11, 12, 16, 17, 18, 19), bits(PadKind.N64, portrait))
            val controls = padLayout(PadKind.N64, portrait).associateBy { it.control }
            assertTrue(PadControl.STICK_L in controls && PadControl.DPAD in controls)
            // Z, the stick and a C button at once: two thumbs and a finger.
            val z = controls.getValue(PadControl.L2)
            assertTrue(z.zone == Zone.LEFT_RAIL || portrait && z.x == 0f)
        }
        assertEquals(listOf("Z", "A", "B"), listOf(PadControl.L2, PadControl.B, PadControl.Y).map { it.label(PadKind.N64) })
    }

    @Test fun dreamcastPadHasEveryButtonWhereTheConsoleHasIt() {
        for (portrait in listOf(true, false)) {
            val places = padLayout(PadKind.DREAMCAST, portrait)
            // A, X, Start, B, Y and the triggers. There is no Select.
            assertEquals(listOf(0, 1, 3, 8, 9, 12, 13), places.mapNotNull { it.control.bit }.sorted())
            val controls = places.map { it.control }
            assertTrue(PadControl.STICK_L in controls && PadControl.DPAD in controls)
            val buttons = places.filter { it.control.bit != null }.associateBy { it.control.label(PadKind.DREAMCAST) }
            val (a, b, x, y) = listOf("A", "B", "X", "Y").map { buttons.getValue(it) }
            assertTrue(y.y < x.y && x.y == b.y && b.y < a.y)
            assertTrue(x.x < a.x && a.x == y.x && a.x < b.x)
            assertEquals(listOf(PadControl.B, PadControl.A, PadControl.Y, PadControl.X), listOf(a, b, x, y).map { it.control })
            val colors = listOf(a, b, x, y).map { it.control.color(PadKind.DREAMCAST) }
            assertEquals(listOf(0xffff8f8f, 0xff8fa8ff, 0xfff5c86b, 0xff7fd7a8).map { it.toInt() }, colors)
        }
    }

    @Test fun pspPadIsThatOfTheDreamcastWithTheButtonsOfItsConsole() {
        for (portrait in listOf(true, false)) {
            val places = padLayout(PadKind.PSP, portrait)
            // Cross, square, Select, Start, circle, triangle, L and R. No L2, R2, L3 or R3.
            assertEquals(listOf(0, 1, 2, 3, 8, 9, 10, 11), places.mapNotNull { it.control.bit }.sorted())
            val same = mapOf(PadControl.L to PadControl.L2, PadControl.R to PadControl.R2)
            val dreamcast = padLayout(PadKind.DREAMCAST, portrait).associateBy { it.control }
            for (place in places.filter { it.control != PadControl.SELECT }) {
                val other = same[place.control] ?: place.control
                assertEquals(dreamcast.getValue(other), place.copy(control = other))
            }
            val buttons = places.filter { it.control.bit != null }.associateBy { it.control.label(PadKind.PSP) }
            assertTrue("L" in buttons && "R" in buttons)
            val (triangle, square, circle, cross) = listOf("△", "□", "○", "×").map { buttons.getValue(it) }
            assertTrue(triangle.y < square.y && square.y == circle.y && circle.y < cross.y)
            assertTrue(square.x < cross.x && cross.x == triangle.x && cross.x < circle.x)
            for (control in listOf(PadControl.X, PadControl.Y, PadControl.A, PadControl.B)) {
                assertEquals(control.icon(PadKind.PS1), control.icon(PadKind.PSP))
                assertEquals(control.color(PadKind.PS1), control.color(PadKind.PSP))
            }
        }
    }

    @Test fun gameCubePadHasEveryButtonAroundALargeA() {
        for (portrait in listOf(true, false)) {
            val places = padLayout(PadKind.GAMECUBE, portrait)
            // B, Y, Start, A, X, Z and the triggers. There is no Select.
            assertEquals(listOf(0, 1, 3, 8, 9, 11, 12, 13), places.mapNotNull { it.control.bit }.sorted())
            val controls = places.map { it.control }
            assertTrue(PadControl.STICK_L in controls && PadControl.STICK_R in controls && PadControl.DPAD in controls)
            val buttons = places.filter { it.control.bit != null }.associateBy { it.control.label(PadKind.GAMECUBE) }
            assertTrue(listOf("L", "R", "Z", "Start").all { it in buttons })
            val (a, b, x, y) = listOf("A", "B", "X", "Y").map { buttons.getValue(it) }
            assertEquals(listOf(PadControl.A, PadControl.B, PadControl.X, PadControl.Y), listOf(a, b, x, y).map { it.control })
            assertTrue(listOf(b, x, y).all { it.w < a.w })
            assertTrue(b.middle().first < a.middle().first && b.middle().second > a.middle().second)
            assertTrue(x.middle().first > a.middle().first && y.middle().second < a.middle().second)
            val colors = listOf(a, b, x, y).map { it.control.color(PadKind.GAMECUBE) }
            assertEquals(listOf(0xff7fd7a8, 0xffff8f8f, 0xffe9eaf2, 0xffe9eaf2).map { it.toInt() }, colors)
        }
    }

    @Test fun playStation2PadIsThatOfThePlayStationWithSticksThatAreAlwaysOn() {
        for (portrait in listOf(true, false)) {
            val places = padLayout(PadKind.PS2, portrait)
            assertEquals(padLayout(PadKind.PS1, portrait), places)
            for (control in places.map { it.control }) {
                assertEquals(control.label(PadKind.PS1), control.label(PadKind.PS2))
                assertEquals(control.icon(PadKind.PS1), control.icon(PadKind.PS2))
                assertEquals(control.color(PadKind.PS1), control.color(PadKind.PS2))
            }
        }
        val sticks = listOf(PadControl.STICK_L, PadControl.STICK_R)
        assertEquals(listOf("L3" to 14, "R3" to 15), sticks.map { it.stickLabel(PadKind.PS2) to it.clickBit(PadKind.PS2) })
    }

    private fun Placement.middle() = x + w / 2 to y + h / 2

    private fun Placement.hitBox() = Box(x, y - hitPadY, x + w, y + h + hitPadY)

    private fun overlap(a: Placement, b: Placement): Boolean {
        if (a.shape == PadShape.ROUND && b.shape == PadShape.ROUND) {
            return hypot(a.x + a.w / 2 - b.x - b.w / 2, a.y + a.h / 2 - b.y - b.h / 2) < (a.w + b.w) / 2
        }
        val first = a.hitBox()
        val second = b.hitBox()
        return first.left < second.right && second.left < first.right &&
            first.top < second.bottom && second.top < first.bottom
    }
}
