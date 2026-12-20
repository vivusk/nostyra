#if os(iOS)
import Foundation
import GameController
import NostyraGameLogic

/// Bridges MFi / Xbox / PlayStation Bluetooth controllers via `GCController` to `GameControlState`.
final class GameControllerInput {
    private let controls: GameControlState
    private let onConnectionChanged: (Bool) -> Void
    private let onPauseToggle: () -> Void
    private var observers: [NSObjectProtocol] = []

    var hasConnectedController: Bool {
        GCController.controllers().contains { $0.extendedGamepad != nil }
    }

    init(
        controls: GameControlState,
        onConnectionChanged: @escaping (Bool) -> Void,
        onPauseToggle: @escaping () -> Void
    ) {
        self.controls = controls
        self.onConnectionChanged = onConnectionChanged
        self.onPauseToggle = onPauseToggle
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
            controls.set(source: sourceKey(for: controller), mask: 0)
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
            self.controls.set(source: self.sourceKey(for: controller), mask: 0)
            self.onConnectionChanged(self.hasConnectedController)
        })
    }

    private func sourceKey(for controller: GCController) -> String {
        "controller:\(ObjectIdentifier(controller).hashValue)"
    }

    private func attach(_ controller: GCController) {
        guard let pad = controller.extendedGamepad else { return }
        let key = sourceKey(for: controller)
        pad.valueChangedHandler = { [weak self] gamepad, _ in
            guard let self else { return }
            self.controls.set(source: key, mask: Self.bitmask(from: gamepad))
        }
        pad.buttonHome?.pressedChangedHandler = { [weak self] _, _, pressed in
            if pressed {
                DispatchQueue.main.async { self?.onPauseToggle() }
            }
        }
    }

    private static func bitmask(from pad: GCExtendedGamepad) -> UInt32 {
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
        if pad.dpad.up.isPressed || pad.leftThumbstick.yAxis.value > stickDeadzone {
            mask |= PadButtonBit.up.mask
        }
        if pad.dpad.down.isPressed || pad.leftThumbstick.yAxis.value < -stickDeadzone {
            mask |= PadButtonBit.down.mask
        }
        if pad.dpad.left.isPressed || pad.leftThumbstick.xAxis.value < -stickDeadzone {
            mask |= PadButtonBit.left.mask
        }
        if pad.dpad.right.isPressed || pad.leftThumbstick.xAxis.value > stickDeadzone {
            mask |= PadButtonBit.right.mask
        }
        return mask
    }
}
#endif
