import Foundation
import NostyraGameLogic
import XCTest

final class AnalogStickVectorTests: XCTestCase {
    func testCenterAndDeadZoneAreNeutral() {
        let center = stickVector(dx: 0, dy: 0, radius: 100)
        XCTAssertEqual(center.x, 0)
        XCTAssertEqual(center.y, 0)

        let insideDeadZone = stickVector(dx: 4, dy: -4, radius: 100)
        XCTAssertEqual(insideDeadZone.x, 0)
        XCTAssertEqual(insideDeadZone.y, 0)

        let zeroRadius = stickVector(dx: 50, dy: 50, radius: 0)
        XCTAssertEqual(zeroRadius.x, 0)
        XCTAssertEqual(zeroRadius.y, 0)
    }

    func testEdgeUsesFullSignedRange() {
        let right = stickVector(dx: 100, dy: 0, radius: 100)
        XCTAssertEqual(right.x, stickMax)
        XCTAssertEqual(right.y, 0)

        let left = stickVector(dx: -200, dy: 0, radius: 100)
        XCTAssertEqual(left.x, -stickMax)
        XCTAssertEqual(left.y, 0)

        let down = stickVector(dx: 0, dy: 100, radius: 100)
        XCTAssertEqual(down.x, 0)
        XCTAssertEqual(down.y, stickMax)
    }

    func testDiagonalClampsToCircle() {
        let diagonal = stickVector(dx: 200, dy: -200, radius: 100)
        XCTAssertGreaterThan(diagonal.x, 0)
        XCTAssertLessThan(diagonal.y, 0)
        XCTAssertLessThanOrEqual(hypot(Double(diagonal.x), Double(diagonal.y)), Double(stickMax))
    }
}
