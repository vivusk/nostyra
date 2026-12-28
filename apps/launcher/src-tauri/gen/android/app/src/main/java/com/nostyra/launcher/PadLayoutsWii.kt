package com.nostyra.launcher

/**
 * Wii Remote held upright, with the Nunchuk in the other hand or alone. The Nunchuk's stick,
 * C, Z and shaking are on the left, what the thumb and finger on the Remote do is on the right.
 */
internal fun wiiUprightLayout(below: Boolean, nunchuk: Boolean): List<Placement> {
    val p = Zone.PORTRAIT
    val l = Zone.LEFT_RAIL
    val r = Zone.RIGHT_RAIL
    val left = when {
        !nunchuk -> listOf(if (below) p.place(PadControl.DPAD, 22, 118, 156, 156) else l.place(PadControl.DPAD, 0, 188, 162, 162))
        below -> listOf(
            p.place(PadControl.Y, 0, 28, 112, 48, PadShape.EDGE_LEFT),
            p.place(PadControl.X, 120, 28, 58, 44),
            p.place(PadControl.STICK_L, 18, 100, 150, 150, PadShape.ROUND),
            p.place(PadControl.L2, 160, 236, 56, 56, PadShape.ROUND),
            p.place(PadControl.DPAD, 42, 290, 104, 104),
        )
        else -> listOf(
            l.place(PadControl.Y, 0, 16, 104, 44),
            l.place(PadControl.X, 110, 16, 52, 44),
            l.place(PadControl.DPAD, 18, 120, 86, 86),
            l.place(PadControl.L2, 112, 186, 48, 48, PadShape.ROUND),
            l.place(PadControl.STICK_L, 12, 232, 138, 138, PadShape.ROUND),
        )
    }
    return left + if (below) listOf(
        p.place(PadControl.B, 278, 28, 112, 48, PadShape.EDGE_RIGHT),
        p.place(PadControl.A, 270, 104, 90, 90, PadShape.ROUND),
        p.place(PadControl.R2, 190, 150, 72, 72, PadShape.ROUND),
        p.place(PadControl.START, 262, 214, 52, 52, PadShape.ROUND),
        p.place(PadControl.SELECT, 326, 214, 52, 52, PadShape.ROUND),
        p.place(PadControl.L, 170, 304, 56, 30, PadShape.PILL, 7),
        p.place(PadControl.HOME, 238, 304, 64, 30, PadShape.PILL, 7),
        p.place(PadControl.R, 314, 304, 56, 30, PadShape.PILL, 7),
        p.place(PadControl.FAST_FORWARD, 262, 354, 76, 44, PadShape.PILL),
    ) else listOf(
        r.place(PadControl.B, 0, 16, 162, 44),
        r.place(PadControl.HOME, 50, 121, 62, 30, PadShape.PILL, 7),
        r.place(PadControl.START, 22, 160, 50, 50, PadShape.ROUND),
        r.place(PadControl.SELECT, 90, 160, 50, 50, PadShape.ROUND),
        r.place(PadControl.R2, 0, 238, 64, 64, PadShape.ROUND),
        r.place(PadControl.A, 70, 268, 88, 88, PadShape.ROUND),
    ) + systemButtons(68, PadControl.L, PadControl.R)
}

/** Wii Remote in both hands: 1 and 2 under the right thumb, and a stick that turns it like a wheel. */
internal fun wiiSidewaysLayout(below: Boolean): List<Placement> {
    val p = Zone.PORTRAIT
    val l = Zone.LEFT_RAIL
    val r = Zone.RIGHT_RAIL
    return if (below) listOf(
        p.place(PadControl.L2, 0, 18, 128, 44, PadShape.EDGE_LEFT),
        p.place(PadControl.R2, 262, 18, 128, 44, PadShape.EDGE_RIGHT),
        p.place(PadControl.DPAD, 22, 118, 156, 156),
        p.place(PadControl.X, 226, 116, 52, 52, PadShape.ROUND),
        p.place(PadControl.Y, 306, 116, 52, 52, PadShape.ROUND),
        p.place(PadControl.B, 206, 190, 72, 72, PadShape.ROUND),
        p.place(PadControl.A, 296, 190, 72, 72, PadShape.ROUND),
        p.place(PadControl.SELECT, 16, 304, 56, 30, PadShape.PILL, 7),
        p.place(PadControl.HOME, 80, 304, 64, 30, PadShape.PILL, 7),
        p.place(PadControl.START, 152, 304, 56, 30, PadShape.PILL, 7),
        p.place(PadControl.FAST_FORWARD, 76, 354, 72, 44, PadShape.PILL),
        p.place(PadControl.STICK_R, 256, 280, 104, 104, PadShape.ROUND),
    ) else listOf(
        l.place(PadControl.L2, 0, 16, 162, 44),
        r.place(PadControl.R2, 0, 16, 162, 44),
        l.place(PadControl.HOME, 50, 126, 62, 30, PadShape.PILL, 7),
        l.place(PadControl.DPAD, 0, 188, 162, 162),
        r.place(PadControl.STICK_R, 42, 116, 78, 78, PadShape.ROUND),
        r.place(PadControl.X, 18, 204, 48, 48, PadShape.ROUND),
        r.place(PadControl.Y, 96, 204, 48, 48, PadShape.ROUND),
        r.place(PadControl.B, 0, 270, 76, 76, PadShape.ROUND),
        r.place(PadControl.A, 86, 262, 76, 76, PadShape.ROUND),
    ) + systemButtons(68, PadControl.SELECT, PadControl.START)
}

/** What a button of the Remote or the Nunchuk is called, where a RetroPad has it in the core. */
internal fun PadControl.wiiLabel(sideways: Boolean): String = when (this) {
    PadControl.A -> if (sideways) "2" else "A"
    PadControl.B -> if (sideways) "1" else "B"
    PadControl.X -> if (sideways) "A" else "C"
    PadControl.Y -> if (sideways) "B" else "Z"
    PadControl.START -> if (sideways) "+" else "1"
    PadControl.SELECT -> if (sideways) "−" else "2"
    PadControl.L -> "−"
    PadControl.R -> "+"
    PadControl.L2, PadControl.R2 -> "Shake"
    else -> label
}
