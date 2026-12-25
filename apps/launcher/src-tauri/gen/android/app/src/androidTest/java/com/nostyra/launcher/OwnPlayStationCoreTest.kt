package com.nostyra.launcher

import android.content.Intent
import android.os.ParcelFileDescriptor
import android.os.Vibrator
import android.view.KeyEvent
import androidx.lifecycle.Lifecycle
import androidx.test.core.app.ActivityScenario
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import java.io.File
import java.util.concurrent.TimeUnit
import org.junit.After
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertThrows
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith

/** What Nostyra's PlayStation core does otherwise than PCSX ReARMed, and what both share. */
@RunWith(AndroidJUnit4::class)
class OwnPlayStationCoreTest {
    private val instrumentation = InstrumentationRegistry.getInstrumentation()
    private val context = instrumentation.targetContext
    private val root = File(context.cacheDir, "own-ps1-test-${System.nanoTime()}").apply { check(mkdirs()) }
    private val save = File(root, "save")
    private val cards = listOf("save.srm", "pcsx-card2.mcd").map { File(save, it) }

    @After fun cleanUp() { root.deleteRecursively() }

    private fun library(core: String) = File(context.applicationInfo.nativeLibraryDir, "libnostyra_$core.so")

    private fun copyGames() {
        for (name in listOf("nostyra-test-psx.cue", "nostyra-test-psx.bin", CARD_PROGRAM)) {
            instrumentation.context.assets.open(name).use { input ->
                File(root, name).outputStream().use { input.copyTo(it) }
            }
        }
    }

    private fun session(core: String, game: String, check: () -> Unit) {
        copyGames()
        try {
            assertTrue(GameSession.nativeOpen(
                library(core).path, File(root, game).path, File(root, "system").path,
                save.path, File(root, "journal").path, File(root, "states").path,
            ))
            check()
        } finally {
            GameSession.nativeClose()
        }
    }

    private fun run(buttons: Int, frames: Int) = repeat(frames) { GameSession.nativeFrame(buttons, true, false) }

    /** The program of the test saves on both cards at every press of Cross. */
    private fun saveInGame() {
        run(0, 60)
        run(CROSS, 5)
        run(0, 60)
    }

    private fun waitUntil(message: String, check: () -> Boolean) {
        val end = System.nanoTime() + TimeUnit.SECONDS.toNanos(15)
        while (!check()) {
            assertTrue(message, System.nanoTime() < end)
            Thread.sleep(50)
        }
    }

    /** Apps are not told; the state has other words since Android 16. */
    private fun vibrates(): Boolean {
        val answer = instrumentation.uiAutomation.executeShellCommand("dumpsys vibrator_manager")
        val state = ParcelFileDescriptor.AutoCloseInputStream(answer).use { it.readBytes().decodeToString() }
        return Regex("isVibrating = true|currentState = (?!IDLE)").containsMatchIn(state)
    }

    private fun savedNumbers() = cards.map { it.readBytes()[0x2000].toInt() }

    @Test fun startsWithoutABiosAndTheSticksSwitchWithoutAChord() = session("nostyra_psx", DISC) {
        fun crossIsGreen() = (1..10).any {
            GameSession.nativeFrame(CROSS, true, false)?.any { pixel -> pixel and 0xff00 != 0 } == true
        }
        run(0, 90)
        assertEquals("", GameSessionTestDriver.takeCoreMessages())
        assertFalse("4 MB for every step", GameSession.nativeRewindEnable(32))
        assertEquals(SLOT_1, GameSession.nativeState(1, false))
        for (sticks in listOf(true, false)) {
            assertTrue(GameSession.nativeAnalogPad(sticks))
            GameSession.nativeSticks(32767, -32767, 0, 0)
            assertTrue("sticks $sticks", crossIsGreen())
            assertEquals(SLOT_1, GameSession.nativeState(1, true))
            assertTrue("sticks $sticks after a state", crossIsGreen())
        }
    }

