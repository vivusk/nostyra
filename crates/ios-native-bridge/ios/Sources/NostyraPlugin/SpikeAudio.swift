#if DEBUG
import AVFoundation

final class SpikeAudio {
    private let engine = AVAudioEngine()
    private let lock = NSLock()
    private var ring = [Int16](repeating: 0, count: 8192)
    private var head = 0
    private var tail = 0
    private var configured = false

    func push(_ samples: UnsafePointer<Int16>, _ count: Int, _ rate: Double) {
        if !configured {
            configured = true
            do { try start(rate) } catch { NSLog("Spike audio failed: %@", error.localizedDescription) }
        }
        lock.lock()
        defer { lock.unlock() }
        for i in 0..<count where tail - head < ring.count {
            ring[tail % ring.count] = samples[i]
            tail += 1
        }
    }

    private func start(_ rate: Double) throws {
        let session = AVAudioSession.sharedInstance()
        try session.setCategory(.ambient)
        try session.setActive(true)
        guard let format = AVAudioFormat(standardFormatWithSampleRate: rate, channels: 2) else { return }
        let node = AVAudioSourceNode(format: format) { [weak self] _, _, frames, output in
            let list = UnsafeMutableAudioBufferListPointer(output)
            guard let self = self, self.lock.try() else {
                for buffer in list {
                    if let data = buffer.mData { memset(data, 0, Int(buffer.mDataByteSize)) }
                }
                return noErr
            }
            defer { self.lock.unlock() }
            for i in 0..<Int(frames) {
                for buffer in list {
                    let ready = self.head < self.tail
                    let value = ready ? Float(self.ring[self.head % self.ring.count]) / 32768 : 0
                    buffer.mData?.assumingMemoryBound(to: Float.self)[i] = value
                    if ready { self.head += 1 }
                }
            }
            return noErr
        }
        engine.attach(node)
        engine.connect(node, to: engine.mainMixerNode, format: format)
        try engine.start()
    }

    func stop() { engine.stop() }
}
#endif
