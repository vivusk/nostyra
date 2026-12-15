package com.nostyra.launcher

import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import java.io.File
import org.junit.Assert.*
import org.junit.Test
import org.junit.runner.RunWith

@RunWith(AndroidJUnit4::class)
class AchievementFixtureTest {
    @Test fun cartridgeSystemsUnlockOfflineReplayOnce() {
        val instrumentation = InstrumentationRegistry.getInstrumentation()
        val context = instrumentation.targetContext
        val temp = File(context.cacheDir, "achievements-fixture-" + System.nanoTime()).apply { mkdirs() }
        System.loadLibrary("nostyra_launcher_lib")
        try {
            for ((system, extension, core) in listOf(
                Triple("nes", "nes", "mesen"),
                Triple("snes", "sfc", "snes9x"),
                Triple("gba", "gba", "mgba"),
                Triple("genesis", "gen", "genesis_plus_gx"),
                Triple("sms", "sms", "genesis_plus_gx"),
            )) {
                val rom = File(temp, "nostyra-test.$extension")
                instrumentation.context.assets.open("nostyra-test.$extension").use { input ->
                    rom.outputStream().use { input.copyTo(it) }
                }
                val fixtures = File(temp, "fixtures-$system").apply { mkdirs() }
                for (name in listOf("achievementsets.json", "game-hash.txt")) {
                    instrumentation.context.assets.open("achievements/$system/$name").use { input ->
                        File(fixtures, name).outputStream().use { input.copyTo(it) }
                    }
                }
                val root = File(temp, "root-$system")
                val corePath = File(context.applicationInfo.nativeLibraryDir, "libnostyra_$core.so")
                val result = AchievementTestDriver.run(corePath.absolutePath, rom.absolutePath,
                    fixtures.absolutePath, root.absolutePath, system)
                assertEquals("$system: $result", "ok", result)
            }
        } finally { temp.deleteRecursively() }
    }

    @Test fun credentialsAreRemovedOnLogout() {
        val target = InstrumentationRegistry.getInstrumentation().targetContext
        val context = object : android.content.ContextWrapper(target) {
            override fun getSharedPreferences(name: String, mode: Int): android.content.SharedPreferences =
                super.getSharedPreferences("ra-instrumentation-test", mode)
        }
        try {
            RaCredentials.save(context, "FixtureUser", "fixture-token")
            assertEquals("FixtureUser" to "fixture-token", RaCredentials.load(context))
            RaCredentials.clear(context)
            assertNull(RaCredentials.load(context))
        } finally { RaCredentials.clear(context) }
    }
}
