package com.nostyra.launcher

import android.content.Context
import android.graphics.Canvas
import android.graphics.Paint
import android.graphics.Typeface
import android.text.TextUtils
import android.util.TypedValue
import android.view.Gravity
import android.widget.LinearLayout
import android.widget.TextView
import kotlin.math.roundToInt

internal class GameToolbar(
    context: Context,
    profile: PadProfile,
    save: () -> Unit,
    load: () -> Unit,
) : LinearLayout(context) {
    private val density = resources.displayMetrics.density
    private fun dp(value: Int) = (value * density).roundToInt()

    init {
        gravity = Gravity.CENTER_VERTICAL
        layoutDirection = LAYOUT_DIRECTION_LTR
        setPadding(dp(12), 0, dp(8), 0)
        val chipSpace = android.widget.FrameLayout(context)
        profile.label?.let { label ->
            val chip = SystemChip(context, label, profile.accent)
            chipSpace.addView(chip, android.widget.FrameLayout.LayoutParams(
                LayoutParams.WRAP_CONTENT, dp(28), Gravity.LEFT or Gravity.CENTER_VERTICAL,
            ))
        }
        addView(chipSpace, LayoutParams(0, LayoutParams.MATCH_PARENT, 1f))
        addView(action("Quick save", R.drawable.ic_game_save, save), actionParams())
        addView(action("Quick load", R.drawable.ic_game_load, load), actionParams())
    }

    fun actionParams() = LayoutParams(dp(44), dp(44)).apply { leftMargin = dp(2) }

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
