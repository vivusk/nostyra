#if os(iOS)
#if canImport(NostyraFFI)
import NostyraGameLogic
#endif
import UIKit

/// Visual button for on-screen touch controls (face buttons, shoulders, Start/Select, action buttons).
/// Touch tracking is coordinated by `GamePadOverlayView` so thumbs can slide seamlessly across buttons.
final class PadButtonView: UIView {
    let control: PadControl
    let accent: UInt32

    private var labelText: String
    private var symbolName: String?
    private var shape: PadShape = .rect
    private var unit: CGFloat = 1
    private var hitPad: CGFloat = 0
    private var fontSize: CGFloat = 16
    private var labelColor: UInt32 = PadStyle.text
    private var radius: CGFloat = 16
    private var isToolbarStyle = false

    var isPressed = false {
        didSet {
            if oldValue != isPressed { setNeedsDisplay() }
        }
    }

    var isActive = false {
        didSet {
            if oldValue != isActive { setNeedsDisplay() }
        }
    }

    init(control: PadControl, label: String, spokenLabel: String, accent: UInt32, symbolName: String? = nil) {
        self.control = control
        self.labelText = label
        self.accent = accent
        self.symbolName = symbolName
        super.init(frame: .zero)
        isOpaque = false
        backgroundColor = .clear
        isUserInteractionEnabled = false
        accessibilityLabel = spokenLabel
        isAccessibilityElement = true
        accessibilityTraits = .button
    }

    required init?(coder: NSCoder) {
        fatalError("init(coder:) has not been implemented")
    }

    func applyStyle(_ spec: ControlStyleSpec, toolbar: Bool = false) {
        shape = spec.shape
        unit = CGFloat(spec.unit)
        hitPad = CGFloat(spec.hitPad)
        fontSize = CGFloat(spec.fontSize)
        labelColor = spec.labelColor
        radius = CGFloat(spec.radius)
        isToolbarStyle = toolbar
        setNeedsDisplay()
    }

    func updateLabel(_ text: String, symbolName: String? = nil) {
        self.labelText = text
        if let symbolName { self.symbolName = symbolName }
        accessibilityLabel = text
        setNeedsDisplay()
    }

    /// Returns whether a point in this view's coordinate space hits the button (circular check for `.round`).
    func containsTouchPoint(_ point: CGPoint) -> Bool {
        guard bounds.contains(point) else { return false }
        if shape == .round {
            let dx = point.x - bounds.midX
            let dy = point.y - bounds.midY
            let r = min(bounds.width, bounds.height) * 0.5
            return dx * dx + dy * dy <= r * r
        }
        return true
    }

    override func draw(_ rect: CGRect) {
        guard let ctx = UIGraphicsGetCurrentContext() else { return }
        let inset = unit * 0.5
        let visual = CGRect(
            x: inset,
            y: hitPad + inset,
            width: bounds.width - inset * 2,
            height: bounds.height - (hitPad + inset) * 2
        )
        guard visual.width > 1, visual.height > 1 else { return }

        let rounding: CGFloat
        switch shape {
        case .round, .pill:
            rounding = min(visual.width, visual.height) * 0.5
        default:
            rounding = radius * unit
        }

        if !isToolbarStyle || isPressed {
            let path = PadStyle.outlinePath(in: visual, shape: shape, radius: rounding)
            let fill = isPressed ? PadStyle.pressed : (control == .menu ? PadStyle.chip : PadStyle.control)
            let border = isActive ? accent : PadStyle.border
            PadStyle.drawSurface(in: ctx, path: path, bounds: visual, unit: unit, fill: fill, border: border)
        }

        if let symbolName,
           let image = UIImage(
               systemName: symbolName,
               withConfiguration: UIImage.SymbolConfiguration(pointSize: max(12, 16 * unit), weight: .semibold)
           ) {
            let tint = PadStyle.color(isActive ? accent : control.isCButton ? labelColor : PadStyle.icon)
            let tinted = image.withTintColor(tint, renderingMode: .alwaysOriginal)
            let size = tinted.size
            let drawRect = CGRect(
                x: visual.midX - size.width * 0.5,
                y: visual.midY - size.height * 0.5,
                width: size.width,
                height: size.height
            )
            tinted.draw(in: drawRect)
        } else {
            let displayText = fontSize <= 11.5 ? labelText.uppercased() : labelText
            let font = UIFont.systemFont(ofSize: max(9, fontSize * unit), weight: .bold)
            var attributes: [NSAttributedString.Key: Any] = [
                .font: font,
                .foregroundColor: PadStyle.color(labelColor),
            ]
            if fontSize <= 11.5 {
                attributes[.kern] = 0.14 * font.pointSize
            }
            let attributed = NSAttributedString(string: displayText, attributes: attributes)
            let textSize = attributed.size()
            let drawPoint = CGPoint(
                x: visual.midX - textSize.width * 0.5,
                y: visual.midY - textSize.height * 0.5
            )
            attributed.draw(at: drawPoint)
        }
    }
}

