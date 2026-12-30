import Foundation

/// Closer than this, in dp, a control goes to the line.
private let snapReach: Float = 6
/// Layouts put controls side by side; so much, in dp, is rounding.
private let slack: Float = 0.5
private let searchStep: Float = 4
/// So far, in dp, a control goes along its line to a free place, before any other place counts.
private let alongLine: Float = 72

/// What a control takes up: a box with rounded corners. A round button is all corner.
/// Matches Android `PadSnap.kt`.
public struct Solid: Equatable, Sendable {
    public let box: Box
    public let corner: Float

    public init(box: Box, corner: Float) {
        self.box = box
        self.corner = corner
    }

    init(_ control: PadControl, shape: PadShape, box: Box, density: Float) {
        let side = min(box.width, box.height)
        switch control {
        case .stickL, .stickR: self.init(box: box, corner: side / 2)
        // Nothing is drawn in its corners.
        case .dpad: self.init(box: box, corner: side / 4)
        default: self.init(box: box, corner: shape == .round ? side / 2 : min(8 * density, side / 2))
        }
    }

    func at(_ x: Float, _ y: Float, in window: Box) -> Solid {
        Solid(box: box.moved(toX: x, y: y, in: window), corner: corner)
    }

    public func clashes(with other: Solid, density: Float = 1) -> Bool {
        let a = box, b = other.box
        let both = corner + other.corner
        let x = max(0, max(a.left - b.right, b.left - a.right) + both)
        let y = max(0, max(a.top - b.bottom, b.top - a.bottom) + both)
        return hypot(x, y) < both - slack * density
    }

    /// The free place closest to this one; nil: there is none. `onColumn`, `onRow`: it lies on a line
    /// that it should not leave.
    public func free(beside others: [Solid], in window: Box, density: Float, onColumn: Bool = false, onRow: Bool = false) -> Box? {
        func isFree(_ solid: Solid) -> Bool { !others.contains { solid.clashes(with: $0, density: density) } }
        if isFree(self) { return box }
        func distance(_ to: Box) -> Float { hypot(to.left - box.left, to.top - box.top) }
        func closest(_ radius: Float, _ directions: [(Float, Float)]) -> Box? {
            directions.map { at(box.left + $0.0 * radius, box.top + $0.1 * radius, in: window) }
                .filter(isFree).map(\.box).min { distance($0) < distance($1) }
        }
        func search(upTo limit: Float, _ directions: [(Float, Float)]) -> Box? {
            var radius = searchStep * density
            while radius <= limit {
                if let found = closest(radius, directions) { return found }
                radius += searchStep * density
            }
            return nil
        }
        let line: [(Float, Float)] = (onRow ? [(-1, 0), (1, 0)] : []) + (onColumn ? [(0, -1), (0, 1)] : [])
        let around = (0..<32).map { step -> (Float, Float) in
            let angle = Float(step) * .pi / 16
            return (cos(angle), sin(angle))
        }
        guard var free = search(upTo: alongLine * density, line)
            ?? search(upTo: hypot(window.width, window.height), around) else { return nil }
        // Up to the edge of what is in the way.
        var taken = box
        for _ in 0..<6 {
            let middle = at((free.left + taken.left) / 2, (free.top + taken.top) / 2, in: window)
            if isFree(middle) { free = middle.box } else { taken = middle.box }
        }
        return free
    }
}

/// A line that shows with what a control is aligned.
public struct SnapGuide: Equatable, Sendable {
    public let vertical: Bool
    public let at: Float
    public let from: Float
    public let to: Float
}

/// Where something goes that a finger has brought to `box`: in line with the middle of another
/// control or of the window, if that is close.
public func aligned(_ box: Box, with others: [Box], in window: Box, density: Float) -> Box {
    func shift(_ middle: Float, _ lines: [Float]) -> Float {
        let shifts = lines.map { $0 - middle }.filter { abs($0) <= snapReach * density }
        return shifts.min { abs($0) < abs($1) } ?? 0
    }
    let x = shift(box.middleX, (others + [window]).map(\.middleX))
    let y = shift(box.middleY, (others + [window]).map(\.middleY))
    return box.moved(toX: box.left + x, y: box.top + y, in: window)
}

/// The lines on which `box` lies.
public func snapGuides(of box: Box, with others: [Box], in window: Box, density: Float) -> [SnapGuide] {
    func same(_ a: Float, _ b: Float) -> Bool { abs(a - b) < slack * density }
    let inColumn = (others + [window]).filter { same($0.middleX, box.middleX) }
    let inRow = (others + [window]).filter { same($0.middleY, box.middleY) }
    var guides: [SnapGuide] = []
    if !inColumn.isEmpty {
        let all = inColumn + [box]
        guides.append(SnapGuide(vertical: true, at: box.middleX, from: all.map(\.top).min()!, to: all.map(\.bottom).max()!))
    }
    if !inRow.isEmpty {
        let all = inRow + [box]
        guides.append(SnapGuide(vertical: false, at: box.middleY, from: all.map(\.left).min()!, to: all.map(\.right).max()!))
    }
    return guides
}

extension Solid {
    /// Where a finger puts this control: in line with others if it is close to that, and never on
    /// them. Nil: there is no room.
    public func placed(beside others: [Solid], in window: Box, density: Float) -> Box? {
        let boxes = others.map(\.box)
        let target = aligned(box, with: boxes, in: window, density: density)
        let guides = snapGuides(of: target, with: boxes, in: window, density: density)
        return Solid(box: target, corner: corner).free(
            beside: others, in: window, density: density,
            onColumn: guides.contains(where: \.vertical), onRow: guides.contains { !$0.vertical }
        )
    }
}

extension Box {
    var middleX: Float { (left + right) / 2 }
    var middleY: Float { (top + bottom) / 2 }
}
