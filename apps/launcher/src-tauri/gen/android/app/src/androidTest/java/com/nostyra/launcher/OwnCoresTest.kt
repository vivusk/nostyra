package com.nostyra.launcher

import android.content.Context
import android.graphics.BitmapFactory
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import java.io.File
import java.nio.ByteBuffer
import java.nio.ByteOrder
import java.util.zip.CRC32
import org.json.JSONObject
import org.junit.After
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith

/** Nostyra's own cores as packaged, through the same native calls as the game screen. */
@RunWith(AndroidJUnit4::class)
class OwnCoresTest {
    private val systems = listOf(
        "sfc" to "nostyra_snes", "nes" to "nostyra_nes", "gb" to "nostyra_gb", "gbc" to "nostyra_gb",
        "gba" to "nostyra_gba", "gen" to "nostyra_sega", "sms" to "nostyra_sega",
        "gg" to "nostyra_sega", "sg" to "nostyra_sega", "a26" to "nostyra_atari",
        "a78" to "nostyra_atari", "lnx" to "nostyra_lynx", "cue" to "nostyra_psx",
        "nds" to "nostyra_nds", "z64" to "nostyra_n64",
        "gdi" to "nostyra_dreamcast", "iso" to "nostyra_psp", "dol" to "nostyra_gamecube",
        "wii" to "nostyra_gamecube", "ps2" to "nostyra_ps2",
    )
    private val instrumentation = InstrumentationRegistry.getInstrumentation()
    private val context = instrumentation.targetContext
    private val libraries = File(context.applicationInfo.nativeLibraryDir)
    private val root = File(context.cacheDir, "own-cores-test-${System.nanoTime()}")

    @After fun cleanUp() { root.deleteRecursively() }

    private fun session(directory: File, core: String, ext: String, frames: Int = 8, check: () -> Unit) {
        directory.mkdirs()
        // Two consoles share the ending of their games with others.
        val shared = mapOf("wii" to "dol", "ps2" to "iso")[ext]
        val rom = File(directory, "content.${shared ?: ext}")
        if (ext == "cue") {
            copyAsset("nostyra-test-psx.cue", rom)
            copyAsset("nostyra-test-psx.bin", File(directory, "nostyra-test-psx.bin"))
        } else if (ext == "gdi") {
            copyAsset("nostyra-test-dc.gdi", rom)
            for (track in listOf("1).bin", "2).raw", "3).bin")) {
                copyAsset("nostyra-test-dc (Track $track", File(directory, "nostyra-test-dc (Track $track"))
            }
        } else if (ext == "iso") {
            copyAsset("nostyra-test-psp.iso", rom)
        } else if (shared != null) {
            copyAsset("nostyra-test-$ext.$shared", rom)
        } else {
            copyAsset("nostyra-test.$ext", rom)
        }
        try {
            assertTrue(ext, GameSession.nativeOpen(
                File(libraries, "libnostyra_$core.so").path, rom.path, File(root, "system").path,
                File(directory, "save").path, File(directory, "journal").path, File(directory, "states").path,
            ))
            repeat(frames) { GameSession.nativeFrame(0, true, true) }
            check()
        } finally {
            GameSession.nativeClose()
        }
    }

    private fun copyAsset(name: String, to: File) {
        instrumentation.context.assets.open(name).use { input ->
            to.outputStream().use { input.copyTo(it) }
        }
    }

    @Test fun onlyTwoScreensHaveAPenAndALid() {
        for ((ext, core) in listOf("nds" to "nostyra_nds", "z64" to "nostyra_n64", "nes" to "nostyra_nes")) {
            session(File(root, "pen-$ext"), core, ext) {
                val dual = ext == "nds"
                assertEquals(ext, dual, GameSession.nativePen(100, 60))
                assertEquals(ext, dual, GameSession.nativeLid(true))
                repeat(4) { GameSession.nativeFrame(0, true, true) }
                assertEquals(ext, dual, GameSession.nativeLid(false))
            }
        }
    }

    @Test fun aWiiRemoteIsHeldInFourWays() {
        for ((ext, core) in listOf("wii" to "nostyra_gamecube", "ps2" to "nostyra_ps2", "nes" to "nostyra_nes")) {
            session(File(root, "grip-$ext"), core, ext) {
                val wii = ext == "wii"
                for (grip in WiiGrip.entries) {
                    assertEquals("$ext $grip", wii, GameSession.nativeGrip(grip.ordinal))
                    assertEquals(ext, wii, GameSession.nativePen(100, 60))
                    GameSession.nativeFrame(0, true, true)
                }
                assertFalse(ext, GameSession.nativeGrip(WiiGrip.entries.size))
                assertFalse(ext, GameSession.nativeGrip(-1))
            }
        }
    }

    @Test fun packagedBesideTheDefaultCores() {
        val packaged = libraries.list().orEmpty().toSet()
        val own = systems.map { (_, core) -> "libnostyra_$core.so" }.toSet()
        assertEquals(own, packaged.filter { it.startsWith("libnostyra_nostyra_") }.toSet())
        for (core in listOf("genesis_plus_gx", "handy", "mesen", "mgba", "pcsx-rearmed", "prosystem", "snes9x", "stella")) {
            assertTrue(core, "libnostyra_$core.so" in packaged)
        }
    }

    /** The PlayStation 2 draws on a thread of its own: only a picture that had time to be drawn is
     *  the one of its field. */
    private fun nextPicture(ext: String): IntArray? {
        if (ext == "ps2") {
            GameSession.nativeFrame(0, true, true)
            Thread.sleep(100)
        }
        return GameSession.nativeFrame(0, true, true)
    }

