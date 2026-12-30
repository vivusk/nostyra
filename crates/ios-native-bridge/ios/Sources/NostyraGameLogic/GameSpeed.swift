import Foundation

/// Playback speed options matching Android `PlaybackSpeed` in `GameSpeed.kt`.
public enum PlaybackSpeed: CaseIterable, Equatable, Hashable, Sendable {
    case half
    case normal
    case double
    case five
    case ten
    case unlimited

    public var label: String {
        switch self {
        case .half: return "0.5x"
        case .normal: return "1x"
        case .double: return "2x"
        case .five: return "5x"
        case .ten: return "10x"
        case .unlimited: return "xxx"
        }
    }

    public var multiplier: Double? {
        switch self {
        case .half: return 0.5
        case .normal: return 1.0
        case .double: return 2.0
        case .five: return 5.0
        case .ten: return 10.0
        case .unlimited: return nil
        }
    }

    public var previewIntervalNanos: UInt64 {
        switch self {
        case .ten, .unlimited: return 33_000_000
        default: return 16_000_000
        }
    }

    /// Selectable base speeds shown in the in-game menu (all except `.unlimited`).
    public static var selectable: [PlaybackSpeed] {
        allCases.filter { $0 != .unlimited }
    }

    public func frameIntervalNanos(fps: Double) -> UInt64 {
        guard let multiplier else { return 0 }
        let clampedFps = min(max(fps, 1.0), 240.0)
        return UInt64(1_000_000_000.0 / (clampedFps * multiplier))
    }
}

/// Anchors each deadline to the last one so late frames don't slow the whole game.
public final class GameFrameClock {
    private var interval: UInt64 = 0
    private var deadline: UInt64 = 0
    private var batchSize: UInt64 = 1
    private var remainingInBatch: UInt64 = 1

    public init() {}

    public func reset() {
        interval = 0
        deadline = 0
        remainingInBatch = 1
    }

    /// `soundNanos`: how much sound is kept ready while it plays. A stall eats it up, so that much
    /// time is won back; without that the sound would break off at every heavy frame from then on.
    public func waitNanos(started: UInt64, now: UInt64, frameInterval: UInt64, soundNanos: UInt64 = 0) -> UInt64 {
        if frameInterval == 0 {
            reset()
            return 0
        }
        // Bound catch-up after a stall, a pause, or a speed change.
        let maxCatchup = max(frameInterval * 3, 24_000_000, soundNanos)
        let changed = frameInterval != interval
        if changed || started > deadline && (started - deadline) > maxCatchup {
            interval = frameInterval
            deadline = changed ? started : started - min(soundNanos, started)
            // A few frames per sleep avoid sub-millisecond timer waits at high speed.
            batchSize = (8_000_000 + interval - 1) / interval
            remainingInBatch = batchSize
        }
        deadline &+= interval
        if remainingInBatch > 1 {
            remainingInBatch -= 1
            return 0
        }
        remainingInBatch = batchSize
        return deadline > now ? (deadline - now) : 0
    }
}

/// Thread-safe fast-forward toggle/hold state matching Android `GameSpeed`.
public final class GameSpeed: @unchecked Sendable {
    private let lock = NSLock()
    private var _current: PlaybackSpeed = .normal
    private var _base: PlaybackSpeed = .normal
    private var _toggled = false
    private var _holding = false

    public init() {}

    public var current: PlaybackSpeed {
        lock.lock()
        defer { lock.unlock() }
        return _current
    }

    public var base: PlaybackSpeed {
        lock.lock()
        defer { lock.unlock() }
        return _base
    }

    public var toggled: Bool {
        lock.lock()
        defer { lock.unlock() }
        return _toggled
    }

    public var fastForward: Bool {
        lock.lock()
        defer { lock.unlock() }
        return _toggled || _holding
    }

    public func press() {
        lock.lock()
        _holding = true
        updateCurrentLocked()
        lock.unlock()
    }

    public func release(heldMillis: Int64, tapTimeoutMillis: Int64) {
        lock.lock()
        defer { lock.unlock() }
        guard _holding else { return }
        _holding = false
        if heldMillis < tapTimeoutMillis {
            _toggled.toggle()
        }
        updateCurrentLocked()
    }

    public func cancelHold() {
        lock.lock()
        _holding = false
        updateCurrentLocked()
        lock.unlock()
    }

    public func select(_ speed: PlaybackSpeed) {
        lock.lock()
        _base = speed
        _toggled = false
        updateCurrentLocked()
        lock.unlock()
    }

    private func updateCurrentLocked() {
        _current = (_toggled || _holding) ? .unlimited : _base
    }
}
