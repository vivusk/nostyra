package com.nostyra.launcher

internal fun playStationLayout(portrait: Boolean): List<Placement> {
    val p = Zone.PORTRAIT
    val l = Zone.LEFT_RAIL
    val r = Zone.RIGHT_RAIL
    return if (portrait) listOf(
        p.place(PadControl.L2, 0, 6, 80, 44, PadShape.EDGE_LEFT),
        p.place(PadControl.L, 88, 6, 72, 44),
        p.place(PadControl.R, 230, 6, 72, 44),
        p.place(PadControl.R2, 310, 6, 80, 44, PadShape.EDGE_RIGHT),
        p.place(PadControl.DPAD, 22, 70, 156, 156),
        p.place(PadControl.X, 255, 63, 60, 60, PadShape.ROUND),
        p.place(PadControl.Y, 200, 118, 60, 60, PadShape.ROUND),
        p.place(PadControl.A, 310, 118, 60, 60, PadShape.ROUND),
        p.place(PadControl.B, 255, 173, 60, 60, PadShape.ROUND),
        p.place(PadControl.STICK_L, 36, 258, 104, 104, PadShape.ROUND),
        p.place(PadControl.STICK_R, 250, 258, 104, 104, PadShape.ROUND),
        p.place(PadControl.SELECT, 157, 258, 76, 30, PadShape.PILL, 5),
        p.place(PadControl.START, 157, 298, 76, 30, PadShape.PILL, 5),
        p.place(PadControl.FAST_FORWARD, 157, 338, 76, 44, PadShape.PILL),
    ) else listOf(
        l.place(PadControl.L2, 16, 12, 62, 44),
        l.place(PadControl.L, 84, 12, 62, 44),
        r.place(PadControl.R, 16, 12, 62, 44),
        r.place(PadControl.R2, 84, 12, 62, 44),
        l.place(PadControl.DPAD, 19, 68, 124, 124),
        r.place(PadControl.X, 57, 64, 48, 48, PadShape.ROUND),
        r.place(PadControl.Y, 15, 106, 48, 48, PadShape.ROUND),
        r.place(PadControl.A, 99, 106, 48, 48, PadShape.ROUND),
        r.place(PadControl.B, 57, 148, 48, 48, PadShape.ROUND),
        l.place(PadControl.STICK_L, 39, 208, 84, 84, PadShape.ROUND),
        r.place(PadControl.STICK_R, 39, 208, 84, 84, PadShape.ROUND),
        l.place(PadControl.SELECT, 16, 341, 72, 30, PadShape.PILL, 7),
        r.place(PadControl.START, 74, 341, 72, 30, PadShape.PILL, 7),
        r.place(PadControl.FAST_FORWARD, 12, 334, 44, 44),
        l.place(PadControl.MENU, 102, 334, 44, 44),
    )
}
