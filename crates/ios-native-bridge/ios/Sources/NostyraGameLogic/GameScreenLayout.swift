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
    /// Where it lies without the player's changes.
    public let defaultBox: Box
    /// In the toolbar, where it needs no surface.
    public let inToolbar: Bool
    public let alpha: Float

    /// What it takes up on the screen.
    public var solid: Solid {
        Solid(placement.control, shape: placement.shape, box: box, density: 1)
    }

    public init(
        placement: Placement, box: Box, style: ControlStyleSpec,
        defaultBox: Box? = nil, inToolbar: Bool = false, alpha: Float = 1
    ) {
        self.placement = placement
        self.box = box
        self.style = style
        self.defaultBox = defaultBox ?? box
        self.inToolbar = inToolbar
        self.alpha = alpha
    }
}

public struct GameScreenLayout: Equatable, Sendable {
    public let portrait: Bool
    /// The controls are under the picture, not beside it.
    public let below: Bool
    public let frame: ScreenFrame
    public let controls: [GameScreenControlLayout]
    /// Those that the toolbar has without changes, also while a controller hides the others.
    public let toolbarControls: [GameScreenControlLayout]
    /// What can be moved stays in here, and the changes count from it.
    public let window: Box
    /// Without the player's changes.
    public let defaultFrame: ScreenFrame
    /// Which of the player's changes apply.
    public let editsKey: String

    public var allControls: [GameScreenControlLayout] { controls + toolbarControls }

    public static let textColor: UInt32 = 0xffe9eaf2
    public static let softTextColor: UInt32 = 0xffa8aac0

    public static func compute(
        width: Int,
        height: Int,
        safe: Box,
        gestures: Box? = nil,
        density: Float = 1,
        profile: PadProfile,
        view: ScreenView = .equal,
        touchControlsHidden: Bool = false,
        rewindAvailable: Bool = false,
        edits: PadEdits = PadEdits(),
        editing: Bool = false
    ) -> GameScreenLayout {
        let portrait = height >= width
        let below = controlsBelow(kind: profile.kind, width: width, height: height)
        let dual = profile.kind == .ds
        let window = contentBox(width: width, height: height, insets: safe)
        let key = padEditsKey(kind: profile.kind, width: width, height: height, view: view)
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
            let screens = dual ? dualScreens(in: game, view: view, beside: !portrait, centered: true) : []
            frame = ScreenFrame(
                game: union(of: screens) ?? game, toolbar: toolbar, zones: [:], scale: 1, screens: screens
            )
            let bar = toolbarLayouts(
                frame: frame, density: density, kind: profile.kind, rewindAvailable: rewindAvailable, alter: { ($1, 1) }
            )
            return GameScreenLayout(
                portrait: portrait, below: below, frame: frame, controls: [], toolbarControls: bar,
                window: window, defaultFrame: frame, editsKey: key
            )
        }
        if dual && below {
            frame = dualFrameAbovePad(
                width: width, height: height, safe: safe, density: density, view: view, beside: !portrait
            )
        } else if dual {
            frame = dualRailFrame(
                width: width, height: height, safe: safe, density: density, view: view, gestures: gestures
            )
        } else if below {
            frame = portraitFrame(
                width: width, height: height, safe: safe, density: density, fitPad: profile.kind.fitsLowWindows
            )
        } else {
            frame = landscapeFrame(width: width, height: height, safe: safe, density: density, gestures: gestures)
        }
        let unit = frame.scale * density
        let placements = padLayout(kind: profile.kind, portrait: below, view: view)
        let edited = frame.withPicture(edits, in: window)
        /// Nil: the player has hidden it.
        func alter(_ control: PadControl, _ box: Box) -> (box: Box, alpha: Float)? {
            let hidden = edits.hidden.contains(control)
            if hidden && !editing { return nil }
            let box = box.shifted(by: edits.moved[control] ?? .none, in: window)
            // The game stays visible behind what now lies on it.
            let onPicture = edits != PadEdits() && box.overlaps(edited.game)
            return (box, hidden ? 0.3 : onPicture ? 0.6 : 1)
        }
        let controls = placements.compactMap { placement -> GameScreenControlLayout? in
            let place = frame.placementBox(placement, density: density)
            guard let shown = alter(placement.control, place) else { return nil }
            return GameScreenControlLayout(
                placement: placement,
                box: shown.box,
                style: styleSpec(for: placement, unit: unit, portrait: below, kind: profile.kind),
                defaultBox: place,
                alpha: shown.alpha
            )
        }
        let bar = toolbarLayouts(
            frame: frame, density: density, kind: profile.kind, rewindAvailable: rewindAvailable, alter: alter
        )
        return GameScreenLayout(
            portrait: portrait, below: below, frame: edited, controls: controls, toolbarControls: bar,
            window: window, defaultFrame: frame, editsKey: key
        )
    }

    private static func toolbarLayouts(
        frame: ScreenFrame, density: Float, kind: PadKind, rewindAvailable: Bool,
        alter: (PadControl, Box) -> (box: Box, alpha: Float)?
    ) -> [GameScreenControlLayout] {
        guard let toolbar = frame.toolbar else { return [] }
        return toolbarPlaces(kind: kind, toolbar: toolbar, density: density).compactMap { control, place in
            guard control != .rewind || rewindAvailable, let shown = alter(control, place) else { return nil }
            let placement = Zone.portrait.place(control, 0, 0, 44, 44)
            return GameScreenControlLayout(
                placement: placement,
                box: shown.box,
                style: ControlStyleSpec(
                    shape: .rect, unit: density, hitPad: 0, fontSize: 16, labelColor: textColor, radius: 12
                ),
                defaultBox: place,
                // One that left the toolbar needs a surface to be seen.
                inToolbar: shown.box == place,
                alpha: shown.alpha
            )
        }
    }

    /// The picture without its black bars. Two screens have none.
    public func pictureOutline(aspect: Float) -> Box {
        frame.screens.isEmpty ? frame.picture(aspect: aspect) : frame.game
    }

    /// Whether a picture of this shape is drawn larger at `scale` than with `edits`.
    public func pictureGrows(to scale: Float, from edits: PadEdits, aspect: Float) -> Bool {
        func width(_ edits: PadEdits) -> Float {
            let frame = defaultFrame.withPicture(edits, in: window)
            return frame.screens.isEmpty ? frame.picture(aspect: aspect).width : frame.game.width
        }
        var larger = edits
        larger.pictureScale = scale
        return width(larger) > width(edits) + 0.5
    }

    public static func styleSpec(
        for placement: Placement,
        unit: Float,
        portrait: Bool,
        kind: PadKind
    ) -> ControlStyleSpec {
        let playStation = kind.looksLikePlayStation
        let shoulder: Bool
        switch placement.control {
        case .l, .r, .l2, .r2: shoulder = true
        default: shoulder = false
        }
        let fontSize: Float
        if placement.hitPadY > 0 && (!shoulder || placement.shape == .pill) {
            // A single sign would be hard to see.
            fontSize = placement.control.label(for: kind).count == 1 ? 16 : 11
        } else if placement.shape == .round && placement.control.label(for: kind).count > 1 {
            fontSize = kind.isWiiRemote ? 12 : placement.w / 4
        } else if placement.shape == .round && kind != .snes && !playStation {
            fontSize = placement.w / 3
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
        case .menu, .fastForward, .saveState, .loadState, .screenSize, .mic: isRailAction = true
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
            labelColor: placement.control.color(for: kind),
            radius: radius
        )
    }
}
