package org.nostyra.launcher

import android.os.Bundle
import androidx.activity.enableEdgeToEdge

class MainActivity : TauriActivity() {
  override fun onWindowFocusChanged(hasFocus: Boolean) {
    super.onWindowFocusChanged(hasFocus)
    if (hasFocus) GameActivity.restoreDetachedSession(this)
  }

  override fun onCreate(savedInstanceState: Bundle?) {
    CatalogAssets.install(this)
    enableEdgeToEdge()
    super.onCreate(savedInstanceState)
  }
}
