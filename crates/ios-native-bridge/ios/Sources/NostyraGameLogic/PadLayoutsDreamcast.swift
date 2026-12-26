import Foundation

/// Dreamcast, matching Android `PadLayoutsDreamcast.kt`: the large stick of the Nintendo 64 with four
/// face buttons. L and R go all the way down.
func dreamcastLayout(below: Bool) -> [Placement] {
    let p = Zone.portrait
    let l = Zone.leftRail
    let r = Zone.rightRail
    if below {
        return [
            p.place(.l2, 0, 28, 112, 48, .edgeLeft),
            p.place(.r2, 278, 28, 112, 48, .edgeRight),
            p.place(.stickL, 18, 100, 150, 150, .round),
            p.place(.dpad, 42, 290, 104, 104),
            p.place(.start, 157, 360, 76, 30, .pill, 7),
            p.place(.fastForward, 262, 354, 76, 44, .pill),
        ] + faceButtons(p, 200, 90, 60, 55)
    }
    return [
        l.place(.l2, 0, 16, 162, 44),
        r.place(.r2, 0, 16, 162, 44),
        l.place(.dpad, 36, 120, 90, 90),
        l.place(.stickL, 12, 232, 138, 138, .round),
    ] + systemButtons(68, select: false) + faceButtons(r, 0, 196, 58, 52)
}
