import Foundation

/// GameCube, matching Android `PadLayoutsGameCube.kt`: B, X and Y around a large A, as on its
/// controller. L and R go all the way down.
func gameCubeLayout(below: Bool) -> [Placement] {
    let p = Zone.portrait
    let l = Zone.leftRail
    let r = Zone.rightRail
    if below {
        return [
            p.place(.l2, 0, 28, 112, 48, .edgeLeft),
            p.place(.r, 212, 28, 58, 44),
            p.place(.r2, 278, 28, 112, 48, .edgeRight),
            p.place(.stickL, 18, 100, 150, 150, .round),
            p.place(.dpad, 42, 290, 104, 104),
            p.place(.a, 248, 150, 80, 80, .round),
            p.place(.b, 188, 202, 60, 60, .round),
            p.place(.x, 330, 146, 56, 56, .round),
            p.place(.y, 244, 90, 56, 56, .round),
            p.place(.stickR, 264, 284, 104, 104, .round),
            p.place(.fastForward, 157, 300, 76, 44, .pill),
            p.place(.start, 157, 360, 76, 30, .pill, 7),
        ]
    }
    return [
        l.place(.l2, 0, 16, 162, 44),
        r.place(.r, 0, 16, 52, 44),
        r.place(.r2, 58, 16, 104, 44),
        l.place(.dpad, 36, 120, 90, 90),
        l.place(.stickL, 12, 232, 138, 138, .round),
        r.place(.stickR, 42, 118, 78, 78, .round),
        r.place(.a, 44, 246, 72, 72, .round),
        r.place(.b, 0, 293, 50, 50, .round),
        r.place(.x, 116, 245, 46, 46, .round),
        r.place(.y, 37, 201, 46, 46, .round),
    ] + systemButtons(68)
}
