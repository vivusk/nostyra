package com.nostyra.launcher

import android.content.Context
import android.graphics.RectF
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

/** How the game screen is arranged. [below]: the controls are under the picture. */
private data class Arrangement(val portrait: Boolean, val below: Boolean, val view: ScreenView)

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
    private val chosenView: (Boolean) -> ScreenView = { ScreenView.EQUAL },
    /** The controls have moved, and every finger was let go. */
    private val onRearranged: () -> Unit = {},
    nextView: () -> Unit = {},
    pen: () -> GamePen = { GamePen() },
) : ViewGroup(context) {
    private val density = resources.displayMetrics.density
    /** Only the PS1 has a switch for its sticks. */
    private val sticksSwitch = profile.kind == PadKind.PS1
    /** The rails have every control of a pad. */
    private val controls = padLayout(profile.kind, portrait = false).map { it.control }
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
    private val sizeButton = PadButtonView(
        context, PadControl.SCREEN_SIZE.label, profile.accent, R.drawable.ic_game_screens,
    ).apply { setOnClickListener { nextView() } }
    private val dpad = DpadView(context, split = profile.kind.looksLikePlayStation) { setTouch("D-pad", it) }
    private val padButtons = PadControl.entries.mapNotNull { control ->
        val bit = control.bit ?: return@mapNotNull null
        if (control !in controls) return@mapNotNull null
        val icon = control.icon(profile.kind)
        control to PadButtonView(context, control.label(profile.kind), profile.accent, icon) { event ->
            setTouch(control.label, if (event.actionMasked == MotionEvent.ACTION_DOWN) 1 shl bit else 0)
        }.apply { contentDescription = control.spokenLabel(profile.kind) }
    }.toMap() + mapOf(
        PadControl.FAST_FORWARD to speedButton, PadControl.MENU to menuButton,
        PadControl.SAVE_STATE to saveButton, PadControl.LOAD_STATE to loadButton,
        PadControl.SCREEN_SIZE to sizeButton,
    )
    /** In the toolbar if there is one, else in the rails. */
    private val barButtons = if (profile.kind == PadKind.DS) {
        listOf(sizeButton, padButtons.getValue(PadControl.MIC), menuButton)
    } else listOf(menuButton)
    /** Over the lower screen of a Nintendo DS, or over the picture that a Wii Remote points at. */
    private val penView = when {
        profile.kind == PadKind.DS -> PenView(context, "Touch screen", PEN_WIDTH, PEN_HEIGHT, pen)
        profile.grip?.points == true -> PenView(context, "Pointer", POINTER_STEPS, POINTER_STEPS, pen)
        else -> null
    }
    private val sticks = listOf(PadControl.STICK_L, PadControl.STICK_R).filter { it in controls }.associateWith { stick ->
        val label = stick.stickLabel(profile.kind)
        val click = stick.clickBit(profile.kind)?.let { bit ->
            { down: Boolean -> setTouch(stick.label, if (down) 1 shl bit else 0) }
        }
        AnalogStickView(
            context, label, { x, y -> setStick(stick == PadControl.STICK_R, x, y) }, click,
            labelColor = if (label == "C") YELLOW else PadStyle.ARROW,
        ).apply { isEnabled = !sticksSwitch }
    }
    private var arrangement = Arrangement(portrait = true, below = true, ScreenView.EQUAL)
    val portrait get() = arrangement.portrait
    private var placements = padLayout(profile.kind, portrait = true)
    /** Where the two screens of a picture go in [surface], in its pixels; empty: one screen. */
    @Volatile var screens: List<RectF> = emptyList()
        private set
    private var lastInsets: WindowInsetsCompat? = null
    private val childBounds = mutableMapOf<View, Box>()

    init {
        isMotionEventSplittingEnabled = true
        setBackgroundColor(PadStyle.SCREEN)
        addView(surface)
        penView?.let { addView(it) }
        addView(toolbar)
        barButtons.forEach { it.toToolbar() }
        addView(dpad)
        sticks.values.forEach { addView(it) }
        padButtons.values.filter { it !in barButtons && it !== sizeButton }.forEach { addView(it) }
        showRailStateButtons()
        ViewCompat.setOnApplyWindowInsetsListener(this) { _, insets ->
            if (lastInsets != insets) {
                lastInsets = insets
                requestLayout()
            }
            insets
        }
    }

    fun rearrange() {
        if (width > 0 && height > 0) arrangeFor(width, height)
    }

    /** By the real size: before Android 15 a Configuration leaves out the system bars. */
    private fun arrangeFor(width: Int, height: Int) {
        val portrait = width <= height
        val below = controlsBelow(profile.kind, width, height)
        val next = Arrangement(portrait, below, chosenView(portrait))
        if (arrangement == next) return
        cancelTouches()
        if (arrangement.below != below) {
            dpad.showLandscape(!below)
            sticks.values.forEach { it.showLandscape(!below) }
            toolbar.visibility = if (below) VISIBLE else GONE
            for (button in barButtons) {
                (button.parent as ViewGroup).removeView(button)
                if (below) button.toToolbar() else addView(button)
            }
        }
        arrangement = next
        placements = padLayout(profile.kind, below, next.view)
        showRailStateButtons()
        requestLayout()
        onRearranged()
    }

    private fun PadButtonView.toToolbar() {
        style(PadShape.RECT, density, radius = 12f, toolbar = true)
        toolbar.addAction(this, first = this !== menuButton)
    }

    private fun showRailStateButtons() {
        val visibility = if (arrangement.below) GONE else VISIBLE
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
        if (sticksSwitch) sticks.values.forEach { it.isEnabled = on }
    }

    fun showRewind(available: Boolean, held: Boolean) = toolbar.showRewind(available, held)

    fun showFastForward(on: Boolean) {
        speedButton.active = on
        speedButton.contentDescription = if (on) "Fast-forward, on" else "Fast-forward, off"
    }

    override fun onMeasure(widthSpec: Int, heightSpec: Int) {
        val width = MeasureSpec.getSize(widthSpec)
        val height = MeasureSpec.getSize(heightSpec)
        arrangeFor(width, height)
        val safeTypes = WindowInsetsCompat.Type.systemBars() or WindowInsetsCompat.Type.displayCutout()
        val safe = lastInsets?.getInsets(safeTypes)?.asBox() ?: Box.ZERO
        val dual = profile.kind == PadKind.DS
        val view = arrangement.view
        val frame = if (arrangement.below) {
            if (dual) dualFrameAbovePad(width, height, safe, density, view, beside = !arrangement.portrait)
            else portraitFrame(width, height, safe, density, fitPad = profile.kind.fitsLowWindows)
        } else {
            // A landscape cutout is a small hole at the side edge, where no control sits, so
            // only the system bars count: the game stays centered on the screen.
            val bars = lastInsets?.getInsets(WindowInsetsCompat.Type.systemBars())?.asBox() ?: Box.ZERO
            val gestures = lastInsets?.getInsets(WindowInsetsCompat.Type.mandatorySystemGestures())?.asBox()
            if (dual) dualRailFrame(width, height, bars, density, view, gestures ?: bars)
            else landscapeFrame(width, height, bars, density, gestures ?: bars)
        }
        childBounds.clear()
        measureChildAt(surface, frame.game)
        screens = frame.screens.map { it.inside(frame.game) }
        penView?.let { view ->
            measureChildAt(view, frame.screens.lastOrNull() ?: pictureBox(frame.game, profile.displayAspect ?: GAME_ASPECT))
        }
        frame.toolbar?.let { measureChildAt(toolbar, it) }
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
        val color = placement.control.color(profile.kind)
        val shoulder = when (placement.control) {
            PadControl.L, PadControl.R, PadControl.L2, PadControl.R2 -> true
            else -> false
        }
        val portrait = arrangement.below
        val isWord = placement.control.label(profile.kind).length > 1
        val playStation = profile.kind.looksLikePlayStation
        val size = when {
            placement.hitPadY > 0f && isWord -> 11f
            placement.shape == PadShape.ROUND && profile.kind != PadKind.SNES && !playStation -> placement.w / if (isWord) 4 else 3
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
        view.style(placement.shape, unit, placement.hitPadY * unit, size, color, radius,
            iconColor = if (placement.control in C_BUTTONS) color else PadStyle.ICON)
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

    /** In whole pixels, as the views are laid out. */
    private fun Box.inside(area: Box): RectF {
        val x = area.left.toInt()
        val y = area.top.toInt()
        return RectF((left.toInt() - x).toFloat(), (top.toInt() - y).toFloat(),
            (right.toInt() - x).toFloat(), (bottom.toInt() - y).toFloat())
    }

    private fun Insets.asBox() = Box(left.toFloat(), top.toFloat(), right.toFloat(), bottom.toFloat())
}

private val RAIL_ACTIONS = setOf(
    PadControl.MENU, PadControl.FAST_FORWARD, PadControl.SAVE_STATE, PadControl.LOAD_STATE,
    PadControl.SCREEN_SIZE, PadControl.MIC,
)
