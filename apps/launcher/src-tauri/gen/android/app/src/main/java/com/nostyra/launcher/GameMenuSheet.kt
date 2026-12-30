package com.nostyra.launcher

import android.app.Activity
import android.app.Dialog
import android.content.Context
import android.content.res.ColorStateList
import android.content.res.Configuration
import android.graphics.Color
import android.graphics.Typeface
import android.graphics.drawable.ColorDrawable
import android.graphics.drawable.Drawable
import android.graphics.drawable.GradientDrawable
import android.graphics.drawable.StateListDrawable
import android.text.TextUtils
import android.util.TypedValue
import android.view.Gravity
import android.view.KeyEvent
import android.view.View
import android.view.Window
import android.view.WindowManager
import android.view.animation.DecelerateInterpolator
import android.widget.FrameLayout
import android.widget.ImageView
import android.widget.LinearLayout
import android.widget.ScrollView
import android.widget.TextView
import androidx.core.view.WindowCompat
import androidx.core.view.WindowInsetsCompat
import androidx.core.view.WindowInsetsControllerCompat
import kotlin.math.roundToInt

/**
 * Golden-ratio rhythm shared with the launcher's phone layout (design-tokens.css): Fibonacci
 * steps, each ≈ the previous × φ. XS/SM inside a control, MD between related items, LG
 * between groups. CONTROL is the height of every full-width row, TILE of the save/load tiles.
 */
internal object Phi {
    const val XXS = 3
    const val XS = 5
    const val SM = 8
    const val MD = 13
    const val LG = 21
    const val XL = 34
    const val XXL = 55
    const val CONTROL = 55
    const val TILE = 89
    const val GOLDEN = 1.618f
}

internal object MenuStyle {
    const val SCRIM = 0xc7080910.toInt()
    const val CARD = 0xff14161f.toInt()
    const val DANGER = 0xffff7a85.toInt()
    const val DANGER_FILL = 0x1fff7a85
    const val ON_ACCENT = 0xff0d0e14.toInt()
    const val DISABLED_ALPHA = .4f

    // The launcher's brand accent (--color-accent).
    const val NOSTYRA = 0xff8c7dff.toInt()
    const val NOSTYRA_FILL = 0x298c7dff
    const val NOSTYRA_PRESSED = 0x528c7dff
}

/** A full-window dialog with a dimmed backdrop and a centered card. A confirms, B or Start closes. */
internal class MenuSheet(activity: Activity, onDismiss: () -> Unit) {
    val dialog = Dialog(activity, android.R.style.Theme_Translucent_NoTitleBar).apply {
        requestWindowFeature(Window.FEATURE_NO_TITLE)
        window?.apply {
            setBackgroundDrawable(ColorDrawable(Color.TRANSPARENT))
            setLayout(WindowManager.LayoutParams.MATCH_PARENT, WindowManager.LayoutParams.MATCH_PARENT)
            attributes = attributes.apply {
                layoutInDisplayCutoutMode = activity.window.attributes.layoutInDisplayCutoutMode
            }
        }
        setOnKeyListener { _, keyCode, event -> handleKey(keyCode, event) }
        setOnDismissListener { onDismiss() }
    }

    val context: Context get() = dialog.context

    fun dismiss() = dialog.dismiss()

    /** Replaces the content; keeps the focused control when the new content has one with the same id. */
    fun setContent(content: MenuContent, animate: Boolean) {
        val focused = dialog.currentFocus?.id ?: View.NO_ID
        dialog.setContentView(content.root)
        dialog.window?.let { window ->
            // Match the game window, which hides the system bars in landscape.
            WindowCompat.getInsetsController(window, window.decorView).apply {
                systemBarsBehavior = WindowInsetsControllerCompat.BEHAVIOR_SHOW_TRANSIENT_BARS_BY_SWIPE
                if (content.wide) hide(WindowInsetsCompat.Type.systemBars())
                else show(WindowInsetsCompat.Type.systemBars())
            }
        }
        if (animate) {
            content.root.alpha = 0f
            content.root.animate().alpha(1f).setDuration(140).start()
            content.card.scaleX = .94f
            content.card.scaleY = .94f
            content.card.animate().scaleX(1f).scaleY(1f).setDuration(180)
                .setInterpolator(DecelerateInterpolator()).start()
        }
        val restored = focused != View.NO_ID && content.root.findViewById<View>(focused)?.requestFocus() == true
        if (!restored) content.initialFocus.requestFocus()
    }

    fun show() = dialog.show()

    private fun handleKey(keyCode: Int, event: KeyEvent): Boolean {
        val handled = keyCode == KeyEvent.KEYCODE_BUTTON_A || keyCode == KeyEvent.KEYCODE_BUTTON_B ||
            keyCode == KeyEvent.KEYCODE_BUTTON_START
        if (!handled || event.action != KeyEvent.ACTION_UP) return handled
        if (keyCode == KeyEvent.KEYCODE_BUTTON_A) dialog.currentFocus?.performClick() else dialog.dismiss()
        return true
    }
}

internal class MenuContent(val root: View, val card: View, val initialFocus: View, val wide: Boolean)

/** View builders shared by the in-game sheets. */
internal class MenuViews(val context: Context) {
    val accent = MenuStyle.NOSTYRA
    private val density = context.resources.displayMetrics.density
    val wide = context.resources.configuration.orientation == Configuration.ORIENTATION_LANDSCAPE
    private var nextId = 1
    fun dp(value: Number) = (value.toFloat() * density).roundToInt()
    fun newId() = nextId++

