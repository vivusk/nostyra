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

/** What the pause menu shows; `analog` is null when the pad has no analog mode. */
internal data class GameMenuState(
    val label: String?,
    val slot: Int,
    val slotSaved: Boolean,
    val speed: PlaybackSpeed,
    val analog: Boolean?,
)

internal class GameMenuActions(
    val save: () -> Unit,
    val load: () -> Unit,
    val pickSlot: () -> Unit,
    val selectSpeed: (PlaybackSpeed) -> Unit,
    val toggleAnalog: () -> Unit,
    val exit: () -> Unit,
)

internal class GameMenu {
    private var sheet: MenuSheet? = null
    private var sheetActivity: Activity? = null
    private var state: GameMenuState? = null
    private var actions: GameMenuActions? = null

    @Volatile var open = false
        private set

    fun show(activity: Activity, state: GameMenuState, actions: GameMenuActions) {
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
                addView(speedSection())
                addView(View(context), LinearLayout.LayoutParams(0, 0, 1f))
                addView(resume, views.fullWidth(dp(52)).apply { topMargin = dp(16) })
                addView(exitButton(), views.fullWidth(dp(48)).apply { topMargin = dp(10) })
            }
            val right = column().apply { addOptions(this) }
            val columns = LinearLayout(context).apply {
                addView(left, LinearLayout.LayoutParams(0, LinearLayout.LayoutParams.MATCH_PARENT, 1f))
                addView(right, LinearLayout.LayoutParams(0, LinearLayout.LayoutParams.WRAP_CONTENT, 1.2f).apply {
                    leftMargin = dp(20)
                })
            }
            card.addView(columns, views.fullWidth(LinearLayout.LayoutParams.WRAP_CONTENT).apply { topMargin = dp(16) })
        } else {
            card.addView(resume, views.fullWidth(dp(52)).apply { topMargin = dp(20) })
            addOptions(card, top = dp(12))
            card.addView(speedSection(), views.fullWidth(LinearLayout.LayoutParams.WRAP_CONTENT).apply {
                topMargin = dp(16)
            })
            card.addView(View(context).apply { setBackgroundColor(PadStyle.BORDER) }, views.fullWidth(dp(1)).apply {
                topMargin = dp(16)
            })
            card.addView(exitButton(), views.fullWidth(dp(48)).apply { topMargin = dp(16) })
        }
        return views.content(card, resume, actions.resume)
    }

    /** Save and load tiles, the slot row and, for analog pads, the analog switch. */
    private fun addOptions(parent: LinearLayout, top: Int = 0) {
        val tiles = LinearLayout(context).apply {
            addView(tile("Save state", R.drawable.ic_game_save, enabled = true, actions.save),
                LinearLayout.LayoutParams(0, dp(84), 1f))
            addView(tile("Load state", R.drawable.ic_game_load, enabled = state.slotSaved, actions.load),
                LinearLayout.LayoutParams(0, dp(84), 1f).apply { leftMargin = dp(10) })
        }
        parent.addView(tiles, views.fullWidth(LinearLayout.LayoutParams.WRAP_CONTENT).apply { topMargin = top })
        parent.addView(slotRow(), views.fullWidth(dp(52)).apply { topMargin = dp(10) })
        state.analog?.let { on ->
            parent.addView(analogRow(on), views.fullWidth(dp(52)).apply { topMargin = dp(10) })
        }
    }

    private fun primaryButton() = views.row(
        views.surface(accent, dp(16), pressed = blend(accent, Color.BLACK, .18f), focusStroke = PadStyle.TEXT),
    ).apply {
        gravity = Gravity.CENTER
        addView(views.icon(R.drawable.ic_game_play, MenuStyle.ON_ACCENT, 20))
        addView(views.text("Resume", 16f, MenuStyle.ON_ACCENT, bold = true).apply { setPadding(dp(10), 0, 0, 0) })
        contentDescription = "Resume game"
        setOnClickListener { actions.resume() }
    }

    private fun exitButton() = views.row(
        views.surface(MenuStyle.DANGER_FILL, dp(14), pressed = 0x33ff7a85, focusStroke = MenuStyle.DANGER),
    ).apply {
        gravity = Gravity.CENTER
        addView(views.icon(R.drawable.ic_game_exit, MenuStyle.DANGER, 20))
        addView(views.text("Exit game", 15f, MenuStyle.DANGER, bold = true).apply { setPadding(dp(10), 0, 0, 0) })
        setOnClickListener { actions.exit() }
    }

    private fun tile(title: String, iconId: Int, enabled: Boolean, click: () -> Unit) =
        LinearLayout(context).apply {
            id = views.newId()
            orientation = LinearLayout.VERTICAL
            gravity = Gravity.CENTER_VERTICAL
            background = views.surface(PadStyle.CONTROL, dp(16))
            setPadding(dp(14), dp(12), dp(14), dp(12))
            isFocusable = enabled
            isEnabled = enabled
            alpha = if (enabled) 1f else MenuStyle.DISABLED_ALPHA
            addView(views.icon(iconId, accent, 22))
            addView(views.text(title, 14f, PadStyle.TEXT, bold = true).apply { setPadding(0, dp(8), 0, 0) })
            addView(views.text(
                if (enabled) "Slot ${state.slot}" else "Slot ${state.slot} is empty", 12f, PadStyle.SOFT_TEXT,
            ))
            setOnClickListener { click() }
        }

    private fun slotRow() = views.row(views.surface(PadStyle.CONTROL, dp(14))).apply {
        setPadding(dp(14), 0, dp(14), 0)
        addView(views.icon(R.drawable.ic_game_slot, PadStyle.ICON, 20))
        addView(views.text("Save slot", 14f, PadStyle.TEXT, bold = true).apply { setPadding(dp(12), 0, 0, 0) },
            LinearLayout.LayoutParams(0, LinearLayout.LayoutParams.WRAP_CONTENT, 1f))
        addView(views.text("Slot ${state.slot}", 14f, PadStyle.SOFT_TEXT))
        addView(views.text("›", 20f, PadStyle.ARROW).apply { setPadding(dp(10), 0, 0, dp(2)) })
        contentDescription = "Save slot ${state.slot}, change"
        setOnClickListener { actions.pickSlot() }
    }

    private fun speedSection() = LinearLayout(context).apply {
        orientation = LinearLayout.VERTICAL
        addView(LinearLayout(context).apply {
            gravity = Gravity.CENTER_VERTICAL
            addView(views.icon(R.drawable.ic_game_fast_forward, PadStyle.ICON, 18))
            addView(views.text("Game speed", 13f, PadStyle.SOFT_TEXT, bold = true).apply {
                setPadding(dp(8), 0, 0, 0)
                letterSpacing = .04f
            })
        })
        val segments = LinearLayout(context).apply {
            background = views.rounded(PadStyle.CHIP, dp(14), PadStyle.BORDER, strokeWidth = 1)
            setPadding(dp(4), dp(4), dp(4), dp(4))
            PlaybackSpeed.entries.filter { it != PlaybackSpeed.UNLIMITED }.forEach { speed ->
                addView(segment(speed, speed == state.speed), LinearLayout.LayoutParams(0, dp(40), 1f))
            }
        }
        addView(segments, views.fullWidth(LinearLayout.LayoutParams.WRAP_CONTENT).apply { topMargin = dp(8) })
    }

    private fun segment(speed: PlaybackSpeed, selected: Boolean) =
        views.text(speed.label, 14f, if (selected) MenuStyle.ON_ACCENT else PadStyle.SOFT_TEXT, bold = true).apply {
            id = views.newId()
            gravity = Gravity.CENTER
            background = views.surface(if (selected) accent else Color.TRANSPARENT, dp(10),
                pressed = if (selected) accent else PadStyle.PRESSED)
            isFocusable = true
            isClickable = true
            isSelected = selected
            contentDescription = "Speed ${speed.label}" + if (selected) ", selected" else ""
            setOnClickListener { if (!selected) actions.selectSpeed(speed) }
        }

    private fun analogRow(on: Boolean) = views.row(views.surface(PadStyle.CONTROL, dp(14))).apply {
        setPadding(dp(14), 0, dp(10), 0)
        addView(LinearLayout(context).apply {
            orientation = LinearLayout.VERTICAL
            addView(views.text("Analog mode", 14f, PadStyle.TEXT, bold = true))
            addView(views.text("Use the touch sticks", 12f, PadStyle.SOFT_TEXT))
        }, LinearLayout.LayoutParams(0, LinearLayout.LayoutParams.WRAP_CONTENT, 1f))
        addView(MenuSwitch(context, on, accent), LinearLayout.LayoutParams(dp(44), dp(26)))
        contentDescription = "Analog mode, " + if (on) "on" else "off"
        setOnClickListener { actions.toggleAnalog() }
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
