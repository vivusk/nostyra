import Foundation

/// Libretro joypad button bit positions matching `mobile_pad_input.rs` and Android `GameControls.kt`.
public enum PadButtonBit: Int, CaseIterable, Sendable {
    case b = 0
    case y = 1
    case select = 2
    case start = 3
    case up = 4
    case down = 5
    case left = 6
    case right = 7
    case a = 8
    case x = 9
    case l = 10
    case r = 11
    case l2 = 12
    case r2 = 13
    case l3 = 14
    case r3 = 15
    // The C buttons lie above the bits of a RetroPad; mobile_touch_controls.rs knows them.
    case cUp = 16
    case cDown = 17
    case cLeft = 18
    case cRight = 19

    public var mask: UInt32 { 1 << UInt32(rawValue) }
}

/// Computes the 4-way/8-way D-pad bitmask for a touch at `(x, y)` inside a `width x height` D-pad view.
public func dpadMask(x: Float, y: Float, width: Float, height: Float) -> UInt32 {
    guard width > 0, height > 0, x >= 0, y >= 0, x < width, y < height else { return 0 }
    let dx = (x / width - 0.5) * 2
    let dy = (y / height - 0.5) * 2
    let horizontal = abs(dx)
    let vertical = abs(dy)
    if max(horizontal, vertical) < 0.25 { return 0 }
    var mask: UInt32 = 0
    if horizontal > vertical / 2 {
        mask |= dx < 0 ? PadButtonBit.left.mask : PadButtonBit.right.mask
    }
    if vertical > horizontal / 2 {
        mask |= dy < 0 ? PadButtonBit.up.mask : PadButtonBit.down.mask
    }
    return mask
}

/// Thread-safe union of all independent touch and hardware controller inputs.
public final class GameControlState: @unchecked Sendable {
    private let lock = NSLock()
    private var sources: [String: UInt32] = [:]
    private var touchAxes: [Int32] = [0, 0, 0, 0]
    private var controllerAxes: [String: [Int32]] = [:]
    /// Goes up with the other touches.
    public let pen = GamePen()

    public init() {}

    public func set(source: String, mask: UInt32) {
        lock.lock()
        defer { lock.unlock() }
        if mask == 0 {
            sources.removeValue(forKey: source)
        } else {
            sources[source] = mask
        }
    }

    public func setBit(source: String, bit: Int, pressed: Bool) {
        lock.lock()
        defer { lock.unlock() }
        let old = sources[source] ?? 0
        let bitMask = UInt32(1) << UInt32(bit)
        let next = pressed ? (old | bitMask) : (old & ~bitMask)
        if next == 0 {
            sources.removeValue(forKey: source)
        } else {
            sources[source] = next
        }
    }

    public func clear() {
        lock.lock()
        defer { lock.unlock() }
        sources.removeAll()
        touchAxes = [0, 0, 0, 0]
        pen.cancel()
        controllerAxes.removeAll()
    }

    public func clearTouch() {
        lock.lock()
        defer { lock.unlock() }
        sources = sources.filter { !$0.key.hasPrefix("touch:") }
        touchAxes = [0, 0, 0, 0]
        pen.cancel()
    }

    public func setTouchStick(right: Bool, x: Int32, y: Int32) {
        lock.lock()
        defer { lock.unlock() }
        let index = right ? 2 : 0
        touchAxes[index] = x
        touchAxes[index + 1] = y
    }

    public func setControllerSticks(source: String, lx: Int32, ly: Int32, rx: Int32, ry: Int32) {
        lock.lock()
        defer { lock.unlock() }
        if lx == 0 && ly == 0 && rx == 0 && ry == 0 {
            controllerAxes.removeValue(forKey: source)
        } else {
            controllerAxes[source] = [lx, ly, rx, ry]
        }
    }

    public func clearControllerSticks(source: String) {
        lock.lock()
        defer { lock.unlock() }
        controllerAxes.removeValue(forKey: source)
    }

    public func sticks() -> (lx: Int32, ly: Int32, rx: Int32, ry: Int32) {
        lock.lock()
        defer { lock.unlock() }
        var result = touchAxes
        for axes in controllerAxes.values {
            for i in 0..<4 where abs(axes[i]) > abs(result[i]) {
                result[i] = axes[i]
            }
        }
        return (result[0], result[1], result[2], result[3])
    }

    public func buttons() -> UInt32 {
        lock.lock()
        defer { lock.unlock() }
        return sources.values.reduce(0, |)
    }
}
