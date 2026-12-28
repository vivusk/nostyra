import Foundation

/// A Wii Remote that points at the picture, with a Nunchuk in the other hand or without. The same
/// places as on Android.
func wiiUprightLayout(below: Bool, nunchuk: Bool) -> [Placement] {
    let p = Zone.portrait
    let l = Zone.leftRail
    let r = Zone.rightRail
    if below {
        let left = nunchuk ? [
            p.place(.y, 0, 28, 112, 48, .edgeLeft),
            p.place(.x, 120, 28, 58, 44),
            p.place(.stickL, 18, 100, 150, 150, .round),
            p.place(.l2, 160, 236, 56, 56, .round),
            p.place(.dpad, 42, 290, 104, 104),
        ] : [p.place(.dpad, 22, 118, 156, 156)]
        return left + [
            p.place(.b, 278, 28, 112, 48, .edgeRight),
            p.place(.a, 270, 104, 90, 90, .round),
            p.place(.r2, 190, 150, 72, 72, .round),
            p.place(.start, 262, 214, 52, 52, .round),
            p.place(.select, 326, 214, 52, 52, .round),
            p.place(.l, 170, 304, 56, 30, .pill, 7),
            p.place(.home, 238, 304, 64, 30, .pill, 7),
            p.place(.r, 314, 304, 56, 30, .pill, 7),
            p.place(.fastForward, 262, 354, 76, 44, .pill),
        ]
    }
    let left = nunchuk ? [
        l.place(.y, 0, 16, 104, 44),
        l.place(.x, 110, 16, 52, 44),
        l.place(.dpad, 18, 120, 86, 86),
        l.place(.l2, 112, 186, 48, 48, .round),
        l.place(.stickL, 12, 232, 138, 138, .round),
    ] : [l.place(.dpad, 0, 188, 162, 162)]
    return left + [
        r.place(.b, 0, 16, 162, 44),
        // One lower or higher and it touches its neighbours on the lowest displays.
        r.place(.home, 50, 121, 62, 30, .pill, 7),
        r.place(.start, 22, 160, 50, 50, .round),
        r.place(.select, 90, 160, 50, 50, .round),
        r.place(.r2, 0, 238, 64, 64, .round),
        r.place(.a, 70, 268, 88, 88, .round),
    ] + systemButtons(68, left: .l, right: .r)
}

/// A Wii Remote in both hands. The right stick turns it like a wheel.
func wiiSidewaysLayout(below: Bool) -> [Placement] {
    let p = Zone.portrait
    let l = Zone.leftRail
    let r = Zone.rightRail
    if below {
        return [
            p.place(.l2, 0, 18, 128, 44, .edgeLeft),
            p.place(.r2, 262, 18, 128, 44, .edgeRight),
            p.place(.dpad, 22, 118, 156, 156),
            p.place(.x, 226, 116, 52, 52, .round),
            p.place(.y, 306, 116, 52, 52, .round),
            p.place(.b, 206, 190, 72, 72, .round),
            p.place(.a, 296, 190, 72, 72, .round),
            p.place(.select, 16, 304, 56, 30, .pill, 7),
            p.place(.home, 80, 304, 64, 30, .pill, 7),
            p.place(.start, 152, 304, 56, 30, .pill, 7),
            p.place(.fastForward, 76, 354, 72, 44, .pill),
            p.place(.stickR, 256, 280, 104, 104, .round),
        ]
    }
    return [
        l.place(.l2, 0, 16, 162, 44),
        l.place(.home, 50, 126, 62, 30, .pill, 7),
        l.place(.dpad, 0, 188, 162, 162),
        r.place(.r2, 0, 16, 162, 44),
        r.place(.stickR, 42, 116, 78, 78, .round),
        r.place(.x, 18, 204, 48, 48, .round),
        r.place(.y, 96, 204, 48, 48, .round),
        r.place(.b, 0, 270, 76, 76, .round),
        r.place(.a, 86, 262, 76, 76, .round),
    ] + systemButtons(68, left: .select, right: .start)
}
