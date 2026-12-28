import UIKit
import XCTest

/// A finger that a test puts where it wants.
final class FakeFinger: UITouch {
    var at: CGPoint
    weak var root: UIView?

    init(_ at: CGPoint, in root: UIView) {
        self.at = at
        self.root = root
        super.init()
    }

    override func location(in view: UIView?) -> CGPoint { root?.convert(at, to: view) ?? at }
    override var timestamp: TimeInterval { 1 }
}

/// Fingers on the pads of the Nintendo DS and of the consoles whose sticks are always on, matching Android
/// `NintendoControlsTest.kt`.
@MainActor
final class NintendoPadTests: XCTestCase {
    /// The views of the game screen, stacked as there.
    @MainActor
    final class Pad {
        let controls = GameControlState()
        let root = UIView()
        let pen: PenView
        let overlay: GamePadOverlayView
        let profile: PadProfile
        var layout: GameScreenLayout!
        private var owners: [FakeFinger: UIView] = [:]

        init(_ core: String, grip: WiiGrip? = nil) {
            profile = padProfile(core: core, systemLabel: grip.map { _ in "Wii" }, grip: grip ?? .nunchuk)
            pen = PenView(pen: controls.pen)
            overlay = GamePadOverlayView(
                profile: profile, controls: controls, onMenuTap: {}, onQuickSaveTap: {}, onQuickLoadTap: {},
                onFastForwardPress: {}, onFastForwardRelease: { _ in }, onFastForwardCancel: {}, onNextViewTap: {}
            )
            root.addSubview(pen)
            root.addSubview(overlay)
        }

        func show(_ width: Int, _ height: Int, _ view: ScreenView = .equal) {
            layout = GameScreenLayout.compute(
                width: width, height: height, safe: .zero, gestures: .zero, density: 1, profile: profile, view: view
            )
            root.frame = CGRect(x: 0, y: 0, width: width, height: height)
            overlay.frame = root.bounds
            overlay.applyLayout(layout, touchHidden: false)
            let picture = profile.grip?.points == true ? layout.frame.picture(aspect: 16.0 / 9.0) : nil
            pen.frame = (layout.frame.screens.last ?? picture)?.cgRect ?? .zero
        }

        var lower: CGRect { pen.frame }

        func center(_ control: PadControl) -> CGPoint {
            let box = layout.controls.first { $0.placement.control == control }!.box.cgRect
            return CGPoint(x: box.midX, y: box.midY)
        }

        func press(_ at: CGPoint) -> FakeFinger {
            let finger = FakeFinger(at, in: root)
            let owner = root.hitTest(at, with: nil)
            owners[finger] = owner
            owner?.touchesBegan([finger], with: nil)
            return finger
        }

        func move(_ finger: FakeFinger, to at: CGPoint) {
            finger.at = at
            owners[finger]?.touchesMoved([finger], with: nil)
        }

        func lift(_ finger: FakeFinger) {
            owners.removeValue(forKey: finger)?.touchesEnded([finger], with: nil)
        }

        func letGo() {
            overlay.cancelAllTouches()
            pen.cancel()
            controls.clearTouch()
        }
    }

    static let displays = [
        (393, 873), (873, 393), (360, 640), (640, 360), (720, 1152), (1152, 720), (690, 829), (829, 690),
    ]

    private func everyView(_ check: (Pad, String) -> Void) {
        for (width, height) in Self.displays {
            for view in ScreenView.order(portrait: width <= height) {
                let pad = Pad("nostyra_nds")
                pad.show(width, height, view)
                check(pad, "\(width) x \(height) \(view)")
            }
        }
    }

    func testPenHitsThePixelUnderTheFingerInEveryView() {
        everyView { pad, name in
            let lower = pad.lower
            for (x, y) in [(0, 0), (255, 0), (0, 191), (255, 191), (128, 96), (37, 150)] {
                let finger = pad.press(CGPoint(
                    x: lower.minX + (CGFloat(x) + 0.5) * lower.width / 256,
                    y: lower.minY + (CGFloat(y) + 0.5) * lower.height / 192
                ))
                XCTAssertEqual(pad.controls.pen.next(), PenPixel(x: Int32(x), y: Int32(y)), name)
                pad.lift(finger)
                pad.controls.pen.cancel()
            }
        }
    }

