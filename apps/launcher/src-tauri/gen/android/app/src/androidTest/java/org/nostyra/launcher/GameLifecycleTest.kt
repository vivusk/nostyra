package org.nostyra.launcher

import android.content.Intent
import android.view.View
import android.view.ViewGroup
import android.widget.Button
import androidx.test.core.app.ActivityScenario
import androidx.test.platform.app.InstrumentationRegistry
import androidx.test.ext.junit.runners.AndroidJUnit4
import java.io.File
import java.util.concurrent.TimeUnit
import org.junit.Assert.*
import org.junit.Test
import org.junit.runner.RunWith

/** Exercises the real native core on a single emulation thread. */
@RunWith(AndroidJUnit4::class)
class GameLifecycleTest {
    private fun waitUntil(message: String, check: () -> Boolean) {
        val end = System.nanoTime() + TimeUnit.SECONDS.toNanos(15)
        while (System.nanoTime() < end) {
            if (check()) return
            Thread.sleep(50)
        }
        fail(message)
    }

    private fun button(view: View, label: String): Button? {
        if (view is Button && view.text.toString() == label) return view
        if (view is ViewGroup) {
            for (i in 0 until view.childCount) button(view.getChildAt(i), label)?.let { return it }
        }
        return null
    }

    @Test fun dirtyMemorySurvivesFailedExitAndActivityRecreation() {
        val instrumentation = InstrumentationRegistry.getInstrumentation()
        val context = instrumentation.targetContext
        val temp = File(context.cacheDir, "game-lifecycle-test-${System.nanoTime()}")
        val system = File(temp, "system").apply { mkdirs() }
        val save = File(temp, "save").apply { mkdirs() }
        val journal = File(temp, "journal")
        val rom = File(temp, "test.nes")
        instrumentation.context.assets.open("nostyra-test.nes").use { input -> rom.outputStream().use { input.copyTo(it) } }
        val saved = File(save, "save.srm")
        val initial = ByteArray(8192).apply { this[0] = 7; this[1] = 0xa5.toByte() }
        saved.writeBytes(initial)
        assertTrue(save.setWritable(false, false))
        val intent = Intent(context, GameActivity::class.java).apply {
            putExtra("core", File(context.applicationInfo.nativeLibraryDir, "libnostyra_mesen.so").absolutePath)
            putExtra("rom", rom.absolutePath)
            putExtra("system", system.absolutePath)
            putExtra("save", save.absolutePath)
            putExtra("journal", journal.absolutePath)
        }
        val scenario = ActivityScenario.launch<GameActivity>(intent)
        try {
            var frames = 0
            waitUntil("core did not render a frame") {
                scenario.onActivity { frames = it.renderedFrames }
                frames > 0
            }
            // An unrelated thread cannot unload the already running core.
            Thread { GameSession.nativeClose() }.apply { start(); join() }
            scenario.onActivity { frames = it.renderedFrames }
            val before = frames
            waitUntil("core stopped after foreign close") {
                scenario.onActivity { frames = it.renderedFrames }
                frames > before
            }
            // A few frames are required for the test ROM to update battery RAM.
            Thread.sleep(1000)
            scenario.onActivity { button(it.window.decorView, "Exit")!!.performClick() }
            waitUntil("failed save did not pause the game") {
                var paused = false
                scenario.onActivity { paused = button(it.window.decorView, "Resume") != null }
                paused
            }
            assertArrayEquals(initial, saved.readBytes())
            scenario.recreate()
            waitUntil("recreated activity did not retain paused session") {
                var paused = false
                scenario.onActivity { paused = button(it.window.decorView, "Resume") != null }
                paused
            }
            assertTrue(save.setWritable(true, true))
            scenario.onActivity { button(it.window.decorView, "Exit")!!.performClick() }
            waitUntil("retry did not persist the new save") { saved.readBytes().first().toInt() == 8 }
            assertEquals(0xa5, saved.readBytes()[1].toInt() and 0xff)
        } finally {
            save.setWritable(true, true)
            scenario.close()
            temp.deleteRecursively()
        }
    }
}
