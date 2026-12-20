#if os(iOS)
import Darwin
import Foundation
import NostyraFFI
import NostyraGameLogic
import os.signpost

/// Owns the single emulation thread and all `nostyra_game_*` FFI calls.
final class GameEmulationThread {
    enum OpenResult {
        case success(recovered: Bool, fps: Double, sampleRate: Double)
        case failure(String)
    }

    private enum Command {
        case flush(DispatchSemaphore?)
        case exit(DispatchSemaphore?)
    }

    private let args: GameLaunchArgs
    private let corePath: String
    private let displayAspect: Float?
    private let controls: GameControlState
    private let videoView: GameMetalView
    private let audio: GameAudioOutput

    private let stateLock = NSLock()
    private var isRunning = false
    private var paused = false
    private var commands: [Command] = []
    private var _renderedFrames: Int = 0
    private var _waitingForSaveRetry = false

    private var thread: Thread?

    private static let signpostLog = OSLog(subsystem: "com.nostyra.launcher", category: "Emulation")

    var onOpenResult: ((OpenResult) -> Void)?
    var onNotice: ((String) -> Void)?
    var onSaveBlockedChanged: ((Bool) -> Void)?
    var onFinish: (() -> Void)?

    var renderedFrames: Int {
        stateLock.lock()
        let v = _renderedFrames
        stateLock.unlock()
        return v
    }

    var waitingForSaveRetry: Bool {
        stateLock.lock()
        let v = _waitingForSaveRetry
        stateLock.unlock()
        return v
    }

    var isPaused: Bool {
        stateLock.lock()
        let v = paused
        stateLock.unlock()
        return v
    }

    init(
        args: GameLaunchArgs,
        corePath: String,
        displayAspect: Float?,
        controls: GameControlState,
        videoView: GameMetalView,
        audio: GameAudioOutput
    ) {
        self.args = args
        self.corePath = corePath
        self.displayAspect = displayAspect
        self.controls = controls
        self.videoView = videoView
        self.audio = audio
    }

    func start() {
        stateLock.lock()
        guard !isRunning else {
            stateLock.unlock()
            return
        }
        isRunning = true
        stateLock.unlock()

        let worker = Thread { [weak self] in
            self?.runLoop()
        }
        worker.name = "nostyra-emulation"
        worker.qualityOfService = .userInteractive
        thread = worker
        worker.start()
    }

    func setPaused(_ value: Bool) {
        stateLock.lock()
        paused = value
        stateLock.unlock()
        if value {
            audio.pause()
        }
    }

    @discardableResult
    func flushSync(timeout: TimeInterval = 2.0) -> Bool {
        let sem = DispatchSemaphore(value: 0)
        stateLock.lock()
        guard isRunning else {
            stateLock.unlock()
            return false
        }
        commands.append(.flush(sem))
        stateLock.unlock()
        return sem.wait(timeout: .now() + timeout) == .success
    }

    func requestExit() {
        enqueue(.exit(nil))
    }

    private func enqueue(_ command: Command) {
        stateLock.lock()
        commands.append(command)
        stateLock.unlock()
    }

    private func pollCommand() -> Command? {
        stateLock.lock()
        defer { stateLock.unlock() }
        guard !commands.isEmpty else { return nil }
        return commands.removeFirst()
    }

    private func setSaveBlocked(_ blocked: Bool) {
        stateLock.lock()
        let changed = _waitingForSaveRetry != blocked
        _waitingForSaveRetry = blocked
        stateLock.unlock()
        if changed {
            onSaveBlockedChanged?(blocked)
        }
    }

    private func takeFFIError(fallback: String) -> String {
        guard let ptr = nostyra_game_take_error() else { return fallback }
        defer { nostyra_string_free(ptr) }
        let message = String(cString: ptr)
        return message.isEmpty ? fallback : message
    }

    private func flushCartridge() -> Bool {
        if nostyra_game_flush() {
            setSaveBlocked(false)
            return true
        }
        let reason = takeFFIError(fallback: "Storage write failed.")
        setSaveBlocked(true)
        onNotice?("Could not save: \(reason). Tap Exit to retry.")
        return false
    }

