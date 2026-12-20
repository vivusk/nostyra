import Foundation

public enum PadControl: CaseIterable, Equatable, Hashable, Sendable {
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
        default: return nil
        }
    }

    public func label(for kind: PadKind) -> String {
        if kind == .snes { return label }
        switch self {
        case .l: return "L1"
        case .r: return "R1"
        case .x: return "△"
        case .y: return "□"
        case .a: return "○"
        case .b: return "×"
        default: return label
        }
    }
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

private extension Zone {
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

public func padLayout(kind: PadKind, portrait: Bool) -> [Placement] {
    if kind == .ps1 { return playStationLayout(portrait: portrait) }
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
        l.place(.l, 0, 8, 76, 44),
        l.place(.l2, 86, 8, 76, 44),
        r.place(.r2, 0, 8, 76, 44),
        r.place(.r, 86, 8, 76, 44),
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
