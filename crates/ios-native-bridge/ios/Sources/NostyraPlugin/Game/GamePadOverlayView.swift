#if os(iOS)
import NostyraGameLogic
import UIKit

/// Multi-touch overlay managing the D-pad, face buttons, shoulders, Select/Start,
/// PlayStation dual analog sticks, fast-forward button, and landscape rail actions (Menu / Save / Load).
/// Supports sliding a thumb across gameplay buttons and triggers light haptic feedback on press transitions.
final class GamePadOverlayView: UIView {
    private let profile: PadProfile
    private let controls: GameControlState
    private let onMenuTap: () -> Void
    private let onQuickSaveTap: () -> Void
    private let onQuickLoadTap: () -> Void
    private let onFastForwardPress: () -> Void
    private let onFastForwardRelease: (Int64) -> Void
    private let onFastForwardCancel: () -> Void

    private let dpad: DpadView
    private var stickL: AnalogStickView?
    private var stickR: AnalogStickView?
    private var buttonViews: [PadControl: PadButtonView] = [:]
    private let haptics = UIImpactFeedbackGenerator(style: .light)

    // Active touch tracking: each UITouch maps to either the D-pad or a button control.
    private var dpadTouch: UITouch?
    private var buttonTouches: [UITouch: PadControl] = [:]
    private var fastForwardTouch: UITouch?
    private var fastForwardDownTime: TimeInterval = 0

    private var currentLayout: GameScreenLayout?

    init(
        profile: PadProfile,
        controls: GameControlState,
        onMenuTap: @escaping () -> Void,
        onQuickSaveTap: @escaping () -> Void,
        onQuickLoadTap: @escaping () -> Void,
        onFastForwardPress: @escaping () -> Void,
        onFastForwardRelease: @escaping (Int64) -> Void,
        onFastForwardCancel: @escaping () -> Void
    ) {
        self.profile = profile
        self.controls = controls
        self.onMenuTap = onMenuTap
        self.onQuickSaveTap = onQuickSaveTap
        self.onQuickLoadTap = onQuickLoadTap
        self.onFastForwardPress = onFastForwardPress
        self.onFastForwardRelease = onFastForwardRelease
        self.onFastForwardCancel = onFastForwardCancel
        self.dpad = DpadView(split: profile.kind == .ps1)
        super.init(frame: .zero)

        isMultipleTouchEnabled = true
        isOpaque = false
        backgroundColor = .clear
        haptics.prepare()

        addSubview(dpad)
        buildControls()
    }

    required init?(coder: NSCoder) {
        fatalError("init(coder:) has not been implemented")
    }

