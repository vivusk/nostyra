package com.nostyra.launcher

import android.annotation.SuppressLint
import android.app.Activity
import android.content.Context
import android.content.res.Configuration
import android.graphics.Canvas
import android.graphics.Paint
import android.os.Build
import android.os.Bundle
import android.view.View
import android.view.WindowManager.LayoutParams
import android.widget.FrameLayout
import androidx.core.view.WindowCompat

/** The touch controls of a system, opened from the settings: no game runs. */
class PadEditorActivity : Activity() {
    private lateinit var screen: GameScreenLayout

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        WindowCompat.setDecorFitsSystemWindows(window, false)
        window.attributes = window.attributes.apply {
            layoutInDisplayCutoutMode = if (Build.VERSION.SDK_INT >= 30) {
                LayoutParams.LAYOUT_IN_DISPLAY_CUTOUT_MODE_ALWAYS
            } else {
                LayoutParams.LAYOUT_IN_DISPLAY_CUTOUT_MODE_SHORT_EDGES
            }
        }
        val profile = padProfile(intent.getStringExtra("core"), intent.getStringExtra("systemLabel"))
        val picture = EmptyPicture(this, profile.usualAspect)
        screen = GameScreenLayout(
            context = this,
            surface = picture,
            profile = profile,
            setTouch = { _, _ -> },
            saveState = {},
            loadState = {},
            menu = {},
            fastForward = {},
            editsStore = PadEditsStore(getSharedPreferences(PAD_EDITS, Context.MODE_PRIVATE)),
        )
        screen.showAnalog(true)
        screen.showRewind(intent.getBooleanExtra("rewind", false), false)
        screen.editing = true
        setContentView(FrameLayout(this).apply {
            addView(screen)
            addView(PadEditor(context, screen, { profile.usualAspect }, ::finish))
        })
        showFullscreen(resources.configuration)
    }

    override fun onConfigurationChanged(newConfig: Configuration) {
        super.onConfigurationChanged(newConfig)
        showFullscreen(newConfig)
    }

    private fun showFullscreen(config: Configuration) =
        screen.showFullscreen(window, config.orientation == Configuration.ORIENTATION_LANDSCAPE)
}

/** Where a game would show its picture. */
@SuppressLint("ViewConstructor")
private class EmptyPicture(context: Context, private val aspect: Float) : View(context) {
    private val paint = Paint().apply { color = PadStyle.CONTROL }

    override fun onDraw(canvas: Canvas) {
        val box = pictureBox(Box(0f, 0f, width.toFloat(), height.toFloat()), aspect)
        canvas.drawRect(box.left, box.top, box.right, box.bottom, paint)
    }
}
