package com.nostyra.launcher

internal enum class PadControl(val label: String, val bit: Int? = null) {
    L("L", 10), R("R", 11), L2("L2", 12), R2("R2", 13), DPAD("D-pad"),
    X("X", 9), Y("Y", 1), A("A", 8), B("B", 0),
    SELECT("Select", 2), START("Start", 3), FAST_FORWARD("Fast-forward"), MENU("Menu");

    fun label(kind: PadKind): String = if (kind == PadKind.SNES) label else when (this) {
        L -> "L1"
        R -> "R1"
        X -> "△"
        Y -> "□"
        A -> "○"
        B -> "×"
        else -> label
    }
}

internal enum class PadShape { RECT, EDGE_LEFT, EDGE_RIGHT, ROUND, PILL }

internal data class Placement(
    val control: PadControl, val zone: Zone,
    val x: Float, val y: Float, val w: Float, val h: Float,
    val shape: PadShape = PadShape.RECT, val hitPadY: Float = 0f,
)

private fun Zone.place(
    control: PadControl, x: Int, y: Int, w: Int, h: Int,
    shape: PadShape = PadShape.RECT, hitPadY: Int = 0,
) = Placement(control, this, x.toFloat(), y.toFloat(), w.toFloat(), h.toFloat(), shape, hitPadY.toFloat())

internal fun padLayout(kind: PadKind, portrait: Boolean): List<Placement> {
    val p = Zone.PORTRAIT
    val l = Zone.LEFT_RAIL
    val r = Zone.RIGHT_RAIL
    val common = if (portrait) listOf(
        p.place(PadControl.DPAD, 22, 118, 156, 156),
        p.place(PadControl.X, 255, 111, 60, 60, PadShape.ROUND),
        p.place(PadControl.Y, 200, 166, 60, 60, PadShape.ROUND),
        p.place(PadControl.A, 310, 166, 60, 60, PadShape.ROUND),
        p.place(PadControl.B, 255, 221, 60, 60, PadShape.ROUND),
        p.place(PadControl.SELECT, 71, 349, 76, 30, PadShape.PILL, 7),
        p.place(PadControl.START, 243, 349, 76, 30, PadShape.PILL, 7),
        p.place(PadControl.FAST_FORWARD, 159, 342, 72, 44, PadShape.PILL),
    ) else listOf(
        l.place(PadControl.DPAD, 15, 146, 132, 132),
        r.place(PadControl.X, 55, 137, 52, 52, PadShape.ROUND),
        r.place(PadControl.Y, 6, 186, 52, 52, PadShape.ROUND),
        r.place(PadControl.A, 104, 186, 52, 52, PadShape.ROUND),
        r.place(PadControl.B, 55, 235, 52, 52, PadShape.ROUND),
        l.place(PadControl.SELECT, 16, 337, 76, 30, PadShape.PILL, 7),
        r.place(PadControl.START, 70, 337, 76, 30, PadShape.PILL, 7),
        r.place(PadControl.FAST_FORWARD, 14, 330, 44, 44),
        l.place(PadControl.MENU, 104, 330, 44, 44),
    )
    val shoulders = when {
        portrait && kind == PadKind.PS1 -> listOf(
            p.place(PadControl.L2, 0, 18, 80, 44, PadShape.EDGE_LEFT),
            p.place(PadControl.L, 88, 18, 72, 44),
            p.place(PadControl.R, 230, 18, 72, 44),
            p.place(PadControl.R2, 310, 18, 80, 44, PadShape.EDGE_RIGHT),
        )
        portrait -> listOf(
            p.place(PadControl.L, 0, 18, 128, 44, PadShape.EDGE_LEFT),
            p.place(PadControl.R, 262, 18, 128, 44, PadShape.EDGE_RIGHT),
        )
        kind == PadKind.PS1 -> listOf(
            l.place(PadControl.L2, 16, 12, 62, 44),
            l.place(PadControl.L, 84, 12, 62, 44),
            r.place(PadControl.R, 16, 12, 62, 44),
            r.place(PadControl.R2, 84, 12, 62, 44),
        )
        else -> listOf(l.place(PadControl.L, 16, 12, 130, 44), r.place(PadControl.R, 16, 12, 130, 44))
    }
    return common + shoulders
}
