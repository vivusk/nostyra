import Foundation

public enum PadControl: String, CaseIterable, Equatable, Hashable, Sendable {
    case l
    case r
    case l2
    case r2
    case dpad
    case x
    case y
    case a
    case b
    case stickL
    case stickR
    case select
    case start
    case fastForward
    case menu
    case saveState
    case loadState
    case screenSize
    case rewind
    case mic
    case cUp
    case cDown
    case cLeft
    case cRight
    /// The Wii Remote's own button, and not the click of a stick.
    case home
    /// Switches of an Atari 2600.
    case colour
    case gray

    public var label: String {
        switch self {
        case .l: return "L"
        case .r: return "R"
        case .l2: return "L2"
        case .r2: return "R2"
        case .dpad: return "D-pad"
        case .x: return "X"
        case .y: return "Y"
        case .a: return "A"
        case .b: return "B"
        case .stickL: return "L3"
        case .stickR: return "R3"
        case .select: return "Select"
        case .start: return "Start"
        case .fastForward: return "Fast-forward"
        case .menu: return "Menu"
        case .saveState: return "Quick save"
        case .loadState: return "Quick load"
        case .screenSize: return "Screen sizes"
        case .rewind: return "Rewind"
        case .mic: return "Blow into the microphone"
        case .cUp: return "C up"
        case .cDown: return "C down"
        case .cLeft: return "C left"
        case .cRight: return "C right"
        case .home: return "Home"
        case .colour: return "Colour"
        case .gray: return "B/W"
        }
    }

    public var bit: Int? {
        switch self {
        case .l: return PadButtonBit.l.rawValue
        case .r: return PadButtonBit.r.rawValue
        case .l2: return PadButtonBit.l2.rawValue
        case .r2: return PadButtonBit.r2.rawValue
        case .x: return PadButtonBit.x.rawValue
        case .y: return PadButtonBit.y.rawValue
        case .a: return PadButtonBit.a.rawValue
        case .b: return PadButtonBit.b.rawValue
        case .select: return PadButtonBit.select.rawValue
        case .start: return PadButtonBit.start.rawValue
        case .mic, .colour: return PadButtonBit.l3.rawValue
        case .cUp: return PadButtonBit.cUp.rawValue
        case .cDown: return PadButtonBit.cDown.rawValue
        case .cLeft: return PadButtonBit.cLeft.rawValue
        case .cRight: return PadButtonBit.cRight.rawValue
        case .home, .gray: return PadButtonBit.r3.rawValue
        default: return nil
        }
    }

    public var isCButton: Bool { [.cUp, .cDown, .cLeft, .cRight].contains(self) }

    /// A finger that slides over it presses it. Nobody blows into the microphone by chance.
    public var takesSlidingFinger: Bool { bit != nil && self != .mic }
}

public enum PadShape: Equatable, Hashable, Sendable {
    case rect
    case edgeLeft
    case edgeRight
    case round
    case pill
}

public struct Placement: Equatable, Sendable {
    public let control: PadControl
    public let zone: Zone
    public let x: Float
    public let y: Float
    public let w: Float
    public let h: Float
    public let shape: PadShape
    public let hitPadY: Float

    public init(
        control: PadControl,
        zone: Zone,
        x: Float,
        y: Float,
        w: Float,
        h: Float,
        shape: PadShape = .rect,
        hitPadY: Float = 0
    ) {
        self.control = control
        self.zone = zone
        self.x = x
        self.y = y
        self.w = w
        self.h = h
        self.shape = shape
        self.hitPadY = hitPadY
    }
}

extension Zone {
    func place(
        _ control: PadControl,
        _ x: Int,
        _ y: Int,
        _ w: Int,
        _ h: Int,
        _ shape: PadShape = .rect,
        _ hitPadY: Int = 0
    ) -> Placement {
        Placement(
            control: control,
            zone: self,
            x: Float(x),
            y: Float(y),
            w: Float(w),
            h: Float(h),
            shape: shape,
            hitPadY: Float(hitPadY)
        )
    }
}

/// `portrait`: the controls are below the picture. `view` matters to consoles with two screens.
public func padLayout(kind: PadKind, portrait: Bool, view: ScreenView = .equal) -> [Placement] {
    switch kind {
    case .ps1, .ps2: return playStationLayout(portrait: portrait)
    case .ds: return dualScreenLayout(below: portrait, view: view)
    case .n64: return nintendo64Layout(below: portrait)
    case .dreamcast: return dreamcastLayout(below: portrait)
    case .psp: return pspLayout(below: portrait)
    case .gameCube: return gameCubeLayout(below: portrait)
    case .wiiNunchuk: return wiiUprightLayout(below: portrait, nunchuk: true)
    case .wiiRemote: return wiiUprightLayout(below: portrait, nunchuk: false)
    case .wiiSideways: return wiiSidewaysLayout(below: portrait)
    case .twoButtons: return twoButtonLayout(portrait: portrait)
    case .gba: return gameBoyAdvanceLayout(portrait: portrait)
    case .megaDrive: return megaDriveLayout(portrait: portrait)
    case .masterSystem, .gameGear: return segaTwoButtonLayout(portrait: portrait)
    case .atari2600: return atari2600Layout(portrait: portrait)
    case .atari7800: return atari7800Layout(portrait: portrait)
    case .lynx: return lynxLayout(portrait: portrait)
    case .snes: break
    }
    let p = Zone.portrait
    let l = Zone.leftRail
    let r = Zone.rightRail
    let common: [Placement] = portrait ? [
        p.place(.dpad, 22, 118, 156, 156),
        p.place(.x, 255, 111, 60, 60, .round),
        p.place(.y, 200, 166, 60, 60, .round),
        p.place(.a, 310, 166, 60, 60, .round),
        p.place(.b, 255, 221, 60, 60, .round),
        p.place(.select, 71, 349, 76, 30, .pill, 7),
        p.place(.start, 243, 349, 76, 30, .pill, 7),
        p.place(.fastForward, 159, 342, 72, 44, .pill),
    ] : [
        l.place(.dpad, 0, 188, 162, 162),
        r.place(.x, 52, 188, 58, 58, .round),
        r.place(.y, 0, 240, 58, 58, .round),
        r.place(.a, 104, 240, 58, 58, .round),
        r.place(.b, 52, 292, 58, 58, .round),
        l.place(.menu, 0, 68, 44, 44),
        l.place(.select, 50, 75, 62, 30, .pill, 7),
        l.place(.loadState, 118, 68, 44, 44),
        r.place(.saveState, 0, 68, 44, 44),
        r.place(.start, 50, 75, 62, 30, .pill, 7),
        r.place(.fastForward, 118, 68, 44, 44),
    ]
    let shoulders: [Placement] = portrait ? [
        p.place(.l, 0, 18, 128, 44, .edgeLeft),
        p.place(.r, 262, 18, 128, 44, .edgeRight),
    ] : [
        l.place(.l, 0, 16, 162, 44),
        r.place(.r, 0, 16, 162, 44),
    ]
    return common + shoulders
}