    private func buildControls() {
        if profile.kind == .ps1 {
            let left = AnalogStickView(
                label: "L3",
                onMove: { [weak self] x, y in self?.controls.setTouchStick(right: false, x: x, y: y) },
                onClick: { [weak self] pressed in
                    self?.controls.setBit(source: "touch:l3", bit: PadButtonBit.l3.rawValue, pressed: pressed)
                }
            )
            let right = AnalogStickView(
                label: "R3",
                onMove: { [weak self] x, y in self?.controls.setTouchStick(right: true, x: x, y: y) },
                onClick: { [weak self] pressed in
                    self?.controls.setBit(source: "touch:r3", bit: PadButtonBit.r3.rawValue, pressed: pressed)
                }
            )
            stickL = left
            stickR = right
            addSubview(left)
            addSubview(right)
        }

        for control in PadControl.allCases {
            switch control {
            case .dpad, .stickL, .stickR:
                continue
            case .l2, .r2 where profile.kind != .ps1:
                continue
            case .menu:
                let view = PadButtonView(control: .menu, label: "Menu", accent: profile.accent, symbolName: "line.3.horizontal")
                buttonViews[.menu] = view
                addSubview(view)
            case .saveState:
                let view = PadButtonView(control: .saveState, label: "Quick save", accent: profile.accent, symbolName: "square.and.arrow.down")
                buttonViews[.saveState] = view
                addSubview(view)
            case .loadState:
                let view = PadButtonView(control: .loadState, label: "Quick load", accent: profile.accent, symbolName: "square.and.arrow.up")
                buttonViews[.loadState] = view
                addSubview(view)
            case .fastForward:
                let view = PadButtonView(control: .fastForward, label: "Fast-forward", accent: profile.accent, symbolName: "forward.fill")
                buttonViews[.fastForward] = view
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
    }

    func showAnalog(_ enabled: Bool) {
        stickL?.isAnalogEnabled = enabled
        stickR?.isAnalogEnabled = enabled
    }

    func showFastForward(_ active: Bool) {
        buttonViews[.fastForward]?.isActive = active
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
        stickL?.showLandscape(!layout.portrait)
        stickR?.showLandscape(!layout.portrait)

        var placed = Set<PadControl>()
        for item in layout.controls {
            let control = item.placement.control
            if control == .dpad {
                dpad.frame = item.box.cgRect
                dpad.isHidden = false
                placed.insert(.dpad)
            } else if control == .stickL, let stick = stickL {
                stick.frame = item.box.cgRect
                stick.isHidden = false
                placed.insert(.stickL)
            } else if control == .stickR, let stick = stickR {
                stick.frame = item.box.cgRect
                stick.isHidden = false
                placed.insert(.stickR)
            } else if let button = buttonViews[control] {
                button.frame = item.box.cgRect
                button.applyStyle(item.style)
                button.isHidden = false
                placed.insert(control)
            }
        }
        if !placed.contains(.dpad) { dpad.isHidden = true }
        if !placed.contains(.stickL) { stickL?.isHidden = true }
        if !placed.contains(.stickR) { stickR?.isHidden = true }
        for (control, button) in buttonViews where !placed.contains(control) {
            button.isHidden = true
        }
    }

    func cancelAllTouches() {
        dpadTouch = nil
        if fastForwardTouch != nil {
            fastForwardTouch = nil
            onFastForwardCancel()
        }
        buttonTouches.removeAll()
        dpad.activeMask = 0
        stickL?.reset()
        stickR?.reset()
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
        if let stick = stickL, !stick.isHidden, stick.isAnalogEnabled,
           stick.point(inside: convert(point, to: stick), with: event) {
            return true
        }
        if let stick = stickR, !stick.isHidden, stick.isAnalogEnabled,
           stick.point(inside: convert(point, to: stick), with: event) {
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
                if hit == .fastForward && fastForwardTouch == nil {
                    fastForwardTouch = touch
                    fastForwardDownTime = touch.timestamp
                    onFastForwardPress()
                }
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
            if touch === fastForwardTouch {
                continue
            }
            let pt = touch.location(in: self)
            let previous = buttonTouches[touch]
            // Allow sliding between gameplay buttons (e.g. rolling thumb across face buttons).
            if let prev = previous, prev.bit == nil {
                // Action buttons (Menu / Save / Load / Fast-forward) do not slide-activate other buttons.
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
        var triggerMenu = false
        var triggerSave = false
        var triggerLoad = false
        for touch in touches {
            if touch === dpadTouch {
                dpadTouch = nil
                dpad.activeMask = 0
                controls.set(source: "touch:dpad", mask: 0)
                continue
            }
            if touch === fastForwardTouch {
                let heldMs = Int64(((touch.timestamp - fastForwardDownTime) * 1000.0).rounded())
                fastForwardTouch = nil
                buttonTouches.removeValue(forKey: touch)
                onFastForwardRelease(max(0, heldMs))
                continue
            }
            if let control = buttonTouches.removeValue(forKey: touch) {
                let pt = touch.location(in: self)
                if let view = buttonViews[control], view.frame.contains(pt) {
                    if control == .menu { triggerMenu = true }
                    if control == .saveState { triggerSave = true }
                    if control == .loadState { triggerLoad = true }
                }
            }
        }
        syncButtonState()
        if triggerMenu { onMenuTap() }
        if triggerSave { onQuickSaveTap() }
        if triggerLoad { onQuickLoadTap() }
    }

    override func touchesCancelled(_ touches: Set<UITouch>, with event: UIEvent?) {
        for touch in touches {
            if touch === dpadTouch {
                dpadTouch = nil
                dpad.activeMask = 0
                controls.set(source: "touch:dpad", mask: 0)
            } else if touch === fastForwardTouch {
                fastForwardTouch = nil
                buttonTouches.removeValue(forKey: touch)
                onFastForwardCancel()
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
