import CoreGraphics
import Foundation

public struct Box: Equatable, Sendable {
    public let left: Float
    public let top: Float
    public let right: Float
    public let bottom: Float

    public var width: Float { right - left }
    public var height: Float { bottom - top }

    public var cgRect: CGRect {
        CGRect(x: CGFloat(left), y: CGFloat(top), width: CGFloat(width), height: CGFloat(height))
    }

    public static let zero = Box(left: 0, top: 0, right: 0, bottom: 0)

    public init(left: Float, top: Float, right: Float, bottom: Float) {
        self.left = left
        self.top = top
        self.right = right
        self.bottom = bottom
    }
}

public enum Zone: CaseIterable, Equatable, Hashable, Sendable {
    case portrait
    case leftRail
    case rightRail
}

public struct ScreenFrame: Equatable, Sendable {
    public let game: Box
    public let toolbar: Box?
    public let zones: [Zone: Box]
    public let scale: Float
    /// Scale of vertical positions; below `scale` when the controls are compressed to fit the height.
    public let yScale: Float
    /// Portrait tablets: controls left of the zone's middle move this far left, those right of
    /// it this far right, so the D-pad and face buttons sit under the thumbs at the edges.
    public let spread: Float
    /// Upper and lower screen of a console with two; `game` is then the area of both.
    public let screens: [Box]

    public init(
        game: Box,
        toolbar: Box?,
        zones: [Zone: Box],
        scale: Float,
        yScale: Float? = nil,
        spread: Float = 0,
        screens: [Box] = []
    ) {
        self.game = game
        self.toolbar = toolbar
        self.zones = zones
        self.scale = scale
        self.yScale = yScale ?? scale
        self.spread = spread
        self.screens = screens
    }

    /// Where a control is placed, hit padding included.
    public func placementBox(_ place: Placement, density: Float, hitPad: Bool = true) -> Box {
        guard let zone = zones[place.zone] else { return .zero }
        let unit = scale * density
        // Sizes follow scale; centers follow yScale, which is smaller when the rail is compressed.
        let centerY = zone.top + (place.y + place.h / 2) * yScale * density
        let halfHeight = (place.h / 2 + (hitPad ? place.hitPadY : 0)) * unit
        let offset = place.x + place.w / 2 - zone.width / unit / 2
        let shift: Float
        if offset < -0.5 {
            shift = -spread
        } else if offset > 0.5 {
            shift = spread
        } else {
            shift = 0
        }
        let left = zone.left + place.x * unit + shift
        return Box(left: left, top: centerY - halfHeight, right: left + place.w * unit, bottom: centerY + halfHeight)
    }
}

public let portraitWidth: Float = 390
public let portraitHeight: Float = 404
public let railWidth: Float = 162
public let railHeight: Float = 390

let toolbarSize: Float = 44
let toolbarGap: Float = 4
private let minScale: Float = 0.85
let maxScale: Float = 1.3
private let gameAspect: Float = 4.0 / 3.0
/// Landscape controls span this share of their rail's width, centered in it.
private let railFill: Float = 0.9
/// How far control sizes may outgrow the height before positions are compressed.
private let railSqueeze: Float = 1.04
/// Shortest side, in points/dp, from which a screen is treated as a tablet.
private let tabletPoints: Float = 600
/// Tablets: the game shrinks before the landscape controls drop below this scale.
private let tabletMinScale: Float = 1.0
/// Landscape tablets: the D-pad and face buttons are centered at this share of the screen height
/// from the top, two fifths up from the bottom, where the thumbs rest.
private let tabletThumbLine: Float = 0.6
/// Center of the D-pad and face buttons in the SNES rail layout (PlayStation sits 8 lower).
private let railThumbCenter: Float = 269

func isTablet(width: Int, height: Int, density: Float) -> Bool {
    Float(min(width, height)) / density >= tabletPoints
}

/// What of the safe area counts. Beside the game no control sits at the top or the bottom edge;
/// with the controls below it the status bar and the home indicator are in the way.
public func usedSafeArea(kind: PadKind, width: Int, height: Int, insets: Box) -> Box {
    if controlsBelow(kind: kind, width: width, height: height) { return insets }
    return Box(left: insets.left, top: 0, right: insets.right, bottom: 0)
}

/// Safe and gesture boxes carry an inset distance on each edge. `fitPad`: in a low window the
/// pad shrinks until it fits under the toolbar.
public func portraitFrame(
    width: Int, height: Int, safe: Box, density: Float, fitPad: Bool = false
) -> ScreenFrame {
    let content = contentBox(width: width, height: height, insets: safe)
    let toolbarHeight = min(toolbarSize * density, content.height)
    let gap = min(toolbarGap * density, content.height - toolbarHeight)
    let sectionHeight = portraitHeight * density
    let widthScale = min(content.width / (portraitWidth * density), maxScale)
    let fullGameHeight = content.width / gameAspect
    let smallestGame = content.height / 4
    let padSpace = fitPad ? content.height - smallestGame - gap - toolbarHeight : content.height
    let floor = min(widthScale, minScale, padSpace / sectionHeight)
    let fittingScale = (content.height - fullGameHeight - gap - toolbarHeight) / sectionHeight
    let scale = max(floor, min(fittingScale, widthScale))
    let gameHeight: Float
    if fittingScale >= floor {
        gameHeight = fullGameHeight
    } else {
        gameHeight = min(
            max(content.height - gap - toolbarHeight - sectionHeight * scale, smallestGame),
            fullGameHeight
        )
    }
    let game = centeredBox(area: content, width: gameHeight * gameAspect, height: gameHeight, top: content.top)
    let toolbarTop = min(game.bottom + gap, content.bottom - toolbarHeight)
    let toolbar = Box(left: content.left, top: toolbarTop, right: content.right, bottom: toolbarTop + toolbarHeight)
    let padHeight = sectionHeight * scale
    let zone = centeredBox(
        area: content,
        width: portraitWidth * density * scale,
        height: padHeight,
        top: content.bottom - padHeight
    )
    // A tablet is held at its lower sides: the D-pad and face buttons go to the edges.
    let spread = isTablet(width: width, height: height, density: density) ? (zone.left - content.left) : 0
    return ScreenFrame(game: game, toolbar: toolbar, zones: [.portrait: zone], scale: scale, spread: spread)
}

