import Foundation

/// How far something was moved, in shares of the window: so it also fits one of another size.
public struct Shift: Equatable, Sendable {
    public let x: Float
    public let y: Float

    public static let none = Shift(x: 0, y: 0)

    public init(x: Float, y: Float) {
        self.x = x
        self.y = y
    }
}

/// What the player changed on one pad. Without changes everything lies where the layouts put it.
/// Matches Android `PadEdits.kt`.
public struct PadEdits: Equatable, Sendable {
    public static let pictureScales: ClosedRange<Float> = 0.5...3

    public private(set) var moved: [PadControl: Shift] = [:]
    public private(set) var hidden: Set<PadControl> = []
    public var picture = Shift.none
    public var pictureScale: Float = 1

    public init() {}

    public var pictureChanged: Bool { picture != .none || pictureScale != 1 }

    public mutating func move(_ control: PadControl, by shift: Shift) { moved[control] = shift }

    /// Menu stays: without it there is no way back to the editor.
    public mutating func toggle(_ control: PadControl) {
        guard control != .menu else { return }
        if hidden.remove(control) == nil { hidden.insert(control) }
    }

    public var stored: String {
        func number(_ value: Float) -> String { String(format: "%.5f", locale: Locale(identifier: "en_US_POSIX"), value) }
        var parts = moved.map { "\($0.key.rawValue)=\(number($0.value.x)),\(number($0.value.y))" }
        parts += hidden.map { "hidden=\($0.rawValue)" }
        if pictureChanged { parts.append("picture=\(number(picture.x)),\(number(picture.y)),\(number(pictureScale))") }
        return parts.sorted().joined(separator: ";")
    }

    /// Leaves out what it does not understand, for example a button of a later version.
    public init(stored: String?) {
        for part in (stored ?? "").split(separator: ";") {
            let pair = part.split(separator: "=")
            guard pair.count == 2 else { continue }
            if pair[0] == "hidden" {
                if let control = PadControl(rawValue: String(pair[1])), !hidden.contains(control) { toggle(control) }
                continue
            }
            let numbers = pair[1].split(separator: ",").map { Float($0).flatMap { $0.isFinite ? $0 : nil } ?? 0 }
            if pair[0] == "picture", numbers.count == 3 {
                picture = Shift(x: numbers[0], y: numbers[1])
                pictureScale = min(max(numbers[2], Self.pictureScales.lowerBound), Self.pictureScales.upperBound)
            } else if numbers.count == 2, let control = PadControl(rawValue: String(pair[0])) {
                move(control, by: Shift(x: numbers[0], y: numbers[1]))
            }
        }
    }
}

/// Systems with the same pad share their changes. Each way to hold the device has its own, and so
/// has a tablet.
public func padEditsKey(kind: PadKind, width: Int, height: Int, view: ScreenView) -> String {
    let way = controlsBelow(kind: kind, width: width, height: height) ? "below" : "beside"
    let device = isTablet(width: width, height: height, density: 1) ? "tablet" : "phone"
    // The buttons of a Nintendo DS have other places with each choice of screens.
    return ([kind.rawValue, way, device] + (kind == .ds ? [view.rawValue] : [])).joined(separator: ":")
}

public struct PadEditsStore {
    private let defaults: UserDefaults

    public init(defaults: UserDefaults = .standard) { self.defaults = defaults }

    public subscript(key: String) -> PadEdits {
        get { PadEdits(stored: defaults.string(forKey: "pad-edits:\(key)")) }
        nonmutating set {
            defaults.set(newValue == PadEdits() ? nil : newValue.stored, forKey: "pad-edits:\(key)")
        }
    }
}

extension Box {
    /// The box moved by `shift`, but never out of the window.
    public func shifted(by shift: Shift, in window: Box) -> Box {
        if shift == .none { return self }
        return moved(toX: left + shift.x * window.width, y: top + shift.y * window.height, in: window)
    }

    public func moved(toX x: Float, y: Float, in window: Box) -> Box {
        let left = max(min(x, window.right - width), window.left)
        let top = max(min(y, window.bottom - height), window.top)
        return Box(left: left, top: top, right: left + width, bottom: top + height)
    }

    /// What `shifted` needs to bring this box to `target`.
    public func shift(to target: Box, in window: Box) -> Shift {
        Shift(
            x: window.width > 0 ? (target.left - left) / window.width : 0,
            y: window.height > 0 ? (target.top - top) / window.height : 0
        )
    }

    /// What `withPicture` needs to bring the middle of this picture to that of `target`.
    public func centerShift(to target: Box, in window: Box) -> Shift {
        centeredBox(area: self, width: target.width, height: target.height).shift(to: target, in: window)
    }

    public func overlaps(_ other: Box) -> Bool {
        left < other.right && other.left < right && top < other.bottom && other.top < bottom
    }
}

extension ScreenFrame {
    /// The picture bigger or smaller and elsewhere, always whole in the window. Its area grows each
    /// way as far as there is room: a wide picture goes on growing where the height is used up.
    public func withPicture(_ edits: PadEdits, in window: Box) -> ScreenFrame {
        guard edits.pictureChanged, game.width > 0, game.height > 0 else { return self }
        var width = min(game.width * edits.pictureScale, window.width)
        var height = min(game.height * edits.pictureScale, window.height)
        if !screens.isEmpty {
            // Two screens keep their places beside or below each other.
            let fit = min(width / game.width, height / game.height)
            width = game.width * fit
            height = game.height * fit
        }
        let centered = centeredBox(area: game, width: width, height: height)
        let area = centered.moved(
            toX: centered.left + edits.picture.x * window.width,
            y: centered.top + edits.picture.y * window.height,
            in: window
        )
        let scale = area.width / game.width
        let moved = screens.map { screen -> Box in
            let left = area.left + (screen.left - game.left) * scale
            let top = area.top + (screen.top - game.top) * scale
            return Box(left: left, top: top, right: left + screen.width * scale, bottom: top + screen.height * scale)
        }
        return ScreenFrame(
            game: area, toolbar: toolbar, zones: zones, scale: self.scale, yScale: yScale, spread: spread, screens: moved
        )
    }
}

private let toolbarButton: Float = 44
private let toolbarButtonGap: Float = 2
private let toolbarEnd: Float = 8

/// The buttons in the toolbar below the picture, from left to right. The rails have none.
public func toolbarControls(kind: PadKind) -> [PadControl] {
    [.rewind] + (kind == .ds ? [.screenSize, .mic] : []) + [.saveState, .loadState, .menu]
}

func toolbarPlaces(kind: PadKind, toolbar: Box, density: Float) -> [(control: PadControl, box: Box)] {
    let controls = toolbarControls(kind: kind)
    let size = toolbarButton * density
    let top = toolbar.top + (toolbar.height - size) / 2
    return controls.enumerated().map { index, control in
        let after = Float(controls.count - 1 - index)
        let right = toolbar.right - (toolbarEnd + after * (toolbarButton + toolbarButtonGap)) * density
        return (control, Box(left: right - size, top: top, right: right, bottom: top + size))
    }
}
