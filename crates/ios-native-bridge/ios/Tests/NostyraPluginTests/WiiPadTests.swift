import UIKit
import XCTest

/// Fingers on the pads of a Wii Remote, on the picture it points at, and on the second stick of the
/// GameCube and the PlayStation 2.
@MainActor
final class WiiPadTests: XCTestCase {
    private typealias Pad = NintendoPadTests.Pad

    private func everyDisplay(_ core: String, _ grip: WiiGrip?, _ check: (Pad, String) throws -> Void) rethrows {
        for (width, height) in NintendoPadTests.displays {
            let pad = Pad(core, grip: grip)
            pad.show(width, height)
            try check(pad, "\(core) \(grip?.name ?? "") \(width) x \(height)")
        }
    }

    func testAFingerOnThePicturePointsWhileTheOthersPress() {
        for grip in [WiiGrip.nunchuk, .remote] {
            everyDisplay("nostyra_gamecube", grip) { pad, name in
                pad.pen.picture = PenPicture(width: 640, height: 456)
                let picture = pad.pen.frame
                XCTAssertEqual(picture.width, picture.height * 16 / 9, accuracy: 0.01, name)
                for (x, y) in [(0, 0), (639, 0), (0, 455), (639, 455), (320, 228)] {
                    let finger = pad.press(CGPoint(
                        x: picture.minX + (CGFloat(x) + 0.5) * picture.width / 640,
                        y: picture.minY + (CGFloat(y) + 0.5) * picture.height / 456
                    ))
                    XCTAssertEqual(pad.controls.pen.next(), PenPixel(x: Int32(x), y: Int32(y)), name)
                    // Both at once, the shot at what the player points at.
                    let button = pad.press(pad.center(.a))
                    XCTAssertEqual(pad.controls.buttons(), 1 << 8, name)
                    pad.lift(button)
                    pad.lift(finger)
                    pad.controls.pen.cancel()
                }
            }
        }
    }

    /// A game may change its picture under a finger that rests.
    func testARestingFingerStaysWhereItIsInAnotherPicture() {
        let pad = Pad("nostyra_gamecube", grip: .remote)
        pad.show(393, 873)
        pad.pen.picture = PenPicture(width: 640, height: 480)
        let finger = pad.press(CGPoint(x: pad.pen.frame.midX, y: pad.pen.frame.midY))
        XCTAssertEqual(pad.controls.pen.next(), PenPixel(x: 320, y: 240))
        pad.pen.picture = PenPicture(width: 1280, height: 912)
        XCTAssertEqual(pad.controls.pen.next(), PenPixel(x: 640, y: 456))
        pad.lift(finger)
        pad.controls.pen.cancel()
        pad.pen.picture = PenPicture(width: 640, height: 480)
        XCTAssertNil(pad.controls.pen.next())
    }

    func testEveryButtonOfEveryGripSendsItsBit() {
        for grip in WiiGrip.allCases {
            everyDisplay("nostyra_gamecube", grip) { pad, name in
                for item in pad.layout.controls {
                    guard let bit = item.placement.control.bit else { continue }
                    let finger = pad.press(pad.center(item.placement.control))
                    XCTAssertEqual(pad.controls.buttons(), 1 << UInt32(bit), "\(name) \(item.placement.control)")
                    XCTAssertEqual(pad.controls.sticks().0, 0, name)
                    pad.lift(finger)
                }
                XCTAssertEqual(pad.controls.buttons(), 0, name)
            }
        }
    }

    /// The C stick, the wheel of a Remote held sideways, and the right stick of the PlayStation 2:
    /// on from the start.
    func testTheRightStickIsOnAndDoesNotTouchTheLeft() {
        for (core, grip) in [("nostyra_gamecube", nil), ("nostyra_gamecube", .sideways), ("nostyra_ps2", nil)] as [(String, WiiGrip?)] {
            everyDisplay(core, grip) { pad, name in
                var at = pad.center(.stickR)
                let finger = pad.press(at)
                at.x += 400
                pad.move(finger, to: at)
                XCTAssertGreaterThan(pad.controls.sticks().2, 30_000, name)
                XCTAssertEqual(pad.controls.sticks().0, 0, name)
                XCTAssertEqual(pad.controls.buttons(), 0, name)
                pad.lift(finger)
                XCTAssertEqual(pad.controls.sticks().2, 0, name)
            }
        }
    }

    func testATapOnAStickOfThePs2ClicksIt() {
        let pad = Pad("nostyra_ps2")
        pad.show(393, 873)
        pad.lift(pad.press(pad.center(.stickR)))
        XCTAssertEqual(pad.controls.buttons(), 1 << 15)
        pad.letGo()
        pad.lift(pad.press(pad.center(.stickL)))
        XCTAssertEqual(pad.controls.buttons(), 1 << 14)
        pad.letGo()
        XCTAssertEqual(pad.controls.buttons(), 0)
    }

    func testVoiceOverSaysWhatShakes() {
        func spoken(_ grip: WiiGrip) -> [String] {
            Pad("nostyra_gamecube", grip: grip).overlay.subviews.compactMap(\.accessibilityLabel)
        }
        XCTAssertTrue(Set(spoken(.nunchuk)).isSuperset(of: ["Shake the Nunchuk", "Shake the Remote", "Home", "Control stick"]))
        XCTAssertTrue(Set(spoken(.sideways)).isSuperset(of: ["Shake the Remote", "Tilt the Remote"]))
        XCTAssertTrue(spoken(.gameCube).contains("C stick"))
    }
}
