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
    setStick: (Boolean, Int, Int) -> Unit = { _, _, _ -> },
    toggleAnalog: () -> Unit = {},
    onRewind: (Boolean) -> Unit = {},
) : ViewGroup(context) {
    private val density = resources.displayMetrics.density
    private val playStation = profile.kind == PadKind.PS1
    private val toolbar = GameToolbar(context, profile, saveState, loadState, toggleAnalog, onRewind)
    private val menuButton = PadButtonView(context, "Menu", profile.accent, R.drawable.ic_game_menu)
        .apply { setOnClickListener { menu() } }
    private val speedButton = PadButtonView(
        context, "Fast-forward, off", profile.accent, R.drawable.ic_game_fast_forward, fastForward,
    )
    // Landscape has no toolbar, so quick save and load sit in the rails instead.
    private val saveButton = PadButtonView(context, "Quick save", profile.accent, R.drawable.ic_game_save)
        .apply { setOnClickListener { saveState() } }
    private val loadButton = PadButtonView(context, "Quick load", profile.accent, R.drawable.ic_game_load)
        .apply { setOnClickListener { loadState() } }
    private val dpad = DpadView(context, split = playStation) { setTouch("D-pad", it) }
    private val padButtons = PadControl.entries.mapNotNull { control ->
        val bit = control.bit ?: return@mapNotNull null
        if (profile.kind == PadKind.SNES && (control == PadControl.L2 || control == PadControl.R2)) {
            return@mapNotNull null
        }
        val icon = if (playStation) when (control) {
            PadControl.X -> R.drawable.ic_ps_triangle
            PadControl.Y -> R.drawable.ic_ps_square
            PadControl.A -> R.drawable.ic_ps_circle
            PadControl.B -> R.drawable.ic_ps_cross
            else -> null
        } else null
        control to PadButtonView(context, control.label(profile.kind), profile.accent, icon) { event ->
            setTouch(control.label, if (event.actionMasked == MotionEvent.ACTION_DOWN) 1 shl bit else 0)
        }
    }.toMap() + mapOf(
        PadControl.FAST_FORWARD to speedButton, PadControl.MENU to menuButton,
        PadControl.SAVE_STATE to saveButton, PadControl.LOAD_STATE to loadButton,
    )
    private val sticks = if (playStation) mapOf(
        PadControl.STICK_L to AnalogStickView(context, "L3",
            { x, y -> setStick(false, x, y) }, { down -> setTouch("L3", if (down) 1 shl 14 else 0) }),
        PadControl.STICK_R to AnalogStickView(context, "R3",
            { x, y -> setStick(true, x, y) }, { down -> setTouch("R3", if (down) 1 shl 15 else 0) }),
    ) else emptyMap()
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
        sticks.values.forEach { addView(it) }
        padButtons.values.filter { it !== menuButton }.forEach { addView(it) }
        showRailStateButtons()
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
        dpad.showLandscape(!portrait)
        sticks.values.forEach { it.showLandscape(!portrait) }
        placements = padLayout(profile.kind, portrait)
        (menuButton.parent as ViewGroup).removeView(menuButton)
        toolbar.visibility = if (portrait) VISIBLE else GONE
        if (portrait) toolbar.addView(menuButton, toolbar.actionParams()) else addView(menuButton)
        showRailStateButtons()
        requestLayout()
        return true
    }

    private fun showRailStateButtons() {
        val visibility = if (portrait) GONE else VISIBLE
        saveButton.visibility = visibility
        loadButton.visibility = visibility
    }

    fun cancelTouches() {
        val now = SystemClock.uptimeMillis()
        val cancel = MotionEvent.obtain(now, now, MotionEvent.ACTION_CANCEL, 0f, 0f, 0)
        try {
            dispatchTouchEvent(cancel)
            sticks.values.forEach { it.reset() }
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

    fun showAnalog(on: Boolean) {
        toolbar.showAnalog(on)
        sticks.values.forEach { it.isEnabled = on }
    }

    fun showRewind(available: Boolean, held: Boolean) = toolbar.showRewind(available, held)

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
            // A landscape cutout is a small hole at the side edge, where no control sits, so
            // only the system bars count: the game stays centered on the screen.
            val bars = lastInsets?.getInsets(WindowInsetsCompat.Type.systemBars())?.asBox() ?: Box.ZERO
            val gestures = lastInsets?.getInsets(WindowInsetsCompat.Type.mandatorySystemGestures())?.asBox()
            landscapeFrame(width, height, bars, density, gestures ?: bars)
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
            val view = when (control) {
                PadControl.DPAD -> dpad
                PadControl.STICK_L, PadControl.STICK_R -> sticks.getValue(control)
                else -> padButtons.getValue(control)
            }
            if (view is PadButtonView) styleControl(view, placement, unit)
            measureChildAt(view, frame.placementBox(placement, density))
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
        val shoulder = when (placement.control) {
            PadControl.L, PadControl.R, PadControl.L2, PadControl.R2 -> true
            else -> false
        }
        val size = when {
            placement.hitPadY > 0f -> 11f
            placement.shape == PadShape.ROUND && playStation -> if (portrait) 24f else 20f
            placement.shape == PadShape.ROUND -> if (portrait) 21f else 19f
            shoulder && playStation -> if (portrait) 15f else 14f
            else -> 16f
        }
        val radius = when {
            placement.control in RAIL_ACTIONS -> 12f
            shoulder && playStation && !portrait -> 14f
            else -> 16f
        }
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

private val RAIL_ACTIONS = setOf(
    PadControl.MENU, PadControl.FAST_FORWARD, PadControl.SAVE_STATE, PadControl.LOAD_STATE,
)
