#if os(iOS)
import Foundation
#if canImport(NostyraFFI)
import NostyraFFI
import NostyraGameLogic
#endif

/// What a Nintendo DS has beside its buttons.
final class GameDualScreen: @unchecked Sendable {
    private let lock = NSLock()
    private var _closed = false
    private var applied = false

    /// The player folded the console. A game always starts with it open.
    var closed: Bool {
        get {
            lock.lock()
            defer { lock.unlock() }
            return _closed
        }
        set {
            lock.lock()
            _closed = newValue
            lock.unlock()
        }
    }

    /// Emulation thread only.
    func beforeFrame(controls: GameControlState) {
        let requested = closed
        if applied != requested && nostyra_game_lid(requested) { applied = requested }
        let at = controls.pen.next() ?? PenPixel(x: -1, y: -1)
        _ = nostyra_game_pen(at.x, at.y)
    }
}
#endif
