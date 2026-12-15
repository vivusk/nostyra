package com.nostyra.launcher

import android.content.Intent
import android.os.SystemClock
import android.view.KeyEvent
import android.view.MotionEvent
import android.view.View
import android.view.ViewGroup
import android.widget.ListView
import androidx.test.core.app.ActivityScenario
import androidx.test.espresso.Espresso.onData
import androidx.test.espresso.Espresso.onView
import androidx.test.espresso.action.ViewActions.click
import androidx.test.espresso.matcher.RootMatchers.isDialog
import androidx.test.espresso.matcher.ViewMatchers.isAssignableFrom
import androidx.test.espresso.matcher.ViewMatchers.isDisplayed
import androidx.test.espresso.matcher.ViewMatchers.withContentDescription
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

    private fun control(view: View, label: String): View? {
        if (view.visibility != View.VISIBLE) return null
        if (view.contentDescription?.startsWith(label) == true) return view
        if (view is ViewGroup) {
            for (i in 0 until view.childCount) control(view.getChildAt(i), label)?.let { return it }
        }
        return null
    }

    private fun menuAction(scenario: ActivityScenario<GameActivity>, label: String) {
        scenario.onActivity { control(it.window.decorView, "Menu")!!.performClick() }
        onData(equalTo(label)).inRoot(isDialog()).perform(click())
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
            menuAction(scenario, "Exit game")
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
            menuAction(scenario, "Exit game")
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
                menuAction(scenario, "Change slot…")
                onData(equalTo("Slot 5 · Empty")).inRoot(isDialog()).perform(click())
                menuAction(scenario, "Save state (slot 5)")
                waitUntil("slot 5 was not saved") { slot.isFile }
                assertFalse(File(temp, "states/slot1.state").exists())
                menuAction(scenario, "Exit game")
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
                menuAction(scenario, "Change slot…")
                onData(equalTo("Slot 5 · Saved")).inRoot(isDialog()).perform(click())
                menuAction(scenario, "Load state (slot 5)")
                menuAction(scenario, "Exit game")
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

    @Test fun menuPausesAndReleasesPhysicalInputWhenItTakesFocus() {
        val instrumentation = InstrumentationRegistry.getInstrumentation()
        val temp = File(instrumentation.targetContext.cacheDir, "game-menu-test-${System.nanoTime()}")
        val (intent, _) = game(temp)
        try {
            ActivityScenario.launch<GameActivity>(intent).use { scenario ->
                waitForFrames(scenario)
                scenario.onActivity {
                    val down = KeyEvent(KeyEvent.ACTION_DOWN, KeyEvent.KEYCODE_DPAD_LEFT)
                    assertTrue(it.dispatchKeyEvent(down))
                    assertEquals(1 shl 6, it.inputMask)
                    control(it.window.decorView, "Menu")!!.performClick()
                }
                val resume = onData(equalTo("Resume")).inRoot(isDialog())
                onView(allOf(isAssignableFrom(ListView::class.java), isDisplayed())).inRoot(isDialog())
                    .check { _, error -> if (error != null) throw error }
                scenario.onActivity {
                    assertFalse(it.hasWindowFocus())
                    assertEquals(0, it.inputMask)
                }
                instrumentation.sendKeySync(KeyEvent(KeyEvent.ACTION_UP, KeyEvent.KEYCODE_DPAD_LEFT))
                // Allow an in-flight native frame to finish after the menu sets its pause flag.
                Thread.sleep(150)
                var pausedFrame = 0
                scenario.onActivity {
                    assertFalse(it.hasWindowFocus())
                    pausedFrame = it.renderedFrames
                }
                Thread.sleep(150)
                scenario.onActivity { assertEquals(pausedFrame, it.renderedFrames) }
                resume.perform(click())
                waitUntil("the game did not resume with neutral input") {
                    var resumed = false
                    scenario.onActivity { resumed = it.renderedFrames > pausedFrame && it.inputMask == 0 }
                    resumed
                }
                menuAction(scenario, "Exit game")
                waitUntil("game did not exit after closing the menu") {
                    scenario.state == androidx.lifecycle.Lifecycle.State.DESTROYED
                }
            }
        } finally {
            temp.deleteRecursively()
        }
    }

    @Test fun fastForwardTapTogglesAndHoldRestoresPickedSpeed() {
        val context = InstrumentationRegistry.getInstrumentation().targetContext
        val temp = File(context.cacheDir, "game-speed-test-${System.nanoTime()}")
        val (intent, _) = game(temp)
        try {
            ActivityScenario.launch<GameActivity>(intent).use { scenario ->
                waitForFrames(scenario)
                menuAction(scenario, "Game speed…")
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
                    val view = control(activity.window.decorView, "Fast-forward")!!
                    val event = MotionEvent.obtain(gestureDownTime, buttonDownTime + elapsed, action, 1f, 1f, 0)
                    try {
                        assertTrue(view.dispatchTouchEvent(event))
                    } finally {
                        event.recycle()
                    }
                }
                scenario.onActivity {
                    assertEquals("Fast-forward, off", control(it.window.decorView, "Fast-forward")!!.contentDescription)
                    beforeHold = it.renderedFrames
                    // The D-pad finger started this split gesture before fast-forward was touched.
                    send(it, MotionEvent.ACTION_DOWN, priorTouch = 2000)
                    assertEquals("Fast-forward, on", control(it.window.decorView, "Fast-forward")!!.contentDescription)
                }
                waitUntil("unlimited speed did not advance frames") {
                    var advanced = false
                    scenario.onActivity { advanced = it.renderedFrames > beforeHold + 20 }
                    advanced
                }
                scenario.onActivity {
                    send(it, MotionEvent.ACTION_UP, 50)
                    assertEquals("Fast-forward, on", control(it.window.decorView, "Fast-forward")!!.contentDescription)

                    send(it, MotionEvent.ACTION_DOWN)
                    send(it, MotionEvent.ACTION_UP, 50)
                    assertEquals("Fast-forward, off", control(it.window.decorView, "Fast-forward")!!.contentDescription)

                    send(it, MotionEvent.ACTION_DOWN)
                    assertEquals("Fast-forward, on", control(it.window.decorView, "Fast-forward")!!.contentDescription)
                    send(it, MotionEvent.ACTION_UP, 2000)
                    assertEquals("Fast-forward, off", control(it.window.decorView, "Fast-forward")!!.contentDescription)

                    send(it, MotionEvent.ACTION_DOWN)
                    send(it, MotionEvent.ACTION_CANCEL)
                    assertEquals("Fast-forward, off", control(it.window.decorView, "Fast-forward")!!.contentDescription)
                }
                menuAction(scenario, "Game speed…")
                onView(isAssignableFrom(ListView::class.java)).inRoot(isDialog()).check { view, error ->
                    if (error != null) throw error
                    assertEquals(3, (view as ListView).checkedItemPosition)
                }
                onData(equalTo("5x")).inRoot(isDialog()).perform(click())
                menuAction(scenario, "Exit game")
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
                    menuAction(scenario, "Game speed…")
                    onData(equalTo(label)).inRoot(isDialog()).perform(click())
                    current = label
                    Thread.sleep(250)
                }
                val measured = linkedMapOf<String, Double>()
                for (label in listOf("1x", "0.5x", "2x", "5x", "10x")) {
                    if (label != current) choose(label)
                    measured[label] = sample()
                }
                onView(allOf(withContentDescription("Fast-forward, off"), isDisplayed())).perform(click())
                measured["xxx"] = sample()
                android.util.Log.i("NostyraSnesSpeedTest", measured.toString())
                val normal = measured.getValue("1x")
                val slow = measured.getValue("0.5x")
                val fast = measured.getValue("2x")
                assertTrue("SNES speed samples: $measured", slow in (normal * .35)..(normal * .65))
                assertTrue("SNES speed samples: $measured", fast >= normal * 1.6)
                menuAction(scenario, "Exit game")
                waitUntil("SNES did not exit after speed checks") {
                    scenario.state == androidx.lifecycle.Lifecycle.State.DESTROYED
                }
            }
        } finally {
            temp.deleteRecursively()
        }
    }

    @Test fun snesRewindKeepsNormalSpeedAndHoldsGameplayUntilRelease() {
        val context = InstrumentationRegistry.getInstrumentation().targetContext
        val temp = File(context.cacheDir, "snes-rewind-test-${System.nanoTime()}")
        fun frames(scenario: ActivityScenario<GameActivity>): Int {
            var count = 0
            scenario.onActivity { count = it.renderedFrames }
            return count
        }
        fun exit(scenario: ActivityScenario<GameActivity>) {
            scenario.onActivity { it.onBackPressed() }
            waitUntil("game did not exit") {
                scenario.state == androidx.lifecycle.Lifecycle.State.DESTROYED
            }
        }
        fun sample(scenario: ActivityScenario<GameActivity>): Double {
            val before = frames(scenario)
            val start = System.nanoTime()
            Thread.sleep(2000)
            return (frames(scenario) - before) * 1e9 / (System.nanoTime() - start)
        }
        fun send(view: View, start: Long, action: Int) {
            val event = MotionEvent.obtain(start, SystemClock.uptimeMillis(), action, 1f, 1f, 0)
            try {
                assertTrue(view.dispatchTouchEvent(event))
            } finally {
                event.recycle()
            }
        }
        try {
            fun runSnes(enabled: Boolean): Double {
                val (intent, _) = game(File(temp, "$enabled"), "supafaust", "sfc")
                intent.putExtra("rewind", enabled)
                return ActivityScenario.launch<GameActivity>(intent).use { scenario ->
                    waitForFrames(scenario)
                    scenario.onActivity {
                        assertEquals(enabled, control(it.window.decorView, "Rewind") != null)
                    }
                    val fps = sample(scenario)
                    if (enabled) {
                        val start = SystemClock.uptimeMillis()
                        scenario.onActivity {
                            send(control(it.window.decorView, "Rewind")!!, start, MotionEvent.ACTION_DOWN)
                        }
                        Thread.sleep(100)
                        val held = frames(scenario)
                        Thread.sleep(1500)
                        assertEquals("Forward frames advanced during rewind", held, frames(scenario))
                        scenario.onActivity {
                            send(control(it.window.decorView, "Rewind")!!, start, MotionEvent.ACTION_UP)
                        }
                        waitUntil("game did not resume after rewind") { frames(scenario) > held }
                    }
                    exit(scenario)
                    fps
                }
            }
            val baseline = runSnes(false)
            val enabled = runSnes(true)
            android.util.Log.i("NostyraSnesRewindTest", "No history: $baseline FPS, recording: $enabled FPS")
            assertTrue("SNES rewind speed ratio: ${enabled / baseline}", enabled >= baseline * .95)

            val (nes, _) = game(File(temp, "nes"))
            ActivityScenario.launch<GameActivity>(nes).use { scenario ->
                waitForFrames(scenario)
                scenario.onActivity { assertNull(control(it.window.decorView, "Rewind")) }
                exit(scenario)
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
