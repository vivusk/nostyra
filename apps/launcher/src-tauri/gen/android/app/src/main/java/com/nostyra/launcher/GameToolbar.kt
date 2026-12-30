package com.nostyra.launcher

import android.content.Context
import android.graphics.Canvas
import android.graphics.Paint
import android.graphics.Typeface
import android.text.TextUtils
import android.util.TypedValue
import android.view.Gravity
import android.view.View
import android.widget.LinearLayout
import android.widget.TextView
import kotlin.math.roundToInt

/** What stands at the left of the row below the picture. Its buttons are controls of the pad. */
internal class GameToolbar(
    context: Context,
    private val profile: PadProfile,
    toggleAnalog: () -> Unit,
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
    }

    /** The only button that is always in here. */
    val button: View? get() = analogChip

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
