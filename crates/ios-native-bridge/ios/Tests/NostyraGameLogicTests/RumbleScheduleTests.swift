import XCTest
@testable import NostyraGameLogic

final class RumbleScheduleTests: XCTestCase {
    private let both: UInt32 = 0x8000_4000
    private let weakOnly: UInt32 = 0x0000_ffff
    private let millisecond: UInt64 = 1_000_000

    func testTellsChangesAtOnceAndNothingInBetween() {
        var schedule = RumbleSchedule()
        XCTAssertNil(schedule.afterFrame(packed: 0, nowNanos: 0), "still from the start")
        XCTAssertEqual(schedule.afterFrame(packed: both, nowNanos: 1), .turn(MotorStrength(packed: both)))
        XCTAssertNil(schedule.afterFrame(packed: both, nowNanos: 17 * millisecond))
        XCTAssertEqual(
            schedule.afterFrame(packed: weakOnly, nowNanos: 33 * millisecond),
            .turn(MotorStrength(packed: weakOnly)))
        XCTAssertEqual(schedule.afterFrame(packed: 0, nowNanos: 50 * millisecond), .stop)
        XCTAssertNil(schedule.afterFrame(packed: 0, nowNanos: 5000 * millisecond), "still needs no reminder")
    }

    func testRenewsALongRumbleBeforeItsEffectEnds() {
        var schedule = RumbleSchedule()
        var orders: [UInt64] = []
        for frame in 0..<120 {
            let now = UInt64(frame) * 17
            if schedule.afterFrame(packed: both, nowNanos: now * millisecond) != nil { orders.append(now) }
        }
        XCTAssertGreaterThan(orders.count, 3)
        for (order, next) in zip(orders, orders.dropFirst()) {
            XCTAssertLessThan(Double(next - order) / 1000, RumbleSchedule.effectSeconds)
            XCTAssertGreaterThanOrEqual(next - order, 500)
        }
    }

    func testAPauseStopsOnceAndTheGameGoesOnAtOnce() {
        var schedule = RumbleSchedule()
        XCTAssertNil(schedule.stop())
        _ = schedule.afterFrame(packed: both, nowNanos: 0)
        XCTAssertEqual(schedule.stop(), .stop)
        XCTAssertNil(schedule.stop())
        XCTAssertEqual(schedule.afterFrame(packed: both, nowNanos: 1), .turn(MotorStrength(packed: both)))
    }

    func testOneMotorFeelsTheWeakOneHalf() {
        XCTAssertEqual(MotorStrength(packed: 0x8000_4000).combined, 0x8000)
        XCTAssertEqual(MotorStrength(packed: 0x1000_ffff).combined, 0x7fff)
        XCTAssertEqual(MotorStrength(packed: 0xffff_ffff).combined, 0xffff)
    }
}
