#if os(iOS)
import Foundation
import NostyraGameLogic

/// Keeps CAMetalLayer drawable waits off the emulation thread.
final class GameFramePresenter: @unchecked Sendable {
    private let videoView: GameMetalView
    private let frames = LatestFrameSlot()
    private let condition = NSCondition()
    private let finished = DispatchSemaphore(value: 0)
    private var hasWork = false
    private var stopping = false

    init(videoView: GameMetalView) {
        self.videoView = videoView
    }

    /// Called once by the emulation thread before submitting frames.
    func start() {
        let worker = Thread { self.presentFrames() }
        worker.name = "nostyra-present"
        worker.qualityOfService = .userInteractive
        worker.start()
    }

    func submit(pixels: UnsafePointer<UInt32>, width: Int, height: Int, displayAspect: Float?) {
        frames.submit(pixels: pixels, width: width, height: height, displayAspect: displayAspect)
        condition.lock()
        hasWork = true
        condition.signal()
        condition.unlock()
    }

    /// Joins the worker before the emulation session releases the video surface.
    func stop() {
        condition.lock()
        stopping = true
        condition.signal()
        condition.unlock()
        finished.wait()
    }

    private func waitForWork() -> Bool {
        condition.lock()
        defer { condition.unlock() }
        while !hasWork && !stopping {
            condition.wait()
        }
        hasWork = false
        return !stopping
    }

    private func presentFrames() {
        defer { finished.signal() }
        while waitForWork() {
            frames.take { pixels, width, height, aspect in
                videoView.render(pixels: pixels, width: width, height: height, displayAspect: aspect)
            }
        }
    }
}
#endif
