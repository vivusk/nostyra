package com.nostyra.launcher

import android.content.Intent
import android.view.View
import android.view.ViewGroup
import androidx.lifecycle.Lifecycle
import androidx.test.core.app.ActivityScenario
import androidx.test.platform.app.InstrumentationRegistry
import java.io.File
import java.util.concurrent.TimeUnit
import org.junit.Assert.fail

/** For tests that play a real game in its own screen. */
internal fun waitUntil(message: String, check: () -> Boolean) {
    val end = System.nanoTime() + TimeUnit.SECONDS.toNanos(15)
    while (System.nanoTime() < end) {
        if (check()) return
        Thread.sleep(50)
    }
    fail(message)
}

internal fun control(view: View, label: String): View? {
    if (view.visibility != View.VISIBLE) return null
    if (view.contentDescription?.startsWith(label) == true) return view
    if (view is ViewGroup) {
        for (i in 0 until view.childCount) control(view.getChildAt(i), label)?.let { return it }
    }
    return null
}

internal fun waitForFrames(scenario: ActivityScenario<GameActivity>) {
    waitUntil("core did not render a frame") {
        var ready = false
        scenario.onActivity { ready = it.renderedFrames > 2 }
        ready
    }
}

/** Closing the Activity alone would leave the game running. */
internal fun exitGame(scenario: ActivityScenario<GameActivity>) {
    @Suppress("DEPRECATION") scenario.onActivity { it.onBackPressed() }
    waitUntil("game did not exit") { scenario.state == Lifecycle.State.DESTROYED }
}

/** Ends the game also when a check fails, or no later test could start one. */
internal fun <T> play(intent: Intent, checks: (ActivityScenario<GameActivity>) -> T): T =
    ActivityScenario.launch<GameActivity>(intent).use { scenario ->
        try {
            checks(scenario)
        } finally {
            if (scenario.state != Lifecycle.State.DESTROYED) exitGame(scenario)
        }
    }

internal fun game(temp: File, core: String = "mesen", extension: String = "nes", asset: String = "nostyra-test.$extension"): Pair<Intent, File> {
    val instrumentation = InstrumentationRegistry.getInstrumentation()
    val context = instrumentation.targetContext
    val system = File(temp, "system").apply { mkdirs() }
    val save = File(temp, "save").apply { mkdirs() }
    val rom = File(temp, "test.$extension")
    instrumentation.context.assets.open(asset).use { input ->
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