public func landscapeFrame(
    width: Int,
    height: Int,
    safe: Box,
    density: Float,
    gestures: Box? = nil
) -> ScreenFrame {
    let content = contentBox(width: width, height: height, insets: safe)
    let fullGameWidth = content.height * gameAspect
    let tablet = isTablet(width: width, height: height, density: density)
    let railFloor = railWidth * density * (tablet ? tabletMinScale : minScale) / railFill
    let gameWidth: Float
    if (content.width - fullGameWidth) / 2 >= railFloor {
        gameWidth = fullGameWidth
    } else {
        gameWidth = min(max(content.width - 2 * railFloor, content.width / 3), fullGameWidth)
    }
    let gameHeight = gameWidth / gameAspect
    let game = centeredBox(area: content, width: gameWidth, height: gameHeight)
    return railFrame(width: width, height: height, safe: safe, density: density, gestures: gestures, game: game)
}

/// The controls beside a game that lies in the middle.
func railFrame(
    width: Int,
    height: Int,
    safe: Box,
    density: Float,
    gestures: Box?,
    game: Box,
    screens: [Box] = []
) -> ScreenFrame {
    let gestureInsets = gestures ?? safe
    let tablet = isTablet(width: width, height: height, density: density)
    // Only the bottom gesture area (home indicator) is kept clear in landscape.
    let controlArea = contentBox(
        width: width,
        height: height,
        insets: Box(
            left: safe.left,
            top: safe.top,
            right: safe.right,
            bottom: max(safe.bottom, gestureInsets.bottom)
        )
    )
    let leftRail = Box(left: min(controlArea.left, game.left), top: controlArea.top, right: game.left, bottom: controlArea.bottom)
    let rightRail = Box(left: game.right, top: controlArea.top, right: max(game.right, controlArea.right), bottom: controlArea.bottom)
    let heightScale = controlArea.height / (railHeight * density)
    let scale = min(
        railFill * min(leftRail.width, rightRail.width) / (railWidth * density),
        heightScale * railSqueeze,
        maxScale
    )
    let yScale = min(scale, heightScale)
    let zoneWidth = railWidth * density * scale
    let zoneHeight = railHeight * density * yScale
    // Phones center the controls; a tablet is gripped a little below its middle.
    let thumbTop = Float(height) * tabletThumbLine - railThumbCenter * density * yScale
    let zoneTop: Float? = tablet
        ? max(min(thumbTop, controlArea.bottom - zoneHeight), controlArea.top)
        : nil
    return ScreenFrame(
        game: game,
        toolbar: nil,
        zones: [
            .leftRail: centeredBox(area: leftRail, width: zoneWidth, height: zoneHeight, top: zoneTop ?? centeredTop(area: leftRail, height: zoneHeight)),
            .rightRail: centeredBox(area: rightRail, width: zoneWidth, height: zoneHeight, top: zoneTop ?? centeredTop(area: rightRail, height: zoneHeight)),
        ],
        scale: scale,
        yScale: yScale,
        screens: screens
    )
}

/// Computes the fitted video frame bounds inside a drawable/view of size `viewWidth x viewHeight`.
public func gameFrameBounds(
    frameWidth: Int,
    frameHeight: Int,
    viewWidth: Float,
    viewHeight: Float,
    fillHeight: Bool = false,
    displayAspect: Float? = nil
) -> Box {
    guard frameWidth > 0, frameHeight > 0, viewWidth > 0, viewHeight > 0 else { return .zero }
    let displayWidth = displayAspect.map { Float(frameHeight) * $0 } ?? Float(frameWidth)
    let heightScale = viewHeight / Float(frameHeight)
    let scale = fillHeight ? heightScale : min(viewWidth / displayWidth, heightScale)
    let width = displayWidth * scale
    let height = Float(frameHeight) * scale
    return Box(
        left: (viewWidth - width) / 2,
        top: (viewHeight - height) / 2,
        right: (viewWidth + width) / 2,
        bottom: (viewHeight + height) / 2
    )
}

func contentBox(width: Int, height: Int, insets: Box) -> Box {
    let w = Float(width)
    let h = Float(height)
    let left = max(0, min(insets.left, w))
    let top = max(0, min(insets.top, h))
    let right = max(left, min(w - insets.right, w))
    let bottom = max(top, min(h - insets.bottom, h))
    return Box(left: left, top: top, right: right, bottom: bottom)
}

private func centeredTop(area: Box, height: Float) -> Float {
    area.top + (area.height - height) / 2
}

func centeredBox(area: Box, width: Float, height: Float, top: Float? = nil) -> Box {
    let left = area.left + (area.width - width) / 2
    let resolvedTop = top ?? centeredTop(area: area, height: height)
    return Box(left: left, top: resolvedTop, right: left + width, bottom: resolvedTop + height)
}

/// At most 256 pixels each way, in the shape of the picture.
public func thumbnailSize(width: Int, height: Int) -> (width: Int, height: Int) {
    let longest = max(width, height)
    if longest <= 256 { return (width, height) }
    return (max(1, width * 256 / longest), max(1, height * 256 / longest))
}