    /** Android may kill the app after the flush in `onPause`: later is too late for card 2. */
    @Test fun bothCardsAreOnDiskAfterAFlushAndPassBetweenTheCores() {
        val cores = listOf("pcsx-rearmed", "nostyra_psx")
        for ((index, core) in (cores + cores).withIndex()) {
            session(core, CARD_PROGRAM) {
                saveInGame()
                if (core == "nostyra_psx") {
                    assertTrue(GameSession.nativeFlush())
                    assertEquals("$core before the end", listOf(index + 1, index + 1), savedNumbers())
                }
                assertTrue(GameSession.nativeFlush())
            }
            assertEquals(core, listOf(index + 1, index + 1), savedNumbers())
        }
        for (card in cards) {
            for ((core, number) in listOf("nostyra_psx" to 1, "pcsx-rearmed" to 2)) {
                val copy = File(save, "${card.name}.before-import-$core")
                assertEquals(copy.name, number, copy.readBytes()[0x2000].toInt())
            }
        }
    }

    @Test fun aDamagedSecondCardIsToldOnceAndStaysAsItIs() {
        val damaged = "damaged".toByteArray()
        check(save.mkdirs())
        cards[1].writeBytes(damaged)
        session("nostyra_psx", CARD_PROGRAM) {
            val notice = GameSession.nativeStateNotice().orEmpty()
            assertTrue(notice, notice.contains("pcsx-card2.mcd cannot be read"))
            assertNull(GameSession.nativeStateNotice())
            saveInGame()
            assertTrue(GameSession.nativeFlush())
        }
        assertArrayEquals(damaged, cards[1].readBytes())
        assertEquals("card 1 is saved all the same", 1, cards[0].readBytes()[0x2000].toInt())
    }

    /** The whole game screen: a controller button, the save in the game, the home button. */
    @Test fun goingToTheBackgroundWritesBothCardsAndStopsTheMotor() {
        copyGames()
        val intent = Intent(context, GameActivity::class.java)
            .putExtra("core", library("nostyra_psx").path).putExtra("rom", File(root, CARD_PROGRAM).path)
        for (name in listOf("system", "save", "journal", "states")) {
            intent.putExtra(name, File(root, name).path)
        }
        ActivityScenario.launch<GameActivity>(intent).use { scenario ->
            fun frames(): Int { var frames = 0; scenario.onActivity { frames = it.renderedFrames }; return frames }
            fun play(more: Int) {
                val goal = frames() + more
                waitUntil("the game stands still") { frames() >= goal }
            }
            fun press(action: Int) = scenario.onActivity {
                it.dispatchKeyEvent(KeyEvent(action, KeyEvent.KEYCODE_BUTTON_A))
            }
            play(60)
            press(KeyEvent.ACTION_DOWN)
            play(30)
            if (context.getSystemService(Vibrator::class.java).hasVibrator()) {
                waitUntil("the phone does not vibrate", ::vibrates)
            }
            scenario.moveToState(Lifecycle.State.CREATED)
            assertEquals(listOf(1, 1), savedNumbers())
            waitUntil("the phone goes on vibrating") { !vibrates() }
            scenario.moveToState(Lifecycle.State.RESUMED)
            play(10)
            @Suppress("DEPRECATION") scenario.onActivity { it.onBackPressed() }
            waitUntil("the game did not end") { scenario.state == Lifecycle.State.DESTROYED }
        }
    }

    @Test fun theMotorTurnsWhileTheGameWantsIt() = session("nostyra_psx", CARD_PROGRAM) {
        for ((buttons, expected) in listOf(0 to 0, CROSS to 0xffff, 0 to 0)) {
            run(buttons, 60)
            assertEquals(expected, GameSession.nativeRumble())
        }
    }

    @Test fun aRefusedStateShowsTheReasonOfTheCore() {
        session("nostyra_psx", CARD_PROGRAM) {
            run(0, 60)
            assertEquals(SLOT_1, GameSession.nativeState(1, false))
        }
        session("nostyra_psx", DISC) {
            run(0, 60)
            val refused = assertThrows(Exception::class.java) { GameSession.nativeState(1, true) }
            assertEquals("This save state was made with another disc.", refused.message)
            run(0, 1)
        }
    }

    private companion object {
        const val DISC = "nostyra-test-psx.cue"
        const val CARD_PROGRAM = "nostyra-test-psx-cards.exe"
        const val CROSS = 1
        const val SLOT_1 = 1 shl 1
    }
}
