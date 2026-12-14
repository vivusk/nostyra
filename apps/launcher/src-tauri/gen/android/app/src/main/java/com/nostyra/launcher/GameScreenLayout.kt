package com.nostyra.launcher

import android.content.Context
import android.graphics.Color
import android.view.Gravity
import android.view.MotionEvent
import android.view.View
import android.view.Window
import android.widget.Button
import android.widget.FrameLayout
import android.widget.LinearLayout
import androidx.core.view.ViewCompat
import androidx.core.view.WindowCompat
import androidx.core.view.WindowInsetsCompat
import androidx.core.view.WindowInsetsControllerCompat
import kotlin.math.roundToInt

internal class GameScreenLayout(
    context: Context,
    surface: View,
    private val setTouch: (String, Int) -> Unit,
    exitGame: () -> Unit,
    loadState: () -> Unit,
    pickState: () -> Unit,
    saveState: () -> Unit,
    private val pickSpeed: () -> Unit,
    private val holdSpeed: (Boolean) -> Unit,
    private val extraShoulders: Boolean = false,
) : LinearLayout(context) {
    private val pickButton = actionButton("Pick 1", pickState)
    private val actions = LinearLayout(context).apply {
        orientation = HORIZONTAL
        layoutDirection = LAYOUT_DIRECTION_LTR
        val buttons = listOf(
            actionButton("Exit", exitGame), actionButton("Load", loadState),
            pickButton, actionButton("Save", saveState)
        )
        buttons.forEachIndexed { index, button ->
            val side = when (index) {
                0 -> Gravity.LEFT
                buttons.lastIndex -> Gravity.RIGHT
                else -> Gravity.CENTER_HORIZONTAL
            }
            addView(actionSlot(button, side), LayoutParams(0, LayoutParams.WRAP_CONTENT, 1f))
        }
    }
    private val portraitHold = holdButton()
    private val landscapeHold = holdButton()
    private val portraitSpeed = actionButton("1x", pickSpeed)
    private val landscapeSpeed = actionButton("1x", pickSpeed)
    private val portraitControls = gamepad(false, portraitHold, portraitSpeed)
    private val landscapeControls = gamepad(true, landscapeHold, landscapeSpeed).apply {
        visibility = GONE
    }
    private var lastInsets: WindowInsetsCompat? = null

    init {
        orientation = VERTICAL
        setBackgroundColor(Color.BLACK)
        ViewCompat.setOnApplyWindowInsetsListener(this) { _, insets ->
            lastInsets = insets
            applyInsets(portraitControls.visibility == VISIBLE, insets)
            insets
        }
        val stage = FrameLayout(context).apply {
            addView(surface, FrameLayout.LayoutParams(LayoutParams.MATCH_PARENT, LayoutParams.MATCH_PARENT))
            addView(
                landscapeControls,
                FrameLayout.LayoutParams(LayoutParams.MATCH_PARENT, LayoutParams.WRAP_CONTENT, Gravity.BOTTOM)
                    .apply { topMargin = dp(60) }
            )
            addView(
                actions,
                FrameLayout.LayoutParams(LayoutParams.MATCH_PARENT, LayoutParams.WRAP_CONTENT, Gravity.TOP)
            )
        }
        addView(stage, LayoutParams(LayoutParams.MATCH_PARENT, 0, 1f))
        addView(portraitControls, LayoutParams(LayoutParams.MATCH_PARENT, LayoutParams.WRAP_CONTENT))
    }

    fun showPortrait(portrait: Boolean): Boolean {
        if ((portraitControls.visibility == VISIBLE) == portrait) return false
        portraitControls.visibility = if (portrait) VISIBLE else GONE
        landscapeControls.visibility = if (portrait) GONE else VISIBLE
        actions.alpha = if (portrait) 1f else GAME_OVERLAY_OPACITY
        lastInsets?.let { applyInsets(portrait, it) }
        return true
    }

    fun showFullscreen(window: Window, fullscreen: Boolean) {
        val bars = WindowInsetsCompat.Type.systemBars()
        WindowCompat.getInsetsController(window, this).apply {
            systemBarsBehavior = WindowInsetsControllerCompat.BEHAVIOR_SHOW_TRANSIENT_BARS_BY_SWIPE
            if (fullscreen) hide(bars) else show(bars)
        }
    }

    private fun applyInsets(portrait: Boolean, insets: WindowInsetsCompat) {
        val safeTypes = WindowInsetsCompat.Type.systemBars() or WindowInsetsCompat.Type.displayCutout()
        if (portrait) {
            val safe = insets.getInsets(safeTypes)
            setPadding(safe.left, safe.top, safe.right, safe.bottom)
            actions.setPadding(0, 0, 0, 0)
        } else {
            setPadding(0, 0, 0, 0)
            val safe = insets.getInsets(safeTypes or WindowInsetsCompat.Type.mandatorySystemGestures())
            landscapeControls.setPadding(safe.left, safe.top, safe.right, safe.bottom)
            actions.setPadding(safe.left, safe.top, safe.right, 0)
        }
    }

    fun showSlot(slot: Int) {
        pickButton.text = "Pick $slot"
        pickButton.contentDescription = "Pick save state slot, selected slot $slot"
    }

    fun showSpeed(speed: PlaybackSpeed, holding: Boolean) {
        for (button in listOf(portraitSpeed, landscapeSpeed)) {
            button.text = speed.label
            button.contentDescription = "Game speed: ${speed.label}"
        }
        portraitHold.isPressed = holding && portraitControls.visibility == VISIBLE
        landscapeHold.isPressed = holding && landscapeControls.visibility == VISIBLE
    }

    private fun gamepad(overlay: Boolean, hold: Button, speed: Button) = SnesGamepad(
        context,
        overlay,
        DpadView(context) { setTouch("dpad", it) },
        ::gameButton,
        hold,
        speed,
        extraShoulders,
    )

    private fun actionSlot(button: Button, side: Int) = FrameLayout(context).apply {
        val position = FrameLayout.LayoutParams(LayoutParams.WRAP_CONTENT, dp(44), Gravity.TOP or side).apply {
            leftMargin = dp(6)
            rightMargin = dp(6)
            topMargin = dp(8)
        }
        addView(button, position)
    }

    private fun dp(value: Int) = (value * resources.displayMetrics.density).roundToInt()

    private fun actionButton(label: String, action: () -> Unit) = Button(context).apply {
        text = label
        isAllCaps = false
        isSingleLine = true
        minWidth = dp(66)
        stylePadButton(0xff333647.toInt(), 12)
        setOnClickListener { action() }
    }

    private fun holdButton() = Button(context).apply {
        text = "Hold ▶▶"
        contentDescription = "Hold for unlimited speed"
        isAllCaps = false
        isSingleLine = true
        setOnTouchListener { _, event ->
            when (event.actionMasked) {
                MotionEvent.ACTION_DOWN -> holdSpeed(true)
                MotionEvent.ACTION_UP, MotionEvent.ACTION_CANCEL -> holdSpeed(false)
            }
            true
        }
    }

    private fun gameButton(button: PadButton) = Button(context).apply {
        text = if (extraShoulders) when (button) {
            PadButton.A -> "○"
            PadButton.B -> "×"
            PadButton.X -> "△"
            PadButton.Y -> "□"
            PadButton.L -> "L1"
            PadButton.R -> "R1"
            else -> button.label
        } else button.label
        isAllCaps = false
        isSingleLine = true
        setOnTouchListener { view, event ->
            when (event.actionMasked) {
                MotionEvent.ACTION_DOWN -> {
                    view.isPressed = true
                    setTouch(button.label, 1 shl button.bit)
                }
                MotionEvent.ACTION_UP, MotionEvent.ACTION_CANCEL -> {
                    view.isPressed = false
                    setTouch(button.label, 0)
                }
            }
            true
        }
    }
}

internal enum class PadButton(val label: String, val bit: Int) {
    B("B", 0), Y("Y", 1), SELECT("Select", 2), START("Start", 3),
    A("A", 8), X("X", 9), L("L", 10), R("R", 11), L2("L2", 12), R2("R2", 13)
}
