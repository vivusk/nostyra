import Foundation

/// PlayStation dual-analog touch pad layout matching Android `PadLayoutsPlayStation.kt`.
public func playStationLayout(portrait: Bool) -> [Placement] {
    let p = Zone.portrait
    let l = Zone.leftRail
    let r = Zone.rightRail
    return portrait ? [
        p.place(.l2, 0, 6, 80, 44, .edgeLeft),
        p.place(.l, 88, 6, 72, 44),
        p.place(.r, 230, 6, 72, 44),
        p.place(.r2, 310, 6, 80, 44, .edgeRight),
        p.place(.dpad, 22, 70, 156, 156),
        p.place(.x, 255, 63, 60, 60, .round),
        p.place(.y, 200, 118, 60, 60, .round),
        p.place(.a, 310, 118, 60, 60, .round),
        p.place(.b, 255, 173, 60, 60, .round),
        p.place(.stickL, 36, 258, 104, 104, .round),
        p.place(.stickR, 250, 258, 104, 104, .round),
        p.place(.select, 157, 258, 76, 30, .pill, 5),
        p.place(.start, 157, 298, 76, 30, .pill, 5),
        p.place(.fastForward, 157, 338, 76, 44, .pill),
    ] : [
        // L2/R2 are pressed less often, so they sit on the inner side next to the game.
        l.place(.l, 0, 8, 76, 44),
        l.place(.l2, 86, 8, 76, 44),
        r.place(.r2, 0, 8, 76, 44),
        r.place(.r, 86, 8, 76, 44),
        // Thumbs rest low in landscape: D-pad and face buttons at the bottom, sticks above them,
        // system buttons under the shoulders with Select and Start in the middle
        // so a slip from Menu or fast-forward never saves or loads.
        l.place(.menu, 0, 60, 44, 44),
        l.place(.select, 50, 67, 62, 30, .pill, 7),
        l.place(.loadState, 118, 60, 44, 44),
        r.place(.saveState, 0, 60, 44, 44),
        r.place(.start, 50, 67, 62, 30, .pill, 7),
        r.place(.fastForward, 118, 60, 44, 44),
        l.place(.stickL, 42, 112, 78, 78, .round),
        r.place(.stickR, 42, 112, 78, 78, .round),
        l.place(.dpad, 0, 196, 162, 162),
        r.place(.x, 52, 196, 58, 58, .round),
        r.place(.y, 0, 248, 58, 58, .round),
        r.place(.a, 104, 248, 58, 58, .round),
        r.place(.b, 52, 300, 58, 58, .round),
    ]
}
