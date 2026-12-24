package com.nostyra.launcher

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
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
        assertEquals(PadKind.PS1, profile("pcsx-rearmed").kind)
    }
}
