package com.nostyra.launcher

import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import java.nio.file.Files

class RomTreeCleanupTest {
    @Test
    fun cleanupDeletesOnlyStagedFiles() {
        val cache = Files.createTempDirectory("nostyra-staging-test").toFile()
        try {
            val staging = cache.resolve("rom-staging").apply { mkdir() }
            val stale = staging.resolve("rom-stale.tmp").apply { writeText("ROM") }
            val unrelated = cache.resolve("other.tmp").apply { writeText("keep") }
            RomTreePlugin.clearStaging(cache)
            assertFalse(stale.exists())
            assertTrue(unrelated.exists())
        } finally {
            cache.deleteRecursively()
        }
    }
}
