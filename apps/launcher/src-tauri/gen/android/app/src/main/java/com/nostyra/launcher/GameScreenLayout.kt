package com.nostyra.launcher

import android.content.Context
import android.os.SystemClock
import android.view.MotionEvent
import android.view.View
import android.view.ViewGroup
import android.view.Window
import androidx.core.graphics.Insets
import androidx.core.view.ViewCompat
import androidx.core.view.WindowCompat
import androidx.core.view.WindowInsetsCompat
import androidx.core.view.WindowInsetsControllerCompat

internal class GameScreenLayout(
    context: Context,
    private val surface: View,
    private val profile: PadProfile,
    private val setTouch: (String, Int) -> Unit,
    saveState: () -> Unit,
    loadState: () -> Unit,
    menu: () -> Unit,
    private val fastForward: (MotionEvent) -> Unit,
) : ViewGroup(context) {
    private val density = resources.displayMetrics.density
    private val toolbar = GameToolbar(context, profile, saveState, loadState)
    private val menuButton = PadButtonView(context, "Menu", profile.accent, R.drawable.ic_game_menu)
        .apply { setOnClickListener { menu() } }
    private val speedButton = PadButtonView(
        context, "Fast-forward, off", profile.accent, R.drawable.ic_game_fast_forward, fastForward,
    )
    private val dpad = DpadView(context) { setTouch("D-pad", it) }
    private val padButtons = PadControl.entries.mapNotNull { control ->
        val bit = control.bit ?: return@mapNotNull null
        if (profile.kind == PadKind.SNES && (control == PadControl.L2 || control == PadControl.R2)) {
            return@mapNotNull null
        }
        control to PadButtonView(context, control.label(profile.kind), profile.accent) { event ->
            setTouch(control.label, if (event.actionMasked == MotionEvent.ACTION_DOWN) 1 shl bit else 0)
        }
    }.toMap() + mapOf(PadControl.FAST_FORWARD to speedButton, PadControl.MENU to menuButton)
    private var portrait = true
    private var placements = padLayout(profile.kind, portrait)
    private var lastInsets: WindowInsetsCompat? = null
    private val childBounds = mutableMapOf<View, Box>()

    init {
        isMotionEventSplittingEnabled = true
        setBackgroundColor(PadStyle.SCREEN)
        addView(surface)
        addView(toolbar)
        toolbar.addView(menuButton, toolbar.actionParams())
        addView(dpad)
        padButtons.values.filter { it !== menuButton }.forEach { addView(it) }
        ViewCompat.setOnApplyWindowInsetsListener(this) { _, insets ->
            if (lastInsets != insets) {
                lastInsets = insets
                requestLayout()
            }
            insets
        }
    }

    fun showPortrait(portrait: Boolean): Boolean {
        if (this.portrait == portrait) return false
        cancelTouches()
        this.portrait = portrait
        placements = padLayout(profile.kind, portrait)
        (menuButton.parent as ViewGroup).removeView(menuButton)
        toolbar.visibility = if (portrait) VISIBLE else GONE
        if (portrait) toolbar.addView(menuButton, toolbar.actionParams()) else addView(menuButton)
        requestLayout()
        return true
    }

    fun cancelTouches() {
        val now = SystemClock.uptimeMillis()
        val cancel = MotionEvent.obtain(now, now, MotionEvent.ACTION_CANCEL, 0f, 0f, 0)
        try {
            dispatchTouchEvent(cancel)
        } finally {
            cancel.recycle()
        }
    }

    fun showFullscreen(window: Window, fullscreen: Boolean) {
        val bars = WindowInsetsCompat.Type.systemBars()
        WindowCompat.getInsetsController(window, this).apply {
            systemBarsBehavior = WindowInsetsControllerCompat.BEHAVIOR_SHOW_TRANSIENT_BARS_BY_SWIPE
            if (fullscreen) hide(bars) else show(bars)
        }
    }

    fun showFastForward(on: Boolean) {
        speedButton.active = on
        speedButton.contentDescription = if (on) "Fast-forward, on" else "Fast-forward, off"
    }

    override fun onMeasure(widthSpec: Int, heightSpec: Int) {
        val width = MeasureSpec.getSize(widthSpec)
        val height = MeasureSpec.getSize(heightSpec)
        val safeTypes = WindowInsetsCompat.Type.systemBars() or WindowInsetsCompat.Type.displayCutout()
        val safe = lastInsets?.getInsets(safeTypes)?.asBox() ?: Box.ZERO
        val frame = if (portrait) portraitFrame(width, height, safe, density) else {
            val railInsets = lastInsets?.getInsets(safeTypes or WindowInsetsCompat.Type.mandatorySystemGestures())
            landscapeFrame(width, height, safe, density, railInsets?.asBox() ?: safe)
        }
        childBounds.clear()
        measureChildAt(surface, frame.game)
        frame.toolbar?.let {
            menuButton.style(PadShape.RECT, density, radius = 12f, toolbar = true)
            measureChildAt(toolbar, it)
        }
        val unit = frame.scale * density
        for (placement in placements) {
            val control = placement.control
            val view = if (control == PadControl.DPAD) dpad else padButtons.getValue(control)
            val zone = frame.zones.getValue(placement.zone)
            if (view is PadButtonView) styleControl(view, placement, unit)
            measureChildAt(view, Box(
                zone.left + placement.x * unit,
                zone.top + (placement.y - placement.hitPadY) * unit,
                zone.left + (placement.x + placement.w) * unit,
                zone.top + (placement.y + placement.h + placement.hitPadY) * unit,
            ))
        }
        setMeasuredDimension(width, height)
    }

    private fun styleControl(view: PadButtonView, placement: Placement, unit: Float) {
        val color = when (placement.control) {
            PadControl.X -> 0xff8fa8ff.toInt()
            PadControl.Y -> 0xff7fd7a8.toInt()
            PadControl.A -> 0xffff8f8f.toInt()
            PadControl.B -> 0xfff5c86b.toInt()
            PadControl.SELECT, PadControl.START -> PadStyle.SOFT_TEXT
            else -> PadStyle.TEXT
        }
        val size = when {
            placement.hitPadY > 0f -> 11f
            placement.shape == PadShape.ROUND -> if (portrait) 21f else 19f
            else -> 16f
        }
        val radius = if (placement.control in listOf(PadControl.MENU, PadControl.FAST_FORWARD)) 12f else 16f
        view.style(placement.shape, unit, placement.hitPadY * unit, size, color, radius)
    }

    private fun measureChildAt(child: View, box: Box) {
        childBounds[child] = box
        child.measure(
            MeasureSpec.makeMeasureSpec(box.right.toInt() - box.left.toInt(), MeasureSpec.EXACTLY),
            MeasureSpec.makeMeasureSpec(box.bottom.toInt() - box.top.toInt(), MeasureSpec.EXACTLY),
        )
    }

    override fun onLayout(changed: Boolean, left: Int, top: Int, right: Int, bottom: Int) {
        for ((child, box) in childBounds) {
            child.layout(box.left.toInt(), box.top.toInt(), box.right.toInt(), box.bottom.toInt())
        }
    }

    private fun Insets.asBox() = Box(left.toFloat(), top.toFloat(), right.toFloat(), bottom.toFloat())
}
