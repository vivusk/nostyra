#if os(iOS)
import Darwin
import Foundation
#if canImport(NostyraFFI)
import NostyraFFI
import NostyraGameLogic
#endif
import os.signpost

/// Owns the single emulation thread and all `nostyra_game_*` FFI calls.
final class GameEmulationThread {
    enum OpenResult {
        case success(recovered: Bool, fps: Double, sampleRate: Double)
        case failure(String)
    }

    private enum Command {
        case flush(DispatchSemaphore?)
        case flushAndAutoSave((Bool) -> Void)
        case saveState(Int32)
        case loadState(Int32)
        case rewindStep((Bool) -> Void)
        case startBenchmark(TimeInterval)
        case exit(DispatchSemaphore?)
    }

    private let args: GameLaunchArgs
    private let corePath: String
    /// As the game started: another grip changes neither its shape nor that its sticks are on.
    private let profile: PadProfile
    private let controls: GameControlState
    private let presenter: GameFramePresenter
    private let audio: GameAudioOutput

    let states: GameStateCommands
    let speed = GameSpeed()
    let analog = GameAnalogState()
    let dualScreen = GameDualScreen()
    /// Nil: not a game of the Wii.
    let wiiRemote: GameWiiRemote?
    let rewind = GameRewindState()
    private let rumble = GameRumble()

    private let stateLock = NSLock()
    private var isRunning = false
    private var paused = false
    private var commands: [Command] = []
    private var _renderedFrames: Int = 0
    /// Emulation thread only.
    private var picture: PenPicture?
    private var _waitingForSaveRetry = false
    private var periodicFlushFailing = false
    private var _benchmarkRemainingSeconds: TimeInterval?

    private var thread: Thread?

    /// A thread has 512 KB otherwise. Our cores of the later consoles need more to start a game.
    static let stackSize = 8 * 1024 * 1024

    private static let signpostLog = OSLog(subsystem: "com.nostyra.launcher", category: "Emulation")

    var onOpenResult: ((OpenResult) -> Void)?
    var onNotice: ((String) -> Void)?
    var onSaveBlockedChanged: ((Bool) -> Void)?
    var onRewindAvailabilityChanged: (() -> Void)?
    /// The game draws in another number of pixels now.
    var onPictureChanged: ((PenPicture) -> Void)?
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

    var benchmarkRemainingSeconds: TimeInterval? {
        stateLock.lock()
        let v = _benchmarkRemainingSeconds
        stateLock.unlock()
        return v
    }

    init(
        args: GameLaunchArgs,
        corePath: String,
        profile: PadProfile,
        controls: GameControlState,
        videoView: GameMetalView,
        audio: GameAudioOutput
    ) {
        self.args = args
        self.corePath = corePath
        self.profile = profile
        self.wiiRemote = profile.grip.map(GameWiiRemote.init)
        self.controls = controls
        self.presenter = GameFramePresenter(videoView: videoView)
        self.audio = audio
        self.states = GameStateCommands(statesPath: args.states)
        rewind.onAvailabilityChanged = { [weak self] in
            self?.onRewindAvailabilityChanged?()
        }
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
        worker.stackSize = Self.stackSize
        worker.qualityOfService = .userInteractive
        thread = worker
        worker.start()
    }

    /// The view of the picture has changed.
    func redraw() { presenter.redraw() }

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

    /// Completes on the emulation thread, or immediately if the session has ended.
    func flushAndAutoSave(completion: @escaping (Bool) -> Void) {
        stateLock.lock()
        guard isRunning else {
            stateLock.unlock()
            completion(false)
            return
        }
        commands.append(.flushAndAutoSave(completion))
        stateLock.unlock()
    }

    func queueSaveState(slot: Int32) {
        enqueue(.saveState(slot))
    }

    func queueLoadState(slot: Int32) {
        enqueue(.loadState(slot))
    }

    func queueRewindStep(completion: @escaping (Bool) -> Void) {
        enqueue(.rewindStep(completion))
    }

