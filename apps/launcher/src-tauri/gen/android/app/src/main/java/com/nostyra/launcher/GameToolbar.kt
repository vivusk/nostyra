package com.nostyra.launcher

import android.content.Context
import android.graphics.Canvas
import android.graphics.Paint
import android.graphics.Typeface
import android.text.TextUtils
import android.util.TypedValue
import android.view.Gravity
import android.view.MotionEvent
import android.widget.LinearLayout
import android.widget.TextView
import kotlin.math.roundToInt

internal class GameToolbar(
    context: Context,
    private val profile: PadProfile,
    save: () -> Unit,
    load: () -> Unit,
    toggleAnalog: () -> Unit,
    onRewind: (Boolean) -> Unit,
) : LinearLayout(context) {
    private val density = resources.displayMetrics.density
    private fun dp(value: Int) = (value * density).roundToInt()

    private val analogChip = if (profile.kind == PadKind.PS1) TextView(context).apply {
        text = "ANALOG"
        setTextSize(TypedValue.COMPLEX_UNIT_SP, 11f)
        typeface = Typeface.DEFAULT_BOLD
        gravity = Gravity.CENTER
        letterSpacing = .12f
        setSingleLine()
        setPadding(dp(12), 0, dp(12), 0)
        setOnClickListener { toggleAnalog() }
    } else null

    private val rewindButton = PadButtonView(
        context, "Rewind", profile.accent, R.drawable.ic_game_rewind,
    ) { event ->
        onRewind(event.actionMasked == MotionEvent.ACTION_DOWN)
    }.apply {
        style(PadShape.RECT, density, radius = 12f, toolbar = true)
        visibility = GONE
    }

    private val saveButton = action("Quick save", R.drawable.ic_game_save, save)

    init {
        gravity = Gravity.CENTER_VERTICAL
        layoutDirection = LAYOUT_DIRECTION_LTR
        setPadding(dp(12), 0, dp(8), 0)
        val chipSpace = LinearLayout(context).apply { gravity = Gravity.CENTER_VERTICAL }
        profile.label?.let { label ->
            chipSpace.addView(SystemChip(context, label, profile.accent), LayoutParams(
                LayoutParams.WRAP_CONTENT, dp(28),
            ))
        }
        analogChip?.let { chip ->
            chipSpace.addView(chip, LayoutParams(LayoutParams.WRAP_CONTENT, dp(28)).apply {
                if (profile.label != null) leftMargin = dp(6)
            })
        }
        showAnalog(false)
        addView(chipSpace, LayoutParams(0, LayoutParams.MATCH_PARENT, 1f))
        addView(rewindButton, actionParams())
        addView(saveButton, actionParams())
        addView(action("Quick load", R.drawable.ic_game_load, load), actionParams())
    }

    fun showAnalog(enabled: Boolean) {
        val chip = analogChip ?: return
        val color = if (enabled) profile.accent else PadStyle.SOFT_TEXT
        chip.setTextColor(color)
        chip.contentDescription = if (enabled) "Analog mode, on" else "Analog mode, off"
        chip.background = android.graphics.drawable.GradientDrawable().apply {
            cornerRadius = 14 * density
            setStroke(dp(1), if (enabled) color else PadStyle.BORDER)
        }
    }

    fun showRewind(available: Boolean, held: Boolean) {
        rewindButton.visibility = if (available) VISIBLE else GONE
        rewindButton.active = held
    }

    /** First: before saving and loading, else at the end. */
    fun addAction(button: PadButtonView, first: Boolean) =
        addView(button, if (first) indexOfChild(saveButton) else childCount, actionParams())

    private fun actionParams() = LayoutParams(dp(44), dp(44)).apply { leftMargin = dp(2) }

    private fun action(label: String, icon: Int, click: () -> Unit) =
        PadButtonView(context, label, PadStyle.ICON, icon).apply {
            style(PadShape.RECT, density, radius = 12f, toolbar = true)
            setOnClickListener { click() }
        }
}

private class SystemChip(context: Context, label: String, accent: Int) : TextView(context) {
    private val density = resources.displayMetrics.density
    private val dot = Paint(Paint.ANTI_ALIAS_FLAG).apply { color = accent }

    init {
        text = label
        setTextSize(TypedValue.COMPLEX_UNIT_SP, 11f)
        typeface = Typeface.DEFAULT_BOLD
        setTextColor(0xff9a9cb0.toInt())
        gravity = Gravity.CENTER_VERTICAL
        letterSpacing = .12f
        setSingleLine()
        ellipsize = TextUtils.TruncateAt.END
        setPadding((26 * density).roundToInt(), 0, (12 * density).roundToInt(), 0)
        background = android.graphics.drawable.GradientDrawable().apply {
            setColor(PadStyle.CHIP)
            cornerRadius = 14 * density
        }
    }

    override fun onDraw(canvas: Canvas) {
        canvas.drawCircle(15 * density, height / 2f, 3 * density, dot)
        super.onDraw(canvas)
    }
}
