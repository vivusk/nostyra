#if os(iOS)
import Foundation
#if canImport(NostyraFFI)
import NostyraGameLogic
#endif

/// Keeps CAMetalLayer drawable waits off the emulation thread.
final class GameFramePresenter: @unchecked Sendable {
    private let videoView: GameMetalView
    private let frames = LatestFrameSlot()
    private let condition = NSCondition()
    private let finished = DispatchSemaphore(value: 0)
    private var hasWork = false
    private var redrawing = false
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

    /// Draws the last frame once more, for a view that has changed while the game is paused.
    func redraw() {
        condition.lock()
        redrawing = true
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

    /// Nil: stop. True: also without a new frame.
    private func waitForWork() -> Bool? {
        condition.lock()
        defer { condition.unlock() }
        while !hasWork && !redrawing && !stopping {
            condition.wait()
        }
        defer { redrawing = false }
        hasWork = false
        return stopping ? nil : redrawing
    }

    private func presentFrames() {
        defer { finished.signal() }
        func draw(pixels: UnsafePointer<UInt32>, width: Int, height: Int, aspect: Float?) {
            videoView.render(pixels: pixels, width: width, height: height, displayAspect: aspect)
        }
        while let redraw = waitForWork() {
            if !frames.take(draw) && redraw { frames.takeAgain(draw) }
        }
    }
}
#endif
