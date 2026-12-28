package com.nostyra.launcher

import android.content.Context
import androidx.test.core.app.ActivityScenario
import androidx.test.espresso.Espresso.onView
import androidx.test.espresso.action.ViewActions.click
import androidx.test.espresso.action.ViewActions.scrollTo
import androidx.test.espresso.matcher.RootMatchers.isDialog
import androidx.test.espresso.matcher.ViewMatchers.withContentDescription
import androidx.test.espresso.matcher.ViewMatchers.withText
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import java.io.File
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith

/** The real game screen of a Wii game: the row in its menu, the pad that follows, and the choice it keeps. */
@RunWith(AndroidJUnit4::class)
class GameWiiGripTest {
    private val context = InstrumentationRegistry.getInstrumentation().targetContext

    private fun isShown(scenario: ActivityScenario<GameActivity>, label: String): Boolean {
        var found = false
        scenario.onActivity { found = control(it.window.decorView, label) != null }
        return found
    }

    @Test fun theMenuGoesThroughTheGripsAndTheGameKeepsTheLastOne() {
        val preferences = context.getSharedPreferences("wii-grips", Context.MODE_PRIVATE)
        val temp = File(context.cacheDir, "grip-test-${System.nanoTime()}")
        val key = "wii/${temp.name}"
        val (intent, _) = game(temp, "nostyra_gamecube", "dol", asset = "nostyra-test-wii.dol")
        intent.putExtra("states", File(temp, key).path).putExtra("systemLabel", "Wii").putExtra("autoSave", false)
        fun nextGrip(from: WiiGrip) = onView(withContentDescription("Controls, ${from.title}, change"))
            .inRoot(isDialog()).perform(scrollTo(), click())
        try {
            play(intent) { scenario ->
                waitForFrames(scenario)
                assertTrue(isShown(scenario, "Pointer") && isShown(scenario, "Shake the Nunchuk"))
                scenario.onActivity { control(it.window.decorView, "Menu")!!.performClick() }
                nextGrip(WiiGrip.NUNCHUK)
                nextGrip(WiiGrip.REMOTE)
                onView(withText(WiiGrip.SIDEWAYS.detail)).inRoot(isDialog()).perform(scrollTo())
                onView(withText("Resume")).inRoot(isDialog()).perform(scrollTo(), click())
                waitUntil("the pad did not change") { isShown(scenario, "Tilt the Remote") }
                assertFalse(isShown(scenario, "Pointer"))
                assertEquals("SIDEWAYS", preferences.getString(key, null))
                // The game goes on, on the new surface.
                var before = 0
                scenario.onActivity { before = it.renderedFrames }
                waitUntil("the game stands still") {
                    var now = 0
                    scenario.onActivity { now = it.renderedFrames }
                    now > before + 2
                }
            }
            play(intent) { scenario ->
                waitForFrames(scenario)
                assertTrue(isShown(scenario, "Tilt the Remote"))
            }
        } finally {
            preferences.edit().remove(key).apply()
            temp.deleteRecursively()
        }
    }
}
