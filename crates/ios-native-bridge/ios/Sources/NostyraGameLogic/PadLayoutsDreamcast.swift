import Foundation

/// Dreamcast, matching Android `PadLayoutsDreamcast.kt`: the large stick of the Nintendo 64 with four
/// face buttons. L and R go all the way down.
func dreamcastLayout(below: Bool) -> [Placement] {
    stickAndFaceButtons(below: below, left: .l2, right: .r2, select: false)
}

/// One large stick, a small D-pad, four face buttons and two shoulder buttons.
func stickAndFaceButtons(below: Bool, left: PadControl, right: PadControl, select: Bool) -> [Placement] {
    let p = Zone.portrait
    let l = Zone.leftRail
    let r = Zone.rightRail
    if below {
        return [
            p.place(left, 0, 28, 112, 48, .edgeLeft),
            p.place(right, 278, 28, 112, 48, .edgeRight),
            p.place(.stickL, 18, 100, 150, 150, .round),
            p.place(.dpad, 42, 290, 104, 104),
            p.place(.start, 157, 360, 76, 30, .pill, 7),
            p.place(.fastForward, 262, 354, 76, 44, .pill),
        ] + (select ? [p.place(.select, 157, 312, 76, 30, .pill, 7)] : []) + faceButtons(p, 200, 90, 60, 55)
    }
    return [
        l.place(left, 0, 16, 162, 44),
        r.place(right, 0, 16, 162, 44),
        l.place(.dpad, 36, 120, 90, 90),
        l.place(.stickL, 12, 232, 138, 138, .round),
    ] + systemButtons(68, left: select ? .select : nil) + faceButtons(r, 0, 196, 58, 52)
}
