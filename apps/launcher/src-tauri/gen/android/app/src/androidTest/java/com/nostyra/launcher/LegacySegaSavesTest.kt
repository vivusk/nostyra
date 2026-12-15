package com.nostyra.launcher

import androidx.test.platform.app.InstrumentationRegistry
import java.io.File
import org.junit.Assert.*
import org.junit.Test

class LegacySegaSavesTest {
    @Test fun previousBetaSaves() {
        val instrumentation = InstrumentationRegistry.getInstrumentation()
        val context = instrumentation.targetContext
        val assets = instrumentation.context.assets
        val library = File(context.applicationInfo.nativeLibraryDir, "libnostyra_genesis_plus_gx.so")
        val root = File(context.cacheDir, "legacy-sega-${System.nanoTime()}")
        try {
            for ((ext, core) in mapOf("gen" to "blastem", "sms" to "gearsystem", "gg" to "gearsystem")) {
                val dir = File(root, ext)
                val save = File(dir, "save/save.srm")
                check(save.parentFile!!.mkdirs())
                val original = assets.open("saves/$core-$ext.srm").use { it.readBytes() }
                save.writeBytes(original)
                val rom = File(dir, "content.$ext")
                assets.open("nostyra-test.$ext").use { input ->
                    rom.outputStream().use { input.copyTo(it) }
                }
                try {
                    assertTrue(ext, GameSession.nativeOpen(
                        library.path, rom.path, File(dir, "system").path,
                        save.parentFile!!.path, File(dir, "journal").path, File(dir, "states").path,
                    ))
                    var rendered = false
                    repeat(8) {
                        if (GameSession.nativeFrame(0, true, true)?.isNotEmpty() == true) rendered = true
                    }
                    assertTrue(ext, rendered)
                    assertTrue(ext, GameSession.nativeFlush())
                    if (ext == "gen") {
                        assertArrayEquals(original, File(dir, "save/save.srm.before-import-blastem").readBytes())
                    } else {
                        assertArrayEquals(ext, byteArrayOf(0x42, 0xa5.toByte()), save.readBytes())
                    }
                } finally {
                    GameSession.nativeClose()
                }
            }
        } finally {
            root.deleteRecursively()
        }
    }
}
