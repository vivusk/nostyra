package com.nostyra.launcher

internal val C_BUTTONS = setOf(PadControl.C_UP, PadControl.C_DOWN, PadControl.C_LEFT, PadControl.C_RIGHT)

private const val BLUE = 0xff8fa8ff.toInt()
private const val GREEN = 0xff7fd7a8.toInt()
private const val RED = 0xffff8f8f.toInt()
internal const val YELLOW = 0xfff5c86b.toInt()

internal fun PadControl.color(kind: PadKind): Int = when (this) {
    PadControl.X -> when (kind) {
        PadKind.DREAMCAST -> GREEN
        PadKind.GAMECUBE -> PadStyle.TEXT
        else -> BLUE
    }
    PadControl.Y -> when (kind) {
        PadKind.DREAMCAST -> YELLOW
        PadKind.GAMECUBE -> PadStyle.TEXT
        else -> GREEN
    }
    PadControl.A -> when (kind) {
        PadKind.DREAMCAST -> BLUE
        PadKind.GAMECUBE -> GREEN
        else -> RED
    }
    PadControl.B -> when (kind) {
        // The blue A button of a Nintendo 64, the red one of a Dreamcast, a GameCube's B.
        PadKind.N64 -> BLUE
        PadKind.DREAMCAST, PadKind.GAMECUBE -> RED
        else -> YELLOW
    }
    in C_BUTTONS -> YELLOW
    PadControl.SELECT, PadControl.START -> PadStyle.SOFT_TEXT
    else -> PadStyle.TEXT
}

/** Drawn instead of the label. */
internal fun PadControl.icon(kind: PadKind): Int? = when (this) {
    PadControl.MIC -> R.drawable.ic_game_mic
    PadControl.C_UP -> R.drawable.ic_c_up
    PadControl.C_DOWN -> R.drawable.ic_c_down
    PadControl.C_LEFT -> R.drawable.ic_c_left
    PadControl.C_RIGHT -> R.drawable.ic_c_right
    else -> if (!kind.looksLikePlayStation) null else when (this) {
        PadControl.X -> R.drawable.ic_ps_triangle
        PadControl.Y -> R.drawable.ic_ps_square
        PadControl.A -> R.drawable.ic_ps_circle
        PadControl.B -> R.drawable.ic_ps_cross
        else -> null
    }
}
