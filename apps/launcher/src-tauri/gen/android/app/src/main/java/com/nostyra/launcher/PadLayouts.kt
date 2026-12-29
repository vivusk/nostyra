package com.nostyra.launcher

internal enum class PadControl(val label: String, val bit: Int? = null) {
    L("L", 10), R("R", 11), L2("L2", 12), R2("R2", 13), DPAD("D-pad"),
    X("X", 9), Y("Y", 1), A("A", 8), B("B", 0),
    STICK_L("L3"), STICK_R("R3"),
    SELECT("Select", 2), START("Start", 3), FAST_FORWARD("Fast-forward"), MENU("Menu"),
    SAVE_STATE("Quick save"), LOAD_STATE("Quick load"),
    SCREEN_SIZE("Screen sizes"), REWIND("Rewind"), MIC("Blow into the microphone", 14), HOME("Home", 15),
    // Switches of an Atari 2600.
    COLOUR("Colour", 14), GRAY("B/W", 15),
    // The C buttons lie above the bits of a RetroPad; mobile_touch_controls.rs knows them.
    C_UP("C up", 16), C_DOWN("C down", 17), C_LEFT("C left", 18), C_RIGHT("C right", 19);

    fun label(kind: PadKind): String = when (kind) {
        PadKind.SNES, PadKind.TWO_BUTTONS, PadKind.GBA, PadKind.DS -> label
        PadKind.MEGA_DRIVE -> when (this) {
            Y -> "A"
            B -> "B"
            A -> "C"
            L -> "X"
            X -> "Y"
            R -> "Z"
            SELECT -> "Mode"
            else -> label
        }
        PadKind.MASTER_SYSTEM, PadKind.GAME_GEAR -> when (this) {
            B -> "1"
            A -> "2"
            START -> if (kind == PadKind.MASTER_SYSTEM) "Pause" else label
            else -> label
        }
        PadKind.ATARI_2600 -> when (this) {
            B -> "Fire"
            START -> "Reset"
            L -> "Left A"
            L2 -> "Left B"
            R -> "Right A"
            R2 -> "Right B"
            else -> label
        }
        PadKind.ATARI_7800 -> when (this) {
            B -> "1"
            A -> "2"
            X -> "Reset"
            START -> "Pause"
            L -> "Left diff"
            R -> "Right diff"
            else -> label
        }
        PadKind.LYNX -> when (this) {
            L -> "Option 1"
            R -> "Option 2"
            START -> "Pause"
            else -> label
        }
        PadKind.PS1, PadKind.PS2, PadKind.PSP -> when (this) {
            L -> if (kind == PadKind.PSP) label else "L1"
            R -> if (kind == PadKind.PSP) label else "R1"
            X -> "△"
            Y -> "□"
            A -> "○"
            B -> "×"
            else -> label
        }
        PadKind.N64 -> when (this) {
            L2 -> "Z"
            B -> "A"
            Y -> "B"
            else -> label
        }
        // A RetroPad has the letters of the SNES, on other sides than here.
        PadKind.DREAMCAST -> when (this) {
            L2 -> "L"
            R2 -> "R"
            X -> "Y"
            Y -> "X"
            A -> "B"
            B -> "A"
            else -> label
        }
        PadKind.GAMECUBE -> when (this) {
            L2 -> "L"
            R2 -> "R"
            R -> "Z"
            else -> label
        }
        PadKind.WII, PadKind.WII_REMOTE, PadKind.WII_SIDEWAYS -> wiiLabel(sideways = kind == PadKind.WII_SIDEWAYS)
    }
}

internal enum class PadShape { RECT, EDGE_LEFT, EDGE_RIGHT, ROUND, PILL }

internal data class Placement(
    val control: PadControl, val zone: Zone,
    val x: Float, val y: Float, val w: Float, val h: Float,
    val shape: PadShape = PadShape.RECT, val hitPadY: Float = 0f,
)

internal fun Zone.place(
    control: PadControl, x: Int, y: Int, w: Int, h: Int,
    shape: PadShape = PadShape.RECT, hitPadY: Int = 0,
) = Placement(control, this, x.toFloat(), y.toFloat(), w.toFloat(), h.toFloat(), shape, hitPadY.toFloat())

/** [portrait]: the controls are below the picture. [view] matters to consoles with two screens. */
internal fun padLayout(kind: PadKind, portrait: Boolean, view: ScreenView = ScreenView.EQUAL): List<Placement> {
    when (kind) {
        PadKind.PS1, PadKind.PS2 -> return playStationLayout(portrait)
        PadKind.DS -> return dualScreenLayout(portrait, view)
        PadKind.N64 -> return nintendo64Layout(portrait)
        PadKind.DREAMCAST -> return dreamcastLayout(portrait)
        PadKind.PSP -> return pspLayout(portrait)
        PadKind.GAMECUBE -> return gameCubeLayout(portrait)
        PadKind.WII -> return wiiUprightLayout(portrait, nunchuk = true)
        PadKind.WII_REMOTE -> return wiiUprightLayout(portrait, nunchuk = false)
        PadKind.WII_SIDEWAYS -> return wiiSidewaysLayout(portrait)
        PadKind.TWO_BUTTONS -> return twoButtonLayout(portrait)
        PadKind.GBA -> return gameBoyAdvanceLayout(portrait)
        PadKind.MEGA_DRIVE -> return megaDriveLayout(portrait)
        PadKind.MASTER_SYSTEM, PadKind.GAME_GEAR -> return segaTwoButtonLayout(portrait)
        PadKind.ATARI_2600 -> return atari2600Layout(portrait)
        PadKind.ATARI_7800 -> return atari7800Layout(portrait)
        PadKind.LYNX -> return lynxLayout(portrait)
        PadKind.SNES -> {}
    }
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
        // Thumbs rest low in landscape: the D-pad and face buttons sit at the bottom, the rarely
        // used system buttons under the shoulders, Select and Start in the middle
        // so a slip from Menu or fast-forward never saves or loads.
        // Every row spans the rail's full width.
        l.place(PadControl.DPAD, 0, 188, 162, 162),
        r.place(PadControl.X, 52, 188, 58, 58, PadShape.ROUND),
        r.place(PadControl.Y, 0, 240, 58, 58, PadShape.ROUND),
        r.place(PadControl.A, 104, 240, 58, 58, PadShape.ROUND),
        r.place(PadControl.B, 52, 292, 58, 58, PadShape.ROUND),
        l.place(PadControl.MENU, 0, 68, 44, 44),
        l.place(PadControl.SELECT, 50, 75, 62, 30, PadShape.PILL, 7),
        l.place(PadControl.LOAD_STATE, 118, 68, 44, 44),
        r.place(PadControl.SAVE_STATE, 0, 68, 44, 44),
        r.place(PadControl.START, 50, 75, 62, 30, PadShape.PILL, 7),
        r.place(PadControl.FAST_FORWARD, 118, 68, 44, 44),
    )
    val shoulders = if (portrait) listOf(
        p.place(PadControl.L, 0, 18, 128, 44, PadShape.EDGE_LEFT),
        p.place(PadControl.R, 262, 18, 128, 44, PadShape.EDGE_RIGHT),
    ) else listOf(l.place(PadControl.L, 0, 16, 162, 44), r.place(PadControl.R, 0, 16, 162, 44))
    return common + shoulders
}