    private func runLoop() {
        var timebase = mach_timebase_info_data_t()
        mach_timebase_info(&timebase)
        let numer = UInt64(timebase.numer)
        let denom = UInt64(timebase.denom)
        func nanosToTicks(_ nanos: UInt64) -> UInt64 {
            (nanos / numer) * denom + ((nanos % numer) * denom) / numer
        }
        func ticksToNanos(_ ticks: UInt64) -> UInt64 {
            (ticks / denom) * numer + ((ticks % denom) * numer) / denom
        }

        var opened = false
        var startedAt: Int64 = 0
        var playNanos: UInt64 = 0

        defer {
            audio.stop()
            if opened {
                var saved = false
                while !saved {
                    if flushCartridge() {
                        saved = true
                    } else {
                        // Keep core memory alive until user retries Exit or Flush.
                        while true {
                            if let cmd = pollCommand() {
                                switch cmd {
                                case .flush(let sem):
                                    let ok = flushCartridge()
                                    sem?.signal()
                                    if ok { saved = true }
                                case .exit(let sem):
                                    let ok = flushCartridge()
                                    sem?.signal()
                                    if ok { saved = true }
                                }
                                if saved { break }
                            }
                            Thread.sleep(forTimeInterval: 0.03)
                        }
                    }
                }
            }
            let durationS = Int64(playNanos / 1_000_000_000)
            nostyra_game_close(startedAt, durationS)
            #if DEBUG
            if opened && playNanos > 0 {
                let secs = Double(playNanos) / 1e9
                let avgFps = Double(renderedFrames) / max(0.001, secs)
                NSLog(
                    "Nostyra session ended: frames=%d avgFps=%.2f audioUnderruns=%d",
                    renderedFrames, avgFps, audio.underrunCount
                )
            }
            #endif
            stateLock.lock()
            isRunning = false
            let remaining = commands
            commands.removeAll()
            stateLock.unlock()
            for cmd in remaining {
                switch cmd {
                case .flush(let sem), .exit(let sem):
                    sem?.signal()
                }
            }
            onFinish?()
        }

        guard nostyra_game_open(
            corePath,
            args.rom,
            args.system,
            args.save,
            args.journal,
            args.states
        ) else {
            let err = takeFFIError(fallback: "Could not start game.")
            onOpenResult?(.failure(err))
            return
        }
        opened = true

        let rawFps = nostyra_game_fps()
        let fps = (rawFps.isFinite && rawFps > 1 && rawFps <= 240) ? rawFps : 60.0
        let sampleRate = nostyra_game_sample_rate()
        let recovered = nostyra_game_recovered()

        audio.configure(sampleRate: sampleRate)
        onOpenResult?(.success(recovered: recovered, fps: fps, sampleRate: sampleRate))
        if recovered {
            onNotice?("An interrupted save was restored.")
        }

        let frameNanos = UInt64((1_000_000_000.0 / fps).rounded())
        let frameTicks = nanosToTicks(frameNanos)
        let maxCatchupTicks = frameTicks * 3
        let flushIntervalNanos: UInt64 = 5_000_000_000

        var audioPlaying = false
        var deadlineTicks: UInt64 = 0
        var lastFlushTicks = mach_absolute_time()

        while !Thread.current.isCancelled {
            if let cmd = pollCommand() {
                switch cmd {
                case .flush(let sem):
                    _ = flushCartridge()
                    sem?.signal()
                case .exit(let sem):
                    if audioPlaying {
                        audio.pause()
                        audioPlaying = false
                    }
                    let ok = flushCartridge()
                    sem?.signal()
                    if ok {
                        return
                    }
                }
            }

            if isPaused || waitingForSaveRetry {
                deadlineTicks = 0
                if audioPlaying {
                    audio.pause()
                    audioPlaying = false
                }
                nostyra_game_achievement_idle()
                if let ptr = nostyra_game_achievement_notice() {
                    let msg = String(cString: ptr)
                    nostyra_string_free(ptr)
                    if !msg.isEmpty { onNotice?(msg) }
                }
                Thread.sleep(forTimeInterval: 0.025)
                continue
            }

            if !audioPlaying {
                audio.start()
                audioPlaying = true
            }

            let frameStart = mach_absolute_time()
            if deadlineTicks == 0 || frameStart > deadlineTicks + maxCatchupTicks {
                deadlineTicks = frameStart
            }
            let dropVideo = frameStart > deadlineTicks + frameTicks

            os_signpost(.begin, log: Self.signpostLog, name: "Frame")
            let buttons = controls.buttons()
            let ok = nostyra_game_frame(buttons, !dropVideo, true)
            if !ok {
                os_signpost(.end, log: Self.signpostLog, name: "Frame")
                let err = takeFFIError(fallback: "Game core stopped unexpectedly.")
                onNotice?(err)
                return
            }

            if startedAt == 0 {
                startedAt = Int64(Date().timeIntervalSince1970)
            }
            stateLock.lock()
            _renderedFrames += 1
            stateLock.unlock()

            var sampleCount: Int = 0
            if let audioPtr = nostyra_game_audio(&sampleCount), sampleCount > 0 {
                audio.push(audioPtr, count: sampleCount)
            }

            if !dropVideo {
                var width: UInt32 = 0
                var height: UInt32 = 0
                if let pixels = nostyra_game_pixels(&width, &height), width > 0, height > 0 {
                    videoView.render(
                        pixels: pixels,
                        width: Int(width),
                        height: Int(height),
                        displayAspect: displayAspect
                    )
                }
            }
            os_signpost(.end, log: Self.signpostLog, name: "Frame")

            if let ptr = nostyra_game_achievement_notice() {
                let msg = String(cString: ptr)
                nostyra_string_free(ptr)
                if !msg.isEmpty { onNotice?(msg) }
            }

            let nowAfterFrame = mach_absolute_time()
            if ticksToNanos(nowAfterFrame - lastFlushTicks) >= flushIntervalNanos {
                _ = flushCartridge()
                lastFlushTicks = nowAfterFrame
            }

            deadlineTicks += frameTicks
            let nowBeforeWait = mach_absolute_time()
            if deadlineTicks > nowBeforeWait {
                mach_wait_until(deadlineTicks)
            }
            let frameEnd = mach_absolute_time()
            if frameEnd > frameStart {
                playNanos += ticksToNanos(frameEnd - frameStart)
            }
        }
    }
}
#endif
