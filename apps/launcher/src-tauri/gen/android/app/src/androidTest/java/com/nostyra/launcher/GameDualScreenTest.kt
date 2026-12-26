package com.nostyra.launcher

import android.content.Context
import android.content.pm.ActivityInfo
import android.graphics.Bitmap
import android.os.SystemClock
import android.view.MotionEvent
import android.view.View
import android.view.ViewGroup
import android.widget.ImageView
import android.widget.TextView
import androidx.core.view.children
import androidx.test.core.app.ActivityScenario
import androidx.test.espresso.Espresso.onView
import androidx.test.espresso.action.ViewActions.click
import androidx.test.espresso.action.ViewActions.scrollTo
import androidx.test.espresso.matcher.RootMatchers.isDialog
import androidx.test.espresso.matcher.ViewMatchers.withText
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import java.io.File
import kotlin.math.roundToInt
import org.hamcrest.CoreMatchers.startsWith
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith

/** The real game screen of a Nintendo DS: its size button, a rotation, and the choice it keeps. */
@RunWith(AndroidJUnit4::class)
class GameDualScreenTest {
    private val context = InstrumentationRegistry.getInstrumentation().targetContext

    private fun screen(activity: GameActivity): GameScreenLayout {
        fun find(view: View): GameScreenLayout? = view as? GameScreenLayout
            ?: (view as? ViewGroup)?.children?.firstNotNullOfOrNull(::find)
        return find(activity.window.decorView)!!
    }

    private fun stored(portrait: Boolean) = context.getSharedPreferences("screen-views", Context.MODE_PRIVATE)
        .all.entries.singleOrNull { it.key.startsWith("nds/dual-test-") && it.key.endsWith(if (portrait) ":portrait" else ":landscape") }
        ?.value

    private fun turn(scenario: ActivityScenario<GameActivity>, portrait: Boolean) {
        scenario.onActivity {
            it.requestedOrientation = if (portrait) ActivityInfo.SCREEN_ORIENTATION_PORTRAIT
            else ActivityInfo.SCREEN_ORIENTATION_LANDSCAPE
        }
        waitUntil("the screen did not turn") {
            var turned = false
            scenario.onActivity { turned = screen(it).run { width > 0 && (width <= height) == portrait && this.portrait == portrait } }
            turned
        }
    }

    private fun touch(view: View, action: Int) {
        val now = SystemClock.uptimeMillis()
        val event = MotionEvent.obtain(now, now, action, (view.left + view.right) / 2f, (view.top + view.bottom) / 2f, 0)
        try { (view.parent as View).dispatchTouchEvent(event) } finally { event.recycle() }
    }

    @Test fun sizeButtonAndRotationLetGoAndTheChoiceIsKept() {
        val preferences = context.getSharedPreferences("screen-views", Context.MODE_PRIVATE)
        val temp = File(context.cacheDir, "dual-test-${System.nanoTime()}")
        val (intent, _) = game(temp, "nostyra_nds", "nds")
        intent.putExtra("states", File(temp, "nds/${temp.name}").path)
        intent.putExtra("autoSave", false)
        fun size(scenario: ActivityScenario<GameActivity>) = scenario.onActivity {
            touch(screen(it).control("A"), MotionEvent.ACTION_DOWN)
            assertEquals(1 shl 8, it.inputMask)
            control(it.window.decorView, PadControl.SCREEN_SIZE.label)!!.performClick()
            assertEquals("the size button lets go", 0, it.inputMask)
        }
        fun widths(scenario: ActivityScenario<GameActivity>): List<Int> {
            InstrumentationRegistry.getInstrumentation().waitForIdleSync()
            var widths = emptyList<Int>()
            scenario.onActivity { activity -> widths = screen(activity).screens.map { it.width().roundToInt() } }
            return widths
        }
        try {
            val chosen = play(intent) { scenario ->
                waitForFrames(scenario)
                turn(scenario, portrait = true)
                assertNull(stored(portrait = true))
                val equal = widths(scenario)
                size(scenario)
                assertEquals("FULL", stored(portrait = true))
                assertTrue(widths(scenario)[1] >= equal[1])

                scenario.onActivity { touch(screen(it).control("A"), MotionEvent.ACTION_DOWN) }
                turn(scenario, portrait = false)
                scenario.onActivity { assertEquals("the rotation lets go", 0, it.inputMask) }
                assertNull(stored(portrait = false))
                widths(scenario).let { (upper, lower) -> assertEquals(upper.toFloat(), lower.toFloat(), 1f) }
                size(scenario)
                assertEquals("LOWER_LARGE", stored(portrait = false))
                val large = widths(scenario)
                assertTrue("$large", large[1] > large[0])
                large
            }
            play(intent) { scenario ->
                waitForFrames(scenario)
                turn(scenario, portrait = false)
                assertEquals(chosen, widths(scenario))
                turn(scenario, portrait = true)
                assertEquals("FULL", stored(portrait = true))
            }
        } finally {
            preferences.edit().apply {
                preferences.all.keys.filter { it.startsWith("nds/dual-test-") }.forEach { remove(it) }
            }.apply()
            temp.deleteRecursively()
        }
    }

    /** Also with a large font: nothing of the text is cut off. */
    @Test fun lidRowShowsItsWholeText() {
        val temp = File(context.cacheDir, "dual-test-${System.nanoTime()}")
        try {
            play(game(temp, "nostyra_nds", "nds").first) { scenario ->
                waitForFrames(scenario)
                for (portrait in listOf(true, false)) {
                    turn(scenario, portrait)
                    scenario.onActivity { control(it.window.decorView, "Menu")!!.performClick() }
                    onView(withText(startsWith("Some puzzles need it"))).inRoot(isDialog()).perform(scrollTo()).check { view, error ->
                        if (error != null) throw error
                        val text = view as TextView
                        assertEquals(0, text.layout.getEllipsisCount(text.lineCount - 1))
                        assertTrue(text.layout.height <= text.height)
                        assertTrue((text.parent.parent as View).height >= text.bottom)
                    }
                    onView(withText("Resume")).inRoot(isDialog()).perform(scrollTo(), click())
                }
            }
        } finally {
            temp.deleteRecursively()
        }
    }

    /** 256 x 384 pixels in a frame of 4:3. */
    @Test fun slotPicturesOfTwoScreensKeepTheirShape() =
        InstrumentationRegistry.getInstrumentation().runOnMainSync {
            fun scale(twoScreens: Boolean): ImageView.ScaleType {
                val picture = Bitmap.createBitmap(171, 256, Bitmap.Config.ARGB_8888)
                val slots = listOf(SlotEntry(0, saved = true, picture, twoScreens))
                val panel = SlotPickerPanel(MenuViews(context), "NDS", slots, selected = 0, select = {}, close = {}).build()
                fun find(view: View): ImageView? = (view as? ImageView)?.takeIf { it.drawable is android.graphics.drawable.BitmapDrawable }
                    ?: (view as? ViewGroup)?.children?.firstNotNullOfOrNull(::find)
                return find(panel.root)!!.scaleType
            }
            assertEquals(ImageView.ScaleType.FIT_CENTER, scale(twoScreens = true))
            assertEquals(ImageView.ScaleType.FIT_XY, scale(twoScreens = false))
        }
}
