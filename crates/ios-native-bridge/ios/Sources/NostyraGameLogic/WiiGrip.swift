import Foundation

/// How the player holds a Wii Remote. The raw value is what `nostyra_game_grip` takes.
public enum WiiGrip: Int, CaseIterable, Equatable, Sendable {
    case nunchuk
    case remote
    case sideways
    /// No Remote: some games take the controller of the GameCube.
    case gameCube

    public var name: String {
        switch self {
        case .nunchuk: return "Remote + Nunchuk"
        case .remote: return "Remote"
        case .sideways: return "Remote sideways"
        case .gameCube: return "GameCube pad"
        }
    }

    public var detail: String {
        switch self {
        case .nunchuk, .remote: return "Touch the picture to point"
        case .sideways: return "Held in both hands, D-pad on the left"
        case .gameCube: return "For games that take one"
        }
    }

    public var pad: PadKind {
        switch self {
        case .nunchuk: return .wiiNunchuk
        case .remote: return .wiiRemote
        case .sideways: return .wiiSideways
        case .gameCube: return .gameCube
        }
    }

    /// The Remote points at the television: a finger on the picture does that.
    public var points: Bool { self == .nunchuk || self == .remote }

    public var next: WiiGrip { WiiGrip(rawValue: rawValue + 1) ?? .nunchuk }
}

/// The player's choice of grip, for each game.
public struct WiiGripChoice {
    private let defaults: UserDefaults
    private let key: String

    /// `statesPath`: as for `GameScreenViews`.
    public init(statesPath: String, defaults: UserDefaults = .standard) {
        self.defaults = defaults
        self.key = gameChoiceKey("wii-grip", statesPath: statesPath)
    }

    public var grip: WiiGrip {
        (defaults.object(forKey: key) as? Int).flatMap(WiiGrip.init(rawValue:)) ?? .nunchuk
    }

    public func choose(_ grip: WiiGrip) { defaults.set(grip.rawValue, forKey: key) }
}
