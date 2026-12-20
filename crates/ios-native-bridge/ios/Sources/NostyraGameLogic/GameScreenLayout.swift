import Foundation

public struct ControlStyleSpec: Equatable, Sendable {
    public let shape: PadShape
    public let unit: Float
    public let hitPad: Float
    public let fontSize: Float
    public let labelColor: UInt32
    public let radius: Float

    public init(
        shape: PadShape,
        unit: Float,
        hitPad: Float,
        fontSize: Float,
        labelColor: UInt32,
        radius: Float
    ) {
        self.shape = shape
        self.unit = unit
        self.hitPad = hitPad
        self.fontSize = fontSize
        self.labelColor = labelColor
        self.radius = radius
    }
}

public struct GameScreenControlLayout: Equatable, Sendable {
    public let placement: Placement
    public let box: Box
    public let style: ControlStyleSpec

    public init(placement: Placement, box: Box, style: ControlStyleSpec) {
        self.placement = placement
        self.box = box
        self.style = style
    }
}

public struct GameScreenLayout: Equatable, Sendable {
    public let portrait: Bool
    public let frame: ScreenFrame
    public let controls: [GameScreenControlLayout]

    public static let textColor: UInt32 = 0xffe9eaf2
    public static let softTextColor: UInt32 = 0xffa8aac0

    public static func compute(
        width: Int,
        height: Int,
        safe: Box,
        gestures: Box? = nil,
        density: Float = 1,
        profile: PadProfile,
        touchControlsHidden: Bool = false
    ) -> GameScreenLayout {
        let portrait = height >= width
        let frame: ScreenFrame
        if touchControlsHidden {
            let content = Box(
                left: max(0, min(safe.left, Float(width))),
                top: max(0, min(safe.top, Float(height))),
                right: max(0, min(Float(width) - safe.right, Float(width))),
                bottom: max(0, min(Float(height) - safe.bottom, Float(height)))
            )
            let toolbarHeight = min(44 * density, content.height)
            let toolbar = Box(
                left: content.left,
                top: content.top,
                right: content.right,
                bottom: content.top + toolbarHeight
            )
            let game = Box(
                left: content.left,
                top: toolbar.bottom,
                right: content.right,
                bottom: content.bottom
            )
            frame = ScreenFrame(game: game, toolbar: toolbar, zones: [:], scale: 1)
            return GameScreenLayout(portrait: portrait, frame: frame, controls: [])
        }
        if portrait {
            frame = portraitFrame(width: width, height: height, safe: safe, density: density)
        } else {
            frame = landscapeFrame(width: width, height: height, safe: safe, density: density, gestures: gestures)
        }
        let unit = frame.scale * density
        let playStation = profile.kind == .ps1
        let placements = padLayout(kind: profile.kind, portrait: portrait)
        let controls = placements.map { placement in
            GameScreenControlLayout(
                placement: placement,
                box: frame.placementBox(placement, density: density),
                style: styleSpec(for: placement, unit: unit, portrait: portrait, playStation: playStation)
            )
        }
        return GameScreenLayout(portrait: portrait, frame: frame, controls: controls)
    }

    public static func styleSpec(
        for placement: Placement,
        unit: Float,
        portrait: Bool,
        playStation: Bool
    ) -> ControlStyleSpec {
        let color: UInt32
        switch placement.control {
        case .x: color = 0xff8fa8ff
        case .y: color = 0xff7fd7a8
        case .a: color = 0xffff8f8f
        case .b: color = 0xfff5c86b
        case .select, .start: color = softTextColor
        default: color = textColor
        }
        let shoulder: Bool
        switch placement.control {
        case .l, .r, .l2, .r2: shoulder = true
        default: shoulder = false
        }
        let fontSize: Float
        if placement.hitPadY > 0 {
            fontSize = 11
        } else if placement.shape == .round && playStation {
            fontSize = portrait ? 24 : 20
        } else if placement.shape == .round {
            fontSize = portrait ? 21 : 19
        } else if shoulder && playStation {
            fontSize = portrait ? 15 : 14
        } else {
            fontSize = 16
        }
        let isRailAction: Bool
        switch placement.control {
        case .menu, .fastForward, .saveState, .loadState: isRailAction = true
        default: isRailAction = false
        }
        let radius: Float
        if isRailAction {
            radius = 12
        } else if shoulder && playStation && !portrait {
            radius = 14
        } else {
            radius = 16
        }
        return ControlStyleSpec(
            shape: placement.shape,
            unit: unit,
            hitPad: placement.hitPadY * unit,
            fontSize: fontSize,
            labelColor: color,
            radius: radius
        )
    }
}
