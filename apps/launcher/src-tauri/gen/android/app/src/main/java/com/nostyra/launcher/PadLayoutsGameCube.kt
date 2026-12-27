package com.nostyra.launcher

/** GameCube: B, X and Y around a large A, as on its controller. L and R go all the way down. */
internal fun gameCubeLayout(below: Boolean): List<Placement> {
    val p = Zone.PORTRAIT
    val l = Zone.LEFT_RAIL
    val r = Zone.RIGHT_RAIL
    return if (below) listOf(
        p.place(PadControl.L2, 0, 28, 112, 48, PadShape.EDGE_LEFT),
        p.place(PadControl.R, 212, 28, 58, 44),
        p.place(PadControl.R2, 278, 28, 112, 48, PadShape.EDGE_RIGHT),
        p.place(PadControl.STICK_L, 18, 100, 150, 150, PadShape.ROUND),
        p.place(PadControl.DPAD, 42, 290, 104, 104),
        p.place(PadControl.A, 248, 150, 80, 80, PadShape.ROUND),
        p.place(PadControl.B, 188, 202, 60, 60, PadShape.ROUND),
        p.place(PadControl.X, 330, 146, 56, 56, PadShape.ROUND),
        p.place(PadControl.Y, 244, 90, 56, 56, PadShape.ROUND),
        p.place(PadControl.STICK_R, 264, 284, 104, 104, PadShape.ROUND),
        p.place(PadControl.FAST_FORWARD, 157, 300, 76, 44, PadShape.PILL),
        p.place(PadControl.START, 157, 360, 76, 30, PadShape.PILL, 7),
    ) else listOf(
        l.place(PadControl.L2, 0, 16, 162, 44),
        r.place(PadControl.R, 0, 16, 52, 44),
        r.place(PadControl.R2, 58, 16, 104, 44),
        l.place(PadControl.DPAD, 36, 120, 90, 90),
        l.place(PadControl.STICK_L, 12, 232, 138, 138, PadShape.ROUND),
        r.place(PadControl.STICK_R, 42, 118, 78, 78, PadShape.ROUND),
        r.place(PadControl.A, 44, 246, 72, 72, PadShape.ROUND),
        r.place(PadControl.B, 0, 293, 50, 50, PadShape.ROUND),
        r.place(PadControl.X, 116, 245, 46, 46, PadShape.ROUND),
        r.place(PadControl.Y, 37, 201, 46, 46, PadShape.ROUND),
    ) + systemButtons(68, select = false)
}
