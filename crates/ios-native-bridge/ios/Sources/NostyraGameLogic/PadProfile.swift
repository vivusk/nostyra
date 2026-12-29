import Foundation

public enum PadKind: String, CaseIterable, Equatable, Hashable, Sendable {
    case snes
    /// NES, Game Boy and Game Boy Color.
    case twoButtons
    case gba
    case megaDrive
    /// Master System and SG-1000.
    case masterSystem
    case gameGear
    case atari2600
    case atari7800
    case lynx
    case ps1
    case ds
    case n64
    case dreamcast
    case psp
    case ps2
    case gameCube
    /// The ways to hold a Wii Remote, see `WiiGrip`. With a GameCube controller: `gameCube`.
    case wiiNunchuk
    case wiiRemote
    case wiiSideways

    /// One large stick for the left thumb.
    public var hasLargeStick: Bool { [.n64, .dreamcast, .psp, .gameCube, .wiiNunchuk].contains(self) }

    /// The core reads the sticks without a switch, also those of a real controller.
    public var sticksAlwaysOn: Bool { hasLargeStick || isWiiRemote || self == .ps2 }

    public var isWiiRemote: Bool { [.wiiNunchuk, .wiiRemote, .wiiSideways].contains(self) }

    /// In a low window the pad shrinks until it fits under the picture.
    var fitsLowWindows: Bool { hasLargeStick || isWiiRemote }

    /// Symbols on the face buttons and a D-pad of four parts.
    public var looksLikePlayStation: Bool { [.ps1, .psp, .ps2].contains(self) }

    /// Two sticks that are buttons, too.
    public var sticksClick: Bool { self == .ps1 || self == .ps2 }

    public var accent: UInt32 { looksLikePlayStation ? 0xff5fb4ff : 0xff8b7cf6 }
}

public struct PadProfile: Equatable, Sendable {
    public let kind: PadKind
    public let label: String?
    public let accent: UInt32
    public let displayAspect: Float?
    /// Nil: not a game of the Wii.
    public let grip: WiiGrip?

    /// Build each control once, including buttons visible only after rotation.
    public var controls: [PadControl] {
        let placements = padLayout(kind: kind, portrait: true) + padLayout(kind: kind, portrait: false)
        let used = Set(placements.map(\.control) + toolbarControls(kind: kind))
        return PadControl.allCases.filter(used.contains)
    }

    /// The shape of the picture while no game shows one.
    public var usualAspect: Float {
        if let displayAspect { return displayAspect }
        switch kind {
        case .gba: return 3 / 2
        case .gameGear: return 10 / 9
        case .lynx: return 160 / 102
        case .psp: return 480 / 272
        case .twoButtons where label != "NES": return 10 / 9
        default: return 4 / 3
        }
    }

    public init(kind: PadKind, label: String?, accent: UInt32, displayAspect: Float?, grip: WiiGrip? = nil) {
        self.kind = kind
        self.label = label
        self.accent = accent
        self.displayAspect = displayAspect
        self.grip = grip
    }
}

/// By `short_label` in crates/system-catalog, as the choice of a core changes no buttons. Their
/// buttons are `pad_actions` there.
private let simplePads: [String: PadKind] = [
    "NES": .twoButtons, "GB": .twoButtons, "GBC": .twoButtons, "GBA": .gba,
    "MD": .megaDrive, "SMS": .masterSystem, "GG": .gameGear, "SG": .masterSystem,
    "2600": .atari2600, "7800": .atari7800, "Lynx": .lynx,
]

/// Resolves the touch pad profile from a core id (e.g. `"snes9x"`, `"pcsx-rearmed"`) or library path.
/// All cores of a system get the same pad and shape: the SNES, PS1, N64, Dreamcast, PS2 and GameCube ones fill a 4:3 screen, so changing the core keeps the picture's shape.
/// `grip`: only matters to a game of the Wii.
public func padProfile(core: String?, systemLabel: String?, grip: WiiGrip = .nunchuk) -> PadProfile {
    let trimmed = core?.trimmingCharacters(in: .whitespacesAndNewlines) ?? ""
    func isOne(of cores: [String]) -> Bool {
        cores.contains { id in
            trimmed == id
                || trimmed.hasSuffix("/\(id)_libretro")
                || trimmed.hasSuffix("/libnostyra_\(id).so")
        }
    }
    let cleanLabel = systemLabel?.trimmingCharacters(in: .whitespacesAndNewlines)
    let kind: PadKind
    var wiiGrip: WiiGrip?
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
    } else if isOne(of: ["nostyra_ps2"]) {
        kind = .ps2
    } else if isOne(of: ["nostyra_gamecube"]) {
        // One core for two consoles. The label is `short_label` of the Rust side.
        wiiGrip = cleanLabel == "Wii" ? grip : nil
        kind = wiiGrip?.pad ?? .gameCube
    } else {
        kind = cleanLabel.flatMap { simplePads[$0] } ?? .snes
    }
    // The PSP has a wide screen of its own.
    let onTelevision = [.ps1, .n64, .dreamcast, .ps2, .gameCube].contains(kind) || isOne(of: ["snes9x", "nostyra_snes"])
    return PadProfile(
        kind: kind,
        label: (cleanLabel?.isEmpty == false) ? cleanLabel : nil,
        accent: kind.accent,
        displayAspect: wiiGrip != nil ? (16.0 / 9.0) : onTelevision ? (4.0 / 3.0) : nil,
        grip: wiiGrip
    )
}
