import Foundation

/// Mirrors the `Launch` payload sent by `apps/launcher/src-tauri/src/mobile_game_launch.rs`.
public struct GameLaunchArgs: Decodable, Sendable {
    public let core: String
    public let systemLabel: String
    public let rewind: Bool
    public let resume: Bool
    public let autoSave: Bool
    public let benchmarkId: String?
    public let rom: String
    public let system: String
    public let save: String
    public let journal: String
    public let states: String
    public let patchNotice: String?

    public init(
        core: String,
        systemLabel: String,
        rewind: Bool = false,
        resume: Bool = false,
        autoSave: Bool = true,
        benchmarkId: String? = nil,
        rom: String,
        system: String,
        save: String,
        journal: String,
        states: String,
        patchNotice: String? = nil
    ) {
        self.core = core
        self.systemLabel = systemLabel
        self.rewind = rewind
        self.resume = resume
        self.autoSave = autoSave
        self.benchmarkId = benchmarkId
        self.rom = rom
        self.system = system
        self.save = save
        self.journal = journal
        self.states = states
        self.patchNotice = patchNotice
    }

    /// Resolves a core id (e.g. `"snes9x"`) to the bundled `.framework` executable path.
    /// If `core` is already an absolute path, returns it unchanged.
    public func resolvedCorePath(frameworksURL: URL? = Bundle.main.privateFrameworksURL) -> String? {
        if core.hasPrefix("/") {
            return core
        }
        guard let frameworksURL else { return nil }
        let name = "\(core)_libretro"
        return frameworksURL
            .appendingPathComponent("\(name).framework")
            .appendingPathComponent(name)
            .path
    }
}
