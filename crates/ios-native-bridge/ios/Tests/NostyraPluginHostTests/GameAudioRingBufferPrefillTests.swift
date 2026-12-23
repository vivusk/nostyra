import NostyraPlugin
import XCTest

final class GameAudioRingBufferPrefillTests: XCTestCase {
    func testPrefillPreservesSamplesAndClearRearmsIt() {
        let ring = GameAudioRingBuffer(capacityFrames: 8, prefillSamples: 4)
        var left = [Float](repeating: 1, count: 2)
        var right = [Float](repeating: 1, count: 2)

        write([8192, -8192], to: ring)
        ring.readPlanarFloat(left: &left, right: &right, frameCount: 2)
        XCTAssertEqual(left, [0, 0])
        XCTAssertEqual(right, [0, 0])
        XCTAssertEqual(ring.availableSamples, 2)
        XCTAssertEqual(ring.underrunCount, 0)

        write([16384, -16384], to: ring)
        ring.readPlanarFloat(left: &left, right: &right, frameCount: 2)
        XCTAssertEqual(left, [0.25, 0.5])
        XCTAssertEqual(right, [-0.25, -0.5])
        XCTAssertEqual(ring.availableSamples, 0)

        // A primed ring can emit fewer samples than the original threshold.
        write([8192, -8192], to: ring)
        ring.readPlanarFloat(left: &left, right: &right, frameCount: 2)
        XCTAssertEqual(left, [0.25, 0])
        XCTAssertEqual(right, [-0.25, 0])
        XCTAssertEqual(ring.underrunCount, 1)

        ring.clear()
        write([8192, -8192], to: ring)
        ring.readPlanarFloat(left: &left, right: &right, frameCount: 2)
        XCTAssertEqual(left, [0, 0])
        XCTAssertEqual(right, [0, 0])
        XCTAssertEqual(ring.availableSamples, 2)
        XCTAssertEqual(ring.underrunCount, 1)
    }

    func testDefaultThresholdPlaysImmediately() {
        let ring = GameAudioRingBuffer(capacityFrames: 8)
        write([8192, -8192], to: ring)
        var samples = [Int16](repeating: 0, count: 2)
        XCTAssertEqual(ring.readInterleaved(into: &samples, sampleCount: 2), 2)
        XCTAssertEqual(samples, [8192, -8192])
    }

    private func write(_ samples: [Int16], to ring: GameAudioRingBuffer) {
        samples.withUnsafeBufferPointer {
            ring.write($0.baseAddress!, sampleCount: $0.count)
        }
    }
}
