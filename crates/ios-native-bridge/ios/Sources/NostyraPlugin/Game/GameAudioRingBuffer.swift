import Foundation
import os.lock

/// Stereo Int16 ring buffer with real-time-safe non-blocking reads, wrap-around,
/// silence on underrun, and oldest-sample drop on overrun.
public final class GameAudioRingBuffer {
    public let capacitySamples: Int

    // Unfair locks require a stable address across render and producer threads.
    private let lock: UnsafeMutablePointer<os_unfair_lock>
    private let prefillSamples: Int
    private var primed = false
    // Owned by the single consumer. Fold failed lock attempts into the shared counter
    // once that consumer can acquire the lock again.
    private var pendingContended = 0
    private let storage: UnsafeMutablePointer<Int16>
    private var readIndex = 0
    private var writeIndex = 0
    private var count = 0
    private var _underrunCount = 0
    private var _overrunCount = 0

    /// Creates a ring buffer sized for `capacityFrames` stereo frames (`capacityFrames * 2` Int16 samples).
    public init(capacityFrames: Int, prefillSamples: Int = 0) {
        let frames = max(1, capacityFrames)
        self.capacitySamples = frames * 2
        self.prefillSamples = min(max(0, prefillSamples), frames) & ~1
        self.lock = .allocate(capacity: 1)
        self.lock.initialize(to: os_unfair_lock())
        self.storage = .allocate(capacity: self.capacitySamples)
        self.storage.initialize(repeating: 0, count: self.capacitySamples)
    }

    /// Creates a ring buffer holding approximately `milliseconds` of stereo audio at `sampleRate`.
    public convenience init(sampleRate: Double, milliseconds: Double = 100, prefillMilliseconds: Double = 0) {
        let clampedRate = max(8_000, min(192_000, sampleRate))
        let frames = max(256, Int((clampedRate * milliseconds / 1000.0).rounded()))
        let prefill = min(max(0, prefillMilliseconds), milliseconds / 2)
        let prefillFrames = Int((clampedRate * prefill / 1000.0).rounded(.up))
        self.init(capacityFrames: frames, prefillSamples: prefillFrames * 2)
    }

    deinit {
        storage.deinitialize(count: capacitySamples)
        storage.deallocate()
        lock.deinitialize(count: 1)
        lock.deallocate()
    }

    public var availableSamples: Int {
        os_unfair_lock_lock(lock)
        defer { os_unfair_lock_unlock(lock) }
        return count
    }

    public var underrunCount: Int {
        os_unfair_lock_lock(lock)
        defer { os_unfair_lock_unlock(lock) }
        return _underrunCount
    }

    public var overrunCount: Int {
        os_unfair_lock_lock(lock)
        defer { os_unfair_lock_unlock(lock) }
        return _overrunCount
    }

    public func clear() {
        os_unfair_lock_lock(lock)
        readIndex = 0
        writeIndex = 0
        count = 0
        primed = false
        os_unfair_lock_unlock(lock)
    }

    /// Writes interleaved stereo Int16 samples. On overrun, oldest samples are discarded.
    public func write(_ samples: UnsafePointer<Int16>, sampleCount rawCount: Int) {
        // Align to stereo pairs so left/right channels never swap on overrun.
        let incoming = rawCount & ~1
        guard incoming > 0 else { return }

        os_unfair_lock_lock(lock)
        defer { os_unfair_lock_unlock(lock) }

        if incoming >= capacitySamples {
            let offset = incoming - capacitySamples
            storage.update(from: samples.advanced(by: offset), count: capacitySamples)
            readIndex = 0
            writeIndex = 0
            count = capacitySamples
            _overrunCount += 1
            return
        }

        let overflow = count + incoming - capacitySamples
        if overflow > 0 {
            let drop = (overflow + 1) & ~1
            readIndex = (readIndex + drop) % capacitySamples
            count -= drop
            _overrunCount += 1
        }

        let firstChunk = min(incoming, capacitySamples - writeIndex)
        storage.advanced(by: writeIndex).update(from: samples, count: firstChunk)
        let remaining = incoming - firstChunk
        if remaining > 0 {
            storage.update(from: samples.advanced(by: firstChunk), count: remaining)
        }
        writeIndex = (writeIndex + incoming) % capacitySamples
        count += incoming
    }

    // Return with the lock held only when playback can consume samples.
    private func beginRead() -> Bool {
        guard os_unfair_lock_trylock(lock) else {
            pendingContended += 1
            return false
        }
        _underrunCount += pendingContended
        pendingContended = 0
        guard primed || count >= prefillSamples else {
            os_unfair_lock_unlock(lock)
            return false
        }
        primed = true
        return true
    }

    /// Single consumer: use either this method or `readPlanarFloat` on that thread.
    /// Reads `sampleCount` interleaved Int16 samples into `destination`, zero-filling on underrun.
    /// Returns the number of samples actually read from the buffer (excluding silence padding).
    @discardableResult
    public func readInterleaved(into destination: UnsafeMutablePointer<Int16>, sampleCount rawCount: Int) -> Int {
        let requested = rawCount & ~1
        guard requested > 0 else { return 0 }

        guard beginRead() else {
            destination.initialize(repeating: 0, count: requested)
            return 0
        }
        defer { os_unfair_lock_unlock(lock) }

        let available = min(requested, count) & ~1
        if available > 0 {
            let firstChunk = min(available, capacitySamples - readIndex)
            destination.update(from: storage.advanced(by: readIndex), count: firstChunk)
            let remaining = available - firstChunk
            if remaining > 0 {
                destination.advanced(by: firstChunk).update(from: storage, count: remaining)
            }
            readIndex = (readIndex + available) % capacitySamples
            count -= available
        }

        if available < requested {
            destination.advanced(by: available).initialize(repeating: 0, count: requested - available)
            _underrunCount += 1
        }
        return available
    }

    /// Reads `frameCount` stereo frames into non-interleaved Float32 left/right buffers for `AVAudioSourceNode`.
    /// Single-consumer and non-blocking. Outputs silence during prefill, contention, or underrun.
    public func readPlanarFloat(
        left: UnsafeMutablePointer<Float>,
        right: UnsafeMutablePointer<Float>,
        frameCount: Int
    ) {
        guard frameCount > 0 else { return }
        guard beginRead() else {
            left.initialize(repeating: 0, count: frameCount)
            right.initialize(repeating: 0, count: frameCount)
            return
        }
        defer { os_unfair_lock_unlock(lock) }

        let scale: Float = 1.0 / 32768.0
        let availableFrames = min(frameCount, count / 2)
        var idx = readIndex
        for frame in 0..<availableFrames {
            left[frame] = Float(storage[idx]) * scale
            right[frame] = Float(storage[idx + 1]) * scale
            idx += 2
            if idx >= capacitySamples { idx = 0 }
        }
        readIndex = idx
        count -= availableFrames * 2

        if availableFrames < frameCount {
            let silence = frameCount - availableFrames
            left.advanced(by: availableFrames).initialize(repeating: 0, count: silence)
            right.advanced(by: availableFrames).initialize(repeating: 0, count: silence)
            _underrunCount += 1
        }
    }
}
