#if os(iOS)
import Foundation
#if canImport(NostyraFFI)
import NostyraFFI
import NostyraGameLogic
#endif

/// How the player holds the Wii Remote, and where it points.
final class GameWiiRemote: @unchecked Sendable {
    private let lock = NSLock()
    private var _grip: WiiGrip
    /// Nil: the core has not been told yet.
    private var applied: WiiGrip?

    init(grip: WiiGrip) { _grip = grip }

    var grip: WiiGrip {
        get {
            lock.lock()
            defer { lock.unlock() }
            return _grip
        }
        set {
            lock.lock()
            _grip = newValue
            lock.unlock()
        }
    }

    /// Emulation thread only.
    func beforeFrame(controls: GameControlState) {
        let requested = grip
        if applied != requested && nostyra_game_grip(UInt32(requested.rawValue)) { applied = requested }
        // Without a finger the core keeps pointing at the last place.
        let at = controls.pen.next() ?? PenPixel(x: -1, y: -1)
        _ = nostyra_game_pen(at.x, at.y)
    }
}
#endif
