package com.nostyra.launcher

import android.content.SharedPreferences
import java.util.Locale

/** How far something was moved, in shares of the window: so it also fits one of another size. */
internal data class Shift(val x: Float, val y: Float) {
    companion object { val NONE = Shift(0f, 0f) }
}

internal const val MIN_PICTURE_SCALE = .5f
internal const val MAX_PICTURE_SCALE = 3f

/** What the player changed on one pad. Without changes everything lies where the layouts put it. */
internal data class PadEdits(
    val moved: Map<PadControl, Shift> = emptyMap(),
    val hidden: Set<PadControl> = emptySet(),
    val picture: Shift = Shift.NONE,
    val pictureScale: Float = 1f,
) {
    val pictureChanged get() = picture != Shift.NONE || pictureScale != 1f

    fun move(control: PadControl, shift: Shift) = copy(moved = moved + (control to shift))

    /** Menu stays: without it there is no way back to the editor. */
    fun toggle(control: PadControl) = when (control) {
        PadControl.MENU -> this
        in hidden -> copy(hidden = hidden - control)
        else -> copy(hidden = hidden + control)
    }

    fun stored(): String {
        fun number(value: Float) = String.format(Locale.ROOT, "%.5f", value)
        val parts = moved.map { (control, shift) -> "${control.name}=${number(shift.x)},${number(shift.y)}" } +
            hidden.map { "$HIDDEN=${it.name}" } +
            if (pictureChanged) listOf("$PICTURE=${number(picture.x)},${number(picture.y)},${number(pictureScale)}") else emptyList()
        return parts.joinToString(";")
    }

    companion object {
        private const val PICTURE = "picture"
        private const val HIDDEN = "hidden"

        /** Leaves out what it does not understand, for example a button of a later version. */
        fun parse(text: String?): PadEdits {
            var edits = PadEdits()
            for (part in text.orEmpty().split(';')) {
                val (name, value) = part.split('=').takeIf { it.size == 2 } ?: continue
                if (name == HIDDEN) {
                    val control = control(value) ?: continue
                    if (control !in edits.hidden) edits = edits.toggle(control)
                    continue
                }
                val numbers = value.split(',').map { it.toFloatOrNull()?.takeIf(Float::isFinite) ?: 0f }
                if (name == PICTURE && numbers.size == 3) edits = edits.copy(
                    picture = Shift(numbers[0], numbers[1]),
                    pictureScale = numbers[2].coerceIn(MIN_PICTURE_SCALE, MAX_PICTURE_SCALE),
                ) else if (numbers.size == 2) {
                    edits = edits.move(control(name) ?: continue, Shift(numbers[0], numbers[1]))
                }
            }
            return edits
        }

        private fun control(name: String) = PadControl.entries.firstOrNull { it.name == name }
    }
}

/**
 * Systems with the same pad share their changes. Each way to hold the device has its own, and so has
 * a tablet: an unfolded phone is one.
 */
internal fun padEditsKey(kind: PadKind, below: Boolean, tablet: Boolean, view: ScreenView): String {
    val way = if (below) "below" else "beside"
    val device = if (tablet) "tablet" else "phone"
    // The buttons of a Nintendo DS have other places with each choice of screens.
    return listOfNotNull(kind.name, way, device, view.name.takeIf { kind == PadKind.DS }).joinToString(":")
}

internal class PadEditsStore(private val preferences: SharedPreferences) {
    operator fun get(key: String) = PadEdits.parse(preferences.getString(key, null))

    operator fun set(key: String, edits: PadEdits) = preferences.edit().run {
        if (edits == PadEdits()) remove(key) else putString(key, edits.stored())
        apply()
    }
}

/** The box moved by [shift], but never out of the window. */
internal fun Box.shifted(shift: Shift, window: Box): Box {
    if (shift == Shift.NONE) return this
    return movedTo(left + shift.x * window.width, top + shift.y * window.height, window)
}

internal fun Box.movedTo(x: Float, y: Float, window: Box): Box {
    val newLeft = x.coerceAtMost(window.right - width).coerceAtLeast(window.left)
    val newTop = y.coerceAtMost(window.bottom - height).coerceAtLeast(window.top)
    return Box(newLeft, newTop, newLeft + width, newTop + height)
}

/** What [shifted] needs to bring this box to [target]. */
internal fun Box.shiftTo(target: Box, window: Box) = Shift(
    if (window.width > 0) (target.left - left) / window.width else 0f,
    if (window.height > 0) (target.top - top) / window.height else 0f,
)

/** What [withPicture] needs to bring the middle of this picture to that of [target]. */
internal fun Box.centerShiftTo(target: Box, window: Box) = centeredBox(this, target.width, target.height).shiftTo(target, window)

internal fun Box.overlaps(other: Box) =
    left < other.right && other.left < right && top < other.bottom && other.top < bottom

/**
 * The picture bigger or smaller and elsewhere, always whole in the window. Its area grows each way
 * as far as there is room: a wide picture goes on growing where the height is used up.
 */
internal fun ScreenFrame.withPicture(edits: PadEdits, window: Box): ScreenFrame {
    if (!edits.pictureChanged || game.width <= 0 || game.height <= 0) return this
    var width = minOf(game.width * edits.pictureScale, window.width)
    var height = minOf(game.height * edits.pictureScale, window.height)
    if (screens.isNotEmpty()) {
        // Two screens keep their places beside or below each other.
        val fit = minOf(width / game.width, height / game.height)
        width = game.width * fit
        height = game.height * fit
    }
    val area = centeredBox(game, width, height).let {
        it.movedTo(it.left + edits.picture.x * window.width, it.top + edits.picture.y * window.height, window)
    }
    val scale = area.width / game.width
    return copy(game = area, screens = screens.map {
        val left = area.left + (it.left - game.left) * scale
        val top = area.top + (it.top - game.top) * scale
        Box(left, top, left + it.width * scale, top + it.height * scale)
    })
}

private const val TOOLBAR_BUTTON = 44f
private const val TOOLBAR_BUTTON_GAP = 2f
private const val TOOLBAR_END = 8f

/** The buttons in the toolbar below the picture, from left to right. The rails have none. */
internal fun toolbarControls(kind: PadKind) = listOf(PadControl.REWIND) +
    (if (kind == PadKind.DS) listOf(PadControl.SCREEN_SIZE, PadControl.MIC) else emptyList()) +
    listOf(PadControl.SAVE_STATE, PadControl.LOAD_STATE, PadControl.MENU)

internal fun toolbarBoxes(kind: PadKind, toolbar: Box, density: Float): Map<PadControl, Box> {
    val controls = toolbarControls(kind)
    val size = TOOLBAR_BUTTON * density
    val top = toolbar.top + (toolbar.height - size) / 2
    return controls.withIndex().associate { (index, control) ->
        val after = controls.size - 1 - index
        val right = toolbar.right - (TOOLBAR_END + after * (TOOLBAR_BUTTON + TOOLBAR_BUTTON_GAP)) * density
        control to Box(right - size, top, right, top + size)
    }
}
