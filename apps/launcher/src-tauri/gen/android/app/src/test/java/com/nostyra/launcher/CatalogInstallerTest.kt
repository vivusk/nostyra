package com.nostyra.launcher

import java.io.File
import java.io.FileNotFoundException
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertThrows
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder

class CatalogInstallerTest {
  @get:Rule val temp = TemporaryFolder()

  private fun install(version: String, missing: String? = null) {
    CatalogInstaller.install(temp.root, version) { path ->
      if (path.endsWith(missing ?: "\u0000")) throw FileNotFoundException(path)
      version.byteInputStream()
    }
  }

  @Test fun installsAndUpgradesCompleteCatalog() {
    install("1")
    val target = File(temp.root, "libretro-database")
    assertEquals("1", File(target, ".version").readText())
    CatalogInstaller.paths.forEach { assertEquals("1", File(target, it).readText()) }
    install("2")
    CatalogInstaller.paths.forEach { assertEquals("2", File(target, it).readText()) }
    assertEquals("2", File(target, ".version").readText())
  }

  @Test fun missingAssetRetainsPreviousCatalog() {
    install("1")
    assertThrows(FileNotFoundException::class.java) { install("2", "SOURCE.txt") }
    val target = File(temp.root, "libretro-database")
    assertEquals("1", File(target, ".version").readText())
    assertEquals("1", File(target, "SOURCE.txt").readText())
  }

  @Test fun recoversAfterInterruptionBetweenRenames() {
    install("1")
    val target = File(temp.root, "libretro-database")
    val previous = File(temp.root, "libretro-database-previous")
    assert(target.renameTo(previous))
    assertFalse(target.exists())
    assertThrows(FileNotFoundException::class.java) { install("2", "LICENSE") }
    assertEquals("1", File(target, ".version").readText())
    assertEquals("1", File(target, "LICENSE").readText())
  }
}
