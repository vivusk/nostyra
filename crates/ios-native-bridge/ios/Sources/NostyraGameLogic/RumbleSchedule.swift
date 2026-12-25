/// How strong the two motors of a DualShock turn, 0 to 65535 each.
public struct MotorStrength: Equatable, Sendable {
    public let strong: UInt16
    public let weak: UInt16

    /// From `nostyra_game_rumble`.
    public init(packed: UInt32) {
        strong = UInt16(packed >> 16)
        weak = UInt16(packed & 0xffff)
    }

    public var isStill: Bool { strong == 0 && weak == 0 }

    /// For hardware with one motor. The weak motor is felt about half as much.
    public var combined: UInt16 { max(strong, weak / 2) }
}

public enum RumbleOrder: Equatable, Sendable {
    /// Turn for `RumbleSchedule.effectSeconds` unless told something else before.
    case turn(MotorStrength)
    case stop
}

/// Decides when the motors need to be told what the game wants. Every order ends by itself, so
/// a session that hangs never leaves a device vibrating; one that goes on is renewed in time.
public struct RumbleSchedule: Sendable {
    public static let effectSeconds = 1.0
    static let renewNanos: UInt64 = 500_000_000

    private var told: MotorStrength?
    private var toldAt: UInt64 = 0

    public init() {}

    public mutating func afterFrame(packed: UInt32, nowNanos: UInt64) -> RumbleOrder? {
        let strength = MotorStrength(packed: packed)
        if strength.isStill { return stop() }
        if strength == told && nowNanos - toldAt < Self.renewNanos { return nil }
        told = strength
        toldAt = nowNanos
        return .turn(strength)
    }

    /// The game pauses, goes to the background or ends.
    public mutating func stop() -> RumbleOrder? {
        guard told != nil else { return nil }
        told = nil
        return .stop
    }
}
