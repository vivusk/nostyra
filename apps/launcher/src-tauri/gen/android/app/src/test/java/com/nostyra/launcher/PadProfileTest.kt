package com.nostyra.launcher

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class PadProfileTest {
    private fun profile(core: String) = padProfile("/data/app/lib/arm64/libnostyra_$core.so", " ")

    @Test fun bothSnesCoresFillAFourToThreeScreen() {
        for (core in listOf("snes9x", "nostyra_snes")) {
            assertEquals(core, 4f / 3f, profile(core).displayAspect)
            assertEquals(core, PadKind.SNES, profile(core).kind)
        }
    }

    @Test fun otherCoresKeepThePixelAspect() {
        for (core in listOf("mesen", "nostyra_nes", "nostyra_gba", "nostyra_lynx")) {
            assertNull(core, profile(core).displayAspect)
        }
        assertNull(padProfile(null, null).displayAspect)
    }

    @Test fun bothPlayStationCoresHaveTheSamePadAndScreen() {
        for (core in listOf("pcsx-rearmed", "nostyra_psx")) {
            assertEquals(core, PadKind.PS1, profile(core).kind)
            assertEquals(core, 4f / 3f, profile(core).displayAspect)
        }
        assertEquals(profile("pcsx-rearmed"), profile("nostyra_psx"))
    }

    @Test fun coresWithoutAnotherOneHaveTheirOwnPad() {
        assertEquals(PadKind.DS, profile("nostyra_nds").kind)
        assertNull(profile("nostyra_nds").displayAspect)
        assertEquals(PadKind.N64, profile("nostyra_n64").kind)
        assertEquals(4f / 3f, profile("nostyra_n64").displayAspect)
        assertEquals(PadKind.DREAMCAST, profile("nostyra_dreamcast").kind)
        assertEquals(4f / 3f, profile("nostyra_dreamcast").displayAspect)
        // One stick, but a wide screen that no television stretches.
        assertEquals(PadKind.PSP, profile("nostyra_psp").kind)
        assertTrue(profile("nostyra_psp").kind.hasLargeStick)
        assertNull(profile("nostyra_psp").displayAspect)
        assertEquals(PadKind.GAMECUBE, profile("nostyra_gamecube").kind)
        assertTrue(profile("nostyra_gamecube").kind.hasLargeStick)
        assertEquals(4f / 3f, profile("nostyra_gamecube").displayAspect)
    }
}
