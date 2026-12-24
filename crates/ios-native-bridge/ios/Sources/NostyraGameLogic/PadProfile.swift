import Foundation

public enum PadKind: CaseIterable, Equatable, Hashable, Sendable {
    case snes
    case ps1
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
/// Both SNES cores fill a 4:3 screen, so changing the core keeps the picture's shape.
public func padProfile(core: String?, systemLabel: String?) -> PadProfile {
    let trimmed = core?.trimmingCharacters(in: .whitespacesAndNewlines) ?? ""
    let playStation = trimmed == "pcsx-rearmed"
        || trimmed.hasSuffix("/pcsx-rearmed_libretro")
        || trimmed.hasSuffix("/libnostyra_pcsx-rearmed.so")
    let snes = ["snes9x", "nostyra_snes"].contains { id in
        trimmed == id
            || trimmed.hasSuffix("/\(id)_libretro")
            || trimmed.hasSuffix("/libnostyra_\(id).so")
    }
    let cleanLabel = systemLabel?.trimmingCharacters(in: .whitespacesAndNewlines)
    return PadProfile(
        kind: playStation ? .ps1 : .snes,
        label: (cleanLabel?.isEmpty == false) ? cleanLabel : nil,
        accent: playStation ? 0xff5fb4ff : 0xff8b7cf6,
        displayAspect: (playStation || snes) ? (4.0 / 3.0) : nil
    )
}
