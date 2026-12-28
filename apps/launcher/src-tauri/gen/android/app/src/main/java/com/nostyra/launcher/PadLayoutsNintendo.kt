package com.nostyra.launcher

/** Nintendo DS. [below]: the controls are under the screens. */
internal fun dualScreenLayout(below: Boolean, view: ScreenView): List<Placement> {
    val p = Zone.PORTRAIT
    val l = Zone.LEFT_RAIL
    val r = Zone.RIGHT_RAIL
    return when {
        below && view == ScreenView.FULL -> listOf(
            p.place(PadControl.L, 0, 3, 84, 38, PadShape.EDGE_LEFT, 3),
            p.place(PadControl.R, 306, 3, 84, 38, PadShape.EDGE_RIGHT, 3),
            p.place(PadControl.SELECT, 94, 7, 64, 30, PadShape.PILL, 7),
            p.place(PadControl.FAST_FORWARD, 166, 0, 58, 44, PadShape.PILL),
            p.place(PadControl.START, 232, 7, 64, 30, PadShape.PILL, 7),
            p.place(PadControl.DPAD, 14, 50, 120, 120),
        ) + faceButtons(p, 256, 50, 44, 38)
        below -> listOf(
            p.place(PadControl.L, 0, 2, 110, 44, PadShape.EDGE_LEFT),
            p.place(PadControl.R, 280, 2, 110, 44, PadShape.EDGE_RIGHT),
            p.place(PadControl.SELECT, 157, 82, 76, 30, PadShape.PILL, 7),
            p.place(PadControl.START, 157, 126, 76, 30, PadShape.PILL, 7),
            p.place(PadControl.FAST_FORWARD, 157, 170, 76, 44, PadShape.PILL),
            p.place(PadControl.DPAD, 10, 68, 146, 146),
        ) + faceButtons(p, 234, 58, 56, 46)
        else -> listOf(
            l.place(PadControl.L, 0, 16, 106, 44),
            l.place(PadControl.SCREEN_SIZE, 118, 16, 44, 44),
            r.place(PadControl.MIC, 0, 16, 44, 44),
            r.place(PadControl.R, 56, 16, 106, 44),
            l.place(PadControl.DPAD, 0, 196, 162, 162),
        ) + systemButtons(72, select = true) + faceButtons(r, 0, 196, 58, 52)
    }
}

/** Nintendo 64: Z on the left shoulder, so it goes with the stick and the C buttons. */
internal fun nintendo64Layout(below: Boolean): List<Placement> {
    val p = Zone.PORTRAIT
    val l = Zone.LEFT_RAIL
    val r = Zone.RIGHT_RAIL
    return if (below) listOf(
        p.place(PadControl.L2, 0, 28, 112, 48, PadShape.EDGE_LEFT),
        p.place(PadControl.L, 120, 28, 58, 44),
        p.place(PadControl.R, 278, 28, 112, 48, PadShape.EDGE_RIGHT),
        p.place(PadControl.STICK_L, 18, 100, 150, 150, PadShape.ROUND),
        p.place(PadControl.DPAD, 42, 290, 104, 104),
        p.place(PadControl.Y, 214, 274, 64, 64, PadShape.ROUND),
        p.place(PadControl.B, 296, 260, 80, 80, PadShape.ROUND),
        p.place(PadControl.START, 157, 360, 76, 30, PadShape.PILL, 7),
        p.place(PadControl.FAST_FORWARD, 262, 354, 76, 44, PadShape.PILL),
    ) + cButtons(p, 236, 94, 50, 46) else listOf(
        l.place(PadControl.L2, 0, 16, 104, 44),
        l.place(PadControl.L, 110, 16, 52, 44),
        r.place(PadControl.R, 0, 16, 162, 44),
        l.place(PadControl.DPAD, 36, 120, 90, 90),
        l.place(PadControl.STICK_L, 12, 232, 138, 138, PadShape.ROUND),
        r.place(PadControl.Y, 2, 268, 62, 62, PadShape.ROUND),
        r.place(PadControl.B, 80, 276, 80, 80, PadShape.ROUND),
    ) + systemButtons(68, select = false) + cButtons(r, 16, 118, 46, 42)
}

/** The row under the shoulders: a slip from Menu or fast-forward never saves or loads. */
internal fun systemButtons(y: Int, select: Boolean) =
    systemButtons(y, if (select) PadControl.SELECT else null, PadControl.START)

/** [left] and [right]: what is in the middle of each rail. */
internal fun systemButtons(y: Int, left: PadControl?, right: PadControl): List<Placement> {
    val l = Zone.LEFT_RAIL
    val r = Zone.RIGHT_RAIL
    return listOfNotNull(
        l.place(PadControl.MENU, 0, y, 44, 44),
        left?.let { l.place(it, 50, y + 7, 62, 30, PadShape.PILL, 7) },
        l.place(PadControl.LOAD_STATE, 118, y, 44, 44),
        r.place(PadControl.SAVE_STATE, 0, y, 44, 44),
        r.place(right, 50, y + 7, 62, 30, PadShape.PILL, 7),
        r.place(PadControl.FAST_FORWARD, 118, y, 44, 44),
    )
}

internal fun faceButtons(zone: Zone, x: Int, y: Int, size: Int, step: Int) =
    diamond(zone, x, y, size, step, PadControl.X, PadControl.Y, PadControl.A, PadControl.B)

private fun cButtons(zone: Zone, x: Int, y: Int, size: Int, step: Int) =
    diamond(zone, x, y, size, step, PadControl.C_UP, PadControl.C_LEFT, PadControl.C_RIGHT, PadControl.C_DOWN)

private fun diamond(
    zone: Zone, x: Int, y: Int, size: Int, step: Int,
    top: PadControl, left: PadControl, right: PadControl, bottom: PadControl,
) = listOf(
    zone.place(top, x + step, y, size, size, PadShape.ROUND),
    zone.place(left, x, y + step, size, size, PadShape.ROUND),
    zone.place(right, x + 2 * step, y + step, size, size, PadShape.ROUND),
    zone.place(bottom, x + step, y + 2 * step, size, size, PadShape.ROUND),
)
