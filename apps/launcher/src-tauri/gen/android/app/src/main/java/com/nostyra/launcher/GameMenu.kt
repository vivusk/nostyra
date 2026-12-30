package com.nostyra.launcher

import android.app.Activity
import android.content.Context
import android.graphics.Color
import android.graphics.drawable.GradientDrawable
import android.view.Gravity
import android.view.View
import android.widget.FrameLayout
import android.widget.LinearLayout
import kotlin.math.roundToInt

/** What the pause menu shows. Null: the pad has no analog mode, the console
 *  no lid, or the game no Wii Remote. */
internal data class GameMenuState(
    val label: String?,
    val slot: Int,
    val slotSaved: Boolean,
    val speed: PlaybackSpeed,
    val analog: Boolean?,
    val lidClosed: Boolean? = null,
    val grip: WiiGrip? = null,
)

internal class GameMenuActions(
    val save: () -> Unit,
    val load: () -> Unit,
    val pickSlot: () -> Unit,
    val selectSpeed: (PlaybackSpeed) -> Unit,
    val toggleAnalog: () -> Unit,
    val toggleLid: () -> Unit,
    val chooseGrip: (WiiGrip) -> Unit,
    val editControls: () -> Unit,
    val exit: () -> Unit,
)

internal class GameMenu {
    private var sheet: MenuSheet? = null
    private var sheetActivity: Activity? = null
    private var state: GameMenuState? = null
    private var actions: GameMenuActions? = null

    @Volatile var open = false
        private set

    /** [onClosing] runs before the game goes on. */
    fun show(activity: Activity, state: GameMenuState, actions: GameMenuActions, onClosing: () -> Unit) {
        if (sheet != null) return
        open = true
        sheetActivity = activity
        this.state = state
        this.actions = actions
        val created = MenuSheet(activity) {
            sheet = null
            sheetActivity = null
            this.state = null
            this.actions = null
            onClosing()
            open = false
        }
        sheet = created
        render(animate = true)
        created.show()
    }

    /** Rebuilds the panel, e.g. after rotation, keeping it open. */
    fun relayout(activity: Activity) {
        if (sheetActivity === activity) render(animate = false)
    }

    fun dismiss(activity: Activity) {
        if (sheetActivity === activity) sheet?.dismiss()
    }

    private fun update(change: (GameMenuState) -> GameMenuState) {
        state = state?.let(change) ?: return
        render(animate = false)
    }

    private fun close(then: () -> Unit) {
        sheet?.dismiss()
        then()
    }

    private fun render(animate: Boolean) {
        val sheet = sheet ?: return
        val state = state ?: return
        val actions = actions ?: return
        val panel = GameMenuPanel(MenuViews(sheet.context), state, PanelActions(
            resume = { sheet.dismiss() },
            save = { close(actions.save) },
            load = { close(actions.load) },
            pickSlot = { close(actions.pickSlot) },
            selectSpeed = { speed ->
                actions.selectSpeed(speed)
                update { it.copy(speed = speed) }
            },
            toggleAnalog = {
                actions.toggleAnalog()
                update { it.copy(analog = it.analog?.not()) }
            },
            toggleLid = {
                actions.toggleLid()
                update { it.copy(lidClosed = it.lidClosed?.not()) }
            },
            nextGrip = {
                val next = state.grip?.next()
                if (next != null) actions.chooseGrip(next)
                update { it.copy(grip = next) }
            },
            editControls = { close(actions.editControls) },
            exit = { close(actions.exit) },
        ))
        sheet.setContent(panel.build(), animate)
    }
}

private class PanelActions(
    val resume: () -> Unit,
    val save: () -> Unit,
    val load: () -> Unit,
    val pickSlot: () -> Unit,
    val selectSpeed: (PlaybackSpeed) -> Unit,
    val toggleAnalog: () -> Unit,
    val toggleLid: () -> Unit,
    val nextGrip: () -> Unit,
    val editControls: () -> Unit,
    val exit: () -> Unit,
)

