import Foundation

public enum PadKind: CaseIterable, Equatable, Hashable, Sendable {
    case snes
    case ps1
    case ds
    case n64
    case dreamcast
    case psp

    /// One large stick that is always on.
    public var hasOneStick: Bool { self == .n64 || self == .dreamcast || self == .psp }

    /// Symbols on the face buttons and a D-pad of four parts.
    public var looksLikePlayStation: Bool { self == .ps1 || self == .psp }
}

public struct PadProfile: Equatable, Sendable {
    public let kind: PadKind
    public let label: String?
    public let accent: UInt32
    public let displayAspect: Float?

    /// Build each control once, including buttons visible only after rotation.
    public var controls: [PadControl] {
        let placements = padLayout(kind: kind, portrait: true) + padLayout(kind: kind, portrait: false)
        let used = Set(placements.map(\.control))
        return PadControl.allCases.filter(used.contains)
    }

    public init(kind: PadKind, label: String?, accent: UInt32, displayAspect: Float?) {
        self.kind = kind
        self.label = label
        self.accent = accent
        self.displayAspect = displayAspect
    }
}

/// Resolves the touch pad profile from a core id (e.g. `"snes9x"`, `"pcsx-rearmed"`) or library path.
/// All cores of a system get the same pad and shape: the SNES, PS1, N64 and Dreamcast ones fill a 4:3 screen, so changing the core keeps the picture's shape.
public func padProfile(core: String?, systemLabel: String?) -> PadProfile {
    let trimmed = core?.trimmingCharacters(in: .whitespacesAndNewlines) ?? ""
    func isOne(of cores: [String]) -> Bool {
        cores.contains { id in
            trimmed == id
                || trimmed.hasSuffix("/\(id)_libretro")
                || trimmed.hasSuffix("/libnostyra_\(id).so")
        }
    }
    let kind: PadKind
    if isOne(of: ["pcsx-rearmed", "nostyra_psx"]) {
        kind = .ps1
    } else if isOne(of: ["nostyra_nds"]) {
        kind = .ds
    } else if isOne(of: ["nostyra_n64"]) {
        kind = .n64
    } else if isOne(of: ["nostyra_dreamcast"]) {
        kind = .dreamcast
    } else if isOne(of: ["nostyra_psp"]) {
        kind = .psp
    } else {
        kind = .snes
    }
    // The PSP has a wide screen of its own.
    let onTelevision = [.ps1, .n64, .dreamcast].contains(kind) || isOne(of: ["snes9x", "nostyra_snes"])
    let cleanLabel = systemLabel?.trimmingCharacters(in: .whitespacesAndNewlines)
    return PadProfile(
        kind: kind,
        label: (cleanLabel?.isEmpty == false) ? cleanLabel : nil,
        accent: kind.looksLikePlayStation ? 0xff5fb4ff : 0xff8b7cf6,
        displayAspect: onTelevision ? (4.0 / 3.0) : nil
    )
}