    /** Width of the card: one column in portrait, a wider two-column card in landscape. */
    fun cardWidth(): Int {
        val screen = context.resources.displayMetrics.widthPixels
        return if (wide) minOf(screen - dp(Phi.XXL * 2), dp(680)) else minOf(screen - dp(Phi.LG * 2), dp(400))
    }

    fun card(vertical: Boolean) = LinearLayout(context).apply {
        orientation = if (vertical) LinearLayout.VERTICAL else LinearLayout.HORIZONTAL
        background = GradientDrawable().apply {
            setColor(MenuStyle.CARD)
            cornerRadius = dp(Phi.LG).toFloat()
            setStroke(dp(1), PadStyle.BORDER)
        }
        setPadding(dp(Phi.LG), dp(Phi.LG), dp(Phi.LG), dp(Phi.LG))
        elevation = dp(24).toFloat()
        // Swallow taps so they don't reach the backdrop.
        isClickable = true
    }

    /** Backdrop that closes the sheet when tapped outside the card. */
    fun content(card: View, initialFocus: View, outside: () -> Unit): MenuContent {
        val root = FrameLayout(context).apply {
            setBackgroundColor(MenuStyle.SCRIM)
            fitsSystemWindows = true
            val edge = dp(if (wide) Phi.SM else Phi.LG)
            setPadding(dp(Phi.LG), edge, dp(Phi.LG), edge)
            setOnClickListener { outside() }
            val scroll = ScrollView(context).apply {
                isVerticalScrollBarEnabled = false
                overScrollMode = View.OVER_SCROLL_NEVER
                addView(FrameLayout(context).apply {
                    addView(card, FrameLayout.LayoutParams(cardWidth(), FrameLayout.LayoutParams.WRAP_CONTENT))
                })
            }
            addView(scroll, FrameLayout.LayoutParams(
                FrameLayout.LayoutParams.WRAP_CONTENT, FrameLayout.LayoutParams.WRAP_CONTENT, Gravity.CENTER,
            ))
        }
        return MenuContent(root, card, initialFocus, wide)
    }

    fun closeButton(description: String, click: () -> Unit) = ImageView(context).apply {
        id = newId()
        setImageResource(R.drawable.ic_game_close)
        imageTintList = ColorStateList.valueOf(MenuStyle.NOSTYRA)
        scaleType = ImageView.ScaleType.CENTER
        background = surface(
            MenuStyle.NOSTYRA_FILL, dp(20), pressed = MenuStyle.NOSTYRA_PRESSED, focusStroke = MenuStyle.NOSTYRA,
        )
        contentDescription = description
        isFocusable = true
        setOnClickListener { click() }
        layoutParams = LinearLayout.LayoutParams(dp(40), dp(40))
    }

    fun title(eyebrow: String, heading: String, detail: String?) = LinearLayout(context).apply {
        orientation = LinearLayout.VERTICAL
        addView(text(eyebrow, 11f, accent, bold = true).apply { letterSpacing = .18f })
        addView(text(heading, 26f, PadStyle.TEXT, bold = true).apply { setPadding(0, dp(Phi.XXS), 0, 0) })
        detail?.let { addView(text(it, 13f, PadStyle.SOFT_TEXT).apply { setPadding(0, dp(Phi.XS), 0, 0) }) }
    }

    /** A title on the left and a close button pinned to the top right. */
    fun titleRow(title: View, close: View) = LinearLayout(context).apply {
        addView(title, LinearLayout.LayoutParams(0, LinearLayout.LayoutParams.WRAP_CONTENT, 1f))
        addView(close)
    }

    fun row(background: Drawable) = LinearLayout(context).apply {
        id = newId()
        gravity = Gravity.CENTER_VERTICAL
        this.background = background
        isFocusable = true
        isClickable = true
    }

    fun fullWidth(height: Int) = LinearLayout.LayoutParams(LinearLayout.LayoutParams.MATCH_PARENT, height)

    fun text(value: String, size: Float, color: Int, bold: Boolean = false) = TextView(context).apply {
        text = value
        setTextSize(TypedValue.COMPLEX_UNIT_SP, size)
        setTextColor(color)
        if (bold) typeface = Typeface.DEFAULT_BOLD
        setSingleLine()
        ellipsize = TextUtils.TruncateAt.END
        includeFontPadding = false
    }

    fun icon(id: Int, color: Int, size: Int) = ImageView(context).apply {
        setImageResource(id)
        imageTintList = ColorStateList.valueOf(color)
        layoutParams = LinearLayout.LayoutParams(dp(size), dp(size))
        importantForAccessibility = View.IMPORTANT_FOR_ACCESSIBILITY_NO
    }

    fun rounded(fill: Int, radius: Int, stroke: Int? = null, strokeWidth: Int = 2) = GradientDrawable().apply {
        setColor(fill)
        cornerRadius = radius.toFloat()
        if (stroke != null) setStroke(dp(strokeWidth), stroke)
    }

    /** Rounded fill that darkens when pressed and shows an outline under controller focus. */
    fun surface(
        fill: Int, radius: Int, pressed: Int = PadStyle.PRESSED, focusStroke: Int = accent, stroke: Int? = null,
    ) = StateListDrawable().apply {
        addState(intArrayOf(android.R.attr.state_pressed), rounded(pressed, radius, stroke))
        addState(intArrayOf(android.R.attr.state_focused), rounded(fill, radius, focusStroke))
        addState(intArrayOf(), rounded(fill, radius, stroke))
    }
}
