import Foundation

/// Maximum libretro signed 16-bit analog axis magnitude.
public let stickMax: Int32 = 32767
private let stickDeadZone: Float = 0.08

/// Converts a touch offset `(dx, dy)` inside a circular stick of `radius` into a libretro
/// signed 16-bit `(x, y)` pair, applying dead zone and circular clamping.
public func stickVector(dx: Float, dy: Float, radius: Float) -> (x: Int32, y: Int32) {
    guard radius > 0 else { return (0, 0) }
    let distance = hypot(dx, dy)
    let fraction = distance / radius
    if fraction <= stickDeadZone {
        return (0, 0)
    }
    let adjusted = (min(fraction, 1.0) - stickDeadZone) / (1.0 - stickDeadZone)
    let scale = adjusted * Float(stickMax) / distance
    return (Int32(dx * scale), Int32(dy * scale))
}
