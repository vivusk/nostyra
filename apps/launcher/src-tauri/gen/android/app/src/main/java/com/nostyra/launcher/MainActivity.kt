package com.nostyra.launcher

import android.os.Bundle
import android.graphics.Color
import android.view.View
import androidx.activity.SystemBarStyle
import androidx.activity.enableEdgeToEdge
import androidx.core.view.ViewCompat
import androidx.core.view.WindowInsetsCompat

class MainActivity : TauriActivity() {
  override fun onWindowFocusChanged(hasFocus: Boolean) {
    super.onWindowFocusChanged(hasFocus)
    if (hasFocus) GameActivity.restoreDetachedSession(this)
  }

  override fun onCreate(savedInstanceState: Bundle?) {
    CatalogAssets.install(this)
    // Phones and tablets: dark bars over the launcher's own background, content inset
    // below the status bar and above the navigation bar.
    val darkBars = SystemBarStyle.dark(Color.TRANSPARENT)
    enableEdgeToEdge(statusBarStyle = darkBars, navigationBarStyle = darkBars)
    super.onCreate(savedInstanceState)
    insetLauncherContent()
  }

  private fun insetLauncherContent() {
    val content = findViewById<View>(android.R.id.content)
    content.setBackgroundColor(0xff0f0f12.toInt())
    ViewCompat.setOnApplyWindowInsetsListener(content) { view, insets ->
      val safe = insets.getInsets(
        WindowInsetsCompat.Type.systemBars() or WindowInsetsCompat.Type.displayCutout()
      )
      view.setPadding(safe.left, safe.top, safe.right, safe.bottom)
      insets
    }
    ViewCompat.requestApplyInsets(content)
  }
}
