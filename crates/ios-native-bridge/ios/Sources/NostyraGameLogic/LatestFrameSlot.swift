import Foundation

/// One pending frame and one frame owned by the consumer. Submitting copies pixels
/// before the caller can reuse its source, and never waits for the consumer's drawing.
public final class LatestFrameSlot {
    private struct Frame {
        var width: Int
        var height: Int
        var displayAspect: Float?
    }

    private let lock = NSLock()
    private var pending: Frame?
    private var writeBuffer: [UInt32] = []
    private var readBuffer: [UInt32] = []
    private var dropped = 0
    /// What `readBuffer` holds. Only the consumer uses it.
    private var last: Frame?

    public init() {}

    public var droppedCount: Int {
        lock.lock()
        defer { lock.unlock() }
        return dropped
    }

    /// Replaces any frame the consumer has not taken yet.
    public func submit(pixels: UnsafePointer<UInt32>, width: Int, height: Int, displayAspect: Float? = nil) {
        precondition(width > 0 && height > 0)
        let count = width * height
        lock.lock()
        defer { lock.unlock() }

        if writeBuffer.count < count {
            writeBuffer = Array(repeating: 0, count: count)
        }
        writeBuffer.withUnsafeMutableBufferPointer {
            $0.baseAddress!.update(from: pixels, count: count)
        }
        if pending != nil {
            dropped += 1
        }
        pending = Frame(width: width, height: height, displayAspect: displayAspect)
    }

    /// Called by a single consumer. The pixel pointer is valid only during `body`.
    @discardableResult
    public func take(_ body: (UnsafePointer<UInt32>, Int, Int, Float?) -> Void) -> Bool {
        lock.lock()
        guard let frame = pending else {
            lock.unlock()
            return false
        }
        swap(&readBuffer, &writeBuffer)
        pending = nil
        lock.unlock()

        last = frame
        takeAgain(body)
        return true
    }

    /// The frame that was taken last, once more. Called by the consumer.
    public func takeAgain(_ body: (UnsafePointer<UInt32>, Int, Int, Float?) -> Void) {
        guard let frame = last else { return }
        readBuffer.withUnsafeBufferPointer {
            body($0.baseAddress!, frame.width, frame.height, frame.displayAspect)
        }
    }
}
