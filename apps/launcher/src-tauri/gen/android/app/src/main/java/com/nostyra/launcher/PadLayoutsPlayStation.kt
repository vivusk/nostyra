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
        // L2/R2 are pressed less often, so they sit on the inner side next to the game.
        l.place(PadControl.L, 0, 8, 76, 44),
        l.place(PadControl.L2, 86, 8, 76, 44),
        r.place(PadControl.R2, 0, 8, 76, 44),
        r.place(PadControl.R, 86, 8, 76, 44),
        // Thumbs rest low in landscape: D-pad and face buttons at the bottom, sticks above them,
        // system buttons under the shoulders with Select and Start in the middle
        // so a slip from Menu or fast-forward never saves or loads.
        // Every row spans the rail's full width.
        l.place(PadControl.MENU, 0, 60, 44, 44),
        l.place(PadControl.SELECT, 50, 67, 62, 30, PadShape.PILL, 7),
        l.place(PadControl.LOAD_STATE, 118, 60, 44, 44),
        r.place(PadControl.SAVE_STATE, 0, 60, 44, 44),
        r.place(PadControl.START, 50, 67, 62, 30, PadShape.PILL, 7),
        r.place(PadControl.FAST_FORWARD, 118, 60, 44, 44),
        l.place(PadControl.STICK_L, 42, 112, 78, 78, PadShape.ROUND),
        r.place(PadControl.STICK_R, 42, 112, 78, 78, PadShape.ROUND),
        l.place(PadControl.DPAD, 0, 196, 162, 162),
        r.place(PadControl.X, 52, 196, 58, 58, PadShape.ROUND),
        r.place(PadControl.Y, 0, 248, 58, 58, PadShape.ROUND),
        r.place(PadControl.A, 104, 248, 58, 58, PadShape.ROUND),
        r.place(PadControl.B, 52, 300, 58, 58, PadShape.ROUND),
    )
}
