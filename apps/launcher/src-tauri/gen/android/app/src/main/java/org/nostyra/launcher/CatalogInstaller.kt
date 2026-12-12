package org.nostyra.launcher

import java.io.File
import java.io.InputStream

/** Installs a complete catalog while retaining the previous copy on failure. */
internal object CatalogInstaller {
  private val names = listOf(
    "Nintendo - Nintendo Entertainment System.dat",
    "Nintendo - Super Nintendo Entertainment System.dat",
    "Nintendo - Game Boy Advance.dat",
  )
  internal val paths = names + listOf("LICENSE", "SOURCE.txt") +
    listOf("developer", "genre", "maxusers", "publisher", "releaseyear").flatMap { dir ->
      names.map { "metadat/$dir/$it" }
    }

  fun install(root: File, version: String, open: (String) -> InputStream) {
    val target = File(root, "libretro-database")
    val previous = File(root, "libretro-database-previous")
    if (!target.exists() && previous.exists()) check(previous.renameTo(target))
    if (File(target, ".version").takeIf { it.isFile }?.readText() == version) return
    val staging = File(root, "libretro-database-staging")
    staging.deleteRecursively()
    check(staging.mkdirs())
    for (path in paths) {
      open("libretro-database/$path").use { input ->
        val destination = File(staging, path)
        destination.parentFile?.mkdirs()
        destination.outputStream().use { output -> input.copyTo(output) }
      }
    }
    File(staging, ".version").writeText(version)
    previous.deleteRecursively()
    if (target.exists()) check(target.renameTo(previous))
    if (!staging.renameTo(target)) {
      if (previous.exists()) previous.renameTo(target)
      error("Cannot install catalog")
    }
    previous.deleteRecursively()
  }
}
