import NostyraGameLogic
import XCTest

final class GameSpeedTests: XCTestCase {
    private var speed = GameSpeed()
    private let timeout: Int64 = 400

    override func setUp() {
        super.setUp()
        speed = GameSpeed()
    }

    private func gesture(duration: Int64, expected: PlaybackSpeed) {
        speed.press()
        XCTAssertTrue(speed.fastForward)
        XCTAssertEqual(speed.current, .unlimited)
        speed.release(heldMillis: duration, tapTimeoutMillis: timeout)
        XCTAssertEqual(speed.current, expected)
    }

    func testTapsToggleFastForwardAndRestorePickedSpeed() {
        speed.select(.five)
        gesture(duration: 50, expected: .unlimited)
        XCTAssertTrue(speed.toggled)
        gesture(duration: 50, expected: .five)
        XCTAssertFalse(speed.fastForward)
    }

    func testHoldsPreserveThePreviousToggleState() {
        speed.select(.five)
        gesture(duration: timeout, expected: .five)
        XCTAssertFalse(speed.toggled)
        gesture(duration: 50, expected: .unlimited)
        gesture(duration: 2000, expected: .unlimited)
        XCTAssertTrue(speed.toggled)
    }

    func testFastForwardKeepsBaseAndSelectingClearsTheToggle() {
        speed.select(.five)
        gesture(duration: 50, expected: .unlimited)
        XCTAssertEqual(speed.base, .five)
        speed.select(.double)
        XCTAssertFalse(speed.toggled)
        XCTAssertEqual(speed.current, .double)
    }

    func testCancellingHoldKeepsToggleAndIgnoresLateRelease() {
        speed.select(.five)
        speed.press()
        speed.cancelHold()
        speed.release(heldMillis: 50, tapTimeoutMillis: timeout)
        XCTAssertFalse(speed.toggled)
        XCTAssertEqual(speed.current, .five)

        gesture(duration: 50, expected: .unlimited)
        speed.press()
        speed.cancelHold()
        speed.release(heldMillis: 50, tapTimeoutMillis: timeout)
        XCTAssertTrue(speed.toggled)
        XCTAssertEqual(speed.current, .unlimited)
    }

    func testFrameIntervalAndClock() {
        XCTAssertEqual(PlaybackSpeed.unlimited.frameIntervalNanos(fps: 60), 0)
        XCTAssertEqual(PlaybackSpeed.normal.frameIntervalNanos(fps: 60), 16_666_666)
        XCTAssertEqual(PlaybackSpeed.double.frameIntervalNanos(fps: 60), 8_333_333)
        XCTAssertEqual(PlaybackSpeed.half.frameIntervalNanos(fps: 60), 33_333_333)

        let clock = GameFrameClock()
        let interval = PlaybackSpeed.normal.frameIntervalNanos(fps: 60)
        let wait = clock.waitNanos(started: 100_000_000, now: 105_000_000, frameInterval: interval)
        XCTAssertEqual(wait, interval - 5_000_000)
        XCTAssertEqual(clock.waitNanos(started: 120_000_000, now: 121_000_000, frameInterval: 0), 0)
    }

    /// How many milliseconds of sound are left before each frame brings its own.
    private func soundLeft(frames: Int, stalls: [Int: UInt64], soundNanos: UInt64) -> [UInt64] {
        let ms: UInt64 = 1_000_000
        let clock = GameFrameClock()
        var now = 1_000 * ms, played = now, ready = 45 * ms
        return (0..<frames).map { frame in
            let started = now
            now += (stalls[frame] ?? 5) * ms
            ready -= min(ready, now - played)
            played = now
            let left = ready
            ready += 20 * ms
            now += clock.waitNanos(started: started, now: now, frameInterval: 20 * ms, soundNanos: soundNanos)
            return left / ms
        }
    }

    func testTheSoundCushionFillsUpAgainAfterAStall() {
        let stalls: [Int: UInt64] = [50: 250]
        let left = soundLeft(frames: 300, stalls: stalls, soundNanos: 45_000_000)
        XCTAssertEqual(left[50], 0)
        XCTAssertTrue(left.dropFirst(70).allSatisfy { $0 >= 40 })
        // What the clock did before: next to nothing was left for the whole game.
        let before = soundLeft(frames: 300, stalls: stalls, soundNanos: 0)
        XCTAssertTrue(before.dropFirst(70).allSatisfy { $0 < 25 })
    }

    func testALongStallIsNotPlayedBackInARush() {
        let ms: UInt64 = 1_000_000
        let clock = GameFrameClock()
        _ = clock.waitNanos(started: 1_000 * ms, now: 1_000 * ms, frameInterval: 20 * ms, soundNanos: 45 * ms)
        // Two seconds late: only the sound that is missing is won back.
        var now = 3_000 * ms, rushed = 0
        while true {
            let wait = clock.waitNanos(started: now, now: now + 5 * ms, frameInterval: 20 * ms, soundNanos: 45 * ms)
            now += 5 * ms + wait
            if wait > 0 { break }
            rushed += 1
        }
        XCTAssertTrue((1...4).contains(rushed), "\(rushed)")
    }
}
