package com.nostyra.launcher

import android.annotation.SuppressLint
import android.content.Context
import android.graphics.Canvas
import android.graphics.DashPathEffect
import android.graphics.Paint
import android.view.Gravity
import android.view.MotionEvent
import android.view.View
import android.view.ViewConfiguration
import android.widget.FrameLayout
import android.widget.LinearLayout
import android.widget.TextView
import kotlin.math.hypot
import kotlin.math.roundToInt

private const val SCALE_STEP = .05f

/**
 * Lies over the game screen while nothing plays. A finger moves the button or the picture that it
 * touches, and a card says what else can be done with it. Every change is kept at once.
 */
@SuppressLint("ViewConstructor")
internal class PadEditor(
    context: Context,
    private val screen: GameScreenLayout,
    /** Shape of the game's picture, width by height. */
    private val pictureAspect: () -> Float,
    private val close: () -> Unit,
) : FrameLayout(context) {
    /** [control] is null for the picture. */
    private data class Selection(val control: PadControl?)

    private val views = MenuViews(context)
    private val density = resources.displayMetrics.density
    private val touchSlop = ViewConfiguration.get(context).scaledTouchSlop
    private val outline = Paint(Paint.ANTI_ALIAS_FLAG).apply { style = Paint.Style.STROKE }
    private val guidePaint = Paint(Paint.ANTI_ALIAS_FLAG).apply {
        color = MenuStyle.NOSTYRA
        strokeWidth = 1.5f * density
    }
    private val dashes = DashPathEffect(floatArrayOf(6 * density, 5 * density), 0f)
    private val hiddenIcon = checkNotNull(context.getDrawable(R.drawable.ic_game_eye_off)).mutate()
    private val card = LinearLayout(context).apply {
        orientation = LinearLayout.VERTICAL
        background = views.rounded(MenuStyle.CARD, dp(Phi.LG), PadStyle.BORDER, strokeWidth = 1)
        setPadding(dp(Phi.MD), dp(Phi.SM), dp(Phi.SM), dp(Phi.SM))
        elevation = dp(12).toFloat()
    }
    private var selected: Selection? = null
    private var key = screen.editsKey
    /** What Reset has put away, until the next change. */
    private var beforeReset: PadEdits? = null
    /** Where the player has dragged the card; null: over the picture. */
    private var cardAt: Pair<Float, Float>? = null

    private var pointer = -1
    private var downX = 0f
    private var downY = 0f
    private var start = Box.ZERO
    private var dragging = false
    /** Selected before the finger came down. */
    private var selectedBefore: Selection? = null
    /** While a finger drags: with what the control or the picture is in line. */
    private var guides: List<SnapGuide> = emptyList()

    init {
        setWillNotDraw(false)
        isClickable = true
        addView(card, LayoutParams(dp(276), LayoutParams.WRAP_CONTENT, Gravity.TOP or Gravity.LEFT))
        dragCard()
        screen.addOnLayoutChangeListener { _, _, _, _, _, _, _, _, _ -> screenArranged() }
        showCard()
    }

    private fun dp(value: Int) = views.dp(value)

    /** Turned or resized, the device has other changes to show. */
    private fun screenArranged() {
        if (key != screen.editsKey) {
            key = screen.editsKey
            beforeReset = null
            cardAt = null
            pointer = -1
            guides = emptyList()
            select(null)
        }
        placeCard()
        invalidate()
    }

    private fun select(selection: Selection?) {
        selected = selection
        showCard()
        invalidate()
    }

    private fun change(edits: PadEdits, undo: PadEdits? = null) {
        beforeReset = undo
        screen.edits = edits
        screen.saveEdits()
        showCard()
    }

    private fun boxOf(selection: Selection): Box? =
        if (selection.control == null) pictureOutline() else screen.boxes[selection.control]

    /** Without the black bars. Two screens have none. */
    private fun pictureOutline() =
        if (screen.screens.isEmpty()) pictureBox(screen.pictureArea, pictureAspect()) else screen.pictureArea

    // The card

    private fun showCard() {
        card.removeAllViews()
        card.addView(LinearLayout(context).apply {
            gravity = Gravity.CENTER_VERTICAL
            val title = when (val selection = selected) {
                null -> "Edit controls"
                else -> selection.control?.let(screen::nameOf) ?: "Picture"
            }
            addView(views.text(title, 14f, PadStyle.TEXT, bold = true), LinearLayout.LayoutParams(0, LayoutParams.WRAP_CONTENT, 1f))
            val undo = beforeReset
            when {
                undo != null -> addView(textButton("Undo", MenuStyle.NOSTYRA) { change(undo) })
                screen.edits != PadEdits() -> addView(textButton("Reset", PadStyle.SOFT_TEXT) {
                    selected = null
                    change(PadEdits(), undo = screen.edits)
                })
            }
            addView(textButton("Done", MenuStyle.NOSTYRA, close))
        }, views.fullWidth(dp(44)))
        val selection = selected
        when {
            selection == null -> card.addView(hint("Drag a button or the picture to move it. Tap it for more."))
            selection.control == null -> card.addView(pictureRow(), views.fullWidth(dp(44)))
            selection.control == PadControl.MENU -> card.addView(hint("Menu can be moved, but not hidden."))
            else -> card.addView(eyeRow(selection.control), views.fullWidth(dp(44)))
        }
    }

    private fun hint(text: String) = views.text(text, 12f, PadStyle.SOFT_TEXT).apply {
        isSingleLine = false
        setPadding(0, 0, dp(Phi.XS), dp(Phi.SM))
    }

    private fun eyeRow(control: PadControl) = LinearLayout(context).apply {
        val hidden = control in screen.edits.hidden
        gravity = Gravity.CENTER_VERTICAL
        addView(views.text(if (hidden) "Hidden while you play" else "Shown while you play", 12f, PadStyle.SOFT_TEXT),
            LinearLayout.LayoutParams(0, LayoutParams.WRAP_CONTENT, 1f))
        addView(iconButton(
            if (hidden) R.drawable.ic_game_eye_off else R.drawable.ic_game_eye,
            if (hidden) "Show ${screen.nameOf(control)}" else "Hide ${screen.nameOf(control)}",
        ) { toggle(control) })
    }

    /** Its place may have been taken while it was hidden. */
    private fun toggle(control: PadControl) {
        val edits = screen.edits.toggle(control)
        val box = screen.boxes[control]
        val from = screen.defaultBoxes[control]
        val free = if (control in edits.hidden) null else
            screen.solid(control)?.freeBeside(screen.solidsBeside(control), screen.window, density)
        change(if (free == null || from == null || free == box) edits else edits.move(control, from.shiftTo(free, screen.window)))
    }

    private fun pictureRow() = LinearLayout(context).apply {
        val scale = screen.edits.pictureScale
        gravity = Gravity.CENTER_VERTICAL
        addView(views.text("Size", 12f, PadStyle.SOFT_TEXT), LinearLayout.LayoutParams(0, LayoutParams.WRAP_CONTENT, 1f))
        addView(stepButton("−", "Smaller", scale - SCALE_STEP))
        addView(views.text("${(scale * 100).roundToInt()}%", 13f, PadStyle.TEXT, bold = true).apply { gravity = Gravity.CENTER },
            LinearLayout.LayoutParams(dp(52), LayoutParams.WRAP_CONTENT))
        addView(stepButton("+", "Larger", scale + SCALE_STEP))
    }

    private fun stepButton(sign: String, name: String, scale: Float) = textButton(sign, MenuStyle.NOSTYRA, 20f) {
        change(screen.edits.copy(pictureScale = scale))
    }.apply {
        contentDescription = "$name picture"
        // At the edges of the window it would only seem to grow.
        isEnabled = scale >= MIN_PICTURE_SCALE - .001f && scale <= MAX_PICTURE_SCALE &&
            (scale < screen.edits.pictureScale || screen.pictureGrows(scale, pictureAspect()))
        alpha = if (isEnabled) 1f else MenuStyle.DISABLED_ALPHA
    }

    private fun textButton(label: String, color: Int, size: Float = 13f, click: () -> Unit): TextView =
        views.text(label, size, color, bold = true).apply {
            gravity = Gravity.CENTER
            minWidth = dp(44)
            height = dp(44)
            setPadding(dp(Phi.SM), 0, dp(Phi.SM), 0)
            background = views.surface(0, dp(Phi.MD))
            isFocusable = true
            setOnClickListener { click() }
        }

    private fun textButton(label: String, color: Int, click: () -> Unit) = textButton(label, color, 13f, click)

    private fun iconButton(icon: Int, name: String, click: () -> Unit) = FrameLayout(context).apply {
        background = views.surface(MenuStyle.NOSTYRA_FILL, dp(Phi.MD), pressed = MenuStyle.NOSTYRA_PRESSED)
        addView(views.icon(icon, MenuStyle.NOSTYRA, 22), LayoutParams(dp(22), dp(22), Gravity.CENTER))
        contentDescription = name
        isFocusable = true
        setOnClickListener { click() }
        layoutParams = LinearLayout.LayoutParams(dp(55), dp(40))
    }

    override fun onLayout(changed: Boolean, left: Int, top: Int, right: Int, bottom: Int) {
        super.onLayout(changed, left, top, right, bottom)
        placeCard()
    }

    private fun placeCard() {
        val picture = screen.pictureArea
        val box = centeredBox(picture, card.width.toFloat(), card.height.toFloat())
        val (x, y) = cardAt ?: (box.left to box.top)
        val at = box.movedTo(x, y, screen.window)
        card.translationX = at.left - card.left
        card.translationY = at.top - card.top
    }

    /** It may lie over a button. */
    @SuppressLint("ClickableViewAccessibility")
    private fun dragCard() {
        var grabX = 0f
        var grabY = 0f
        card.setOnTouchListener { view, event ->
            when (event.actionMasked) {
                MotionEvent.ACTION_DOWN -> {
                    grabX = event.rawX - view.x
                    grabY = event.rawY - view.y
                }
                MotionEvent.ACTION_MOVE -> {
                    cardAt = event.rawX - grabX to event.rawY - grabY
                    placeCard()
                }
            }
            true
        }
    }

    // Buttons and the picture

    @SuppressLint("ClickableViewAccessibility")
    override fun onTouchEvent(event: MotionEvent): Boolean {
        when (event.actionMasked) {
            MotionEvent.ACTION_DOWN -> {
                pointer = event.getPointerId(0)
                downX = event.x
                downY = event.y
                dragging = false
                selectedBefore = selected
                val touched = touched(event.x, event.y)
                select(touched)
                start = when {
                    touched == null -> Box.ZERO
                    touched.control == null -> screen.pictureArea
                    else -> screen.boxes.getValue(touched.control)
                }
            }
            MotionEvent.ACTION_MOVE -> {
                val index = event.findPointerIndex(pointer)
                val selection = selected
                if (index < 0 || selection == null) return true
                val dx = event.getX(index) - downX
                val dy = event.getY(index) - downY
                if (!dragging && hypot(dx, dy) < touchSlop) return true
                dragging = true
                val window = screen.window
                val target = start.movedTo(start.left + dx, start.top + dy, window)
                screen.edits = if (selection.control == null) {
                    val place = target.alignedWith(emptyList(), window, density)
                    guides = snapGuides(place, emptyList(), window, density)
                    screen.edits.copy(picture = screen.defaultPicture.centerShiftTo(place, window))
                } else {
                    val from = screen.defaultBoxes[selection.control] ?: return true
                    val others = screen.solidsBeside(selection.control)
                    // Without room it stays where it is.
                    val place = screen.solid(selection.control)?.copy(box = target)?.placedBeside(others, window, density)
                        ?: return true
                    guides = snapGuides(place, others.map { it.box }, window, density)
                    screen.edits.move(selection.control, from.shiftTo(place, window))
                }
                invalidate()
            }
            MotionEvent.ACTION_UP, MotionEvent.ACTION_CANCEL -> {
                guides = emptyList()
                invalidate()
                if (dragging) change(screen.edits)
                else if (event.actionMasked == MotionEvent.ACTION_UP) selectBelow()
                dragging = false
                pointer = -1
            }
        }
        return true
    }

    private fun Box.has(x: Float, y: Float) = x in left..right && y in top..bottom

    /** The smallest first, as a button may lie on the D-pad, and those that show before the hidden. */
    private fun controlsAt(x: Float, y: Float) = screen.boxes.filterValues { it.has(x, y) }.entries
        .sortedWith(compareBy({ it.key in screen.edits.hidden }, { it.value.width * it.value.height })).map { it.key }

    private fun touched(x: Float, y: Float): Selection? =
        controlsAt(x, y).firstOrNull()?.let { Selection(it) } ?: Selection(null).takeIf { pictureOutline().has(x, y) }

    /** Another tap selects what lies below. */
    private fun selectBelow() {
        val here = controlsAt(downX, downY)
        val index = here.indexOf(selectedBefore?.control)
        if (index >= 0) select(Selection(here[(index + 1) % here.size]))
    }

    override fun onDraw(canvas: Canvas) {
        drawOutline(canvas, pictureOutline(), selected == Selection(null), dashed = true)
        for ((control, box) in screen.boxes) {
            drawOutline(canvas, box, selected?.control == control, dashed = false)
            if (control in screen.edits.hidden) {
                val half = 11 * density
                val x = (box.left + box.right) / 2
                val y = (box.top + box.bottom) / 2
                hiddenIcon.setBounds((x - half).toInt(), (y - half).toInt(), (x + half).toInt(), (y + half).toInt())
                hiddenIcon.draw(canvas)
            }
        }
        for (guide in guides) {
            if (guide.vertical) canvas.drawLine(guide.at, guide.from, guide.at, guide.to, guidePaint)
            else canvas.drawLine(guide.from, guide.at, guide.to, guide.at, guidePaint)
        }
    }

    private fun drawOutline(canvas: Canvas, box: Box, strong: Boolean, dashed: Boolean) {
        outline.color = if (strong) MenuStyle.NOSTYRA else 0x59ffffff
        outline.strokeWidth = (if (strong) 2.5f else 1f) * density
        outline.pathEffect = if (dashed) dashes else null
        val inset = outline.strokeWidth / 2
        val radius = 12 * density
        canvas.drawRoundRect(box.left + inset, box.top + inset, box.right - inset, box.bottom - inset, radius, radius, outline)
    }
}
