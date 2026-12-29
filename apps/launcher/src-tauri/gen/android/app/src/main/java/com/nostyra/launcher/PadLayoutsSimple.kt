package com.nostyra.launcher

// Consoles with a D-pad and one to six buttons. Each shows all of its own and no others; what is
// written on them is in PadLayouts.kt. The same places as in PadLayoutsSimple.swift.

private val p = Zone.PORTRAIT
private val l = Zone.LEFT_RAIL
private val r = Zone.RIGHT_RAIL

/** The row below the controls in portrait. */
private fun lowerRow(select: Boolean) = if (select) listOf(
    p.place(PadControl.SELECT, 71, 349, 76, 30, PadShape.PILL, 7),
    p.place(PadControl.FAST_FORWARD, 159, 342, 72, 44, PadShape.PILL),
    p.place(PadControl.START, 243, 349, 76, 30, PadShape.PILL, 7),
) else listOf(
    p.place(PadControl.START, 157, 349, 76, 30, PadShape.PILL, 7),
    p.place(PadControl.FAST_FORWARD, 262, 342, 76, 44, PadShape.PILL),
)

/** Nintendo Entertainment System, Game Boy and Game Boy Color. */
internal fun twoButtonLayout(portrait: Boolean) = if (portrait) listOf(
    p.place(PadControl.DPAD, 22, 118, 156, 156),
    p.place(PadControl.B, 214, 190, 74, 74, PadShape.ROUND),
    p.place(PadControl.A, 300, 146, 74, 74, PadShape.ROUND),
) + lowerRow(select = true) else listOf(
    l.place(PadControl.DPAD, 0, 188, 162, 162),
    r.place(PadControl.B, 2, 256, 74, 74, PadShape.ROUND),
    r.place(PadControl.A, 86, 208, 74, 74, PadShape.ROUND),
) + systemButtons(68, select = true)

/** Game Boy Advance. */
internal fun gameBoyAdvanceLayout(portrait: Boolean) = if (portrait) listOf(
    p.place(PadControl.DPAD, 22, 118, 156, 156),
    p.place(PadControl.B, 214, 190, 74, 74, PadShape.ROUND),
    p.place(PadControl.A, 300, 146, 74, 74, PadShape.ROUND),
    p.place(PadControl.L, 0, 18, 128, 44, PadShape.EDGE_LEFT),
    p.place(PadControl.R, 262, 18, 128, 44, PadShape.EDGE_RIGHT),
) + lowerRow(select = true) else listOf(
    l.place(PadControl.DPAD, 0, 188, 162, 162),
    r.place(PadControl.B, 2, 256, 74, 74, PadShape.ROUND),
    r.place(PadControl.A, 86, 208, 74, 74, PadShape.ROUND),
    l.place(PadControl.L, 0, 16, 162, 44),
    r.place(PadControl.R, 0, 16, 162, 44),
) + systemButtons(68, select = true)

/** Master System, Game Gear and SG-1000: 1 and 2. */
internal fun segaTwoButtonLayout(portrait: Boolean) = if (portrait) listOf(
    p.place(PadControl.DPAD, 22, 118, 156, 156),
    p.place(PadControl.B, 214, 190, 74, 74, PadShape.ROUND),
    p.place(PadControl.A, 300, 146, 74, 74, PadShape.ROUND),
) + lowerRow(select = false) else listOf(
    l.place(PadControl.DPAD, 0, 188, 162, 162),
    r.place(PadControl.B, 2, 256, 74, 74, PadShape.ROUND),
    r.place(PadControl.A, 86, 208, 74, 74, PadShape.ROUND),
) + systemButtons(68, select = false)

/** Mega Drive: X, Y and Z above A, B and C, in the curve of a thumb. */
internal fun megaDriveLayout(portrait: Boolean) = if (portrait) listOf(
    p.place(PadControl.DPAD, 22, 118, 156, 156),
    p.place(PadControl.Y, 190, 196, 60, 60, PadShape.ROUND),
    p.place(PadControl.B, 256, 186, 60, 60, PadShape.ROUND),
    p.place(PadControl.A, 322, 176, 60, 60, PadShape.ROUND),
    p.place(PadControl.L, 195, 138, 50, 50, PadShape.ROUND),
    p.place(PadControl.X, 261, 128, 50, 50, PadShape.ROUND),
    p.place(PadControl.R, 327, 118, 50, 50, PadShape.ROUND),
) + lowerRow(select = true) else listOf(
    l.place(PadControl.DPAD, 0, 188, 162, 162),
    r.place(PadControl.Y, 0, 282, 52, 52, PadShape.ROUND),
    r.place(PadControl.B, 55, 272, 52, 52, PadShape.ROUND),
    r.place(PadControl.A, 110, 262, 52, 52, PadShape.ROUND),
    r.place(PadControl.L, 3, 226, 46, 46, PadShape.ROUND),
    r.place(PadControl.X, 58, 216, 46, 46, PadShape.ROUND),
    r.place(PadControl.R, 113, 206, 46, 46, PadShape.ROUND),
) + systemButtons(68, select = true)

