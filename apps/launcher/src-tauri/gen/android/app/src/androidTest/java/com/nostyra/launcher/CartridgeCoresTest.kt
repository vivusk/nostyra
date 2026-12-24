package com.nostyra.launcher

import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import java.io.File
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith

@RunWith(AndroidJUnit4::class)
class CartridgeCoresTest {
    @Test fun addedSystemsRenderAndRestoreAStateWithPackagedCores() {
        val instrumentation = InstrumentationRegistry.getInstrumentation()
        val context = instrumentation.targetContext
        val systems = mapOf(
            "sfc" to "snes9x", "gb" to "mgba", "gbc" to "mgba",
            "gen" to "genesis_plus_gx", "sms" to "genesis_plus_gx",
            "gg" to "genesis_plus_gx", "sg" to "genesis_plus_gx",
            "a26" to "stella", "a78" to "prosystem", "lnx" to "handy",
        )
        val root = File(context.cacheDir, "cartridge-cores-test-${System.nanoTime()}")
        try {
            for ((ext, core) in systems) {
                val directory = File(root, ext).apply { check(mkdirs()) }
                val library = File(context.applicationInfo.nativeLibraryDir, "libnostyra_$core.so")
                val rom = File(directory, "content.$ext")
                instrumentation.context.assets.open("nostyra-test.$ext").use { input ->
                    rom.outputStream().use { input.copyTo(it) }
                }
                val save = File(directory, "save/save.srm")
                if (ext in listOf("sfc", "gen", "sms", "gg")) {
                    // Read an existing battery save. Snes9x writes
                    // the full SNES region, Genesis Plus GX trims unused Sega RAM.
                    check(save.parentFile!!.mkdirs())
                    val previous = ByteArray(if (ext == "sfc") 2048 else 2)
                    previous[0] = 7
                    if (ext != "sfc") previous[1] = 0xa5.toByte()
                    save.writeBytes(previous)
                }
                try {
                    assertTrue(ext, GameSession.nativeOpen(
                        library.path, rom.path, File(root, "system").path,
                        File(directory, "save").path, File(directory, "journal").path,
                        File(directory, "states").path,
                    ))
                    assertFalse(ext, GameSession.nativeAnalogPad(true))
                    assertEquals(ext, GameSession.REWIND_DISABLED, GameSession.nativeRewindStep())
                    if (ext != "sfc") {
                        assertFalse(ext, GameSession.nativeRewindEnable(32))
                        assertFalse(ext, GameSession.nativeRewindCapture())
                    }
                    var rendered = false
                    repeat(8) {
                        rendered = (GameSession.nativeFrame(0, true, true)?.isNotEmpty() == true) || rendered
                    }
                    assertTrue("$ext did not render a frame", rendered)
                    if (ext == "lnx") assertEquals(60.0, GameSession.nativeFps(), 0.01)
                    if (ext in listOf("sfc", "gen", "sms", "gg")) {
                        assertTrue(GameSession.nativeFlush())
                        val sram = save.readBytes()
                        assertEquals(ext, 8, sram[0].toInt() and 0xff)
                        if (ext != "sfc") assertEquals(ext, 0xa5, sram[1].toInt() and 0xff)
                    }
                    // The slot mask is 1 shl slot, with slot 0 included, for every core.
                    assertEquals(ext, 1 shl 1, GameSession.nativeState(1, false))
                    assertEquals(ext, 1 shl 1, GameSession.nativeState(1, true))
                    // Snes9x and Genesis Plus GX share their state files with desktop.
                    // The other default cores keep them in a private container.
                    val shared = ext in listOf("sfc", "gen", "sms", "gg", "sg")
                    assertEquals(ext, shared, File(directory, "save/slot1.state").isFile)
                    assertEquals(ext, shared, File(directory, "save/slot1.json").isFile)
                    if (ext == "sfc") checkSnesRewind()
                } finally {
                    GameSession.nativeClose()
                }
            }
        } finally {
            root.deleteRecursively()
        }
    }

    private fun checkSnesRewind() {
        assertTrue(GameSession.nativeRewindEnable(32))
        repeat(20) {
            repeat(2) { GameSession.nativeFrame(0, true, false) }
            assertTrue(GameSession.nativeRewindCapture())
        }
        var steps = 0
        while (true) {
            val result = GameSession.nativeRewindStep()
            if (result == GameSession.REWIND_EXHAUSTED) break
            assertEquals(GameSession.REWIND_RESTORED, result)
            assertTrue(GameSession.nativeFrame(0, true, false)?.isNotEmpty() == true)
            assertTrue("Rewind history should exhaust", ++steps <= 20)
        }
        assertTrue("Unexpected rewind history length: $steps", steps in 19..20)
        repeat(4) {
            repeat(2) { GameSession.nativeFrame(0, true, false) }
            assertTrue(GameSession.nativeRewindCapture())
        }
        assertEquals(2, GameSession.nativeState(1, false))
        assertEquals(2, GameSession.nativeState(1, true))
        assertEquals(GameSession.REWIND_EXHAUSTED, GameSession.nativeRewindStep())
    }
}