    func startBenchmark(durationSeconds: TimeInterval = GameBenchmarkRun.defaultDurationSeconds) {
        speed.select(.normal)
        enqueue(.startBenchmark(durationSeconds))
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

    private func flushCartridge(blocking: Bool) -> Bool {
        if nostyra_game_flush() {
            periodicFlushFailing = false
            if blocking {
                setSaveBlocked(false)
            }
            return true
        }
        let reason = takeFFIError(fallback: "Storage write failed")
        if blocking {
            setSaveBlocked(true)
            onNotice?("Could not save: \(reason). Tap \(Self.saveRetryExitTitle) to try again.")
        } else if !periodicFlushFailing {
            periodicFlushFailing = true
            onNotice?("Could not save: \(reason). Nostyra will keep trying.")
        }
        return false
    }

    static let saveRetryExitTitle = "Retry Exit"

    @discardableResult
    private func saveResumePointIfEnabled() -> Bool {
        guard args.autoSave && renderedFrames > 0 else { return true }
        do {
            _ = try states.save(slot: GameStateCommands.resumeSlot)
            return true
        } catch {
            onNotice?("Could not save resume point: \(error.localizedDescription)")
            return false
        }
    }

    private func renderCurrentPixels(using presenter: GameFramePresenter) -> Bool {
        var width: UInt32 = 0
        var height: UInt32 = 0
        guard let pixels = nostyra_game_pixels(&width, &height), width > 0, height > 0 else {
            return false
        }
        let size = PenPicture(width: Int(width), height: Int(height))
        if picture != size {
            picture = size
            onPictureChanged?(size)
        }
        states.rememberFrame(pixels: pixels, width: Int(width), height: Int(height))
        presenter.submit(
            pixels: pixels,
            width: Int(width),
            height: Int(height),
            displayAspect: profile.displayAspect
        )
        return true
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
        let frameClock = GameFrameClock()
        presenter.start()
        var rumbleSchedule = RumbleSchedule()

        defer {
            rumble.perform(rumbleSchedule.stop())
            #if DEBUG
            let audioUnderruns = audio.underrunCount
            #endif
            audio.stop()
            presenter.stop()
            if opened {
                var saved = false
                while !saved {
                    if flushCartridge(blocking: true) {
                        saved = true
                    } else {
                        // Keep core memory alive until user retries Exit or Flush.
                        while true {
                            if let cmd = pollCommand() {
                                switch cmd {
                                case .flush(let sem), .exit(let sem):
                                    let ok = flushCartridge(blocking: true)
                                    sem?.signal()
                                    if ok { saved = true }
                                case .flushAndAutoSave(let completion):
                                    completion(false)
                                case .rewindStep(let cb):
                                    cb(false)
                                case .saveState, .loadState, .startBenchmark:
                                    break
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
                    renderedFrames, avgFps, audioUnderruns
                )
            }
            #endif
            stateLock.lock()
            isRunning = false
            _benchmarkRemainingSeconds = nil
            let remaining = commands
            commands.removeAll()
            stateLock.unlock()
            for cmd in remaining {
                switch cmd {
                case .flush(let sem), .exit(let sem):
                    sem?.signal()
                case .flushAndAutoSave(let completion):
                    completion(false)
                case .rewindStep(let cb):
                    cb(false)
                case .saveState, .loadState, .startBenchmark:
                    break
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

        rewind.open(requested: args.rewind)
        if args.resume {
            if let stale = nostyra_game_take_error() { nostyra_string_free(stale) }
            _ = nostyra_game_state(GameStateCommands.resumeSlot, true)
            if let errPtr = nostyra_game_take_error() {
                let msg = String(cString: errPtr)
                nostyra_string_free(errPtr)
                if !msg.isEmpty {
                    onNotice?("Could not resume: \(msg)")
                }
            }
        }
        states.refresh()
        if let noticePtr = nostyra_game_state_notice() {
            let msg = String(cString: noticePtr)
            nostyra_string_free(noticePtr)
            if !msg.isEmpty {
                onNotice?(msg)
            }
        }

        let rawFps = nostyra_game_fps()
        var fps = (rawFps.isFinite && rawFps > 1 && rawFps <= 240) ? rawFps : 60.0
        let sampleRate = nostyra_game_sample_rate()
        let recovered = nostyra_game_recovered()

        audio.configure(sampleRate: sampleRate)
        onOpenResult?(.success(recovered: recovered, fps: fps, sampleRate: sampleRate))
        if recovered {
            onNotice?("An interrupted save was restored.")
        }

        let flushIntervalNanos: UInt64 = 5_000_000_000

        var audioPlaying = false
        var nextAudioStartNanos: UInt64 = 0
        var lastFlushTicks = mach_absolute_time()
        var lastPictureNanos: UInt64 = 0
        var activeBenchmark: GameBenchmarkRun?

        while !Thread.current.isCancelled {
            while let cmd = pollCommand() {
                switch cmd {
                case .saveState(let slot):
                    onNotice?(states.perform(slot: slot, load: false))
                case .loadState(let slot):
                    if audioPlaying {
                        audio.pause()
                        audioPlaying = false
                    }
                    onNotice?(states.perform(slot: slot, load: true))
                    frameClock.reset()
                case .rewindStep(let completion):
                    if audioPlaying {
                        audio.pause()
                        audioPlaying = false
                    }
                    nostyra_game_achievement_idle()
                    let restored = rewind.step()
                    if restored {
                        _ = renderCurrentPixels(using: presenter)
                    }
                    frameClock.reset()
                    completion(restored)
                case .startBenchmark(let durationSeconds):
                    guard GameBenchmarkRun.isAvailable else { break }
                    var discard = NostyraFrameTiming()
                    _ = nostyra_game_frame_timing(&discard)
                    let run = GameBenchmarkRun(
                        args: args,
                        fps: fps,
                        durationSeconds: durationSeconds,
                        initialAudioUnderruns: audio.underrunCount
                    )
                    activeBenchmark = run
                    stateLock.lock()
                    _benchmarkRemainingSeconds = run.remainingSeconds()
                    stateLock.unlock()
                    let mins = Int((durationSeconds / 60.0).rounded())
                    onNotice?("Benchmark started (\(mins) min) — play normally")
                case .flush(let sem):
                    _ = flushCartridge(blocking: true)
                    sem?.signal()
                case .flushAndAutoSave(let completion):
                    if audioPlaying {
                        audio.pause()
                        audioPlaying = false
                    }
                    completion(flushCartridge(blocking: false) && saveResumePointIfEnabled())
                case .exit(let sem):
                    if audioPlaying {
                        audio.pause()
                        audioPlaying = false
                    }
                    let ok = flushCartridge(blocking: true)
                    if ok {
                        saveResumePointIfEnabled()
                    }
                    sem?.signal()
                    if ok {
                        return
                    }
                }
            }

            if isPaused || waitingForSaveRetry {
                rumble.perform(rumbleSchedule.stop())
                frameClock.reset()
                if audioPlaying {
                    audio.pause()
                    audioPlaying = false
                }
                activeBenchmark?.setPaused(true)
                nostyra_game_achievement_idle()
                while let ptr = nostyra_game_achievement_notice() {
                    let msg = String(cString: ptr)
                    nostyra_string_free(ptr)
                    if !msg.isEmpty { onNotice?(msg) }
                }
                Thread.sleep(forTimeInterval: 0.025)
                continue
            }

            let rewinding = rewind.active
            let rate = rewinding ? PlaybackSpeed.normal : speed.current
            let normalAudio = !rewinding && rate == .normal

            let frameStartTicks = mach_absolute_time()
            let frameStartNanos = ticksToNanos(frameStartTicks)
            if normalAudio {
                // An engine reset or interruption may have stopped it between frames.
                audioPlaying = audio.isPlaying
                if !audioPlaying && frameStartNanos >= nextAudioStartNanos {
                    audioPlaying = audio.start()
                    nextAudioStartNanos = audioPlaying ? 0 : frameStartNanos + 1_000_000_000
                }
            } else {
                if audioPlaying {
                    audio.pause()
                    audioPlaying = false
                }
                nextAudioStartNanos = 0
            }

            os_signpost(.begin, log: Self.signpostLog, name: "Frame")
            let presentedVideo: Bool
            if rewinding {
                rumble.perform(rumbleSchedule.stop())
                nostyra_game_achievement_idle()
                presentedVideo = rewind.step()
            } else {
                let renderVideo = normalAudio || (frameStartNanos >= lastPictureNanos + rate.previewIntervalNanos)
                switch profile.kind {
                case .ps1: analog.beforeFrame(controls: controls)
                case .n64, .dreamcast, .psp, .ps2, .gameCube, .wiiNunchuk, .wiiRemote, .wiiSideways:
                    let (lx, ly, rx, ry) = controls.sticks()
                    nostyra_game_sticks(lx, ly, rx, ry)
                    wiiRemote?.beforeFrame(controls: controls)
                case .ds: dualScreen.beforeFrame(controls: controls)
                case .snes, .twoButtons, .gba, .megaDrive, .masterSystem, .gameGear, .atari2600, .atari7800, .lynx:
                    break
                }
                let buttons = controls.buttons()
                let ok = nostyra_game_frame(buttons, renderVideo, normalAudio)
                if !ok {
                    os_signpost(.end, log: Self.signpostLog, name: "Frame")
                    let err = takeFFIError(fallback: "Game core stopped unexpectedly.")
                    onNotice?(err)
                    return
                }
                rumble.perform(rumbleSchedule.afterFrame(packed: nostyra_game_rumble(), nowNanos: frameStartNanos))
                rewind.afterFrame(rate: rate)
                if startedAt == 0 {
                    startedAt = Int64(Date().timeIntervalSince1970)
                }
                stateLock.lock()
                _renderedFrames += 1
                stateLock.unlock()
                presentedVideo = renderVideo
            }

            if normalAudio && audioPlaying {
                var sampleCount: Int = 0
                if let audioPtr = nostyra_game_audio(&sampleCount), sampleCount > 0 {
                    audio.push(audioPtr, count: sampleCount)
                }
            }

            if presentedVideo {
                if renderCurrentPixels(using: presenter) {
                    lastPictureNanos = frameStartNanos
                }
            }
            os_signpost(.end, log: Self.signpostLog, name: "Frame")

            updateActiveBenchmark(&activeBenchmark)

            while let ptr = nostyra_game_achievement_notice() {
                let msg = String(cString: ptr)
                nostyra_string_free(ptr)
                if !msg.isEmpty { onNotice?(msg) }
            }

            let nowAfterTicks = mach_absolute_time()
            if !rewinding && ticksToNanos(nowAfterTicks - lastFlushTicks) >= flushIntervalNanos {
                _ = flushCartridge(blocking: false)
                lastFlushTicks = nowAfterTicks
            }

            let reportedFps = nostyra_game_fps()
            if reportedFps.isFinite && reportedFps > 1 && reportedFps <= 240 && reportedFps != fps {
                fps = reportedFps
                frameClock.reset()
            }
            let intervalNanos = rate.frameIntervalNanos(fps: fps)
            let nowNanos = ticksToNanos(mach_absolute_time())
            let waitNanos = frameClock.waitNanos(
                started: frameStartNanos,
                now: nowNanos,
                frameInterval: intervalNanos,
                soundNanos: normalAudio && audioPlaying ? GameAudioOutput.cushionNanos : 0
            )
            if waitNanos > 0 {
                let targetTicks = mach_absolute_time() &+ nanosToTicks(waitNanos)
                mach_wait_until(targetTicks)
            }
            let frameEndTicks = mach_absolute_time()
            if frameEndTicks > frameStartTicks {
                playNanos += ticksToNanos(frameEndTicks - frameStartTicks)
            }
        }
    }

    private func updateActiveBenchmark(_ activeBenchmark: inout GameBenchmarkRun?) {
        guard let bench = activeBenchmark else { return }
        bench.setPaused(false)
        let remaining = bench.remainingSeconds()
        stateLock.lock()
        _benchmarkRemainingSeconds = remaining
        stateLock.unlock()
        guard remaining <= 0 else { return }

        var timing = NostyraFrameTiming()
        if nostyra_game_frame_timing(&timing) {
            do {
                let url = try bench.finishAndWrite(
                    timing: timing,
                    finalAudioUnderruns: audio.underrunCount
                )
                let p95Ms = Double(timing.p95_us) / 1000.0
                onNotice?(String(format: "Benchmark saved: %@ (p95 %.2f ms)", url.lastPathComponent, p95Ms))
            } catch {
                onNotice?("Benchmark save failed: \(error.localizedDescription)")
            }
        } else {
            onNotice?("Benchmark failed: frame timing unavailable")
        }
        activeBenchmark = nil
        stateLock.lock()
        _benchmarkRemainingSeconds = nil
        stateLock.unlock()
    }
}
#endif
