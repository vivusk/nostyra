package com.nostyra.launcher

import android.content.Context
import android.util.Log

/** Copies bundled catalogs to ordinary files for the Rust catalog reader. */
internal object CatalogAssets {
  fun install(context: Context) {
    try {
      val version = context.packageManager.getPackageInfo(context.packageName, 0).lastUpdateTime.toString()
      CatalogInstaller.install(context.filesDir, version) { context.assets.open(it) }
    } catch (error: Exception) {
      Log.e("Nostyra", "Unable to install game catalog", error)
    }
  }
}
