import XCTest

final class GameAudioRingBufferTests: XCTestCase {
    func testWrapAroundPreservesSampleOrder() {
        let ring = GameAudioRingBuffer(capacityFrames: 4) // 8 Int16 samples
        let first: [Int16] = [1, 2, 3, 4, 5, 6]
        first.withUnsafeBufferPointer { ring.write($0.baseAddress!, sampleCount: $0.count) }
        XCTAssertEqual(ring.availableSamples, 6)

        var out = [Int16](repeating: -1, count: 4)
        let read1 = out.withUnsafeMutableBufferPointer { ring.readInterleaved(into: $0.baseAddress!, sampleCount: 4) }
        XCTAssertEqual(read1, 4)
        XCTAssertEqual(out, [1, 2, 3, 4])

        // Next write wraps past the end of the 8-sample backing storage.
        let second: [Int16] = [7, 8, 9, 10, 11, 12]
        second.withUnsafeBufferPointer { ring.write($0.baseAddress!, sampleCount: $0.count) }
        XCTAssertEqual(ring.availableSamples, 8)
        XCTAssertEqual(ring.overrunCount, 0)

        var all = [Int16](repeating: -1, count: 8)
        let read2 = all.withUnsafeMutableBufferPointer { ring.readInterleaved(into: $0.baseAddress!, sampleCount: 8) }
        XCTAssertEqual(read2, 8)
        XCTAssertEqual(all, [5, 6, 7, 8, 9, 10, 11, 12])
        XCTAssertEqual(ring.underrunCount, 0)
    }

    func testUnderrunPadsWithSilenceAndCountsUnderrun() {
        let ring = GameAudioRingBuffer(capacityFrames: 4)
        let input: [Int16] = [16384, -16384]
        input.withUnsafeBufferPointer { ring.write($0.baseAddress!, sampleCount: $0.count) }

        var left = [Float](repeating: 1, count: 3)
        var right = [Float](repeating: 1, count: 3)
        left.withUnsafeMutableBufferPointer { l in
            right.withUnsafeMutableBufferPointer { r in
                ring.readPlanarFloat(left: l.baseAddress!, right: r.baseAddress!, frameCount: 3)
            }
        }
        XCTAssertEqual(left[0], 0.5, accuracy: 0.0001)
        XCTAssertEqual(right[0], -0.5, accuracy: 0.0001)
        XCTAssertEqual(left[1], 0)
        XCTAssertEqual(right[1], 0)
        XCTAssertEqual(left[2], 0)
        XCTAssertEqual(right[2], 0)
        XCTAssertEqual(ring.underrunCount, 1)
    }

    func testOverrunDropsOldestSamples() {
        let ring = GameAudioRingBuffer(capacityFrames: 3) // 6 Int16 samples
        let first: [Int16] = [10, 20, 30, 40]
        let second: [Int16] = [50, 60, 70, 80]
        first.withUnsafeBufferPointer { ring.write($0.baseAddress!, sampleCount: $0.count) }
        second.withUnsafeBufferPointer { ring.write($0.baseAddress!, sampleCount: $0.count) }

        XCTAssertEqual(ring.availableSamples, 6)
        XCTAssertEqual(ring.overrunCount, 1)

        var out = [Int16](repeating: 0, count: 6)
        let read = out.withUnsafeMutableBufferPointer { ring.readInterleaved(into: $0.baseAddress!, sampleCount: 6) }
        XCTAssertEqual(read, 6)
        XCTAssertEqual(out, [30, 40, 50, 60, 70, 80])
    }

    func testOverrunLargerThanCapacityKeepsNewestSamples() {
        let ring = GameAudioRingBuffer(capacityFrames: 2) // 4 Int16 samples
        let big: [Int16] = [1, 2, 3, 4, 5, 6, 7, 8]
        big.withUnsafeBufferPointer { ring.write($0.baseAddress!, sampleCount: $0.count) }

        XCTAssertEqual(ring.availableSamples, 4)
        XCTAssertEqual(ring.overrunCount, 1)

        var out = [Int16](repeating: 0, count: 4)
        out.withUnsafeMutableBufferPointer { _ = ring.readInterleaved(into: $0.baseAddress!, sampleCount: 4) }
        XCTAssertEqual(out, [5, 6, 7, 8])
    }
}
