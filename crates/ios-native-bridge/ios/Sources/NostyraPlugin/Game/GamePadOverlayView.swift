#if os(iOS)
import NostyraGameLogic
import UIKit

/// Multi-touch overlay managing the D-pad, face buttons, shoulders, Select/Start,
/// and landscape action buttons (Pause / Exit). Supports sliding a thumb across buttons
/// and triggers light haptic feedback on press transitions.
final class GamePadOverlayView: UIView {
    private let profile: PadProfile
    private let controls: GameControlState
    private let onPauseTap: () -> Void
    private let onExitTap: () -> Void

    private let dpad: DpadView
    private var buttonViews: [PadControl: PadButtonView] = [:]
    private let haptics = UIImpactFeedbackGenerator(style: .light)

    // Active touch tracking: each UITouch maps to either the D-pad or a button control.
    private var dpadTouch: UITouch?
    private var buttonTouches: [UITouch: PadControl] = [:]

    private var currentLayout: GameScreenLayout?

    init(
        profile: PadProfile,
        controls: GameControlState,
        onPauseTap: @escaping () -> Void,
        onExitTap: @escaping () -> Void
    ) {
        self.profile = profile
        self.controls = controls
        self.onPauseTap = onPauseTap
        self.onExitTap = onExitTap
        self.dpad = DpadView(split: profile.kind == .ps1)
        super.init(frame: .zero)

        isMultipleTouchEnabled = true
        isOpaque = false
        backgroundColor = .clear
        haptics.prepare()

        addSubview(dpad)
        buildButtons()
    }

    required init?(coder: NSCoder) {
        fatalError("init(coder:) has not been implemented")
    }

    private func buildButtons() {
        for control in PadControl.allCases {
            // Analog sticks, quick save/load, and fast-forward are deferred to Phase 6.
            switch control {
            case .dpad, .stickL, .stickR, .saveState, .loadState, .fastForward:
                continue
            case .l2, .r2 where profile.kind != .ps1:
                continue
            case .menu:
                // In landscape (no top toolbar), the Menu slot acts as Pause/Resume.
                let view = PadButtonView(control: .menu, label: "Pause", accent: profile.accent, symbolName: "pause.fill")
                buttonViews[.menu] = view
                addSubview(view)
            default:
                guard control.bit != nil else { continue }
                let view = PadButtonView(
                    control: control,
                    label: control.label(for: profile.kind),
                    accent: profile.accent
                )
                buttonViews[control] = view
                addSubview(view)
            }
        }
        // In landscape, reuse the saveState rail slot for Exit so users can always exit in landscape too.
        let exitBtn = PadButtonView(control: .saveState, label: "Exit", accent: profile.accent, symbolName: "xmark")
        buttonViews[.saveState] = exitBtn
        addSubview(exitBtn)
    }

    func applyLayout(_ layout: GameScreenLayout, touchHidden: Bool) {
        currentLayout = layout
        if touchHidden {
            cancelAllTouches()
            isHidden = true
            return
        }
        isHidden = false
        dpad.setLandscape(!layout.portrait)

        var placed = Set<PadControl>()
        for item in layout.controls {
            let control = item.placement.control
            if control == .dpad {
                dpad.frame = item.box.cgRect
                dpad.isHidden = false
                placed.insert(.dpad)
            } else if let button = buttonViews[control] {
                button.frame = item.box.cgRect
                button.applyStyle(item.style)
                button.isHidden = false
                placed.insert(control)
            }
        }
        if !placed.contains(.dpad) { dpad.isHidden = true }
        for (control, button) in buttonViews where !placed.contains(control) {
            button.isHidden = true
        }
    }

    func cancelAllTouches() {
        dpadTouch = nil
        buttonTouches.removeAll()
        dpad.activeMask = 0
        for button in buttonViews.values {
            button.isPressed = false
        }
        controls.clearTouch()
    }

    // MARK: - Multi-touch + slide-across handling

    override func point(inside point: CGPoint, with event: UIEvent?) -> Bool {
        guard !isHidden, alpha > 0.01 else { return false }
        if !dpad.isHidden && dpad.frame.contains(point) {
            return true
        }
        return hitButton(at: point) != nil
    }

    override func touchesBegan(_ touches: Set<UITouch>, with event: UIEvent?) {
        for touch in touches {
            let pt = touch.location(in: self)
            if !dpad.isHidden && dpadTouch == nil && dpad.frame.contains(pt) {
                dpadTouch = touch
                updateDpad(for: touch)
                haptics.impactOccurred()
                continue
            }
            if let hit = hitButton(at: pt) {
                buttonTouches[touch] = hit
                haptics.impactOccurred()
            }
        }
        syncButtonState()
    }

    override func touchesMoved(_ touches: Set<UITouch>, with event: UIEvent?) {
        var changed = false
        for touch in touches {
            if touch === dpadTouch {
                updateDpad(for: touch)
                continue
            }
            let pt = touch.location(in: self)
            let previous = buttonTouches[touch]
            // Allow sliding between gameplay buttons (e.g. rolling thumb across face buttons).
            if let prev = previous, prev.bit == nil {
                // Action buttons (Pause/Exit) do not slide-activate other buttons.
                continue
            }
            let next = hitButton(at: pt)
            if let next, next.bit != nil {
                if previous != next {
                    buttonTouches[touch] = next
                    haptics.impactOccurred()
                    changed = true
                }
            } else if previous != nil {
                buttonTouches.removeValue(forKey: touch)
                changed = true
            }
        }
        if changed {
            syncButtonState()
        }
    }

    override func touchesEnded(_ touches: Set<UITouch>, with event: UIEvent?) {
        var triggerPause = false
        var triggerExit = false
        for touch in touches {
            if touch === dpadTouch {
                dpadTouch = nil
                dpad.activeMask = 0
                controls.set(source: "touch:dpad", mask: 0)
                continue
            }
            if let control = buttonTouches.removeValue(forKey: touch) {
                let pt = touch.location(in: self)
                if let view = buttonViews[control], view.frame.contains(pt) {
                    if control == .menu { triggerPause = true }
                    if control == .saveState { triggerExit = true }
                }
            }
        }
        syncButtonState()
        if triggerPause { onPauseTap() }
        if triggerExit { onExitTap() }
    }

    override func touchesCancelled(_ touches: Set<UITouch>, with event: UIEvent?) {
        for touch in touches {
            if touch === dpadTouch {
                dpadTouch = nil
                dpad.activeMask = 0
                controls.set(source: "touch:dpad", mask: 0)
            } else {
                buttonTouches.removeValue(forKey: touch)
            }
        }
        syncButtonState()
    }

    private func updateDpad(for touch: UITouch) {
        let local = touch.location(in: dpad)
        let mask = dpadMask(
            x: Float(local.x),
            y: Float(local.y),
            width: Float(dpad.bounds.width),
            height: Float(dpad.bounds.height)
        )
        dpad.activeMask = mask
        controls.set(source: "touch:dpad", mask: mask)
    }

    private func hitButton(at point: CGPoint) -> PadControl? {
        for (control, view) in buttonViews where !view.isHidden {
            let local = convert(point, to: view)
            if view.containsTouchPoint(local) {
                return control
            }
        }
        return nil
    }

    private func syncButtonState() {
        let activeControls = Set(buttonTouches.values)
        var mask: UInt32 = 0
        for (control, view) in buttonViews {
            let pressed = activeControls.contains(control)
            view.isPressed = pressed
            if pressed, let bit = control.bit {
                mask |= UInt32(1) << UInt32(bit)
            }
        }
        controls.set(source: "touch:buttons", mask: mask)
    }
}
#endif
