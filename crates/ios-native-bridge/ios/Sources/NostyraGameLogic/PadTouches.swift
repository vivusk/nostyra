import Foundation

/// Which control each finger on the pad holds. A finger may slide from one button to the next.
public struct PadTouches<Finger: Hashable> {
    /// Fingers that came down on the pad; nil: beside every control now.
    private var held: [Finger: PadControl?] = [:]

    public init() {}

    public var controls: Set<PadControl> { Set(held.values.compactMap { $0 }) }

    /// The bits of the held buttons.
    public var buttons: UInt32 {
        controls.reduce(0) { mask, control in mask | (control.bit.map { 1 << UInt32($0) } ?? 0) }
    }

    public func control(of finger: Finger) -> PadControl? { held[finger] ?? nil }

    public mutating func began(_ finger: Finger, on control: PadControl?) {
        held[finger] = .some(control)
    }

    /// True: the finger holds another control now. Not for one that was let go: it has to come
    /// down again. A finger on Menu, fast-forward and the like stays with it.
    public mutating func moved(_ finger: Finger, to control: PadControl?) -> Bool {
        guard let previous = held[finger] else { return false }
        if let previous, !previous.takesSlidingFinger { return false }
        let next = control.flatMap { $0.takesSlidingFinger ? $0 : nil }
        held[finger] = .some(next)
        return next != previous
    }

    public mutating func ended(_ finger: Finger) -> PadControl? {
        (held.removeValue(forKey: finger) ?? nil)
    }

    /// Lets go of everything, also of fingers that are still on the glass.
    public mutating func cancelAll() {
        held.removeAll()
    }
}
