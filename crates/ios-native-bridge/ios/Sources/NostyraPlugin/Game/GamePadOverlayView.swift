#if os(iOS)
#if canImport(NostyraFFI)
import NostyraGameLogic
#endif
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
    private let onNextViewTap: () -> Void
    private let onRewindHold: (Bool) -> Void

    private let dpad: DpadView
    private var stickL: AnalogStickView?
    private var stickR: AnalogStickView?
    private var buttonViews: [PadControl: PadButtonView] = [:]
    private let haptics = UIImpactFeedbackGenerator(style: .light)

    // Active touch tracking: each UITouch maps to either the D-pad or a button control.
    private var dpadTouch: UITouch?
    private var buttonTouches = PadTouches<UITouch>()
    private var fastForwardTouch: UITouch?
    private var fastForwardDownTime: TimeInterval = 0
    private var rewindTouch: UITouch?

    private var currentLayout: GameScreenLayout?
    private var padHidden = false

    init(
        profile: PadProfile,
        controls: GameControlState,
        onMenuTap: @escaping () -> Void,
        onQuickSaveTap: @escaping () -> Void,
        onQuickLoadTap: @escaping () -> Void,
        onFastForwardPress: @escaping () -> Void,
        onFastForwardRelease: @escaping (Int64) -> Void,
        onFastForwardCancel: @escaping () -> Void,
        onNextViewTap: @escaping () -> Void,
        onRewindHold: @escaping (Bool) -> Void = { _ in }
    ) {
        self.profile = profile
        self.controls = controls
        self.onMenuTap = onMenuTap
        self.onQuickSaveTap = onQuickSaveTap
        self.onQuickLoadTap = onQuickLoadTap
        self.onFastForwardPress = onFastForwardPress
        self.onFastForwardRelease = onFastForwardRelease
        self.onFastForwardCancel = onFastForwardCancel
        self.onNextViewTap = onNextViewTap
        self.onRewindHold = onRewindHold
        self.dpad = DpadView(split: profile.kind.looksLikePlayStation)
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
        for control in profile.controls {
            switch control {
            case .dpad:
                continue
            case .stickL:
                stickL = addStick(control, click: .l3)
            case .stickR:
                stickR = addStick(control, click: .r3)
            default:
                let view = PadButtonView(
                    control: control,
                    label: control.label(for: profile.kind),
                    spokenLabel: control.spokenLabel(for: profile.kind),
                    accent: profile.accent,
                    symbolName: control.symbolName
                )
                buttonViews[control] = view
                addSubview(view)
            }
        }
    }

    private func addStick(_ control: PadControl, click: PadButtonBit) -> AnalogStickView {
        let kind = profile.kind
        let onClick: (Bool) -> Void = { [weak self] pressed in
            self?.controls.setBit(source: "touch:\(click)", bit: click.rawValue, pressed: pressed)
        }
        let stick = AnalogStickView(
            label: control.label(for: kind),
            spokenLabel: control.spokenLabel(for: kind),
            labelColor: control.color(for: kind),
            onMove: { [weak self] x, y in
                self?.controls.setTouchStick(right: control == .stickR, x: x, y: y)
            },
            onClick: kind.sticksClick ? onClick : nil
        )
        stick.isAnalogEnabled = kind.sticksAlwaysOn
        addSubview(stick)
        return stick
    }

    func showAnalog(_ enabled: Bool) {
        stickL?.isAnalogEnabled = enabled
        stickR?.isAnalogEnabled = enabled
    }

    func showFastForward(_ active: Bool) {
        buttonViews[.fastForward]?.isActive = active
    }

    func showRewind(held: Bool) {
        buttonViews[.rewind]?.isActive = held
    }

    /// `touchHidden`: only the buttons of the toolbar are left.
    func applyLayout(_ layout: GameScreenLayout, touchHidden: Bool) {
        currentLayout = layout
        if touchHidden != padHidden { cancelAllTouches() }
        padHidden = touchHidden
        dpad.setLandscape(!layout.below)
        stickL?.showLandscape(!layout.below)
        stickR?.showLandscape(!layout.below)

        var placed = Set<PadControl>()
        let items = touchHidden ? layout.toolbarControls : layout.allControls
        for item in items {
            let control = item.placement.control
            if control == .dpad {
                dpad.frame = item.box.cgRect
                dpad.isHidden = false
                dpad.alpha = CGFloat(item.alpha)
                placed.insert(.dpad)
            } else if control == .stickL, let stick = stickL {
                stick.frame = item.box.cgRect
                stick.placeAlpha = CGFloat(item.alpha)
                stick.isHidden = false
                placed.insert(.stickL)
            } else if control == .stickR, let stick = stickR {
                stick.frame = item.box.cgRect
                stick.placeAlpha = CGFloat(item.alpha)
                stick.isHidden = false
                placed.insert(.stickR)
            } else if let button = buttonViews[control] {
                button.frame = item.box.cgRect
                button.applyStyle(item.style, toolbar: item.inToolbar)
                button.isHidden = false
                button.alpha = CGFloat(item.alpha)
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
        if rewindTouch != nil {
            rewindTouch = nil
            onRewindHold(false)
        }
        buttonTouches.cancelAll()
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
            let hit = hitButton(at: pt)
            buttonTouches.began(touch, on: hit)
            if hit != nil {
                haptics.impactOccurred()
                if hit == .fastForward && fastForwardTouch == nil {
                    fastForwardTouch = touch
                    fastForwardDownTime = touch.timestamp
                    onFastForwardPress()
                }
                if hit == .rewind && rewindTouch == nil {
                    rewindTouch = touch
                    onRewindHold(true)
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
            // Allow sliding between gameplay buttons (e.g. rolling thumb across face buttons).
            if buttonTouches.moved(touch, to: hitButton(at: touch.location(in: self))) {
                if buttonTouches.control(of: touch) != nil { haptics.impactOccurred() }
                changed = true
            }
        }
        if changed {
            syncButtonState()
        }
    }

    override func touchesEnded(_ touches: Set<UITouch>, with event: UIEvent?) {
        var tapped: [PadControl] = []
        for touch in touches {
            letGoOfRewind(touch)
            if touch === dpadTouch {
                dpadTouch = nil
                dpad.activeMask = 0
                controls.set(source: "touch:dpad", mask: 0)
                continue
            }
            if touch === fastForwardTouch {
                let heldMs = Int64(((touch.timestamp - fastForwardDownTime) * 1000.0).rounded())
                fastForwardTouch = nil
                _ = buttonTouches.ended(touch)
                onFastForwardRelease(max(0, heldMs))
                continue
            }
            if let control = buttonTouches.ended(touch) {
                let pt = touch.location(in: self)
                if let view = buttonViews[control], view.frame.contains(pt) {
                    tapped.append(control)
                }
            }
        }
        syncButtonState()
        for control in tapped {
            switch control {
            case .menu: onMenuTap()
            case .saveState: onQuickSaveTap()
            case .loadState: onQuickLoadTap()
            case .screenSize: onNextViewTap()
            default: break
            }
        }
    }

    private func letGoOfRewind(_ touch: UITouch) {
        guard touch === rewindTouch else { return }
        rewindTouch = nil
        onRewindHold(false)
    }

    override func touchesCancelled(_ touches: Set<UITouch>, with event: UIEvent?) {
        for touch in touches {
            letGoOfRewind(touch)
            if touch === dpadTouch {
                dpadTouch = nil
                dpad.activeMask = 0
                controls.set(source: "touch:dpad", mask: 0)
            } else if touch === fastForwardTouch {
                fastForwardTouch = nil
                _ = buttonTouches.ended(touch)
                onFastForwardCancel()
            } else {
                _ = buttonTouches.ended(touch)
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
        let held = buttonTouches.controls
        for (control, view) in buttonViews {
            view.isPressed = held.contains(control)
        }
        controls.set(source: "touch:buttons", mask: buttonTouches.buttons)
    }
}
#endif
