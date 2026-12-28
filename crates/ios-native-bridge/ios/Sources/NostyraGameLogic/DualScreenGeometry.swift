import Foundation

/// How the two screens of a Nintendo DS share the display. The same numbers as Android
/// `DualScreenGeometry.kt`.
public enum ScreenView: String, CaseIterable, Equatable, Sendable {
    case equal
    /// Both at the full width, with small buttons.
    case full
    case lowerLarge
    case upperLarge

    public static func order(portrait: Bool) -> [ScreenView] {
        portrait ? [.equal, .full] : [.equal, .lowerLarge, .upperLarge]
    }

    public static func stored(_ name: String?, portrait: Bool) -> ScreenView {
        order(portrait: portrait).first { $0.rawValue == name } ?? .equal
    }

    public func next(portrait: Bool) -> ScreenView {
        let order = Self.order(portrait: portrait)
        return order[((order.firstIndex(of: self) ?? -1) + 1) % order.count]
    }
}

public let dualPortraitHeight: Float = 222
public let dualFullHeight: Float = 170
private let screenAspect: Float = 4.0 / 3.0
/// The buttons keep at least this share of the height above them for the screens.
private let minScreensShare: Float = 1.0 / 3.0
private let largeScreenShare: Float = 0.675
/// A rail takes this share of the width, within these points.
private let dualRailShare: Float = 0.194
private let dualRailMin: Float = 153
private let dualRailMax: Float = 169.2
private let dualRailTablet: Float = 180
/// Displays closer to a square than this have no room for rails beside two screens.
private let squareAspect: Float = 1.3

/// Whether the controls go below the picture instead of beside it.
public func controlsBelow(kind: PadKind, width: Int, height: Int) -> Bool {
    width <= height || kind == .ds && Float(width) < Float(height) * squareAspect
}

/// Upper and lower screen in an area, in its middle from left to right and at its top.
func dualScreens(in area: Box, view: ScreenView, beside: Bool, centered: Bool = false) -> [Box] {
    func screen(_ left: Float, _ top: Float, _ width: Float) -> Box {
        Box(left: left, top: top, right: left + width, bottom: top + width / screenAspect)
    }
    if centered {
        let height = union(of: dualScreens(in: area, view: view, beside: beside))?.height ?? 0
        let middle = centeredBox(area: area, width: area.width, height: height)
        return dualScreens(in: middle, view: view, beside: beside)
    }
    if !beside {
        let width = min(area.width, area.height / 2 * screenAspect)
        let left = area.left + (area.width - width) / 2
        let upper = screen(left, area.top, width)
        return [upper, screen(left, upper.bottom, width)]
    }
    let widest = area.height * screenAspect
    if view != .lowerLarge && view != .upperLarge {
        let width = min(area.width / 2, widest)
        let middle = area.left + area.width / 2
        return [screen(middle - width, area.top, width), screen(middle, area.top, width)]
    }
    let large = min(area.width * largeScreenShare, widest)
    let small = min(area.width - large, large)
    let left = area.left + (area.width - large - small) / 2
    let screens = [screen(left, area.top, large), screen(left + large, area.top, small)]
    return view == .upperLarge ? screens : screens.reversed()
}

func union(of boxes: [Box]) -> Box? {
    guard let first = boxes.first else { return nil }
    return boxes.dropFirst().reduce(first) { all, box in
        Box(
            left: min(all.left, box.left), top: min(all.top, box.top),
            right: max(all.right, box.right), bottom: max(all.bottom, box.bottom)
        )
    }
}

/// Two screens, a toolbar and the pad under each other. `beside`: the screens side by side.
public func dualFrameAbovePad(
    width: Int, height: Int, safe: Box, density: Float, view: ScreenView, beside: Bool
) -> ScreenFrame {
    let content = contentBox(width: width, height: height, insets: safe)
    let toolbarHeight = min(toolbarSize * density, content.height)
    let gap = min(toolbarGap * density, content.height - toolbarHeight)
    let free = content.height - toolbarHeight - gap
    let section = (view == .full ? dualFullHeight : dualPortraitHeight) * density
    let largest = min(content.width / (portraitWidth * density), maxScale)
    let smallest = min(largest, 1, free * (1 - minScreensShare) / section)
    let area = Box(
        left: content.left, top: content.top,
        right: content.right, bottom: content.top + free - section * smallest
    )
    let screens = dualScreens(in: area, view: view, beside: beside)
    let game = union(of: screens) ?? area
    // What the screens cannot use goes to the buttons.
    let scale = max(smallest, min((free - game.height) / section, largest))
    let toolbar = Box(
        left: content.left, top: game.bottom + gap,
        right: content.right, bottom: game.bottom + gap + toolbarHeight
    )
    let padHeight = section * scale
    let zone = centeredBox(
        area: content, width: portraitWidth * density * scale, height: padHeight, top: content.bottom - padHeight
    )
    let spread = isTablet(width: width, height: height, density: density) ? zone.left - content.left : 0
    return ScreenFrame(
        game: game, toolbar: toolbar, zones: [.portrait: zone], scale: scale, spread: spread, screens: screens
    )
}

/// Two screens side by side between the rails.
public func dualRailFrame(
    width: Int, height: Int, safe: Box, density: Float, view: ScreenView, gestures: Box? = nil
) -> ScreenFrame {
    let content = contentBox(width: width, height: height, insets: safe)
    let rail = isTablet(width: width, height: height, density: density)
        ? dualRailTablet * density
        : max(dualRailMin * density, min(content.width * dualRailShare, dualRailMax * density))
    let between = max(content.width - 2 * rail, content.width / 3)
    let area = centeredBox(area: content, width: between, height: content.height)
    let screens = dualScreens(in: area, view: view, beside: true, centered: true)
    return railFrame(
        width: width, height: height, safe: safe, density: density, gestures: gestures,
        game: union(of: screens) ?? area, screens: screens
    )
}

/// Names a choice that is kept for each game.
func gameChoiceKey(_ choice: String, statesPath: String) -> String {
    let url = URL(fileURLWithPath: statesPath)
    let system = url.deletingLastPathComponent().lastPathComponent
    return "\(choice):\(system)/\(url.lastPathComponent)"
}

/// The player's choice of screen sizes, for each game and each way to hold the device.
public struct GameScreenViews {
    private let defaults: UserDefaults
    private let gameKey: String

    /// `statesPath`: the folder of the game's states, which names the system and the game.
    public init(statesPath: String, defaults: UserDefaults = .standard) {
        self.defaults = defaults
        self.gameKey = gameChoiceKey("screen-views", statesPath: statesPath)
    }

    public func view(portrait: Bool) -> ScreenView {
        ScreenView.stored(defaults.string(forKey: key(portrait)), portrait: portrait)
    }

    public func choose(_ view: ScreenView, portrait: Bool) {
        defaults.set(view.rawValue, forKey: key(portrait))
    }

    private func key(_ portrait: Bool) -> String { "\(gameKey):\(portrait ? "portrait" : "landscape")" }
}