    /** The test program of the PlayStation 2 never touches the sound chip. */
    @Test fun everySystemRendersAndRestoresAState() {
        for ((ext, core) in systems) {
            val directory = File(root, ext)
            session(directory, core, ext, frames = 120) {
                assertTrue("$ext did not render", GameSession.nativeFrame(0, true, true)?.isNotEmpty() == true)
                assertTrue("$ext made no sound", ext == "ps2" || GameSession.nativeAudio().isNotEmpty())
                assertEquals(ext, 9, GameSession.nativeStateSlotRange())
                assertEquals(ext, 2, GameSession.nativeState(1, false))
                val next = nextPicture(ext)
                repeat(30) { GameSession.nativeFrame(0, true, true) }
                assertEquals(ext, 2, GameSession.nativeState(1, true))
                // Drawn beside the game, the picture from before the load may still come first.
                val isBack = (0 until if (ext == "ps2") 10 else 1).any { nextPicture(ext).contentEquals(next) }
                assertTrue("$ext went on from another moment", isBack)
                assertEquals(ext, ext == "sfc", GameSession.nativeRewindEnable(32))
            }
            for (name in listOf("nostyra-slot1.state", "nostyra-slot1.json")) {
                assertTrue("$ext $name", File(directory, "save/$name").isFile)
            }
            assertFalse(ext, File(directory, "save/slot1.state").exists())
            assertFalse(ext, File(directory, "states/slot1.state").exists())
        }
    }

    /** The game screen plays on a thread that ends with the game. What the Rust runtime of a
     *  core does then took the whole app down when the core was already unloaded. */
    @Test fun aThreadThatPlayedCanEnd() {
        for ((ext, core) in systems) {
            Thread { session(File(root, "thread-$ext"), core, ext) {} }.apply { start(); join() }
        }
    }

    /** The test ROM never writes its EEPROM, but a state of this core holds the contents. */
    @Test fun lynxSavesItsEepromInTheFileOfHandy() {
        val directory = File(root, "lynx")
        val eeprom = File(directory, "save/content.eeprom")
        val first = ByteArray(128) { (it * 3 + 1).toByte() }
        val second = ByteArray(128) { (200 - it).toByte() }
        fun lynx(check: () -> Unit) = session(directory, "nostyra_lynx", "lnx", check = check)
        fun restoredFrom(slot: Int) {
            eeprom.writeBytes(second)
            lynx {
                GameSession.nativeState(slot, true)
                assertTrue(GameSession.nativeFlush())
            }
            assertArrayEquals("slot $slot", first, eeprom.readBytes())
        }
        eeprom.parentFile!!.mkdirs()
        eeprom.writeBytes(first)
        lynx { GameSession.nativeState(1, false) }
        restoredFrom(1)
        // Opened again, the core has what the file says: a new state brings it back, too.
        lynx { GameSession.nativeState(2, false) }
        restoredFrom(2)
        assertFalse(File(directory, "save/save.srm").exists())
    }

    @Test fun statesOfTheDefaultCoreAreNoBetaStates() {
        val directory = File(root, "nes")
        val body = byteArrayOf(42)
        val header = JSONObject().put("core_name", "Mesen").put("core_version", "0.9.9")
            .put("created_at", 1).put("state_len", body.size)
            .put("state_crc32", CRC32().apply { update(body) }.value).toString().toByteArray()
        val size = ByteBuffer.allocate(4).order(ByteOrder.LITTLE_ENDIAN).putInt(header.size).array()
        val container = "NSTYA\u0001".toByteArray() + size + header + body
        val states = File(directory, "states").apply { check(mkdirs()) }
        File(states, "slot1.state").writeBytes(container)
        session(directory, "nostyra_nes", "nes") {
            assertNull(GameSession.nativeStateNotice())
            assertEquals(0, GameSession.nativeStateSlots())
        }
        assertEquals(listOf("slot1.state"), states.list().orEmpty().toList())
        assertArrayEquals(container, File(states, "slot1.state").readBytes())
    }

    /** One save folder, two cores: a picture belongs to the state it was taken with. */
    @Test fun picturesStayWithTheirCore() {
        val directory = File(root, "pictures")
        val save = File(directory, "save").apply { check(mkdirs()) }
        val preferences = context.getSharedPreferences("own-cores-test", Context.MODE_PRIVATE)
        fun saved(core: String): List<File> {
            var files = emptyList<File>()
            session(directory, core, "sfc") {
                val states = GameStates(preferences, "test")
                states.refresh()
                states.rememberFrame(
                    GameSession.nativeFrame(0, true, false)!!, GameSession.nativeWidth(), GameSession.nativeHeight(),
                )
                files = listOf(1, GameStates.RESUME_SLOT).map { slot ->
                    states.save(slot)
                    states.thumbnail(slot)!!
                }
                assertNull(states.thumbnail(10))
            }
            for (file in files) assertNotNull(file.name, BitmapFactory.decodeFile(file.path))
            return files
        }
        val default = saved("snes9x")
        assertEquals(listOf("slot1.png", "auto.png").map { File(save, it) }, default)
        // Recognisable contents instead of a picture that may look the same.
        default.forEach { it.writeText(it.name) }
        assertEquals(listOf("nostyra-slot1.png", "nostyra-auto.png").map { File(save, it) }, saved("nostyra_snes"))
        default.forEach { assertEquals(it.name, it.readText()) }
    }
}
