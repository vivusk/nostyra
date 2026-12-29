import Foundation

extension PadControl {
    /// What stands on the control.
    public func label(for kind: PadKind) -> String {
        if kind.looksLikePlayStation, let symbol = playStationSymbol { return symbol }
        switch (kind, self) {
        case (.ps1, .l), (.ps2, .l): return "L1"
        case (.ps1, .r), (.ps2, .r): return "R1"
        case (.megaDrive, .y): return "A"
        case (.megaDrive, .b): return "B"
        case (.megaDrive, .a): return "C"
        case (.megaDrive, .l): return "X"
        case (.megaDrive, .x): return "Y"
        case (.megaDrive, .r): return "Z"
        case (.megaDrive, .select): return "Mode"
        case (.masterSystem, .b), (.gameGear, .b), (.atari7800, .b): return "1"
        case (.masterSystem, .a), (.gameGear, .a), (.atari7800, .a): return "2"
        case (.masterSystem, .start), (.atari7800, .start), (.lynx, .start): return "Pause"
        case (.atari2600, .b): return "Fire"
        case (.atari2600, .start), (.atari7800, .x): return "Reset"
        case (.atari2600, .l): return "Left A"
        case (.atari2600, .l2): return "Left B"
        case (.atari2600, .r): return "Right A"
        case (.atari2600, .r2): return "Right B"
        case (.atari7800, .l): return "Left diff"
        case (.atari7800, .r): return "Right diff"
        case (.lynx, .l): return "Option 1"
        case (.lynx, .r): return "Option 2"
        case (.n64, .l2): return "Z"
        case (.n64, .b): return "A"
        case (.n64, .y): return "B"
        // A RetroPad has the letters of the SNES, on other sides than here.
        case (.dreamcast, .l2): return "L"
        case (.dreamcast, .r2): return "R"
        case (.dreamcast, .x): return "Y"
        case (.dreamcast, .y): return "X"
        case (.dreamcast, .a): return "B"
        case (.dreamcast, .b): return "A"
        case (.gameCube, .l2): return "L"
        case (.gameCube, .r2): return "R"
        case (.gameCube, .r): return "Z"
        case (.gameCube, .stickR): return "C"
        // The core reads these places as wii/hands.rs says.
        case (.wiiNunchuk, .l2), (.wiiNunchuk, .r2), (.wiiRemote, .r2),
             (.wiiSideways, .l2), (.wiiSideways, .r2): return "Shake"
        case (.wiiNunchuk, .x): return "C"
        case (.wiiNunchuk, .y): return "Z"
        case (.wiiNunchuk, .start), (.wiiRemote, .start), (.wiiSideways, .b): return "1"
        case (.wiiNunchuk, .select), (.wiiRemote, .select), (.wiiSideways, .a): return "2"
        case (.wiiNunchuk, .l), (.wiiRemote, .l), (.wiiSideways, .select): return "−"
        case (.wiiNunchuk, .r), (.wiiRemote, .r), (.wiiSideways, .start): return "+"
        case (.wiiSideways, .x): return "A"
        case (.wiiSideways, .y): return "B"
        case (.wiiSideways, .stickR): return "Tilt"
        // A large stick has room for the thumb only.
        case (_, .stickL) where kind.hasLargeStick: return ""
        default: return label
        }
    }

    /// For VoiceOver, where the label alone does not say enough.
    public func spokenLabel(for kind: PadKind) -> String {
        switch (kind, self) {
        case (.wiiNunchuk, .l2): return "Shake the Nunchuk"
        case (.wiiNunchuk, .r2), (.wiiRemote, .r2), (.wiiSideways, .l2), (.wiiSideways, .r2):
            return "Shake the Remote"
        case (.atari2600, .l): return "Left difficulty A"
        case (.atari2600, .l2): return "Left difficulty B"
        case (.atari2600, .r): return "Right difficulty A"
        case (.atari2600, .r2): return "Right difficulty B"
        case (.atari2600, .gray): return "Black and white"
        case (.atari7800, .l): return "Left difficulty, hold for A"
        case (.atari7800, .r): return "Right difficulty, hold for A"
        case (.gameCube, .stickR): return "C stick"
        case (.wiiSideways, .stickR): return "Tilt the Remote"
        case (.ps1, .stickL), (.ps2, .stickL): return "Left stick, press for L3"
        case (.ps1, .stickR), (.ps2, .stickR): return "Right stick, press for R3"
        case (_, .stickL), (_, .stickR): return "Control stick"
        default: return label(for: kind)
        }
    }

    private var playStationSymbol: String? {
        switch self {
        case .x: return "△"
        case .y: return "□"
        case .a: return "○"
        case .b: return "×"
        default: return nil
        }
    }
}

extension PadControl {
    private static let blue: UInt32 = 0xff8fa8ff
    private static let green: UInt32 = 0xff7fd7a8
    private static let red: UInt32 = 0xffff8f8f
    private static let yellow: UInt32 = 0xfff5c86b

    /// The colour of the label.
    public func color(for kind: PadKind) -> UInt32 {
        let text = GameScreenLayout.textColor
        // A Wii Remote is plain.
        if kind.isWiiRemote { return bit == nil ? text : kind.accent }
        let plain: [PadKind] = [.megaDrive, .masterSystem, .gameGear, .atari2600, .atari7800, .lynx]
        if plain.contains(kind) {
            return self == .select || self == .start ? GameScreenLayout.softTextColor : text
        }
        switch self {
        case .x: return kind == .gameCube ? text : kind == .dreamcast ? Self.green : Self.blue
        case .y: return kind == .gameCube ? text : kind == .dreamcast ? Self.yellow : Self.green
        case .a: return kind == .gameCube ? Self.green : kind == .dreamcast ? Self.blue : Self.red
        // The blue A button of a Nintendo 64, the red one of a Dreamcast, a GameCube's B.
        case .b: return kind == .n64 ? Self.blue : [.dreamcast, .gameCube].contains(kind) ? Self.red : Self.yellow
        case .cUp, .cDown, .cLeft, .cRight: return Self.yellow
        case .stickR where kind == .gameCube: return Self.yellow
        case .stickL, .stickR: return 0xff7d809a
        case .select, .start: return GameScreenLayout.softTextColor
        default: return text
        }
    }
}
