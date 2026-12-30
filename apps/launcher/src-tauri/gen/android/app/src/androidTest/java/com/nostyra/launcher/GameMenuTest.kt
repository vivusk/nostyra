package com.nostyra.launcher

import android.content.pm.ActivityInfo
import android.graphics.Bitmap
import android.view.View
import android.view.ViewGroup
import android.view.inspector.WindowInspector
import android.widget.ScrollView
import androidx.test.core.app.ActivityScenario
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import java.io.File
import org.junit.Assert.assertFalse
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder
import org.junit.runner.RunWith

/** The pause menu shows all of itself at once, upright and on its side. */
@RunWith(AndroidJUnit4::class)
class GameMenuTest {
    @get:Rule val temp = TemporaryFolder()

    @Test fun theWholeMenuShowsWithoutScrolling() {
        play(game(temp.root, "nostyra_nes").first) { scenario ->
            waitForFrames(scenario)
            check(scenario, ActivityInfo.SCREEN_ORIENTATION_PORTRAIT, "menu-upright")
            check(scenario, ActivityInfo.SCREEN_ORIENTATION_LANDSCAPE, "menu-on-its-side")
        }
    }

    private fun scrollView(view: View): ScrollView? = when (view) {
        is ScrollView -> view
        is ViewGroup -> (0 until view.childCount).firstNotNullOfOrNull { scrollView(view.getChildAt(it)) }
        else -> null
    }

    /** With every row that one console can have. */
    private fun check(scenario: ActivityScenario<GameActivity>, orientation: Int, name: String) {
        val upright = orientation == ActivityInfo.SCREEN_ORIENTATION_PORTRAIT
        scenario.onActivity { it.requestedOrientation = orientation }
        waitUntil("the screen did not turn") {
            var turned = false
            scenario.onActivity { turned = (it.window.decorView.height > it.window.decorView.width) == upright }
            turned
        }
        val menu = GameMenu()
        scenario.onActivity {
            menu.show(it, GameMenuState("PS1", 0, true, PlaybackSpeed.NORMAL, analog = true), GameMenuActions(
                {}, {}, {}, {}, {}, {}, {}, {}, {},
            )) {}
        }
        Thread.sleep(600)
        val instrumentation = InstrumentationRegistry.getInstrumentation()
        val picture = File(instrumentation.targetContext.getExternalFilesDir(null), "$name.png")
        picture.outputStream().use {
            instrumentation.uiAutomation.takeScreenshot().compress(Bitmap.CompressFormat.PNG, 100, it)
        }
        scenario.onActivity {
            val scroll = WindowInspector.getGlobalWindowViews().firstNotNullOf(::scrollView)
            assertFalse(name, scroll.canScrollVertically(1) || scroll.canScrollVertically(-1))
            menu.dismiss(it)
        }
    }
}
