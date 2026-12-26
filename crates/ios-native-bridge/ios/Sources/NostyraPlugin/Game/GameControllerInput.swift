#if os(iOS)
import Foundation
import GameController
#if canImport(NostyraFFI)
import NostyraGameLogic
#endif

/// Bridges MFi / Xbox / PlayStation Bluetooth controllers via `GCController` to `GameControlState`,
/// including digital buttons, L3/R3, and dual analog thumbsticks.
final class GameControllerInput {
    private let controls: GameControlState
    private let isAnalogEnabled: () -> Bool
    private let onConnectionChanged: (Bool) -> Void
    private let onMenuToggle: () -> Void
    private var observers: [NSObjectProtocol] = []

    var hasConnectedController: Bool {
        GCController.controllers().contains { $0.extendedGamepad != nil }
    }

    init(
        controls: GameControlState,
        isAnalogEnabled: @escaping () -> Bool,
        onConnectionChanged: @escaping (Bool) -> Void,
        onMenuToggle: @escaping () -> Void
    ) {
        self.controls = controls
        self.isAnalogEnabled = isAnalogEnabled
        self.onConnectionChanged = onConnectionChanged
        self.onMenuToggle = onMenuToggle
        registerObservers()
        for controller in GCController.controllers() {
            attach(controller)
        }
    }

    deinit {
        stop()
    }

    func stop() {
        let center = NotificationCenter.default
        for token in observers {
            center.removeObserver(token)
        }
        observers.removeAll()
        for controller in GCController.controllers() {
            controller.extendedGamepad?.valueChangedHandler = nil
            controller.extendedGamepad?.buttonHome?.pressedChangedHandler = nil
            let key = sourceKey(for: controller)
            controls.set(source: key, mask: 0)
            controls.clearControllerSticks(source: key)
        }
    }

    private func registerObservers() {
        let center = NotificationCenter.default
        observers.append(center.addObserver(
            forName: .GCControllerDidConnect,
            object: nil,
            queue: .main
        ) { [weak self] notification in
            guard let self, let controller = notification.object as? GCController else { return }
            self.attach(controller)
            self.onConnectionChanged(self.hasConnectedController)
        })

        observers.append(center.addObserver(
            forName: .GCControllerDidDisconnect,
            object: nil,
            queue: .main
        ) { [weak self] notification in
            guard let self, let controller = notification.object as? GCController else { return }
            let key = self.sourceKey(for: controller)
            self.controls.set(source: key, mask: 0)
            self.controls.clearControllerSticks(source: key)
            self.onConnectionChanged(self.hasConnectedController)
        })
    }

    private func sourceKey(for controller: GCController) -> String {
        "controller:\(ObjectIdentifier(controller).hashValue)"
    }

    func refresh() {
        for controller in GCController.controllers() {
            guard let pad = controller.extendedGamepad else { continue }
            update(controller: controller, gamepad: pad)
        }
    }

    private func update(controller: GCController, gamepad: GCExtendedGamepad) {
        let key = sourceKey(for: controller)
        let analogEnabled = isAnalogEnabled()
        controls.set(source: key, mask: Self.bitmask(from: gamepad, analogEnabled: analogEnabled))
        let (lx, ly, rx, ry) = Self.sticks(from: gamepad)
        controls.setControllerSticks(source: key, lx: lx, ly: ly, rx: rx, ry: ry)
    }

    private func attach(_ controller: GCController) {
        guard let pad = controller.extendedGamepad else { return }
        pad.valueChangedHandler = { [weak self, weak controller] gamepad, _ in
            guard let self, let controller else { return }
            self.update(controller: controller, gamepad: gamepad)
        }
        pad.buttonHome?.pressedChangedHandler = { [weak self] _, _, pressed in
            if pressed {
                DispatchQueue.main.async { self?.onMenuToggle() }
            }
        }
    }

    private static func axisToInt32(_ value: Float) -> Int32 {
        let clamped = max(-1.0, min(1.0, value))
        if abs(clamped) <= 0.08 { return 0 }
        return Int32((clamped * Float(stickMax)).rounded())
    }

    private static func sticks(from pad: GCExtendedGamepad) -> (Int32, Int32, Int32, Int32) {
        // GCController Y axis is +1 up / -1 down; libretro analog Y is -32767 up / +32767 down.
        let lx = axisToInt32(pad.leftThumbstick.xAxis.value)
        let ly = axisToInt32(-pad.leftThumbstick.yAxis.value)
        let rx = axisToInt32(pad.rightThumbstick.xAxis.value)
        let ry = axisToInt32(-pad.rightThumbstick.yAxis.value)
        return (lx, ly, rx, ry)
    }

    private static func bitmask(from pad: GCExtendedGamepad, analogEnabled: Bool) -> UInt32 {
        var mask: UInt32 = 0
        // Face buttons follow physical Nintendo/SNES positions (same as Android KeyEvent mapping):
        // South (A on Xbox / Cross on PS) -> libretro B (bit 0)
        // East  (B on Xbox / Circle on PS) -> libretro A (bit 8)
        // West  (X on Xbox / Square on PS) -> libretro Y (bit 1)
        // North (Y on Xbox / Triangle on PS) -> libretro X (bit 9)
        if pad.buttonA.isPressed { mask |= PadButtonBit.b.mask }
        if pad.buttonB.isPressed { mask |= PadButtonBit.a.mask }
        if pad.buttonX.isPressed { mask |= PadButtonBit.y.mask }
        if pad.buttonY.isPressed { mask |= PadButtonBit.x.mask }

        if pad.leftShoulder.isPressed { mask |= PadButtonBit.l.mask }
        if pad.rightShoulder.isPressed { mask |= PadButtonBit.r.mask }
        if pad.leftTrigger.isPressed { mask |= PadButtonBit.l2.mask }
        if pad.rightTrigger.isPressed { mask |= PadButtonBit.r2.mask }
        if pad.leftThumbstickButton?.isPressed == true { mask |= PadButtonBit.l3.mask }
        if pad.rightThumbstickButton?.isPressed == true { mask |= PadButtonBit.r3.mask }

        if pad.buttonOptions?.isPressed == true { mask |= PadButtonBit.select.mask }
        if pad.buttonMenu.isPressed { mask |= PadButtonBit.start.mask }

        let stickDeadzone: Float = 0.35
        if pad.dpad.up.isPressed || (!analogEnabled && pad.leftThumbstick.yAxis.value > stickDeadzone) {
            mask |= PadButtonBit.up.mask
        }
        if pad.dpad.down.isPressed || (!analogEnabled && pad.leftThumbstick.yAxis.value < -stickDeadzone) {
            mask |= PadButtonBit.down.mask
        }
        if pad.dpad.left.isPressed || (!analogEnabled && pad.leftThumbstick.xAxis.value < -stickDeadzone) {
            mask |= PadButtonBit.left.mask
        }
        if pad.dpad.right.isPressed || (!analogEnabled && pad.leftThumbstick.xAxis.value > stickDeadzone) {
            mask |= PadButtonBit.right.mask
        }
        return mask
    }
}
#endif
