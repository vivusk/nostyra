import XCTest
@testable import NostyraGameLogic

final class GameTouchTests: XCTestCase {
    func testEveryPointOfTheViewIsThePixelUnderIt() {
        for (width, height) in [(256.0, 192.0), (347, 260), (1041, 781), (173, 130), (120, 90)] {
            func pixel(_ x: Double, _ y: Double) -> PenPixel { PenPixel(x: x, y: y, width: width, height: height) }
            for step in 0..<256 {
                let expected = PenPixel(x: Int32(step), y: Int32(step * 3 / 4))
                XCTAssertEqual(
                    pixel((Double(step) + 0.5) * width / 256, (Double(step * 3 / 4) + 0.5) * height / 192), expected
                )
            }
            XCTAssertEqual(pixel(0, 0), PenPixel(x: 0, y: 0))
            XCTAssertEqual(pixel(width, height), PenPixel(x: 255, y: 191))
            // A finger that left the screen stays at the edge where it is.
            XCTAssertEqual(pixel(-500, height + 500), PenPixel(x: 0, y: 191))
            XCTAssertEqual(pixel(width + 1, height * 95.5 / 192), PenPixel(x: 255, y: 95))
        }
        XCTAssertEqual(PenPixel(x: 5, y: 5, width: 0, height: 0), PenPixel(x: 0, y: 0))
    }

    /// A Wii Remote points at a picture that has other pixels in other games.
    func testAPictureOfAnySizeHasItsOwnPixels() {
        for picture in [PenPicture(width: 640, height: 480), .init(width: 640, height: 456), .init(width: 1280, height: 1056)] {
            let (width, height) = (393.0, 221.0)
            func pixel(_ x: Double, _ y: Double) -> PenPixel {
                PenPixel(x: x, y: y, width: width, height: height, picture: picture)
            }
            let last = PenPixel(x: Int32(picture.width - 1), y: Int32(picture.height - 1))
            XCTAssertEqual(pixel(0, 0), PenPixel(x: 0, y: 0))
            XCTAssertEqual(pixel(width / 2, height / 2), PenPixel(x: Int32(picture.width / 2), y: Int32(picture.height / 2)))
            XCTAssertEqual(pixel(width, height), last)
            XCTAssertEqual(pixel(width + 90, height + 90), last)
            XCTAssertEqual(pixel(-1, -1), PenPixel(x: 0, y: 0))
        }
        let none = PenPixel(x: 5, y: 5, width: 9, height: 9, picture: PenPicture(width: 0, height: 0))
        XCTAssertEqual(none, PenPixel(x: 0, y: 0))
    }

    func testGameSeesEveryTapForTwoFrames() {
        func at(_ x: Int32) -> PenPixel { PenPixel(x: x, y: x) }
        let pen = GamePen()
        XCTAssertNil(pen.next())
        pen.touch(at(3))
        pen.lift()
        XCTAssertEqual((0..<3).map { _ in pen.next() }, [at(3), at(3), nil])
        // Held for longer: up at once.
        pen.touch(at(5))
        for _ in 0..<5 { XCTAssertEqual(pen.next(), at(5)) }
        pen.touch(at(7))
        XCTAssertEqual(pen.next(), at(7))
        pen.lift()
        XCTAssertNil(pen.next())
        // The size button, a rotation, the menu.
        pen.touch(at(1))
        pen.cancel()
        XCTAssertNil(pen.next())
        let controls = GameControlState()
        controls.pen.touch(at(2))
        controls.clearTouch()
        XCTAssertNil(controls.pen.next())
        controls.pen.touch(at(2))
        controls.clear()
        XCTAssertNil(controls.pen.next())
    }

    func testPreviewsKeepTheShapeOfThePicture() {
        for (from, to) in [((256, 384), (170, 256)), ((320, 240), (256, 192)), ((512, 224), (256, 112)), ((160, 102), (160, 102))] {
            let size = thumbnailSize(width: from.0, height: from.1)
            XCTAssertEqual([size.width, size.height], [to.0, to.1])
        }
    }

    func testFingersSlideBetweenButtonsAndHoldSeveralAtOnce() {
        var touches = PadTouches<Int>()
        touches.began(1, on: .l2)
        touches.began(2, on: .cUp)
        XCTAssertEqual(touches.buttons, 1 << 12 | 1 << 16)
        XCTAssertTrue(touches.moved(2, to: .cRight))
        XCTAssertFalse(touches.moved(2, to: .cRight))
        XCTAssertEqual(touches.buttons, 1 << 12 | 1 << 19)
        XCTAssertTrue(touches.moved(2, to: nil))
        XCTAssertEqual(touches.controls, [.l2])
        XCTAssertTrue(touches.moved(2, to: .b))
        XCTAssertEqual(touches.ended(2), .b)
        XCTAssertNil(touches.ended(2))
        XCTAssertEqual(touches.buttons, 1 << 12)
    }

    func testAFingerNeverSlidesOntoOrAwayFromAnAction() {
        for action in [PadControl.menu, .saveState, .loadState, .fastForward, .screenSize, .mic] {
            var touches = PadTouches<Int>()
            touches.began(1, on: action)
            XCTAssertFalse(touches.moved(1, to: .a), "\(action)")
            XCTAssertEqual(touches.control(of: 1), action)
            touches.began(2, on: .a)
            XCTAssertTrue(touches.moved(2, to: action), "\(action)")
            XCTAssertNil(touches.control(of: 2), "\(action)")
        }
    }

    /// The size button or a rotation lets go of everything. A finger that is still on the glass
    /// then lies over another button and has to come down again.
    func testAFingerThatWasLetGoPressesNothing() {
        var touches = PadTouches<Int>()
        touches.began(1, on: .a)
        touches.began(2, on: .cUp)
        touches.cancelAll()
        XCTAssertEqual(touches.buttons, 0)
        XCTAssertFalse(touches.moved(1, to: .b))
        XCTAssertNil(touches.ended(1))
        XCTAssertEqual(touches.buttons, 0)
        touches.began(1, on: .b)
        XCTAssertEqual(touches.buttons, 1)
    }
}
