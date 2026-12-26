package com.nostyra.launcher

import android.content.Context
import android.graphics.Bitmap
import android.graphics.Color
import android.graphics.drawable.GradientDrawable
import android.view.Gravity
import android.view.View
import android.widget.FrameLayout
import android.widget.ImageView
import android.widget.LinearLayout

/** [twoScreens]: its pictures are higher than the 4:3 that every other system is shown in. */
internal class SlotEntry(val slot: Int, val saved: Boolean, val preview: Bitmap?, val twoScreens: Boolean = false)

/** The save slot picker: a grid of slot cards with their last saved picture. */
internal class SlotPickerPanel(
    private val views: MenuViews,
    private val label: String?,
    private val slots: List<SlotEntry>,
    private val selected: Int,
    private val select: (Int) -> Unit,
    private val close: () -> Unit,
) {
    private val context = views.context
    private val accent = views.accent
    private fun dp(value: Number) = views.dp(value)

    fun build(): MenuContent {
        val card = views.card(vertical = true)
        card.addView(views.titleRow(
            views.title(label?.uppercase() ?: "NOSTYRA", "Save slots", "Save and load use the slot you pick"),
            views.closeButton("Close slot picker", close),
        ))
        val columns = if (views.wide) 3 else 2
        var focus: View? = null
        slots.chunked(columns).forEachIndexed { rowIndex, entries ->
            val row = LinearLayout(context)
            entries.forEachIndexed { index, entry ->
                val cell = cell(entry)
                if (entry.slot == selected || focus == null) focus = cell
                row.addView(cell, LinearLayout.LayoutParams(0, LinearLayout.LayoutParams.WRAP_CONTENT, 1f).apply {
                    if (index > 0) leftMargin = dp(Phi.MD)
                })
            }
            // Keep cells the same width on a short last row.
            repeat(columns - entries.size) {
                row.addView(View(context), LinearLayout.LayoutParams(0, 0, 1f).apply { leftMargin = dp(Phi.MD) })
            }
            card.addView(row, views.fullWidth(LinearLayout.LayoutParams.WRAP_CONTENT).apply {
                topMargin = if (rowIndex == 0) dp(Phi.LG) else dp(Phi.MD)
            })
        }
        return views.content(card, focus ?: card, close)
    }

    private fun cell(entry: SlotEntry): View {
        val current = entry.slot == selected
        return LinearLayout(context).apply {
            id = views.newId()
            orientation = if (views.wide) LinearLayout.HORIZONTAL else LinearLayout.VERTICAL
            gravity = if (views.wide) Gravity.CENTER_VERTICAL else Gravity.NO_GRAVITY
            background = views.surface(
                if (current) blendFill() else PadStyle.CONTROL, dp(Phi.MD),
                stroke = if (current) accent else null,
                focusStroke = if (current) PadStyle.TEXT else accent,
            )
            setPadding(dp(Phi.SM), dp(Phi.SM), dp(Phi.SM), dp(Phi.SM))
            isFocusable = true
            isClickable = true
            contentDescription = "Slot ${entry.slot}, ${if (entry.saved) "saved" else "empty"}" +
                if (current) ", current" else ""
            setOnClickListener { select(entry.slot) }

            val preview = preview(entry, current)
            val caption = LinearLayout(context).apply {
                orientation = LinearLayout.VERTICAL
                addView(views.text("Slot ${entry.slot}", 13f, PadStyle.TEXT, bold = true))
                addView(views.text(
                    if (entry.saved) "Saved" else "Empty", 12f, if (entry.saved) PadStyle.SOFT_TEXT else PadStyle.ARROW,
                ).apply { setPadding(0, dp(Phi.XXS), 0, 0) })
            }
            if (views.wide) {
                addView(preview, LinearLayout.LayoutParams(dp(Phi.TILE), LinearLayout.LayoutParams.WRAP_CONTENT))
                addView(caption, LinearLayout.LayoutParams(0, LinearLayout.LayoutParams.WRAP_CONTENT, 1f).apply {
                    leftMargin = dp(Phi.MD)
                })
            } else {
                addView(preview, views.fullWidth(LinearLayout.LayoutParams.WRAP_CONTENT))
                addView(caption, views.fullWidth(LinearLayout.LayoutParams.WRAP_CONTENT).apply {
                    topMargin = dp(Phi.SM)
                    leftMargin = dp(Phi.XS)
                    bottomMargin = dp(Phi.XXS)
                })
            }
        }
    }

    private fun preview(entry: SlotEntry, current: Boolean) = AspectFrame(context, 3f / 4f).apply {
        val radius = dp(Phi.SM)
        if (entry.preview != null) {
            background = views.rounded(Color.BLACK, radius)
            clipToOutline = true
            addView(ImageView(context).apply {
                setImageBitmap(entry.preview)
                scaleType = if (entry.twoScreens) ImageView.ScaleType.FIT_CENTER else ImageView.ScaleType.FIT_XY
                importantForAccessibility = View.IMPORTANT_FOR_ACCESSIBILITY_NO
            }, FrameLayout.LayoutParams(FrameLayout.LayoutParams.MATCH_PARENT, FrameLayout.LayoutParams.MATCH_PARENT))
        } else {
            background = GradientDrawable().apply {
                setColor(PadStyle.CHIP)
                cornerRadius = radius.toFloat()
                setStroke(dp(1), 0x26ffffff, dp(5).toFloat(), dp(4).toFloat())
            }
            addView(views.icon(R.drawable.ic_game_slot, PadStyle.ARROW, if (views.wide) 18 else 24).apply {
                layoutParams = FrameLayout.LayoutParams(layoutParams.width, layoutParams.height, Gravity.CENTER)
            })
        }
        if (current) {
            addView(views.text("CURRENT", 9f, MenuStyle.ON_ACCENT, bold = true).apply {
                letterSpacing = .12f
                background = views.rounded(accent, dp(6))
                setPadding(dp(6), dp(3), dp(6), dp(3))
            }, FrameLayout.LayoutParams(
                FrameLayout.LayoutParams.WRAP_CONTENT, FrameLayout.LayoutParams.WRAP_CONTENT, Gravity.TOP or Gravity.START,
            ).apply { setMargins(dp(Phi.XS), dp(Phi.XS), 0, 0) })
        }
    }

    /** The control colour tinted slightly toward the accent. */
    private fun blendFill(): Int {
        fun mix(shift: Int): Int {
            val base = (PadStyle.CONTROL shr shift) and 0xff
            val tint = (accent shr shift) and 0xff
            return (base + (tint - base) * 0.12f).toInt()
        }
        return (0xff shl 24) or (mix(16) shl 16) or (mix(8) shl 8) or mix(0)
    }
}

/** Takes its height from its width. */
private class AspectFrame(context: Context, private val ratio: Float) : FrameLayout(context) {
    override fun onMeasure(widthMeasureSpec: Int, heightMeasureSpec: Int) {
        val width = MeasureSpec.getSize(widthMeasureSpec)
        val height = (width * ratio).toInt()
        super.onMeasure(
            MeasureSpec.makeMeasureSpec(width, MeasureSpec.EXACTLY),
            MeasureSpec.makeMeasureSpec(height, MeasureSpec.EXACTLY),
        )
    }
}
