#if os(iOS)
import AVFoundation
import Foundation

/// Low-latency stereo audio output backed by `AVAudioEngine` + `AVAudioSourceNode`.
/// Uses `.ambient` session category so the hardware silent switch mutes gameplay.
final class GameAudioOutput {
    private let engine = AVAudioEngine()
    private let stateLock = NSLock()
    private var ringBuffer: GameAudioRingBuffer?
    private var sourceNode: AVAudioSourceNode?
    private var sampleRate: Double = 48_000
    private var running = false
    private var observers: [NSObjectProtocol] = []

    var onInterrupt: (() -> Void)?

    var underrunCount: Int {
        stateLock.lock()
        let count = ringBuffer?.underrunCount ?? 0
        stateLock.unlock()
        return count
    }

    init() {
        registerObservers()
    }

    deinit {
        stop()
        let center = NotificationCenter.default
        for token in observers {
            center.removeObserver(token)
        }
        observers.removeAll()
    }

    func configure(sampleRate: Double) {
        let clamped = max(8_000, min(192_000, sampleRate.isFinite ? sampleRate : 48_000))
        stateLock.lock()
        defer { stateLock.unlock() }

        if sourceNode != nil && abs(self.sampleRate - clamped) < 1.0 {
            return
        }
        teardownEngineLocked()
        self.sampleRate = clamped
        let ring = GameAudioRingBuffer(sampleRate: clamped, milliseconds: 100)
        self.ringBuffer = ring

        guard let format = AVAudioFormat(standardFormatWithSampleRate: clamped, channels: 2) else {
            return
        }
        let node = AVAudioSourceNode(format: format) { _, _, frameCount, audioBufferList -> OSStatus in
            let list = UnsafeMutableAudioBufferListPointer(audioBufferList)
            let frames = Int(frameCount)
            if list.count >= 2,
               let leftPtr = list[0].mData?.assumingMemoryBound(to: Float.self),
               let rightPtr = list[1].mData?.assumingMemoryBound(to: Float.self) {
                ring.readPlanarFloat(left: leftPtr, right: rightPtr, frameCount: frames)
            } else {
                for buffer in list {
                    if let data = buffer.mData {
                        memset(data, 0, Int(buffer.mDataByteSize))
                    }
                }
            }
            return noErr
        }
        engine.attach(node)
        engine.connect(node, to: engine.mainMixerNode, format: format)
        sourceNode = node
    }

    func push(_ samples: UnsafePointer<Int16>, count: Int) {
        guard count > 0 else { return }
        stateLock.lock()
        let ring = ringBuffer
        stateLock.unlock()
        ring?.write(samples, sampleCount: count)
    }

    func start() {
        stateLock.lock()
        defer { stateLock.unlock() }
        guard !running, sourceNode != nil else { return }
        do {
            let session = AVAudioSession.sharedInstance()
            try session.setCategory(.ambient, mode: .default, options: [])
            try session.setPreferredIOBufferDuration(0.010)
            try session.setActive(true)
            if !engine.isRunning {
                try engine.start()
            }
            running = true
        } catch {
            NSLog("Nostyra audio start failed: %@", error.localizedDescription)
        }
    }

    func pause() {
        stateLock.lock()
        defer { stateLock.unlock() }
        running = false
        if engine.isRunning {
            engine.pause()
        }
        ringBuffer?.clear()
    }

    func stop() {
        stateLock.lock()
        defer { stateLock.unlock() }
        running = false
        teardownEngineLocked()
        ringBuffer?.clear()
        ringBuffer = nil
    }

    private func teardownEngineLocked() {
        if engine.isRunning {
            engine.stop()
        }
        if let node = sourceNode {
            engine.detach(node)
            sourceNode = nil
        }
    }

    private func registerObservers() {
        let center = NotificationCenter.default
        let session = AVAudioSession.sharedInstance()

        observers.append(center.addObserver(
            forName: AVAudioSession.interruptionNotification,
            object: session,
            queue: .main
        ) { [weak self] notification in
            guard let self else { return }
            guard let rawType = notification.userInfo?[AVAudioSessionInterruptionTypeKey] as? UInt,
                  let type = AVAudioSession.InterruptionType(rawValue: rawType) else { return }
            if type == .began {
                self.pause()
                self.onInterrupt?()
            }
        })

        observers.append(center.addObserver(
            forName: AVAudioSession.routeChangeNotification,
            object: session,
            queue: .main
        ) { [weak self] notification in
            guard let self else { return }
            guard let rawReason = notification.userInfo?[AVAudioSessionRouteChangeReasonKey] as? UInt,
                  let reason = AVAudioSession.RouteChangeReason(rawValue: rawReason) else { return }
            if reason == .oldDeviceUnavailable {
                self.pause()
                self.onInterrupt?()
            }
        })

        observers.append(center.addObserver(
            forName: .AVAudioEngineConfigurationChange,
            object: engine,
            queue: .main
        ) { [weak self] _ in
            guard let self else { return }
            self.stateLock.lock()
            let wasRunning = self.running
            self.running = false
            self.stateLock.unlock()
            if wasRunning {
                self.start()
            }
        })
    }
}
#endif
