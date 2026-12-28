import Foundation

/// Nintendo DS, matching Android `PadLayoutsNintendo.kt`. `below`: the controls are under the screens.
func dualScreenLayout(below: Bool, view: ScreenView) -> [Placement] {
    let p = Zone.portrait
    let l = Zone.leftRail
    let r = Zone.rightRail
    if below && view == .full {
        return [
            p.place(.l, 0, 3, 84, 38, .edgeLeft, 3),
            p.place(.r, 306, 3, 84, 38, .edgeRight, 3),
            p.place(.select, 94, 7, 64, 30, .pill, 7),
            p.place(.fastForward, 166, 0, 58, 44, .pill),
            p.place(.start, 232, 7, 64, 30, .pill, 7),
            p.place(.dpad, 14, 50, 120, 120),
        ] + faceButtons(p, 256, 50, 44, 38)
    }
    if below {
        return [
            p.place(.l, 0, 2, 110, 44, .edgeLeft),
            p.place(.r, 280, 2, 110, 44, .edgeRight),
            p.place(.select, 157, 82, 76, 30, .pill, 7),
            p.place(.start, 157, 126, 76, 30, .pill, 7),
            p.place(.fastForward, 157, 170, 76, 44, .pill),
            p.place(.dpad, 10, 68, 146, 146),
        ] + faceButtons(p, 234, 58, 56, 46)
    }
    return [
        l.place(.l, 0, 16, 106, 44),
        l.place(.screenSize, 118, 16, 44, 44),
        r.place(.mic, 0, 16, 44, 44),
        r.place(.r, 56, 16, 106, 44),
        l.place(.dpad, 0, 196, 162, 162),
    ] + systemButtons(72, left: .select) + faceButtons(r, 0, 196, 58, 52)
}

/// Nintendo 64: Z on the left shoulder, so it goes with the stick and the C buttons.
func nintendo64Layout(below: Bool) -> [Placement] {
    let p = Zone.portrait
    let l = Zone.leftRail
    let r = Zone.rightRail
    if below {
        return [
            p.place(.l2, 0, 28, 112, 48, .edgeLeft),
            p.place(.l, 120, 28, 58, 44),
            p.place(.r, 278, 28, 112, 48, .edgeRight),
            p.place(.stickL, 18, 100, 150, 150, .round),
            p.place(.dpad, 42, 290, 104, 104),
            p.place(.y, 214, 274, 64, 64, .round),
            p.place(.b, 296, 260, 80, 80, .round),
            p.place(.start, 157, 360, 76, 30, .pill, 7),
            p.place(.fastForward, 262, 354, 76, 44, .pill),
        ] + cButtons(p, 236, 94, 50, 46)
    }
    return [
        l.place(.l2, 0, 16, 104, 44),
        l.place(.l, 110, 16, 52, 44),
        r.place(.r, 0, 16, 162, 44),
        l.place(.dpad, 36, 120, 90, 90),
        l.place(.stickL, 12, 232, 138, 138, .round),
        r.place(.y, 2, 268, 62, 62, .round),
        r.place(.b, 80, 276, 80, 80, .round),
    ] + systemButtons(68) + cButtons(r, 16, 118, 46, 42)
}

/// The row under the shoulders: a slip from Menu or fast-forward never saves or loads.
/// `left` and `right`: in the middle of the rails.
func systemButtons(_ y: Int, left: PadControl? = nil, right: PadControl = .start) -> [Placement] {
    let l = Zone.leftRail
    let r = Zone.rightRail
    return [
        l.place(.menu, 0, y, 44, 44),
        l.place(.loadState, 118, y, 44, 44),
        r.place(.saveState, 0, y, 44, 44),
        r.place(right, 50, y + 7, 62, 30, .pill, 7),
        r.place(.fastForward, 118, y, 44, 44),
    ] + (left.map { [l.place($0, 50, y + 7, 62, 30, .pill, 7)] } ?? [])
}

func faceButtons(_ zone: Zone, _ x: Int, _ y: Int, _ size: Int, _ step: Int) -> [Placement] {
    diamond(zone, x, y, size, step, [.x, .y, .a, .b])
}

private func cButtons(_ zone: Zone, _ x: Int, _ y: Int, _ size: Int, _ step: Int) -> [Placement] {
    diamond(zone, x, y, size, step, [.cUp, .cLeft, .cRight, .cDown])
}

/// Top, left, right and bottom.
private func diamond(
    _ zone: Zone, _ x: Int, _ y: Int, _ size: Int, _ step: Int, _ controls: [PadControl]
) -> [Placement] {
    zip(controls, [(1, 0), (0, 1), (2, 1), (1, 2)]).map { control, at in
        zone.place(control, x + at.0 * step, y + at.1 * step, size, size, .round)
    }
}
