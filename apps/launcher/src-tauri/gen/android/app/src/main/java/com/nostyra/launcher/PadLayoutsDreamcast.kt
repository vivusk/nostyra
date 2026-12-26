package com.nostyra.launcher

/** Dreamcast: the large stick of the Nintendo 64 with four face buttons. L and R go all the way down. */
internal fun dreamcastLayout(below: Boolean): List<Placement> {
    val p = Zone.PORTRAIT
    val l = Zone.LEFT_RAIL
    val r = Zone.RIGHT_RAIL
    return if (below) listOf(
        p.place(PadControl.L2, 0, 28, 112, 48, PadShape.EDGE_LEFT),
        p.place(PadControl.R2, 278, 28, 112, 48, PadShape.EDGE_RIGHT),
        p.place(PadControl.STICK_L, 18, 100, 150, 150, PadShape.ROUND),
        p.place(PadControl.DPAD, 42, 290, 104, 104),
        p.place(PadControl.START, 157, 360, 76, 30, PadShape.PILL, 7),
        p.place(PadControl.FAST_FORWARD, 262, 354, 76, 44, PadShape.PILL),
    ) + faceButtons(p, 200, 90, 60, 55) else listOf(
        l.place(PadControl.L2, 0, 16, 162, 44),
        r.place(PadControl.R2, 0, 16, 162, 44),
        l.place(PadControl.DPAD, 36, 120, 90, 90),
        l.place(PadControl.STICK_L, 12, 232, 138, 138, PadShape.ROUND),
    ) + systemButtons(68, select = false) + faceButtons(r, 0, 196, 58, 52)
}
