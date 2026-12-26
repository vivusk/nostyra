import Foundation

/// Pixels of the lower screen of a Nintendo DS.
public let penWidth = 256
public let penHeight = 192

public struct PenPixel: Equatable, Sendable {
    public let x: Int32
    public let y: Int32

    public init(x: Int32, y: Int32) {
        self.x = x
        self.y = y
    }

    /// The pixel under a finger in a view of this size; a finger beside it stays at the edge.
    public init(x: Double, y: Double, width: Double, height: Double) {
        func pixel(_ at: Double, _ size: Double, _ pixels: Int) -> Int32 {
            guard size > 0, at.isFinite else { return 0 }
            return Int32(max(0, min((at / size * Double(pixels)).rounded(.down), Double(pixels - 1))))
        }
        self.init(x: pixel(x, width, penWidth), y: pixel(y, height, penHeight))
    }
}

/// Where the pen is. The display sets it, the emulation reads it once per frame.
/// Matches Android `GamePen.kt`.
public final class GamePen: @unchecked Sendable {
    /// Many games look at the pen in every second frame.
    public static let minFrames = 2

    private let lock = NSLock()
    private var at: PenPixel?
    private var lifted = false
    private var frames = 0

    public init() {}

    public func touch(_ pixel: PenPixel) {
        lock.lock()
        defer { lock.unlock() }
        if at == nil || lifted { frames = 0 }
        at = pixel
        lifted = false
    }

    /// A tap may be over before the game has looked: it sees the pen for `minFrames` frames.
    public func lift() {
        lock.lock()
        defer { lock.unlock() }
        lifted = true
        if frames >= Self.minFrames { at = nil }
    }

    public func cancel() {
        lock.lock()
        defer { lock.unlock() }
        at = nil
        lifted = false
    }

    /// For the next frame of the game; nil: the pen is up.
    public func next() -> PenPixel? {
        lock.lock()
        defer { lock.unlock() }
        guard let now = at else { return nil }
        frames += 1
        if lifted && frames >= Self.minFrames { at = nil }
        return now
    }
}
