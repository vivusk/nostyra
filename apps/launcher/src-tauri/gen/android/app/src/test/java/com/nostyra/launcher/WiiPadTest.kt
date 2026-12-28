package com.nostyra.launcher

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class WiiPadTest {
    private val nunchuk = PadKind.WII
    private val remote = PadKind.WII_REMOTE
    private val sideways = PadKind.WII_SIDEWAYS

    private fun buttons(kind: PadKind, portrait: Boolean) =
        padLayout(kind, portrait).filter { it.control.bit != null }.associate { it.control.bit!! to it.control.label(kind) }

    private fun sticks(kind: PadKind, portrait: Boolean) =
        padLayout(kind, portrait).map { it.control }.filter { it == PadControl.STICK_L || it == PadControl.STICK_R }

    @Test fun everyGripHasItsButtonsWhereTheCoreLooksForThem() {
        val upright = mapOf(8 to "A", 0 to "B", 3 to "1", 2 to "2", 10 to "−", 11 to "+", 15 to "Home", 13 to "Shake")
        val turned = mapOf(8 to "2", 0 to "1", 9 to "A", 1 to "B", 3 to "+", 2 to "−", 15 to "Home", 12 to "Shake", 13 to "Shake")
        for (portrait in listOf(true, false)) {
            assertEquals(upright + mapOf(9 to "C", 1 to "Z", 12 to "Shake"), buttons(nunchuk, portrait))
            assertEquals(upright, buttons(remote, portrait))
            assertEquals(turned, buttons(sideways, portrait))
            assertEquals(listOf(PadControl.STICK_L), sticks(nunchuk, portrait))
            assertEquals(emptyList<PadControl>(), sticks(remote, portrait))
            assertEquals(listOf(PadControl.STICK_R), sticks(sideways, portrait))
            for (kind in listOf(nunchuk, remote, sideways)) {
                assertTrue(padLayout(kind, portrait).any { it.control == PadControl.DPAD })
            }
        }
    }

    @Test fun shakingSaysWhichHandAndTheStickWhatItDoes() {
        assertEquals("Shake the Nunchuk", PadControl.L2.spokenLabel(nunchuk))
        for (kind in listOf(nunchuk, remote, sideways)) assertEquals("Shake the Remote", PadControl.R2.spokenLabel(kind))
        assertEquals("L", PadControl.L2.spokenLabel(PadKind.GAMECUBE))
        assertEquals(listOf("", "Tilt"), listOf(PadControl.STICK_L.stickLabel(nunchuk), PadControl.STICK_R.stickLabel(sideways)))
        // Home has the bit of R3: no stick of these pads may press it.
        for (kind in listOf(nunchuk, sideways)) for (stick in listOf(PadControl.STICK_L, PadControl.STICK_R)) {
            assertNull(stick.clickBit(kind))
        }
    }

    @Test fun buttonsArePlain() {
        for (kind in listOf(nunchuk, remote, sideways)) {
            val colors = padLayout(kind, portrait = true).filter { it.control.bit != null }.map { it.control.color(kind) }
            assertEquals(setOf(padProfile("/lib/libnostyra_nostyra_gamecube.so", "Wii").accent), colors.toSet())
        }
    }

    @Test fun gripsGoRoundInTheOrderOfTheCoreAndTheChoiceSurvives() {
        assertEquals(
            listOf("Remote + Nunchuk", "Remote", "Remote sideways", "GameCube pad"), WiiGrip.entries.map { it.title },
        )
        val round = generateSequence(WiiGrip.NUNCHUK) { it.next() }.take(5).map { it.ordinal }.toList()
        assertEquals(listOf(0, 1, 2, 3, 0), round)
        assertEquals(listOf(true, true, false, false), WiiGrip.entries.map { it.points })
        for (grip in WiiGrip.entries) assertEquals(grip, WiiGrip.stored(grip.name))
        for (name in listOf(null, "", "BALANCE_BOARD")) assertEquals(WiiGrip.NUNCHUK, WiiGrip.stored(name))
    }
}
