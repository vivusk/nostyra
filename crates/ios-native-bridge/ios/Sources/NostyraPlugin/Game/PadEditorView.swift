#if os(iOS)
#if canImport(NostyraFFI)
import NostyraGameLogic
#endif
import UIKit

/// Lies over the game screen while nothing plays. A finger moves the button or the picture that it
/// touches, and a card says what else can be done with it. Matches Android `PadEditor.kt`.
final class PadEditorView: UIView {
    private enum Selection: Equatable {
        case picture
        case control(PadControl)
    }

    private static let slop: CGFloat = 8
    private static let scaleStep: Float = 0.05
    private static let accent = PadStyle.color(0xff8c7dff)

    private let kind: PadKind
    /// Shape of the game's picture, width by height.
    private let pictureAspect: () -> Float
    /// The second value: the finger has let go, or a button of the card was tapped.
    private let onChange: (PadEdits, Bool) -> Void
    private let onDone: () -> Void

    private var layout: GameScreenLayout?
    /// What lies on the screen and cannot be moved.
    private var fixed: [Box] = []
    /// While a finger drags: with what the control or the picture is in line.
    private var guides: [SnapGuide] = []
    private(set) var edits = PadEdits()
    private var selected: Selection?
    /// What Reset has put away, until the next change.
    private var beforeReset: PadEdits?
    /// Where the player has dragged the card; nil: over the picture.
    private var cardAt: CGPoint?

    private let card = UIStackView()
    private var finger: UITouch?
    private var downAt = CGPoint.zero
    private var start = Box.zero
    private var dragging = false
    /// Selected before the finger came down.
    private var selectedBefore: Selection?

