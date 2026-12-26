#if os(iOS)
import Darwin
import Foundation
#if canImport(NostyraFFI)
import NostyraFFI
#endif
import UIKit

/// Records a timed gameplay benchmark (default 10 minutes) and writes a JSON report
/// into `Documents/ps1-bench-<benchmark-id>-<timestamp>.json`.
/// Always compiled into `NostyraPlugin`, but only surfaced in the UI when
/// `nostyra_game_bench_available()` returns `true` (built with cargo feature `ios-bench`).
final class GameBenchmarkRun {
    static let defaultDurationSeconds: TimeInterval = 600.0

    struct Report: Encodable {
        let deviceModel: String
        let iosVersion: String
        let core: String
        let system: String
        let benchmarkId: String
        let startedAt: String
        let finishedAt: String
        let targetDurationS: Double
        let elapsedS: Double
        let fps: Double
        let budgetUs: UInt64
        let count: UInt64
        let meanUs: Double
        let p50Us: UInt64
        let p95Us: UInt64
        let p99Us: UInt64
        let maxUs: UInt64
        let overBudgetCount: UInt64
        let overBudgetPct: Double
        let p95BudgetPct: Double
        let audioUnderruns: Int
        let thermalStart: String
        let thermalEnd: String

        enum CodingKeys: String, CodingKey {
            case deviceModel = "device_model"
            case iosVersion = "ios_version"
            case core
            case system
            case benchmarkId = "benchmark_id"
            case startedAt = "started_at"
            case finishedAt = "finished_at"
            case targetDurationS = "target_duration_s"
            case elapsedS = "elapsed_s"
            case fps
            case budgetUs = "budget_us"
            case count
            case meanUs = "mean_us"
            case p50Us = "p50_us"
            case p95Us = "p95_us"
            case p99Us = "p99_us"
            case maxUs = "max_us"
            case overBudgetCount = "over_budget_count"
            case overBudgetPct = "over_budget_pct"
            case p95BudgetPct = "p95_budget_pct"
            case audioUnderruns = "audio_underruns"
            case thermalStart = "thermal_start"
            case thermalEnd = "thermal_end"
        }
    }

    static var isAvailable: Bool {
        nostyra_game_bench_available()
    }

    let durationSeconds: TimeInterval
    private let startUptime: TimeInterval
    private var pausedAccumulated: TimeInterval = 0
    private var pauseStartedAt: TimeInterval?
    private let startedAtDate: Date
    private let initialThermalState: String
    private let initialAudioUnderruns: Int
    private let core: String
    private let system: String
    private let benchmarkId: String
    private let fps: Double

    init(
        args: GameLaunchArgs,
        fps: Double,
        durationSeconds: TimeInterval = GameBenchmarkRun.defaultDurationSeconds,
        initialAudioUnderruns: Int
    ) {
        self.durationSeconds = max(1.0, durationSeconds)
        self.startUptime = ProcessInfo.processInfo.systemUptime
        self.startedAtDate = Date()
        self.initialThermalState = Self.thermalStateName(ProcessInfo.processInfo.thermalState)
        self.initialAudioUnderruns = initialAudioUnderruns
        self.core = args.core
        self.system = args.systemLabel
        // All staged ROMs share the same basename. Rust supplies the disc serial
        // or a stable local library alias for games without one.
        self.benchmarkId = Self.sanitizeFilenameComponent(args.benchmarkId ?? "game")
        self.fps = fps
    }

    func setPaused(_ paused: Bool, now: TimeInterval = ProcessInfo.processInfo.systemUptime) {
        if paused {
            if pauseStartedAt == nil {
                pauseStartedAt = now
            }
        } else if let started = pauseStartedAt {
            pausedAccumulated += max(0, now - started)
            pauseStartedAt = nil
        }
    }

    func elapsedSeconds(now: TimeInterval = ProcessInfo.processInfo.systemUptime) -> TimeInterval {
        let activePause = pauseStartedAt.map { max(0, now - $0) } ?? 0
        return max(0, (now - startUptime) - pausedAccumulated - activePause)
    }

    func remainingSeconds(now: TimeInterval = ProcessInfo.processInfo.systemUptime) -> TimeInterval {
        max(0, durationSeconds - elapsedSeconds(now: now))
    }

    func isComplete(now: TimeInterval = ProcessInfo.processInfo.systemUptime) -> Bool {
        elapsedSeconds(now: now) >= durationSeconds
    }

