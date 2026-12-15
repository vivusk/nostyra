package com.nostyra.launcher

import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import java.io.File
import java.nio.ByteBuffer
import java.nio.ByteOrder
import java.util.zip.CRC32
import org.json.JSONObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith

@RunWith(AndroidJUnit4::class)
class SharedSnesStateTest {
    private val instrumentation = InstrumentationRegistry.getInstrumentation()
    private val context = instrumentation.targetContext
    private val root = File(context.cacheDir, "shared-test-${System.nanoTime()}")
    private val save = File(root, "save")
    private val states = File(root, "states")

    private fun session(core: String, ext: String, frames: Int = 8, check: () -> Unit) {
        root.mkdirs()
        val rom = File(root, "content.$ext")
        instrumentation.context.assets.open("nostyra-test.$ext").use { input ->
            rom.outputStream().use { input.copyTo(it) }
        }
        val library = File(context.applicationInfo.nativeLibraryDir, "libnostyra_$core.so")
        try {
            assertTrue(GameSession.nativeOpen(
                library.path, rom.path, File(root, "system").path,
                save.path, File(root, "journal").path, states.path,
            ))
            repeat(frames) { GameSession.nativeFrame(0, true, false) }
            check()
        } finally {
            GameSession.nativeClose()
        }
    }

    private fun rejected(reason: String) {
        val error = runCatching { GameSession.nativeState(0, true) }.exceptionOrNull()
        assertTrue(error.toString(), error is IllegalStateException && error.message.orEmpty().contains(reason))
        assertTrue(GameSession.nativeFrame(0, true, false)?.isNotEmpty() == true)
    }

    @Test fun sharedSlotsAndRecovery() {
        try {
            session("snes9x", "sfc") {
                assertEquals(9, GameSession.nativeStateSlotRange())
                assertEquals(1, GameSession.nativeState(0, false))
                assertEquals(0x201, GameSession.nativeState(9, false))
                val json = File(save, "slot0.json")
                val state = File(save, "slot0.state")
                val header = JSONObject(json.readText())
                assertEquals("Snes9x", header.getString("core_name"))
                assertEquals(state.length(), header.getLong("state_len"))
                assertEquals(0x201, GameSession.nativeState(0, true))
                json.writeText(header.put("core_version", "older").toString())
                assertEquals(0x201, GameSession.nativeState(0, true))
                json.writeText(header.put("core_name", "bsnes").toString())
                rejected("bsnes")
                val junk = byteArrayOf(1, 2, 3)
                state.writeBytes(junk)
                json.writeText(header.put("core_name", "Snes9x").put("state_len", junk.size)
                    .put("state_crc32", CRC32().apply { update(junk) }.value).toString())
                rejected("could not load")
            }
        } finally {
            root.deleteRecursively()
        }
    }

    @Test fun legacyNoticeOnce() {
        try {
            states.mkdirs()
            val body = byteArrayOf(42)
            val header = JSONObject().put("core_name", "Beetle Supafaust").put("core_version", "old")
                .put("created_at", 1).put("state_len", body.size)
                .put("state_crc32", CRC32().apply { update(body) }.value).toString().toByteArray()
            val size = ByteBuffer.allocate(4).order(ByteOrder.LITTLE_ENDIAN).putInt(header.size).array()
            val old = File(states, "slot1.state")
            old.writeBytes("NSTYA\u0001".toByteArray() + size + header + body)
            session("snes9x", "sfc") {
                assertTrue(GameSession.nativeStateNotice().orEmpty().contains("Beetle Supafaust"))
                assertNull(GameSession.nativeStateNotice())
                assertEquals(0, GameSession.nativeStateSlots())
            }
            session("snes9x", "sfc") { assertNull(GameSession.nativeStateNotice()) }
            assertTrue(old.isFile)
        } finally {
            root.deleteRecursively()
        }
    }

    @Test fun nesKeepsPrivateSlots() {
        try {
            session("mesen", "nes") {
                assertEquals(0x0105, GameSession.nativeStateSlotRange())
                assertEquals(1, GameSession.nativeState(1, false))
                assertTrue(File(states, "slot1.state").isFile)
                assertEquals(1, GameSession.nativeState(1, true))
            }
        } finally {
            root.deleteRecursively()
        }
    }

    @Test fun loadsDesktopAndAndroidFixtures() {
        for (source in listOf("desktop", "android")) {
            try {
                save.mkdirs()
                for (file in listOf("slot1.state", "slot1.json")) {
                    instrumentation.context.assets.open("states/snes9x/$source/$file").use { input ->
                        File(save, file).outputStream().use { input.copyTo(it) }
                    }
                }
                session("snes9x", "sfc", 60) {
                    val ram = File(save, "save.srm")
                    GameSession.nativeFlush()
                    // Snes9x initializes fresh SRAM to 0x60 before the ROM increments it.
                    assertEquals(0x61, ram.readBytes()[0].toInt())
                    assertEquals(2, GameSession.nativeState(1, true))
                    GameSession.nativeFlush()
                    assertEquals(0x41, ram.readBytes()[0].toInt())
                    repeat(30) { assertTrue(GameSession.nativeFrame(0, true, false)?.isNotEmpty() == true) }
                }
            } finally {
                root.deleteRecursively()
            }
        }
    }

    @Test fun writesAndroidFixture() {
        org.junit.Assume.assumeTrue(InstrumentationRegistry.getArguments().getString("writeFixture") == "true")
        try {
            save.mkdirs()
            File(save, "save.srm").writeBytes(ByteArray(2048).apply { this[0] = 0x40 })
            session("snes9x", "sfc", 60) {
                assertEquals(2, GameSession.nativeState(1, false))
                val dest = File(context.filesDir, "state-fixture").apply { mkdirs() }
                for (file in listOf("slot1.state", "slot1.json")) {
                    File(save, file).copyTo(File(dest, file), overwrite = true)
                }
            }
        } finally {
            root.deleteRecursively()
        }
    }
}
