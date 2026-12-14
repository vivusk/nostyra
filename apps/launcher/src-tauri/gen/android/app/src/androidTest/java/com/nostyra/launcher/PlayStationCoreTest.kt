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

    @Test fun packagedCoreRendersDiscAndPersistsState() {
        val instrumentation = InstrumentationRegistry.getInstrumentation()
        val context = instrumentation.targetContext
        val root = File(context.cacheDir, "ps1-test-${System.nanoTime()}").apply { check(mkdirs()) }
        val library = File(context.applicationInfo.nativeLibraryDir, "libnostyra_pcsx-rearmed.so")
        try {
            for (ext in listOf("cue", "bin")) {
                val name = "nostyra-test-psx.$ext"
                instrumentation.context.assets.open(name).use { input ->
                    File(root, name).outputStream().use { input.copyTo(it) }
                }
            }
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
                    assertEquals(1, GameSession.nativeState(1, false))
                    assertEquals(1, GameSession.nativeState(1, true))
                } finally {
                    GameSession.nativeClose()
                }
            }
        } finally {
            root.deleteRecursively()
        }
    }
}