/** Atari 2600: a stick with one button, and the switches of the console. */
internal fun atari2600Layout(portrait: Boolean) = if (portrait) listOf(
    p.place(PadControl.DPAD, 22, 118, 156, 156),
    p.place(PadControl.B, 252, 148, 104, 104, PadShape.ROUND),
    p.place(PadControl.L, 8, 19, 78, 30, PadShape.PILL, 7),
    p.place(PadControl.L2, 92, 19, 78, 30, PadShape.PILL, 7),
    p.place(PadControl.R, 220, 19, 78, 30, PadShape.PILL, 7),
    p.place(PadControl.R2, 304, 19, 78, 30, PadShape.PILL, 7),
    p.place(PadControl.COLOUR, 50, 67, 78, 30, PadShape.PILL, 7),
    p.place(PadControl.GRAY, 262, 67, 78, 30, PadShape.PILL, 7),
) + lowerRow(select = true) else listOf(
    l.place(PadControl.DPAD, 0, 188, 162, 162),
    r.place(PadControl.B, 30, 218, 102, 102, PadShape.ROUND),
    l.place(PadControl.L, 0, 23, 78, 30, PadShape.PILL, 7),
    l.place(PadControl.L2, 84, 23, 78, 30, PadShape.PILL, 7),
    r.place(PadControl.R, 0, 23, 78, 30, PadShape.PILL, 7),
    r.place(PadControl.R2, 84, 23, 78, 30, PadShape.PILL, 7),
    l.place(PadControl.COLOUR, 42, 128, 78, 30, PadShape.PILL, 7),
    r.place(PadControl.GRAY, 42, 128, 78, 30, PadShape.PILL, 7),
) + systemButtons(68, select = true)

/** Atari 7800: two buttons, and the switches of the console. */
internal fun atari7800Layout(portrait: Boolean) = if (portrait) listOf(
    p.place(PadControl.DPAD, 22, 118, 156, 156),
    p.place(PadControl.B, 214, 190, 74, 74, PadShape.ROUND),
    p.place(PadControl.A, 300, 146, 74, 74, PadShape.ROUND),
    p.place(PadControl.L, 12, 19, 84, 30, PadShape.PILL, 7),
    p.place(PadControl.X, 153, 19, 84, 30, PadShape.PILL, 7),
    p.place(PadControl.R, 294, 19, 84, 30, PadShape.PILL, 7),
) + lowerRow(select = true) else listOf(
    l.place(PadControl.DPAD, 0, 188, 162, 162),
    r.place(PadControl.B, 2, 256, 74, 74, PadShape.ROUND),
    r.place(PadControl.A, 86, 208, 74, 74, PadShape.ROUND),
    l.place(PadControl.L, 42, 23, 78, 30, PadShape.PILL, 7),
    r.place(PadControl.R, 42, 23, 78, 30, PadShape.PILL, 7),
    r.place(PadControl.X, 42, 128, 78, 30, PadShape.PILL, 7),
) + systemButtons(68, select = true)

/** Atari Lynx: the Option buttons at the shoulders. */
internal fun lynxLayout(portrait: Boolean) = if (portrait) listOf(
    p.place(PadControl.DPAD, 22, 118, 156, 156),
    p.place(PadControl.B, 214, 190, 74, 74, PadShape.ROUND),
    p.place(PadControl.A, 300, 146, 74, 74, PadShape.ROUND),
    p.place(PadControl.L, 0, 18, 128, 44, PadShape.EDGE_LEFT),
    p.place(PadControl.R, 262, 18, 128, 44, PadShape.EDGE_RIGHT),
) + lowerRow(select = false) else listOf(
    l.place(PadControl.DPAD, 0, 188, 162, 162),
    r.place(PadControl.B, 2, 256, 74, 74, PadShape.ROUND),
    r.place(PadControl.A, 86, 208, 74, 74, PadShape.ROUND),
    l.place(PadControl.L, 0, 16, 162, 44),
    r.place(PadControl.R, 0, 16, 162, 44),
) + systemButtons(68, select = false)
