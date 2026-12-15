package com.nostyra.launcher

import android.content.Intent
import android.os.SystemClock
import android.view.MotionEvent
import android.view.View
import android.view.ViewGroup
import android.widget.Button
import android.widget.ListView
import androidx.test.core.app.ActivityScenario
import androidx.test.espresso.Espresso.onData
import androidx.test.espresso.Espresso.onView
import androidx.test.espresso.action.ViewActions.click
import androidx.test.espresso.matcher.RootMatchers.isDialog
import androidx.test.espresso.matcher.ViewMatchers.isAssignableFrom
import androidx.test.espresso.matcher.ViewMatchers.isDisplayed
import androidx.test.espresso.matcher.ViewMatchers.withText
import androidx.test.platform.app.InstrumentationRegistry
import androidx.test.ext.junit.runners.AndroidJUnit4
import java.io.File
import java.util.concurrent.TimeUnit
import org.hamcrest.CoreMatchers.allOf
import org.hamcrest.CoreMatchers.equalTo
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
        if (view.visibility != View.VISIBLE) return null
        if (view is Button && view.text.toString() == label) return view
        if (view is ViewGroup) {
            for (i in 0 until view.childCount) button(view.getChildAt(i), label)?.let { return it }
        }
        return null
    }

    @Test fun dirtyMemorySurvivesFailedExitAndActivityRecreation() {
        val instrumentation = InstrumentationRegistry.getInstrumentation()
        val temp = File(instrumentation.targetContext.cacheDir, "game-lifecycle-test-${System.nanoTime()}")
        val (intent, saved) = game(temp)
        val save = saved.parentFile!!
        val initial = ByteArray(8192).apply { this[0] = 7; this[1] = 0xa5.toByte() }
        saved.writeBytes(initial)
        assertTrue(save.setWritable(false, false))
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
                scenario.onActivity { paused = it.waitingForSaveRetry }
                paused
            }
            assertArrayEquals(initial, saved.readBytes())
            scenario.recreate()
            waitUntil("recreated activity did not retain paused session") {
                var paused = false
                scenario.onActivity { paused = it.waitingForSaveRetry }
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
    @Test fun fifthSlotPersistsAndRestoresTheGameAfterReopening() {
        val context = InstrumentationRegistry.getInstrumentation().targetContext
        val temp = File(context.cacheDir, "game-states-test-${System.nanoTime()}")
        val (intent, saved) = game(temp)
        saved.writeBytes(ByteArray(8192).apply { this[0] = 7; this[1] = 0xa5.toByte() })
        val slot = File(temp, "states/slot5.state")
        try {
            ActivityScenario.launch<GameActivity>(intent).use { scenario ->
                waitForFrames(scenario)
                scenario.onActivity { button(it.window.decorView, "Pick 1")!!.performClick() }
                onData(equalTo("Slot 5 · Empty")).inRoot(isDialog()).perform(click())
                scenario.onActivity {
                    assertNotNull(button(it.window.decorView, "Pick 5"))
                    button(it.window.decorView, "Save")!!.performClick()
                }
                waitUntil("slot 5 was not saved") { slot.isFile }
                assertFalse(File(temp, "states/slot1.state").exists())
                scenario.onActivity { button(it.window.decorView, "Exit")!!.performClick() }
                waitUntil("the first game did not exit") {
                    scenario.state == androidx.lifecycle.Lifecycle.State.DESTROYED
                }
            }
            assertEquals(8, saved.readBytes().first().toInt())

            ActivityScenario.launch<GameActivity>(intent).use { scenario ->
                waitForFrames(scenario)
                waitUntil("second launch did not advance the boot counter") {
                    saved.readBytes().first().toInt() == 9
                }
                scenario.onActivity { button(it.window.decorView, "Pick 1")!!.performClick() }
                onData(equalTo("Slot 5 · Saved")).inRoot(isDialog()).perform(click())
                scenario.onActivity {
                    button(it.window.decorView, "Load")!!.performClick()
                    button(it.window.decorView, "Exit")!!.performClick()
                }
                waitUntil("the restored game did not exit") {
                    scenario.state == androidx.lifecycle.Lifecycle.State.DESTROYED
                }
            }
            assertEquals(8, saved.readBytes().first().toInt())
        } finally {
            temp.deleteRecursively()
        }
    }

    private fun waitForFrames(scenario: ActivityScenario<GameActivity>) {
        waitUntil("core did not render a frame") {
            var ready = false
            scenario.onActivity { ready = it.renderedFrames > 2 }
            ready
        }
    }

    @Test fun fastForwardTapTogglesAndHoldRestoresPickedSpeed() {
        val context = InstrumentationRegistry.getInstrumentation().targetContext
        val temp = File(context.cacheDir, "game-speed-test-${System.nanoTime()}")
        val (intent, _) = game(temp)
        try {
            ActivityScenario.launch<GameActivity>(intent).use { scenario ->
                waitForFrames(scenario)
                scenario.onActivity { button(it.window.decorView, "1x")!!.performClick() }
                onView(isAssignableFrom(ListView::class.java)).inRoot(isDialog()).check { view, error ->
                    if (error != null) throw error
                    val adapter = (view as ListView).adapter
                    assertEquals(listOf("0.5x", "1x", "2x", "5x", "10x"), List(adapter.count) {
                        adapter.getItem(it).toString()
                    })
                }
                onData(equalTo("5x")).inRoot(isDialog()).perform(click())
                var beforeHold = 0
                var buttonDownTime = 0L
                var gestureDownTime = 0L
                fun send(activity: GameActivity, action: Int, elapsed: Long = 0, priorTouch: Long = 0) {
                    if (action == MotionEvent.ACTION_DOWN) {
                        buttonDownTime = SystemClock.uptimeMillis()
                        gestureDownTime = buttonDownTime - priorTouch
                    }
                    val view = button(activity.window.decorView, "▶▶")!!
                    val event = MotionEvent.obtain(gestureDownTime, buttonDownTime + elapsed, action, 1f, 1f, 0)
                    try {
                        assertTrue(view.dispatchTouchEvent(event))
                    } finally {
                        event.recycle()
                    }
                }
                scenario.onActivity {
                    assertNotNull(button(it.window.decorView, "5x"))
                    beforeHold = it.renderedFrames
                    // The D-pad finger started this split gesture before fast-forward was touched.
                    send(it, MotionEvent.ACTION_DOWN, priorTouch = 2000)
                    assertNotNull(button(it.window.decorView, "xxx"))
                }
                waitUntil("unlimited speed did not advance frames") {
                    var advanced = false
                    scenario.onActivity { advanced = it.renderedFrames > beforeHold + 20 }
                    advanced
                }
                scenario.onActivity {
                    send(it, MotionEvent.ACTION_UP, 50)
                    assertNotNull(button(it.window.decorView, "xxx"))
                    assertEquals("Fast-forward, on", button(it.window.decorView, "▶▶")!!.contentDescription)

                    send(it, MotionEvent.ACTION_DOWN)
                    send(it, MotionEvent.ACTION_UP, 50)
                    assertNotNull(button(it.window.decorView, "5x"))
                    assertEquals("Fast-forward, off", button(it.window.decorView, "▶▶")!!.contentDescription)

                    send(it, MotionEvent.ACTION_DOWN)
                    assertNotNull(button(it.window.decorView, "xxx"))
                    send(it, MotionEvent.ACTION_UP, 2000)
                    assertNotNull(button(it.window.decorView, "5x"))

                    send(it, MotionEvent.ACTION_DOWN)
                    send(it, MotionEvent.ACTION_CANCEL)
                    assertNotNull(button(it.window.decorView, "5x"))
                    button(it.window.decorView, "Exit")!!.performClick()
                }
                waitUntil("game did not exit after speed changes") {
                    scenario.state == androidx.lifecycle.Lifecycle.State.DESTROYED
                }
            }
        } finally {
            temp.deleteRecursively()
        }
    }

    @Test fun snesSpeedChangesEmulatedFramesPerSecond() {
        val context = InstrumentationRegistry.getInstrumentation().targetContext
        val temp = File(context.cacheDir, "snes-speed-test-${System.nanoTime()}")
        val (intent, _) = game(temp, "supafaust", "sfc")
        try {
            ActivityScenario.launch<GameActivity>(intent).use { scenario ->
                waitForFrames(scenario)
                fun sample(): Double {
                    var before = 0
                    scenario.onActivity { before = it.renderedFrames }
                    val start = System.nanoTime()
                    Thread.sleep(1000)
                    var after = 0
                    scenario.onActivity { after = it.renderedFrames }
                    return (after - before) * 1e9 / (System.nanoTime() - start)
                }
                var current = "1x"
                fun choose(label: String) {
                    scenario.onActivity { button(it.window.decorView, current)!!.performClick() }
                    onData(equalTo(label)).inRoot(isDialog()).perform(click())
                    current = label
                    Thread.sleep(250)
                }
                val measured = linkedMapOf<String, Double>()
                for (label in listOf("1x", "0.5x", "2x", "5x", "10x")) {
                    if (label != current) choose(label)
                    measured[label] = sample()
                }
                onView(allOf(withText("▶▶"), isDisplayed())).perform(click())
                measured["xxx"] = sample()
                android.util.Log.i("NostyraSnesSpeedTest", measured.toString())
                val normal = measured.getValue("1x")
                val slow = measured.getValue("0.5x")
                val fast = measured.getValue("2x")
                assertTrue("SNES speed samples: $measured", slow in (normal * .35)..(normal * .65))
                assertTrue("SNES speed samples: $measured", fast >= normal * 1.6)
                scenario.onActivity { button(it.window.decorView, "Exit")!!.performClick() }
                waitUntil("SNES did not exit after speed checks") {
                    scenario.state == androidx.lifecycle.Lifecycle.State.DESTROYED
                }
            }
        } finally {
            temp.deleteRecursively()
        }
    }

    private fun game(temp: File, core: String = "mesen", extension: String = "nes"): Pair<Intent, File> {
        val instrumentation = InstrumentationRegistry.getInstrumentation()
        val context = instrumentation.targetContext
        val system = File(temp, "system").apply { mkdirs() }
        val save = File(temp, "save").apply { mkdirs() }
        val rom = File(temp, "test.$extension")
        instrumentation.context.assets.open("nostyra-test.$extension").use { input ->
            rom.outputStream().use { input.copyTo(it) }
        }
        val intent = Intent(context, GameActivity::class.java).apply {
            putExtra("core", File(context.applicationInfo.nativeLibraryDir, "libnostyra_$core.so").absolutePath)
            putExtra("rom", rom.absolutePath)
            putExtra("system", system.absolutePath)
            putExtra("save", save.absolutePath)
            putExtra("journal", File(temp, "journal").absolutePath)
            putExtra("states", File(temp, "states").absolutePath)
        }
        return intent to File(save, "save.srm")
    }

}