/// Visual 4-way/8-way D-pad view matching Android `DpadView`.
final class DpadView: UIView {
    private let split: Bool
    private var landscape = false

    var activeMask: UInt32 = 0 {
        didSet {
            if oldValue != activeMask { setNeedsDisplay() }
        }
    }

    init(split: Bool) {
        self.split = split
        super.init(frame: .zero)
        isOpaque = false
        backgroundColor = .clear
        isUserInteractionEnabled = false
        accessibilityLabel = "D-pad"
        isAccessibilityElement = true
    }

    required init?(coder: NSCoder) {
        fatalError("init(coder:) has not been implemented")
    }

    func setLandscape(_ wide: Bool) {
        if landscape != wide {
            landscape = wide
            setNeedsDisplay()
        }
    }

    override func draw(_ rect: CGRect) {
        guard let ctx = UIGraphicsGetCurrentContext(), bounds.width > 2, bounds.height > 2 else { return }
        let w = bounds.width
        let h = bounds.height
        let unit = w / 156.0

        if split {
            drawSplitDpad(ctx: ctx, w: w, h: h, unit: unit)
        } else {
            drawCrossDpad(ctx: ctx, w: w, h: h, unit: unit)
        }
    }

    private func drawCrossDpad(ctx: CGContext, w: CGFloat, h: CGFloat, unit: CGFloat) {
        let radius = w / 13.0
        let inset = w / 312.0
        let vRect = CGRect(x: w / 3.0, y: inset, width: w / 3.0, height: h - inset * 2)
        let hRect = CGRect(x: inset, y: h / 3.0, width: w - inset * 2, height: h / 3.0)
        let vPath = UIBezierPath(roundedRect: vRect, cornerRadius: radius)
        let hPath = UIBezierPath(roundedRect: hRect, cornerRadius: radius)

        // Draw cross arms.
        PadStyle.drawSurface(in: ctx, path: vPath, bounds: vRect, unit: unit, fill: PadStyle.control)
        PadStyle.drawSurface(in: ctx, path: hPath, bounds: hRect, unit: unit, fill: PadStyle.control)

        // Fill center seam cleanly.
        ctx.setFillColor(PadStyle.color(PadStyle.control).cgColor)
        ctx.fill(CGRect(x: w / 3.0, y: h / 3.0, width: w / 3.0, height: h / 3.0))

        // Highlight pressed arms.
        ctx.setFillColor(PadStyle.color(PadStyle.pressed).cgColor)
        if activeMask & PadButtonBit.up.mask != 0 {
            ctx.fill(CGRect(x: w / 3.0, y: inset, width: w / 3.0, height: h / 3.0))
        }
        if activeMask & PadButtonBit.down.mask != 0 {
            ctx.fill(CGRect(x: w / 3.0, y: h * 2.0 / 3.0, width: w / 3.0, height: h / 3.0 - inset))
        }
        if activeMask & PadButtonBit.left.mask != 0 {
            ctx.fill(CGRect(x: inset, y: h / 3.0, width: w / 3.0, height: h / 3.0))
        }
        if activeMask & PadButtonBit.right.mask != 0 {
            ctx.fill(CGRect(x: w * 2.0 / 3.0, y: h / 3.0, width: w / 3.0 - inset, height: h / 3.0))
        }

        // Center dimple.
        let centerR = w * 0.07
        ctx.setFillColor(PadStyle.color(0xff161822).cgColor)
        ctx.fillEllipse(in: CGRect(x: w * 0.5 - centerR, y: h * 0.5 - centerR, width: centerR * 2, height: centerR * 2))

        drawArrow(ctx: ctx, center: CGPoint(x: w * 0.5, y: h / 6.0), rotation: 0, bit: .up)
        drawArrow(ctx: ctx, center: CGPoint(x: w * 0.5, y: h * 5.0 / 6.0), rotation: .pi, bit: .down)
        drawArrow(ctx: ctx, center: CGPoint(x: w / 6.0, y: h * 0.5), rotation: -.pi / 2, bit: .left)
        drawArrow(ctx: ctx, center: CGPoint(x: w * 5.0 / 6.0, y: h * 0.5), rotation: .pi / 2, bit: .right)
    }