    func testPenAndButtonsWorkAtOnceAndThePenStaysAtTheEdge() {
        everyView { pad, name in
            let middle = CGPoint(x: pad.lower.midX, y: pad.lower.midY)
            let pen = pad.press(middle)
            let button = pad.press(pad.center(.a))
            XCTAssertEqual(pad.controls.buttons(), 1 << 8, name)
            XCTAssertEqual(pad.controls.pen.next(), PenPixel(x: 128, y: 96), name)
            pad.lift(button)
            XCTAssertEqual(pad.controls.buttons(), 0, name)
            // Over the other buttons: still the pen, and none of them.
            for control in [PadControl.dpad, .a, .b, .x, .y, .l, .r] {
                pad.move(pen, to: pad.center(control))
                XCTAssertEqual(pad.controls.buttons(), 0, "\(name) \(control)")
                let at = pad.controls.pen.next()
                XCTAssertTrue(at?.x == 0 || at?.x == 255 || at?.y == 0 || at?.y == 191, "\(name) \(control)")
            }
            pad.lift(pen)
            XCTAssertNil(pad.controls.pen.next(), name)
            // The other way round: a finger from a button never becomes the pen.
            let slide = pad.press(pad.center(.a))
            pad.move(slide, to: middle)
            XCTAssertNil(pad.controls.pen.next(), name)
            XCTAssertEqual(pad.controls.buttons(), 0, name)
            pad.lift(slide)
        }
    }

    func testAnotherViewOrRotationLetsGoOfEverything() {
        for (name, width, height, view) in [("size", 873, 393, ScreenView.lowerLarge), ("rotation", 393, 873, .equal)] {
            let pad = Pad("nostyra_nds")
            pad.show(873, 393)
            pad.controls.set(source: "controller:1", mask: 1)
            let pen = pad.press(CGPoint(x: pad.lower.midX, y: pad.lower.midY))
            var left = pad.center(.dpad)
            left.x -= 70
            let direction = pad.press(left)
            let button = pad.press(pad.center(.a))
            XCTAssertEqual(pad.controls.buttons(), 1 | 1 << 6 | 1 << 8, name)
            pad.letGo()
            pad.show(width, height, view)
            XCTAssertEqual(pad.controls.buttons(), 1, name)
            XCTAssertNil(pad.controls.pen.next(), name)
            // The fingers are still on the glass, over something else now.
            pad.move(button, to: pad.center(.y))
            pad.move(direction, to: pad.center(.dpad))
            pad.move(pen, to: CGPoint(x: pad.lower.midX, y: pad.lower.midY))
            XCTAssertEqual(pad.controls.buttons(), 1, name)
            XCTAssertNil(pad.controls.pen.next(), name)
            for finger in [pen, direction, button] { pad.lift(finger) }
            let again = pad.press(pad.center(.y))
            XCTAssertEqual(pad.controls.buttons(), 1 | 1 << 1, name)
            pad.lift(again)
        }
    }

    func testNintendo64TakesZTheStickAndACButtonAtOnce() {
        for (width, height) in Self.displays {
            let pad = Pad("nostyra_n64")
            pad.show(width, height)
            let name = "\(width) x \(height)"
            let z = pad.press(pad.center(.l2))
            var edge = pad.center(.stickL)
            let stick = pad.press(edge)
            edge.x += 400
            pad.move(stick, to: edge)
            for (control, bit) in [(PadControl.cUp, 16), (.cDown, 17), (.cLeft, 18), (.cRight, 19), (.b, 0), (.y, 1)] {
                let finger = pad.press(pad.center(control))
                XCTAssertEqual(pad.controls.buttons(), 1 << 12 | 1 << UInt32(bit), "\(name) \(control)")
                XCTAssertGreaterThan(pad.controls.sticks().0, 30_000, name)
                pad.lift(finger)
            }
            pad.lift(stick)
            XCTAssertEqual(pad.controls.sticks().0, 0, name)
            XCTAssertEqual(pad.controls.buttons(), 1 << 12, name)
            pad.lift(z)
            XCTAssertEqual(pad.controls.buttons(), 0, name)
        }
    }

    func testDreamcastTakesATriggerTheStickAndAButtonAtOnce() {
        takesAShoulderTheStickAndAButtonAtOnce(
            "nostyra_dreamcast", .r2, [(.b, 0), (.y, 1), (.start, 3), (.a, 8), (.x, 9), (.l2, 12)])
    }

