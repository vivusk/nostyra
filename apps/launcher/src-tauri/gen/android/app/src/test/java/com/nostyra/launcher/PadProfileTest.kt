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

    @Test fun theSystemSaysWhichButtonsThereAre() {
        val kinds = mapOf(
            "NES" to PadKind.TWO_BUTTONS, "GB" to PadKind.TWO_BUTTONS, "GBC" to PadKind.TWO_BUTTONS,
            "GBA" to PadKind.GBA, "SNES" to PadKind.SNES, "MD" to PadKind.MEGA_DRIVE, "SMS" to PadKind.MASTER_SYSTEM,
            "GG" to PadKind.GAME_GEAR, "SG" to PadKind.MASTER_SYSTEM, "2600" to PadKind.ATARI_2600,
            "7800" to PadKind.ATARI_7800, "Lynx" to PadKind.LYNX,
        )
        // One core plays several systems, and one system plays on two cores.
        for ((label, kind) in kinds) for (core in listOf("nostyra_sega", "genesis-plus-gx")) {
            assertEquals(label, kind, padProfile("/lib/libnostyra_$core.so", label).kind)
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
        assertNull(profile("nostyra_psp").displayAspect)
        assertEquals(PadKind.GAMECUBE, profile("nostyra_gamecube").kind)
        assertEquals(4f / 3f, profile("nostyra_gamecube").displayAspect)
    }

    @Test fun playStation2HasThePadAndTheColoursOfThePlayStation() {
        assertEquals(profile("nostyra_psx").copy(kind = PadKind.PS2), profile("nostyra_ps2"))
    }

    @Test fun onlyAWiiGameGetsThePadOfAWiiRemote() {
        fun profile(core: String, label: String?, grip: WiiGrip) = padProfile("/lib/libnostyra_$core.so", label, grip)
        val kinds = listOf(PadKind.WII, PadKind.WII_REMOTE, PadKind.WII_SIDEWAYS, PadKind.GAMECUBE)
        for ((grip, kind) in WiiGrip.entries.zip(kinds)) {
            val wii = profile("nostyra_gamecube", "Wii", grip)
            assertEquals(kind, wii.kind)
            assertEquals(grip, wii.grip)
            assertEquals(16f / 9f, wii.displayAspect)
            for (label in listOf("GC", "", null, "GameCube")) {
                val other = profile("nostyra_gamecube", label, grip)
                assertEquals(PadKind.GAMECUBE, other.kind)
                assertNull(other.grip)
                assertEquals(4f / 3f, other.displayAspect)
            }
            assertNull(profile("nostyra_ps2", "Wii", grip).grip)
        }
        assertEquals(WiiGrip.NUNCHUK, padProfile("/lib/libnostyra_nostyra_gamecube.so", "Wii").grip)
    }
}