    private func drawSplitDpad(ctx: CGContext, w: CGFloat, h: CGFloat, unit: CGFloat) {
        let half = w * (landscape ? 20.0 / 124.0 : 26.0 / 156.0)
        let length = h * (landscape ? 48.0 / 124.0 : 60.0 / 156.0)
        let radius = w * (landscape ? 9.0 / 124.0 : 10.0 / 156.0)
        let left = w * 0.5 - half
        let right = w * 0.5 + half
        let inset = w / 312.0

        let armPath = UIBezierPath()
        armPath.move(to: CGPoint(x: left, y: radius + inset))
        armPath.addQuadCurve(to: CGPoint(x: left + radius, y: inset), controlPoint: CGPoint(x: left, y: inset))
        armPath.addLine(to: CGPoint(x: right - radius, y: inset))
        armPath.addQuadCurve(to: CGPoint(x: right, y: radius + inset), controlPoint: CGPoint(x: right, y: inset))
        armPath.addLine(to: CGPoint(x: right, y: length * 0.7))
        armPath.addLine(to: CGPoint(x: w * 0.5, y: length))
        armPath.addLine(to: CGPoint(x: left, y: length * 0.7))
        armPath.close()

        let arms: [(CGFloat, PadButtonBit)] = [
            (0, .up),
            (.pi, .down),
            (-.pi / 2, .left),
            (.pi / 2, .right),
        ]
        for (angle, bit) in arms {
            ctx.saveGState()
            ctx.translateBy(x: w * 0.5, y: h * 0.5)
            ctx.rotate(by: angle)
            ctx.translateBy(x: -w * 0.5, y: -h * 0.5)
            let fill = (activeMask & bit.mask != 0) ? PadStyle.pressed : PadStyle.control
            PadStyle.drawSurface(in: ctx, path: armPath, bounds: armPath.bounds, unit: unit, fill: fill)
            drawArrow(ctx: ctx, center: CGPoint(x: w * 0.5, y: armPath.bounds.height * 0.39), rotation: 0, bit: bit)
            ctx.restoreGState()
        }
    }

    private func drawArrow(ctx: CGContext, center: CGPoint, rotation: CGFloat, bit: PadButtonBit) {
        let size = bounds.width / 26.0
        ctx.saveGState()
        ctx.translateBy(x: center.x, y: center.y)
        ctx.rotate(by: rotation)
        let arrow = UIBezierPath()
        arrow.move(to: CGPoint(x: -size, y: size * 2.0 / 3.0))
        arrow.addLine(to: CGPoint(x: 0, y: -size * 2.0 / 3.0))
        arrow.addLine(to: CGPoint(x: size, y: size * 2.0 / 3.0))
        arrow.close()
        let tint = (activeMask & bit.mask != 0) ? PadStyle.text : PadStyle.arrow
        ctx.setFillColor(PadStyle.color(tint).cgColor)
        ctx.addPath(arrow.cgPath)
        ctx.fillPath()
        ctx.restoreGState()
    }
}
#endif
