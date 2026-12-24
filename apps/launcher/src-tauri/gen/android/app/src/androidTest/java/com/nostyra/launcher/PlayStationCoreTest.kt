package com.nostyra.launcher

import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import java.io.File
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith

@RunWith(AndroidJUnit4::class)
class PlayStationCoreTest {
    @Test fun interlacedFramesKeepThePlayStationAspectRatio() {
        val bounds = gameFrameBounds(320, 480, 1080, 1300, false, 4f / 3f)
        assertEquals(4f / 3f, bounds.width() / bounds.height(), 0.001f)
    }

    @Test fun dualShockModeKeepsDigitalButtonsAndStates() {
        val instrumentation = InstrumentationRegistry.getInstrumentation()
        val context = instrumentation.targetContext
        val root = File(context.cacheDir, "ps1-dualshock-${System.nanoTime()}").apply { check(mkdirs()) }
        val library = File(context.applicationInfo.nativeLibraryDir, "libnostyra_pcsx-rearmed.so")
        try {
            copyTestDisc(root)
            assertTrue(GameSession.nativeOpen(
                library.path, File(root, "nostyra-test-psx.cue").path, File(root, "system").path,
                File(root, "save").path, File(root, "journal").path, File(root, "states").path,
            ))
            repeat(90) { GameSession.nativeFrame(0, true, false) }
            assertEquals(SLOT_1, GameSession.nativeState(1, false))
            assertTrue(GameSession.nativeAnalogPad(true))
            GameSession.nativeSticks(32767, -32767, 0, 0)
            assertTrue("Cross did not reach the DualShock", crossTurnsFrameGreen())
            assertCoreEnabledAnalog()
            repeat(4) { GameSession.nativeFrame(0, true, false) }
            assertTrue("Releasing Cross did not clear green", !framesHaveGreen(0, 1))
            assertEquals(SLOTS_1_AND_2, GameSession.nativeState(2, false))
            assertEquals(SLOTS_1_AND_2, GameSession.nativeState(1, true))
            assertTrue("Cross did not reach the DualShock after restoring a digital state", crossTurnsFrameGreen())
            assertCoreEnabledAnalog()
            assertTrue(GameSession.nativeAnalogPad(false))
            assertEquals(SLOTS_1_AND_2, GameSession.nativeState(2, true))
            assertTrue("Cross did not reach the digital pad after restoring a DualShock state", crossTurnsFrameGreen())
        } finally {
            GameSession.nativeClose()
            root.deleteRecursively()
        }
    }

    private fun assertCoreEnabledAnalog() {
        val messages = GameSessionTestDriver.takeCoreMessages()
        assertTrue("Core did not confirm analog mode: $messages", messages.lineSequence().any { it == "ANALOG ON" })
    }

    // The core simulates a 32-frame disconnect on a port change.
    private fun crossTurnsFrameGreen(): Boolean = framesHaveGreen(1, 90)

    private fun framesHaveGreen(buttons: Int, frames: Int): Boolean {
        var green = false
        repeat(frames) {
            val frame = GameSession.nativeFrame(buttons, true, false)
            green = green || (frame?.any { pixel -> pixel and 0x0000ff00 != 0 } == true)
        }
        return green
    }

    private fun copyTestDisc(root: File) {
        val assets = InstrumentationRegistry.getInstrumentation().context.assets
        for (ext in listOf("cue", "bin")) {
            val name = "nostyra-test-psx.$ext"
            assets.open(name).use { input ->
                File(root, name).outputStream().use { input.copyTo(it) }
            }
        }
    }

    @Test fun packagedCoreRendersDiscAndPersistsState() {
        val instrumentation = InstrumentationRegistry.getInstrumentation()
        val context = instrumentation.targetContext
        val root = File(context.cacheDir, "ps1-test-${System.nanoTime()}").apply { check(mkdirs()) }
        val library = File(context.applicationInfo.nativeLibraryDir, "libnostyra_pcsx-rearmed.so")
        try {
            copyTestDisc(root)
            for (ext in listOf("cue", "bin")) {
                val save = File(root, "save-$ext")
                val rom = if (ext == "bin") {
                    File(root, "nostyra-test-psx.bin").copyTo(File(root, "standalone.bin"))
                } else {
                    File(root, "nostyra-test-psx.cue")
                }
                try {
                    assertTrue(GameSession.nativeOpen(
                        library.path, rom.path, File(root, "system").path, save.path,
                        File(root, "journal-$ext").path, File(root, "states-$ext").path,
                    ))
                    var rendered = false
                    repeat(90) {
                        val frame = GameSession.nativeFrame(0, true, true)
                        rendered = rendered || (frame?.any { pixel -> pixel != 0xff000000.toInt() } == true)
                    }
                    assertTrue("$ext did not render the test game", rendered)
                    assertTrue(GameSession.nativeFlush())
                    assertEquals(SLOT_1, GameSession.nativeState(1, false))
                    assertEquals(SLOT_1, GameSession.nativeState(1, true))
                } finally {
                    GameSession.nativeClose()
                }
            }
        } finally {
            root.deleteRecursively()
        }
    }

    private companion object {
        // Occupied-slot masks are 1 shl slot, with slot 0 included.
        const val SLOT_1 = 1 shl 1
        const val SLOTS_1_AND_2 = (1 shl 1) or (1 shl 2)
    }
}