    func finishAndWrite(
        timing: NostyraFrameTiming,
        finalAudioUnderruns: Int,
        documentsDirectory: URL? = FileManager.default.urls(for: .documentDirectory, in: .userDomainMask).first
    ) throws -> URL {
        guard let documentsDirectory else {
            throw NSError(
                domain: "com.nostyra.launcher.bench",
                code: 1,
                userInfo: [NSLocalizedDescriptionKey: "Documents directory unavailable"]
            )
        }

        let finishedAtDate = Date()
        let elapsed = elapsedSeconds()
        let thermalEnd = Self.thermalStateName(ProcessInfo.processInfo.thermalState)
        let underrunsDelta = max(0, finalAudioUnderruns - initialAudioUnderruns)

        let overBudgetPct: Double = timing.count > 0
            ? (Double(timing.over_budget_count) * 100.0) / Double(timing.count)
            : 0.0
        let p95BudgetPct: Double = timing.budget_us > 0
            ? (Double(timing.p95_us) * 100.0) / Double(timing.budget_us)
            : 0.0

        let iso = ISO8601DateFormatter()
        let report = Report(
            deviceModel: Self.hardwareModelIdentifier(),
            iosVersion: UIDevice.current.systemVersion,
            core: core,
            system: system,
            benchmarkId: benchmarkId,
            startedAt: iso.string(from: startedAtDate),
            finishedAt: iso.string(from: finishedAtDate),
            targetDurationS: durationSeconds,
            elapsedS: elapsed,
            fps: fps,
            budgetUs: timing.budget_us,
            count: timing.count,
            meanUs: timing.mean_us,
            p50Us: timing.p50_us,
            p95Us: timing.p95_us,
            p99Us: timing.p99_us,
            maxUs: timing.max_us,
            overBudgetCount: timing.over_budget_count,
            overBudgetPct: overBudgetPct,
            p95BudgetPct: p95BudgetPct,
            audioUnderruns: underrunsDelta,
            thermalStart: initialThermalState,
            thermalEnd: thermalEnd
        )

        let timestamp = Self.fileTimestamp(finishedAtDate)
        let fileName = "ps1-bench-\(benchmarkId)-\(timestamp).json"
        let outputURL = documentsDirectory.appendingPathComponent(fileName)

        let encoder = JSONEncoder()
        encoder.outputFormatting = [.prettyPrinted, .sortedKeys]
        let data = try encoder.encode(report)
        try data.write(to: outputURL, options: .atomic)

        NSLog(
            "Nostyra benchmark saved to %@ (frames=%llu p50=%lluus p95=%lluus p99=%lluus overBudget=%llu underruns=%d thermal=%@->%@)",
            outputURL.path,
            timing.count,
            timing.p50_us,
            timing.p95_us,
            timing.p99_us,
            timing.over_budget_count,
            underrunsDelta,
            initialThermalState,
            thermalEnd
        )
        return outputURL
    }

    static func thermalStateName(_ state: ProcessInfo.ThermalState) -> String {
        switch state {
        case .nominal: return "nominal"
        case .fair: return "fair"
        case .serious: return "serious"
        case .critical: return "critical"
        @unknown default: return "unknown"
        }
    }

    static func sanitizeFilenameComponent(_ raw: String) -> String {
        let allowed = CharacterSet(charactersIn: "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789._-")
        let mapped = raw.unicodeScalars.map { allowed.contains($0) ? Character($0) : "-" }
        let collapsed = String(mapped).trimmingCharacters(in: CharacterSet(charactersIn: "-."))
        return collapsed.isEmpty ? "game" : String(collapsed.prefix(48))
    }

    private static func fileTimestamp(_ date: Date) -> String {
        let formatter = DateFormatter()
        formatter.locale = Locale(identifier: "en_US_POSIX")
        formatter.timeZone = TimeZone(secondsFromGMT: 0)
        formatter.dateFormat = "yyyyMMdd-HHmmss"
        return formatter.string(from: date)
    }

    private static func hardwareModelIdentifier() -> String {
        var systemInfo = utsname()
        uname(&systemInfo)
        let mirror = Mirror(reflecting: systemInfo.machine)
        let chars = mirror.children.compactMap { element -> Character? in
            guard let value = element.value as? Int8, value != 0 else { return nil }
            return Character(UnicodeScalar(UInt8(value)))
        }
        return chars.isEmpty ? UIDevice.current.model : String(chars)
    }
}
#endif
