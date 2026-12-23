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
}
