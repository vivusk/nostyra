#if os(iOS)
#if canImport(NostyraFFI)
import NostyraGameLogic
#endif
import UIKit

/// On-screen analog stick with dead-zone vector mapping and tap-to-click L3/R3,
/// matching Android `AnalogStickView.kt`.
final class AnalogStickView: UIView {
    private let label: String
    private let labelColor: UInt32
    private let onMove: (Int32, Int32) -> Void
    /// Nil: this stick is no button.
    private let onClick: ((Bool) -> Void)?

    private var activeTouch: UITouch?
    private var downPoint: CGPoint = .zero
    private var downTime: TimeInterval = 0
    private var dragged = false
    private var stickX: Int32 = 0
    private var stickY: Int32 = 0
    private var wide = false
    private var clickReleaseWorkItem: DispatchWorkItem?

    private let touchSlop: CGFloat = 10
    private let tapTimeout: TimeInterval = 0.25

    /// Below 1 on the picture, and in the editor for a stick that the player has hidden.
    var placeAlpha: CGFloat = 1 {
        didSet { alpha = isAnalogEnabled ? placeAlpha : min(placeAlpha, 0.35) }
    }

    var isAnalogEnabled: Bool = false {
        didSet {
            alpha = isAnalogEnabled ? placeAlpha : 0.35
            isUserInteractionEnabled = isAnalogEnabled
            if !isAnalogEnabled {
                reset()
            }
        }
    }

    init(
        label: String,
        spokenLabel: String,
        labelColor: UInt32,
        onMove: @escaping (Int32, Int32) -> Void,
        onClick: ((Bool) -> Void)? = nil
    ) {
        self.label = label
        self.labelColor = labelColor
        self.onMove = onMove
        self.onClick = onClick
        super.init(frame: .zero)
        isOpaque = false
        backgroundColor = .clear
        accessibilityLabel = spokenLabel
        isAccessibilityElement = true
        alpha = 0.35
        isUserInteractionEnabled = false
    }

    required init?(coder: NSCoder) {
        fatalError("init(coder:) has not been implemented")
    }

    func showLandscape(_ wide: Bool) {
        if self.wide != wide {
            self.wide = wide
            setNeedsDisplay()
        }
    }

    func reset() {
        activeTouch = nil
        dragged = false
        update(x: 0, y: 0)
        clickReleaseWorkItem?.cancel()
        clickReleaseWorkItem = nil
        onClick?(false)
    }

    override func willMove(toWindow newWindow: UIWindow?) {
        if newWindow == nil {
            reset()
        }
        super.willMove(toWindow: newWindow)
    }

    override func draw(_ rect: CGRect) {
        guard let ctx = UIGraphicsGetCurrentContext(), bounds.width > 2, bounds.height > 2 else { return }
        let unit = bounds.width / (wide ? 84.0 : 104.0)
        let base = min(bounds.width, bounds.height) * 0.5
        let knob = (wide ? 25.0 : 31.0) * unit
        let cx = bounds.midX
        let cy = bounds.midY

        drawCircle(ctx, x: cx, y: cy, radius: base, color: 0x0fffffff)
        drawCircle(ctx, x: cx, y: cy, radius: base - unit, color: 0xff14161f)

        let travel = (base - knob - unit) / CGFloat(stickMax)
        let knobX = cx + CGFloat(stickX) * travel
        let knobY = cy + CGFloat(stickY) * travel

        drawCircle(ctx, x: knobX, y: knobY, radius: knob, color: 0x1affffff)
        drawCircle(ctx, x: knobX, y: knobY, radius: knob - unit, color: 0xff2d3043)
        drawCircle(ctx, x: knobX, y: knobY, radius: knob - (wide ? 6.0 : 7.0) * unit, color: 0xff262938)

        let font = UIFont.systemFont(ofSize: max(8, (wide ? 10.0 : 11.0) * unit), weight: .bold)
        let attr = NSAttributedString(string: label, attributes: [
            .font: font,
            .foregroundColor: PadStyle.color(labelColor),
        ])
        let size = attr.size()
        attr.draw(at: CGPoint(x: knobX - size.width * 0.5, y: knobY - size.height * 0.5))
    }

    private func drawCircle(_ ctx: CGContext, x: CGFloat, y: CGFloat, radius: CGFloat, color: UInt32) {
        guard radius > 0 else { return }
        ctx.setFillColor(PadStyle.color(color).cgColor)
        ctx.fillEllipse(in: CGRect(x: x - radius, y: y - radius, width: radius * 2, height: radius * 2))
    }

    override func point(inside point: CGPoint, with event: UIEvent?) -> Bool {
        guard isAnalogEnabled, !isHidden, bounds.contains(point) else { return false }
        let dx = point.x - bounds.midX
        let dy = point.y - bounds.midY
        let r = min(bounds.width, bounds.height) * 0.5
        return hypot(dx, dy) <= r
    }

    override func touchesBegan(_ touches: Set<UITouch>, with event: UIEvent?) {
        guard isAnalogEnabled, activeTouch == nil, let touch = touches.first else { return }
        let pt = touch.location(in: self)
        let r = min(bounds.width, bounds.height) * 0.5
        if hypot(pt.x - bounds.midX, pt.y - bounds.midY) > r { return }
        activeTouch = touch
        downPoint = pt
        downTime = touch.timestamp
        // Without a click there is no tap to wait for.
        dragged = onClick == nil
        if dragged { follow(pt) }
    }

    override func touchesMoved(_ touches: Set<UITouch>, with event: UIEvent?) {
        guard let activeTouch, touches.contains(activeTouch) else { return }
        let pt = activeTouch.location(in: self)
        if hypot(pt.x - downPoint.x, pt.y - downPoint.y) > touchSlop {
            dragged = true
        }
        if dragged { follow(pt) }
    }

    override func touchesEnded(_ touches: Set<UITouch>, with event: UIEvent?) {
        guard let activeTouch, touches.contains(activeTouch) else { return }
        let pt = activeTouch.location(in: self)
        if hypot(pt.x - downPoint.x, pt.y - downPoint.y) > touchSlop {
            dragged = true
        }
        let elapsed = activeTouch.timestamp - downTime
        let wasTap = !dragged && elapsed <= tapTimeout
        self.activeTouch = nil
        update(x: 0, y: 0)
        if wasTap && onClick != nil {
            pulseClick()
        }
    }

    override func touchesCancelled(_ touches: Set<UITouch>, with event: UIEvent?) {
        guard let activeTouch, touches.contains(activeTouch) else { return }
        reset()
    }

    private func pulseClick() {
        clickReleaseWorkItem?.cancel()
        onClick?(true)
        let item = DispatchWorkItem { [weak self] in
            self?.onClick?(false)
        }
        clickReleaseWorkItem = item
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.1, execute: item)
    }

    private func follow(_ pt: CGPoint) {
        let r = Float(min(bounds.width, bounds.height) * 0.5)
        let vec = stickVector(dx: Float(pt.x - bounds.midX), dy: Float(pt.y - bounds.midY), radius: r)
        update(x: vec.x, y: vec.y)
    }

    private func update(x: Int32, y: Int32) {
        if stickX != x || stickY != y {
            stickX = x
            stickY = y
            setNeedsDisplay()
        }
        onMove(x, y)
    }
}
#endif