private class GameMenuPanel(
    private val views: MenuViews,
    private val state: GameMenuState,
    private val actions: PanelActions,
) {
    private val context = views.context
    private val accent = MenuStyle.NOSTYRA
    private fun dp(value: Number) = views.dp(value)

    fun build(): MenuContent {
        val card = views.card(vertical = true)
        val resume = primaryButton()
        card.addView(views.titleRow(
            views.title(
                state.label?.uppercase() ?: "NOSTYRA", "Paused",
                "Slot ${state.slot} · ${if (state.slotSaved) "Saved" else "Empty"} · ${state.speed.label}",
            ),
            views.closeButton("Close menu", actions.resume),
        ))
        if (views.wide) {
            val left = column().apply {
                // First, to be seen without scrolling.
                addView(resume, views.fullWidth(dp(Phi.CONTROL)))
                addView(exitButton("Exit game"), views.fullWidth(dp(Phi.CONTROL)).apply { topMargin = dp(Phi.MD) })
                addView(View(context), LinearLayout.LayoutParams(0, 0, 1f))
                addView(speedSection(), views.fullWidth(LinearLayout.LayoutParams.WRAP_CONTENT).apply { topMargin = dp(Phi.MD) })
            }
            val right = column().apply { addOptions(this, stretch = true) }
            // Both columns take the taller one's height, so their last rows line up at the bottom.
            val columns = LinearLayout(context).apply {
                // Golden split: the options column is φ times the speed/resume column.
                addView(left, LinearLayout.LayoutParams(0, LinearLayout.LayoutParams.MATCH_PARENT, 1f))
                addView(right, LinearLayout.LayoutParams(0, LinearLayout.LayoutParams.MATCH_PARENT, Phi.GOLDEN).apply {
                    leftMargin = dp(Phi.LG)
                })
            }
            card.addView(columns, views.fullWidth(LinearLayout.LayoutParams.WRAP_CONTENT).apply { topMargin = dp(Phi.MD) })
        } else {
            card.addView(LinearLayout(context).apply {
                addView(resume, LinearLayout.LayoutParams(0, LinearLayout.LayoutParams.MATCH_PARENT, Phi.GOLDEN))
                addView(exitButton("Exit"), LinearLayout.LayoutParams(0, LinearLayout.LayoutParams.MATCH_PARENT, 1f).apply {
                    leftMargin = dp(Phi.MD)
                })
            }, views.fullWidth(dp(Phi.CONTROL)).apply { topMargin = dp(Phi.LG) })
            addOptions(card, top = dp(Phi.MD))
            card.addView(speedSection(), views.fullWidth(LinearLayout.LayoutParams.WRAP_CONTENT).apply {
                topMargin = dp(Phi.LG)
            })
        }
        return views.content(card, resume, actions.resume)
    }

    /** Save and load tiles, the slot row and the switch that some consoles have. With `stretch` the
     *  tiles grow to fill the column, so in landscape both columns end at the same height. */
    private fun addOptions(parent: LinearLayout, top: Int = 0, stretch: Boolean = false) {
        val tiles = LinearLayout(context).apply {
            minimumHeight = dp(Phi.TILE)
            addView(tile("Save state", R.drawable.ic_game_save, enabled = true, actions.save),
                LinearLayout.LayoutParams(0, LinearLayout.LayoutParams.MATCH_PARENT, 1f))
            addView(tile("Load state", R.drawable.ic_game_load, enabled = state.slotSaved, actions.load),
                LinearLayout.LayoutParams(0, LinearLayout.LayoutParams.MATCH_PARENT, 1f).apply { leftMargin = dp(Phi.MD) })
        }
        parent.addView(tiles, if (stretch) {
            LinearLayout.LayoutParams(LinearLayout.LayoutParams.MATCH_PARENT, 0, 1f).apply { topMargin = top }
        } else {
            views.fullWidth(dp(Phi.TILE)).apply { topMargin = top }
        })
        parent.addView(slotRow(), views.fullWidth(dp(Phi.CONTROL)).apply { topMargin = dp(Phi.MD) })
        state.analog?.let { on ->
            val row = switchRow("Analog mode", "Use the touch sticks", on, actions.toggleAnalog)
            parent.addView(row, views.fullWidth(LinearLayout.LayoutParams.WRAP_CONTENT).apply { topMargin = dp(Phi.MD) })
        }
        state.lidClosed?.let { closed ->
            val row = switchRow("Close the lid", "Some puzzles need it; open it again to go on", closed, actions.toggleLid)
            parent.addView(row, views.fullWidth(LinearLayout.LayoutParams.WRAP_CONTENT).apply { topMargin = dp(Phi.MD) })
        }
        state.grip?.let { grip ->
            parent.addView(gripRow(grip), views.fullWidth(LinearLayout.LayoutParams.WRAP_CONTENT).apply { topMargin = dp(Phi.MD) })
        }
        parent.addView(editRow(), views.fullWidth(LinearLayout.LayoutParams.WRAP_CONTENT).apply { topMargin = dp(Phi.MD) })
    }

    private fun primaryButton() = views.row(
        views.surface(accent, dp(Phi.MD), pressed = blend(accent, Color.BLACK, .18f), focusStroke = PadStyle.TEXT),
    ).apply {
        gravity = Gravity.CENTER
        addView(views.icon(R.drawable.ic_game_play, MenuStyle.ON_ACCENT, 20))
        addView(views.text("Resume", 16f, MenuStyle.ON_ACCENT, bold = true).apply { setPadding(dp(Phi.SM), 0, 0, 0) })
        contentDescription = "Resume game"
        setOnClickListener { actions.resume() }
    }

    private fun exitButton(label: String) = views.row(
        views.surface(MenuStyle.DANGER_FILL, dp(Phi.MD), pressed = 0x33ff7a85, focusStroke = MenuStyle.DANGER),
    ).apply {
        gravity = Gravity.CENTER
        addView(views.icon(R.drawable.ic_game_exit, MenuStyle.DANGER, 20))
        addView(views.text(label, 16f, MenuStyle.DANGER, bold = true).apply { setPadding(dp(Phi.SM), 0, 0, 0) })
        contentDescription = "Exit game"
        setOnClickListener { actions.exit() }
    }

    private fun tile(title: String, iconId: Int, enabled: Boolean, click: () -> Unit) =
        LinearLayout(context).apply {
            id = views.newId()
            orientation = LinearLayout.VERTICAL
            gravity = Gravity.CENTER_VERTICAL
            background = views.surface(PadStyle.CONTROL, dp(Phi.MD))
            setPadding(dp(Phi.MD), dp(Phi.MD), dp(Phi.MD), dp(Phi.MD))
            isFocusable = enabled
            isEnabled = enabled
            alpha = if (enabled) 1f else MenuStyle.DISABLED_ALPHA
            addView(views.icon(iconId, accent, 22))
            addView(views.text(title, 13f, PadStyle.TEXT, bold = true).apply { setPadding(0, dp(Phi.SM), 0, dp(Phi.XXS)) })
            addView(views.text(
                if (enabled) "Slot ${state.slot}" else "Slot ${state.slot} is empty", 12f, PadStyle.SOFT_TEXT,
            ))
            setOnClickListener { click() }
        }

    private fun slotRow() = views.row(views.surface(PadStyle.CONTROL, dp(Phi.MD))).apply {
        setPadding(dp(Phi.MD), 0, dp(Phi.MD), 0)
        addView(views.icon(R.drawable.ic_game_slot, PadStyle.ICON, 20))
        addView(views.text("Save slot", 13f, PadStyle.TEXT, bold = true).apply { setPadding(dp(Phi.MD), 0, 0, 0) },
            LinearLayout.LayoutParams(0, LinearLayout.LayoutParams.WRAP_CONTENT, 1f))
        addView(views.text("Slot ${state.slot}", 13f, PadStyle.SOFT_TEXT))
        addView(views.text("›", 21f, PadStyle.ARROW).apply { setPadding(dp(Phi.SM), 0, 0, dp(Phi.XXS)) })
        contentDescription = "Save slot ${state.slot}, change"
        setOnClickListener { actions.pickSlot() }
    }

    private fun speedSection() = LinearLayout(context).apply {
        orientation = LinearLayout.VERTICAL
        addView(LinearLayout(context).apply {
            gravity = Gravity.CENTER_VERTICAL
            addView(views.icon(R.drawable.ic_game_fast_forward, PadStyle.ICON, 18))
            addView(views.text("Game speed", 13f, PadStyle.SOFT_TEXT, bold = true).apply {
                setPadding(dp(Phi.SM), 0, 0, 0)
                letterSpacing = .04f
            })
        })
        val segments = LinearLayout(context).apply {
            background = views.rounded(PadStyle.CHIP, dp(Phi.MD), PadStyle.BORDER, strokeWidth = 1)
            setPadding(dp(Phi.XS), dp(Phi.XS), dp(Phi.XS), dp(Phi.XS))
            PlaybackSpeed.entries.filter { it != PlaybackSpeed.UNLIMITED }.forEach { speed ->
                addView(segment(speed, speed == state.speed), LinearLayout.LayoutParams(0, LinearLayout.LayoutParams.MATCH_PARENT, 1f))
            }
        }
        // Same height as the rows around it.
        addView(segments, views.fullWidth(dp(Phi.CONTROL)).apply { topMargin = dp(Phi.SM) })
    }

    private fun segment(speed: PlaybackSpeed, selected: Boolean) =
        views.text(speed.label, 13f, if (selected) MenuStyle.ON_ACCENT else PadStyle.SOFT_TEXT, bold = true).apply {
            id = views.newId()
            gravity = Gravity.CENTER
            background = views.surface(if (selected) accent else Color.TRANSPARENT, dp(Phi.SM),
                pressed = if (selected) accent else PadStyle.PRESSED)
            isFocusable = true
            isClickable = true
            isSelected = selected
            contentDescription = "Speed ${speed.label}" + if (selected) ", selected" else ""
            setOnClickListener { if (!selected) actions.selectSpeed(speed) }
        }

    private fun switchRow(title: String, detail: String, on: Boolean, toggle: () -> Unit) = detailRow(title, detail).apply {
        addView(MenuSwitch(context, on, accent), LinearLayout.LayoutParams(dp(44), dp(26)))
        contentDescription = "$title, " + if (on) "on" else "off"
        setOnClickListener { toggle() }
    }

    /** How the player holds a Wii Remote; every tap shows the next way. */
    private fun gripRow(grip: WiiGrip) = detailRow("Controls", grip.detail).apply {
        addView(views.text(grip.title, 13f, PadStyle.SOFT_TEXT).apply { setPadding(dp(Phi.SM), 0, 0, 0) })
        addView(views.text("›", 21f, PadStyle.ARROW).apply { setPadding(dp(Phi.SM), 0, 0, dp(Phi.XXS)) })
        contentDescription = "Controls, ${grip.title}, change"
        setOnClickListener { actions.nextGrip() }
    }

    private fun editRow() = detailRow("Edit controls", "Move or hide buttons, resize the picture").apply {
        addView(views.text("›", 21f, PadStyle.ARROW).apply { setPadding(dp(Phi.SM), 0, 0, dp(Phi.XXS)) })
        contentDescription = "Edit controls"
        setOnClickListener { actions.editControls() }
    }

    private fun detailRow(title: String, detail: String) = views.row(views.surface(PadStyle.CONTROL, dp(Phi.MD))).apply {
        minimumHeight = dp(Phi.CONTROL)
        setPadding(dp(Phi.MD), dp(Phi.SM), dp(Phi.MD), dp(Phi.SM))
        addView(LinearLayout(context).apply {
            orientation = LinearLayout.VERTICAL
            addView(views.text(title, 13f, PadStyle.TEXT, bold = true).apply { setPadding(0, 0, 0, dp(Phi.XXS)) })
            addView(views.text(detail, 12f, PadStyle.SOFT_TEXT).apply {
                isSingleLine = false
                maxLines = 3
            })
        }, LinearLayout.LayoutParams(0, LinearLayout.LayoutParams.WRAP_CONTENT, 1f))
    }

    private fun column() = LinearLayout(context).apply { orientation = LinearLayout.VERTICAL }

    private fun blend(from: Int, to: Int, amount: Float): Int {
        fun mix(shift: Int) =
            (((from shr shift) and 0xff) * (1 - amount) + ((to shr shift) and 0xff) * amount).roundToInt()
        return (0xff shl 24) or (mix(16) shl 16) or (mix(8) shl 8) or mix(0)
    }
}

private class MenuSwitch(context: Context, on: Boolean, accent: Int) : FrameLayout(context) {
    init {
        val density = resources.displayMetrics.density
        background = GradientDrawable().apply {
            setColor(if (on) accent else PadStyle.PRESSED)
            cornerRadius = 13 * density
        }
        val knob = View(context).apply {
            background = GradientDrawable().apply {
                shape = GradientDrawable.OVAL
                setColor(if (on) MenuStyle.ON_ACCENT else PadStyle.SOFT_TEXT)
            }
        }
        val size = (20 * density).roundToInt()
        addView(knob, LayoutParams(size, size, Gravity.CENTER_VERTICAL or if (on) Gravity.END else Gravity.START).apply {
            val margin = (3 * density).roundToInt()
            setMargins(margin, 0, margin, 0)
        })
        importantForAccessibility = View.IMPORTANT_FOR_ACCESSIBILITY_NO
    }
}