    func testPspTakesAShoulderTheStickAndAButtonAtOnce() {
        takesAShoulderTheStickAndAButtonAtOnce(
            "nostyra_psp", .r, [(.b, 0), (.y, 1), (.select, 2), (.start, 3), (.a, 8), (.x, 9), (.l, 10)])
    }

    func testGameCubeTakesATriggerTheStickAndAButtonAtOnce() {
        takesAShoulderTheStickAndAButtonAtOnce(
            "nostyra_gamecube", .r2, [(.b, 0), (.y, 1), (.start, 3), (.a, 8), (.x, 9), (.r, 11), (.l2, 12)])
    }

    func testPs2TakesATriggerTheStickAndAButtonAtOnce() {
        takesAShoulderTheStickAndAButtonAtOnce(
            "nostyra_ps2", .r2,
            [(.b, 0), (.y, 1), (.select, 2), (.start, 3), (.a, 8), (.x, 9), (.l, 10), (.r, 11), (.l2, 12)])
    }

    private func takesAShoulderTheStickAndAButtonAtOnce(
        _ core: String, _ right: PadControl, _ buttons: [(PadControl, UInt32)]
    ) {
        for (width, height) in Self.displays {
            let pad = Pad(core)
            pad.show(width, height)
            let name = "\(core) \(width) x \(height)"
            var edge = pad.center(.stickL)
            let stick = pad.press(edge)
            edge.x += 400
            pad.move(stick, to: edge)
            let shoulder = pad.press(pad.center(right))
            let held = pad.controls.buttons()
            XCTAssertEqual(held, 1 << UInt32(right.bit ?? 31), name)
            for (control, bit) in buttons {
                let finger = pad.press(pad.center(control))
                XCTAssertEqual(pad.controls.buttons(), held | 1 << bit, "\(name) \(control)")
                XCTAssertGreaterThan(pad.controls.sticks().0, 30_000, name)
                pad.lift(finger)
            }
            // A rotation lets go of everything.
            pad.letGo()
            pad.show(height, width)
            XCTAssertEqual(pad.controls.buttons(), 0, name)
            XCTAssertEqual(pad.controls.sticks().0, 0, name)
            pad.lift(shoulder)
            pad.lift(stick)
        }
    }

    /// A thumb often lands where it wants to push, and stays there.
    func testStickFollowsAThumbThatOnlyComesDown() {
        for (core, (width, height)) in ["nostyra_n64", "nostyra_dreamcast", "nostyra_psp", "nostyra_gamecube"].flatMap({ core in
            Self.displays.map { (core, $0) }
        }) {
            let pad = Pad(core)
            pad.show(width, height)
            let name = "\(core) \(width) x \(height)"
            let box = pad.layout.controls.first { $0.placement.control == .stickL }!.box.cgRect
            let edge = pad.press(CGPoint(x: box.maxX - 2, y: box.midY))
            XCTAssertGreaterThan(pad.controls.sticks().0, 30_000, name)
            pad.lift(edge)
            XCTAssertEqual(pad.controls.sticks().0, 0, name)
            let middle = pad.press(CGPoint(x: box.midX, y: box.midY))
            XCTAssertEqual(pad.controls.sticks().0, 0, name)
            pad.lift(middle)
        }
    }

    /// The microphone and the pen are used with a controller connected, too.
    func testOnlyHidingThePadLetsGo() {
        let pad = Pad("nostyra_nds")
        pad.show(873, 393)
        let mic = PadButtonBit.l3.rawValue
        let button = pad.press(pad.center(.a))
        XCTAssertNotEqual(pad.controls.buttons(), 0)
        pad.overlay.applyLayout(pad.layout, touchHidden: true)
        XCTAssertEqual(pad.controls.buttons(), 0)
        pad.controls.setBit(source: "touch:mic", bit: mic, pressed: true)
        pad.controls.pen.touch(PenPixel(x: 9, y: 9))
        pad.overlay.applyLayout(pad.layout, touchHidden: true)
        XCTAssertEqual(pad.controls.buttons(), 1 << mic)
        XCTAssertEqual(pad.controls.pen.next(), PenPixel(x: 9, y: 9))
        pad.lift(button)
    }
}
