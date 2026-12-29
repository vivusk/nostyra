package com.nostyra.launcher

internal val C_BUTTONS = setOf(PadControl.C_UP, PadControl.C_DOWN, PadControl.C_LEFT, PadControl.C_RIGHT)

private const val BLUE = 0xff8fa8ff.toInt()
private const val GREEN = 0xff7fd7a8.toInt()
private const val RED = 0xffff8f8f.toInt()
internal const val YELLOW = 0xfff5c86b.toInt()

private val PLAIN_PADS = setOf(
    PadKind.MEGA_DRIVE, PadKind.MASTER_SYSTEM, PadKind.GAME_GEAR, PadKind.ATARI_2600, PadKind.ATARI_7800, PadKind.LYNX,
)

/** The buttons of a Wii Remote are plain: all in the accent of the pad. */
internal fun PadControl.color(kind: PadKind): Int = if (kind.isWii) ACCENT else if (kind in PLAIN_PADS) {
    if (this == PadControl.SELECT || this == PadControl.START) PadStyle.SOFT_TEXT else PadStyle.TEXT
} else when (this) {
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

/** For a screen reader. "Shake" alone does not say which hand. */
internal fun PadControl.spokenLabel(kind: PadKind): String = when {
    kind == PadKind.ATARI_2600 -> when (this) {
        PadControl.L -> "Left difficulty A"
        PadControl.L2 -> "Left difficulty B"
        PadControl.R -> "Right difficulty A"
        PadControl.R2 -> "Right difficulty B"
        PadControl.GRAY -> "Black and white"
        else -> label(kind)
    }
    kind == PadKind.ATARI_7800 && this == PadControl.L -> "Left difficulty, hold for A"
    kind == PadKind.ATARI_7800 && this == PadControl.R -> "Right difficulty, hold for A"
    !kind.isWii || this != PadControl.L2 && this != PadControl.R2 -> label(kind)
    this == PadControl.L2 && kind == PadKind.WII -> "Shake the Nunchuk"
    else -> "Shake the Remote"
}

/** What is written on a stick. L3 and R3 are buttons too, see [clickBit]. */
internal fun PadControl.stickLabel(kind: PadKind): String = when {
    kind == PadKind.PS1 || kind == PadKind.PS2 -> label
    kind == PadKind.WII_SIDEWAYS -> "Tilt"
    this == PadControl.STICK_R -> "C"
    else -> ""
}

/** The button that a tap on this stick presses. */
internal fun PadControl.clickBit(kind: PadKind): Int? = when {
    kind != PadKind.PS1 && kind != PadKind.PS2 -> null
    this == PadControl.STICK_L -> 14
    else -> 15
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
