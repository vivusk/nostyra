package com.nostyra.launcher

import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import java.io.File
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith

@RunWith(AndroidJUnit4::class)
class CartridgeCoresTest {
    @Test fun addedSystemsRenderAndRestoreAStateWithPackagedCores() {
        val instrumentation = InstrumentationRegistry.getInstrumentation()
        val context = instrumentation.targetContext
        val systems = mapOf(
            "gb" to "mgba", "gbc" to "mgba",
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
                try {
                    assertTrue(ext, GameSession.nativeOpen(
                        library.path, rom.path, File(root, "system").path,
                        File(directory, "save").path, File(directory, "journal").path,
                        File(directory, "states").path,
                    ))
                    var rendered = false
                    repeat(8) {
                        rendered = (GameSession.nativeFrame(0, true, true)?.isNotEmpty() == true) || rendered
                    }
                    assertTrue("$ext did not render a frame", rendered)
                    if (ext == "lnx") assertEquals(60.0, GameSession.nativeFps(), 0.01)
                    if (ext == "gen") {
                        assertTrue(GameSession.nativeFlush())
                        val sram = File(directory, "save/save.srm").readBytes()
                        assertEquals(2, sram.size)
                        assertEquals(0xa5, sram[1].toInt() and 0xff)
                    }
                    assertEquals(ext, 1, GameSession.nativeState(1, false))
                    assertEquals(ext, 1, GameSession.nativeState(1, true))
                } finally {
                    GameSession.nativeClose()
                }
            }
        } finally {
            root.deleteRecursively()
        }
    }
}