    init(
        kind: PadKind,
        pictureAspect: @escaping () -> Float,
        onChange: @escaping (PadEdits, Bool) -> Void,
        onDone: @escaping () -> Void
    ) {
        self.kind = kind
        self.pictureAspect = pictureAspect
        self.onChange = onChange
        self.onDone = onDone
        super.init(frame: .zero)
        isOpaque = false
        backgroundColor = .clear
        contentMode = .redraw
        accessibilityViewIsModal = true

        card.axis = .vertical
        card.isLayoutMarginsRelativeArrangement = true
        card.layoutMargins = UIEdgeInsets(top: 6, left: 14, bottom: 8, right: 8)
        card.backgroundColor = PadStyle.color(0xff14161f)
        card.layer.cornerRadius = 21
        card.layer.borderWidth = 1
        card.layer.borderColor = PadStyle.color(PadStyle.border).cgColor
        // It may lie over a button.
        card.addGestureRecognizer(UIPanGestureRecognizer(target: self, action: #selector(dragCard)))
        addSubview(card)
        showCard()
    }

    required init?(coder: NSCoder) {
        fatalError("init(coder:) has not been implemented")
    }

    /// The game screen as it is arranged now, with these changes.
    func show(_ layout: GameScreenLayout, edits: PadEdits, fixed: [Box] = []) {
        if let old = self.layout, old.editsKey != layout.editsKey {
            // Turned or resized, the device has other changes to show.
            selected = nil
            beforeReset = nil
            cardAt = nil
            finger = nil
            guides = []
        }
        self.layout = layout
        self.fixed = fixed
        self.edits = edits
        if !dragging || finger == nil { showCard() }
        placeCard()
        setNeedsDisplay()
    }

    private func change(undo: PadEdits? = nil, _ edit: (inout PadEdits) -> Void) {
        var next = edits
        edit(&next)
        beforeReset = undo
        edits = next
        onChange(next, true)
    }

    // MARK: - Card

    private func showCard() {
        card.arrangedSubviews.forEach { $0.removeFromSuperview() }
        let title: String
        switch selected {
        case nil: title = "Edit controls"
        case .picture: title = "Picture"
        case .control(let control): title = control.spokenLabel(for: kind)
        }
        var actions: [UIView] = []
        if let undo = beforeReset {
            actions.append(button("Undo") { [weak self] in self?.change { $0 = undo } })
        } else if edits != PadEdits() {
            actions.append(button("Reset", color: PadStyle.color(PadStyle.softText)) { [weak self] in
                guard let self else { return }
                self.selected = nil
                self.change(undo: self.edits) { $0 = PadEdits() }
            })
        }
        actions.append(button("Done") { [weak self] in self?.onDone() })
        card.addArrangedSubview(row([label(title, size: 15, weight: .bold, color: PadStyle.text)] + actions))

        switch selected {
        case nil:
            card.addArrangedSubview(hint("Drag a button or the picture to move it. Tap it for more."))
        case .picture:
            let scale = edits.pictureScale
            let percent = label("\(Int((scale * 100).rounded()))%", size: 13, weight: .bold, color: PadStyle.text)
            percent.textAlignment = .center
            percent.widthAnchor.constraint(equalToConstant: 48).isActive = true
            card.addArrangedSubview(row([
                hint("Size"), step("minus", "Smaller picture", scale - Self.scaleStep), percent,
                step("plus", "Larger picture", scale + Self.scaleStep),
            ]))
        case .control(.menu):
            card.addArrangedSubview(hint("Menu can be moved, but not hidden."))
        case .control(let control):
            let hidden = edits.hidden.contains(control)
            let name = control.spokenLabel(for: kind)
            card.addArrangedSubview(row([
                hint(hidden ? "Hidden while you play" : "Shown while you play"),
                button(symbol: hidden ? "eye.slash" : "eye", name: hidden ? "Show \(name)" : "Hide \(name)") { [weak self] in
                    self?.toggle(control)
                },
            ]))
        }
    }

    /// Its place may have been taken while it was hidden.
    private func toggle(_ control: PadControl) {
        change { edits in
            edits.toggle(control)
            guard !edits.hidden.contains(control), let layout, let item = item(control),
                  let free = item.solid.free(beside: others(than: control), in: layout.window, density: 1),
                  free != item.box else { return }
            edits.move(control, by: item.defaultBox.shift(to: free, in: layout.window))
        }
    }

    private func step(_ symbol: String, _ name: String, _ scale: Float) -> UIButton {
        let button = button(symbol: symbol, name: name) { [weak self] in self?.change { $0.pictureScale = scale } }
        let inRange = scale >= PadEdits.pictureScales.lowerBound - 0.001 && scale <= PadEdits.pictureScales.upperBound
        // At the edges of the window it would only seem to grow.
        let grows = layout?.pictureGrows(to: scale, from: edits, aspect: pictureAspect()) == true
        button.isEnabled = inRange && (scale < edits.pictureScale || grows)
        return button
    }

    private func button(_ title: String, color: UIColor = accent, action: @escaping () -> Void) -> UIButton {
        let button = UIButton(type: .system, primaryAction: UIAction(title: title) { _ in action() })
        button.tintColor = color
        button.titleLabel?.font = UIFont.systemFont(ofSize: 15, weight: .semibold)
        return sized(button)
    }

    private func button(symbol: String, name: String, action: @escaping () -> Void) -> UIButton {
        let image = UIImage(
            systemName: symbol, withConfiguration: UIImage.SymbolConfiguration(pointSize: 17, weight: .semibold)
        )
        let button = UIButton(type: .system, primaryAction: UIAction(image: image) { _ in action() })
        button.tintColor = Self.accent
        button.accessibilityLabel = name
        return sized(button)
    }

    private func sized(_ button: UIButton) -> UIButton {
        button.widthAnchor.constraint(greaterThanOrEqualToConstant: 52).isActive = true
        button.heightAnchor.constraint(equalToConstant: 44).isActive = true
        button.setContentHuggingPriority(.required, for: .horizontal)
        button.setContentCompressionResistancePriority(.required, for: .horizontal)
        return button
    }

    private func label(_ text: String, size: CGFloat, weight: UIFont.Weight, color: UInt32) -> UILabel {
        let label = UILabel()
        label.text = text
        label.font = UIFont.systemFont(ofSize: size, weight: weight)
        label.textColor = PadStyle.color(color)
        return label
    }

    private func hint(_ text: String) -> UILabel {
        let label = label(text, size: 12, weight: .regular, color: PadStyle.softText)
        label.numberOfLines = 0
        return label
    }

    private func row(_ views: [UIView]) -> UIStackView {
        let row = UIStackView(arrangedSubviews: views)
        row.alignment = .center
        return row
    }

    private func placeCard() {
        guard let layout else { return }
        let width: CGFloat = 288
        let size = card.systemLayoutSizeFitting(
            CGSize(width: width, height: 0), withHorizontalFittingPriority: .required, verticalFittingPriority: .fittingSizeLevel
        )
        let picture = layout.frame.game.cgRect
        let at = cardAt ?? CGPoint(x: picture.midX - width / 2, y: picture.midY - size.height / 2)
        card.frame = Box(left: 0, top: 0, right: Float(width), bottom: Float(size.height))
            .moved(toX: Float(at.x), y: Float(at.y), in: layout.window).cgRect
    }

    @objc private func dragCard(_ pan: UIPanGestureRecognizer) {
        let by = pan.translation(in: self)
        pan.setTranslation(.zero, in: self)
        cardAt = CGPoint(x: card.frame.minX + by.x, y: card.frame.minY + by.y)
        placeCard()
    }

    // MARK: - Buttons and the picture

    private var outline: Box { layout?.pictureOutline(aspect: pictureAspect()) ?? .zero }

    /// The smallest first, as a button may lie on the D-pad, and those that show before the hidden.
    private func controls(at point: CGPoint) -> [Selection] {
        func order(_ item: GameScreenControlLayout) -> (Int, Float) {
            (edits.hidden.contains(item.placement.control) ? 1 : 0, item.box.width * item.box.height)
        }
        return (layout?.allControls ?? []).filter { $0.box.cgRect.contains(point) }
            .sorted { order($0) < order($1) }.map { .control($0.placement.control) }
    }

    private func touched(_ point: CGPoint) -> Selection? {
        controls(at: point).first ?? (outline.cgRect.contains(point) ? .picture : nil)
    }

    private func item(_ control: PadControl) -> GameScreenControlLayout? {
        layout?.allControls.first { $0.placement.control == control }
    }

    /// What a control must not cover. One that is hidden is in nobody's way.
    private func others(than control: PadControl) -> [Solid] {
        (layout?.allControls ?? [])
            .filter { $0.placement.control != control && !edits.hidden.contains($0.placement.control) }
            .map(\.solid) + fixed.map { Solid(box: $0, corner: 8) }
    }

    override func touchesBegan(_ touches: Set<UITouch>, with event: UIEvent?) {
        guard finger == nil, let touch = touches.first, let layout else { return }
        finger = touch
        downAt = touch.location(in: self)
        dragging = false
        selectedBefore = selected
        selected = touched(downAt)
        switch selected {
        case .picture: start = layout.frame.game
        case .control(let control): start = item(control)?.box ?? .zero
        case nil: break
        }
        showCard()
        placeCard()
        setNeedsDisplay()
    }

    override func touchesMoved(_ touches: Set<UITouch>, with event: UIEvent?) {
        guard let finger, touches.contains(finger), let selected, let layout else { return }
        let at = finger.location(in: self)
        let by = CGPoint(x: at.x - downAt.x, y: at.y - downAt.y)
        guard dragging || hypot(by.x, by.y) >= Self.slop else { return }
        dragging = true
        var target = start.moved(toX: start.left + Float(by.x), y: start.top + Float(by.y), in: layout.window)
        var next = edits
        switch selected {
        case .picture:
            target = aligned(target, with: [], in: layout.window, density: 1)
            guides = snapGuides(of: target, with: [], in: layout.window, density: 1)
            next.picture = layout.defaultFrame.game.centerShift(to: target, in: layout.window)
        case .control(let control):
            guard let item = item(control) else { return }
            let others = others(than: control)
            let solid = Solid(box: target, corner: item.solid.corner)
            // Without room it stays where it is.
            guard let place = solid.placed(beside: others, in: layout.window, density: 1) else { return }
            guides = snapGuides(of: place, with: others.map(\.box), in: layout.window, density: 1)
            next.move(control, by: item.defaultBox.shift(to: place, in: layout.window))
        }
        // The next layout, which brings them back, may come after the finger lets go.
        edits = next
        onChange(next, false)
    }

    override func touchesEnded(_ touches: Set<UITouch>, with event: UIEvent?) { letGo(touches) }

    override func touchesCancelled(_ touches: Set<UITouch>, with event: UIEvent?) { letGo(touches) }

    private func letGo(_ touches: Set<UITouch>) {
        guard let finger, touches.contains(finger) else { return }
        self.finger = nil
        guides = []
        setNeedsDisplay()
        if dragging {
            change { _ in }
        } else if let selectedBefore {
            // Another tap selects what lies below.
            let here = controls(at: downAt)
            if let index = here.firstIndex(of: selectedBefore) {
                selected = here[(index + 1) % here.count]
                showCard()
                placeCard()
            }
        }
        dragging = false
    }

    // MARK: - Drawing

    override func draw(_ rect: CGRect) {
        guard let layout else { return }
        drawOutline(outline, strong: selected == .picture, dashed: true)
        for item in layout.allControls {
            let control = item.placement.control
            drawOutline(item.box, strong: selected == .control(control), dashed: false)
            guard edits.hidden.contains(control), let eye = UIImage(
                systemName: "eye.slash", withConfiguration: UIImage.SymbolConfiguration(pointSize: 17, weight: .semibold)
            )?.withTintColor(PadStyle.color(PadStyle.text), renderingMode: .alwaysOriginal) else { continue }
            let box = item.box.cgRect
            eye.draw(at: CGPoint(x: box.midX - eye.size.width / 2, y: box.midY - eye.size.height / 2))
        }
        guides.forEach(drawGuide)
    }

    private func drawGuide(_ guide: SnapGuide) {
        let at = CGFloat(guide.at), from = CGFloat(guide.from), to = CGFloat(guide.to)
        let path = UIBezierPath()
        path.move(to: guide.vertical ? CGPoint(x: at, y: from) : CGPoint(x: from, y: at))
        path.addLine(to: guide.vertical ? CGPoint(x: at, y: to) : CGPoint(x: to, y: at))
        path.lineWidth = 1.5
        Self.accent.setStroke()
        path.stroke()
    }

    private func drawOutline(_ box: Box, strong: Bool, dashed: Bool) {
        let width: CGFloat = strong ? 2.5 : 1
        let path = UIBezierPath(roundedRect: box.cgRect.insetBy(dx: width / 2, dy: width / 2), cornerRadius: 12)
        path.lineWidth = width
        if dashed { path.setLineDash([6, 5], count: 2, phase: 0) }
        (strong ? Self.accent : PadStyle.color(0x59ffffff)).setStroke()
        path.stroke()
    }
}
#endif
