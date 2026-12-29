import Foundation

// Consoles with a D-pad and one to six buttons. Each shows all of its own and no others; what is
// written on them is in PadLabels.swift. The same places as in Android `PadLayoutsSimple.kt`.

private let p = Zone.portrait
private let l = Zone.leftRail
private let r = Zone.rightRail

/// The row below the controls in portrait.
private func lowerRow(select: Bool) -> [Placement] {
    select ? [
        p.place(.select, 71, 349, 76, 30, .pill, 7),
        p.place(.fastForward, 159, 342, 72, 44, .pill),
        p.place(.start, 243, 349, 76, 30, .pill, 7),
    ] : [
        p.place(.start, 157, 349, 76, 30, .pill, 7),
        p.place(.fastForward, 262, 342, 76, 44, .pill),
    ]
}

/// Nintendo Entertainment System, Game Boy and Game Boy Color.
func twoButtonLayout(portrait: Bool) -> [Placement] {
    portrait ? [
        p.place(.dpad, 22, 118, 156, 156),
        p.place(.b, 214, 190, 74, 74, .round),
        p.place(.a, 300, 146, 74, 74, .round),
    ] + lowerRow(select: true) : [
        l.place(.dpad, 0, 188, 162, 162),
        r.place(.b, 2, 256, 74, 74, .round),
        r.place(.a, 86, 208, 74, 74, .round),
    ] + systemButtons(68, left: .select)
}

/// Game Boy Advance.
func gameBoyAdvanceLayout(portrait: Bool) -> [Placement] {
    portrait ? [
        p.place(.dpad, 22, 118, 156, 156),
        p.place(.b, 214, 190, 74, 74, .round),
        p.place(.a, 300, 146, 74, 74, .round),
        p.place(.l, 0, 18, 128, 44, .edgeLeft),
        p.place(.r, 262, 18, 128, 44, .edgeRight),
    ] + lowerRow(select: true) : [
        l.place(.dpad, 0, 188, 162, 162),
        r.place(.b, 2, 256, 74, 74, .round),
        r.place(.a, 86, 208, 74, 74, .round),
        l.place(.l, 0, 16, 162, 44),
        r.place(.r, 0, 16, 162, 44),
    ] + systemButtons(68, left: .select)
}

/// Master System, Game Gear and SG-1000: 1 and 2.
func segaTwoButtonLayout(portrait: Bool) -> [Placement] {
    portrait ? [
        p.place(.dpad, 22, 118, 156, 156),
        p.place(.b, 214, 190, 74, 74, .round),
        p.place(.a, 300, 146, 74, 74, .round),
    ] + lowerRow(select: false) : [
        l.place(.dpad, 0, 188, 162, 162),
        r.place(.b, 2, 256, 74, 74, .round),
        r.place(.a, 86, 208, 74, 74, .round),
    ] + systemButtons(68)
}

/// Mega Drive: X, Y and Z above A, B and C, in the curve of a thumb.
func megaDriveLayout(portrait: Bool) -> [Placement] {
    portrait ? [
        p.place(.dpad, 22, 118, 156, 156),
        p.place(.y, 190, 196, 60, 60, .round),
        p.place(.b, 256, 186, 60, 60, .round),
        p.place(.a, 322, 176, 60, 60, .round),
        p.place(.l, 195, 138, 50, 50, .round),
        p.place(.x, 261, 128, 50, 50, .round),
        p.place(.r, 327, 118, 50, 50, .round),
    ] + lowerRow(select: true) : [
        l.place(.dpad, 0, 188, 162, 162),
        r.place(.y, 0, 282, 52, 52, .round),
        r.place(.b, 55, 272, 52, 52, .round),
        r.place(.a, 110, 262, 52, 52, .round),
        r.place(.l, 3, 226, 46, 46, .round),
        r.place(.x, 58, 216, 46, 46, .round),
        r.place(.r, 113, 206, 46, 46, .round),
    ] + systemButtons(68, left: .select)
}

/// Atari 2600: a stick with one button, and the switches of the console.
func atari2600Layout(portrait: Bool) -> [Placement] {
    portrait ? [
        p.place(.dpad, 22, 118, 156, 156),
        p.place(.b, 252, 148, 104, 104, .round),
        p.place(.l, 8, 19, 78, 30, .pill, 7),
        p.place(.l2, 92, 19, 78, 30, .pill, 7),
        p.place(.r, 220, 19, 78, 30, .pill, 7),
        p.place(.r2, 304, 19, 78, 30, .pill, 7),
        p.place(.colour, 50, 67, 78, 30, .pill, 7),
        p.place(.gray, 262, 67, 78, 30, .pill, 7),
    ] + lowerRow(select: true) : [
        l.place(.dpad, 0, 188, 162, 162),
        r.place(.b, 30, 218, 102, 102, .round),
        l.place(.l, 0, 23, 78, 30, .pill, 7),
        l.place(.l2, 84, 23, 78, 30, .pill, 7),
        r.place(.r, 0, 23, 78, 30, .pill, 7),
        r.place(.r2, 84, 23, 78, 30, .pill, 7),
        l.place(.colour, 42, 128, 78, 30, .pill, 7),
        r.place(.gray, 42, 128, 78, 30, .pill, 7),
    ] + systemButtons(68, left: .select)
}

/// Atari 7800: two buttons, and the switches of the console.
func atari7800Layout(portrait: Bool) -> [Placement] {
    portrait ? [
        p.place(.dpad, 22, 118, 156, 156),
        p.place(.b, 214, 190, 74, 74, .round),
        p.place(.a, 300, 146, 74, 74, .round),
        p.place(.l, 12, 19, 84, 30, .pill, 7),
        p.place(.x, 153, 19, 84, 30, .pill, 7),
        p.place(.r, 294, 19, 84, 30, .pill, 7),
    ] + lowerRow(select: true) : [
        l.place(.dpad, 0, 188, 162, 162),
        r.place(.b, 2, 256, 74, 74, .round),
        r.place(.a, 86, 208, 74, 74, .round),
        l.place(.l, 42, 23, 78, 30, .pill, 7),
        r.place(.r, 42, 23, 78, 30, .pill, 7),
        r.place(.x, 42, 128, 78, 30, .pill, 7),
    ] + systemButtons(68, left: .select)
}

/// Atari Lynx: the Option buttons at the shoulders.
func lynxLayout(portrait: Bool) -> [Placement] {
    portrait ? [
        p.place(.dpad, 22, 118, 156, 156),
        p.place(.b, 214, 190, 74, 74, .round),
        p.place(.a, 300, 146, 74, 74, .round),
        p.place(.l, 0, 18, 128, 44, .edgeLeft),
        p.place(.r, 262, 18, 128, 44, .edgeRight),
    ] + lowerRow(select: false) : [
        l.place(.dpad, 0, 188, 162, 162),
        r.place(.b, 2, 256, 74, 74, .round),
        r.place(.a, 86, 208, 74, 74, .round),
        l.place(.l, 0, 16, 162, 44),
        r.place(.r, 0, 16, 162, 44),
    ] + systemButtons(68)
}
