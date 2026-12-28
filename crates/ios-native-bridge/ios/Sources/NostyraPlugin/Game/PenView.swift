#if os(iOS)
#if canImport(NostyraFFI)
import NostyraGameLogic
#endif
import UIKit

/// Lies over the lower screen of a Nintendo DS, or over the picture that a Wii Remote points at.
/// The first finger is the pen until it lifts, wherever it goes.
final class PenView: UIView {
    private let pen: GamePen
    private var finger: UITouch?

    /// Size of what lies under this view. A finger may rest while a game changes it.
    var picture: PenPicture {
        didSet { if picture != oldValue, let finger { follow(finger) } }
    }

    override var frame: CGRect {
        didSet { if frame != oldValue { cancel() } }
    }

    init(pen: GamePen, picture: PenPicture = .dualScreen, label: String = "Touch screen") {
        self.pen = pen
        self.picture = picture
        super.init(frame: .zero)
        backgroundColor = .clear
        isAccessibilityElement = true
        accessibilityLabel = label
        accessibilityTraits = .allowsDirectInteraction
    }

    required init?(coder: NSCoder) {
        fatalError("init(coder:) has not been implemented")
    }

    /// A finger that is still on the glass has to come down again.
    func cancel() {
        finger = nil
        pen.cancel()
    }

    override func touchesBegan(_ touches: Set<UITouch>, with event: UIEvent?) {
        guard finger == nil, let touch = touches.first else { return }
        finger = touch
        follow(touch)
    }

    override func touchesMoved(_ touches: Set<UITouch>, with event: UIEvent?) {
        if let finger, touches.contains(finger) { follow(finger) }
    }

    override func touchesEnded(_ touches: Set<UITouch>, with event: UIEvent?) {
        guard let finger, touches.contains(finger) else { return }
        follow(finger)
        self.finger = nil
        pen.lift()
    }

    override func touchesCancelled(_ touches: Set<UITouch>, with event: UIEvent?) {
        if let finger, touches.contains(finger) { cancel() }
    }

    private func follow(_ touch: UITouch) {
        let at = touch.location(in: self)
        pen.touch(PenPixel(x: at.x, y: at.y, width: bounds.width, height: bounds.height, picture: picture))
    }
}
#endif
