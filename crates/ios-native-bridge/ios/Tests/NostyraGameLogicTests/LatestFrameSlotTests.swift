import NostyraGameLogic
import XCTest

final class LatestFrameSlotTests: XCTestCase {
    func testTakeUsesLatestFrameAndItsGeometry() {
        let slot = LatestFrameSlot()
        XCTAssertFalse(slot.take { _, _, _, _ in XCTFail("Unexpected frame") })

        [UInt32(1)].withUnsafeBufferPointer {
            slot.submit(pixels: $0.baseAddress!, width: 1, height: 1)
        }
        [UInt32(2), 3].withUnsafeBufferPointer {
            slot.submit(pixels: $0.baseAddress!, width: 2, height: 1, displayAspect: 1.5)
        }

        XCTAssertEqual(slot.droppedCount, 1)
        XCTAssertTrue(slot.take { pixels, width, height, aspect in
            XCTAssertEqual(width, 2)
            XCTAssertEqual(height, 1)
            XCTAssertEqual(aspect, 1.5)
            XCTAssertEqual(Array(UnsafeBufferPointer(start: pixels, count: 2)), [2, 3])
        })
        XCTAssertFalse(slot.take { _, _, _, _ in XCTFail("Unexpected frame") })
    }

    func testTheLastFrameCanBeDrawnAgain() {
        let slot = LatestFrameSlot()
        slot.takeAgain { _, _, _, _ in XCTFail("Unexpected frame") }
        [UInt32(7), 8].withUnsafeBufferPointer {
            slot.submit(pixels: $0.baseAddress!, width: 1, height: 2, displayAspect: 2)
        }
        slot.takeAgain { _, _, _, _ in XCTFail("Not taken yet") }
        slot.take { _, _, _, _ in }
        for _ in 0..<2 {
            var drawn: [UInt32] = []
            slot.takeAgain { pixels, width, height, aspect in
                XCTAssertEqual([width, height], [1, 2])
                XCTAssertEqual(aspect, 2)
                drawn = Array(UnsafeBufferPointer(start: pixels, count: 2))
            }
            XCTAssertEqual(drawn, [7, 8])
        }
    }

    func testSubmitDuringTakeDoesNotChangeBorrowedPixels() {
        let slot = LatestFrameSlot()
        [UInt32(1)].withUnsafeBufferPointer {
            slot.submit(pixels: $0.baseAddress!, width: 1, height: 1)
        }
        XCTAssertTrue(slot.take { pixels, _, _, _ in
            [UInt32(2)].withUnsafeBufferPointer {
                slot.submit(pixels: $0.baseAddress!, width: 1, height: 1)
            }
            XCTAssertEqual(pixels.pointee, 1)
        })
        XCTAssertTrue(slot.take { pixels, _, _, _ in
            XCTAssertEqual(pixels.pointee, 2)
        })
        XCTAssertEqual(slot.droppedCount, 0)
    }
}
