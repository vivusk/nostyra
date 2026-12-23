import XCTest
@testable import NostyraGameLogic

final class GameScreenGeometryTests: XCTestCase {
    func testReferenceFramesMatchThePortraitAndLandscapeMockups() {
        let portrait = portraitFrame(width: 390, height: 844, safe: Box(left: 0, top: 54, right: 0, bottom: 34), density: 1)
        XCTAssertEqual(portrait.game, Box(left: 0, top: 54, right: 390, bottom: 346.5))
        XCTAssertEqual(portrait.toolbar?.top ?? -1, 350.5, accuracy: 0.001)
        XCTAssertEqual(portrait.zones[.portrait], Box(left: 0, top: 406, right: 390, bottom: 810))
        XCTAssertEqual(portrait.scale, 1, accuracy: 0.001)

        let landscape = landscapeFrame(width: 844, height: 390, safe: .zero, density: 1)
        XCTAssertEqual(landscape.game, Box(left: 162, top: 0, right: 682, bottom: 390))
        XCTAssertEqual(landscape.scale, 0.9, accuracy: 0.001)

        let smallPortrait = portraitFrame(width: 360, height: 640, safe: Box(left: 0, top: 24, right: 0, bottom: 0), density: 1)
        XCTAssertEqual(smallPortrait.scale, 0.85, accuracy: 0.001)
        XCTAssertEqual(smallPortrait.game.width, 299, accuracy: 1)
        XCTAssertEqual(smallPortrait.game.height, 224, accuracy: 1)
    }

    func testRailsRespectCutoutsGesturesAndTabletAspect() {
        let cutout = landscapeFrame(width: 844, height: 390, safe: Box(left: 30, top: 0, right: 0, bottom: 0), density: 1)
        XCTAssertEqual((cutout.game.left + cutout.game.right) / 2, 437, accuracy: 0.001)
        XCTAssertEqual(cutout.game.left - 30, 844 - cutout.game.right, accuracy: 0.001)
        XCTAssertTrue(cutout.scale < 1)
        let left = cutout.zones[.leftRail]!
        XCTAssertEqual(left.left - 30, cutout.game.left - left.right, accuracy: 0.001)

        let tablet = landscapeFrame(width: 1024, height: 768, safe: .zero, density: 1)
        XCTAssertTrue(tablet.game.height < 768)
        XCTAssertEqual(tablet.scale, 1, accuracy: 0.001)

        let gestures = landscapeFrame(width: 844, height: 390, safe: .zero, density: 1, gestures: Box(left: 0, top: 0, right: 0, bottom: 20))
        XCTAssertTrue(gestures.zones.values.allSatisfy { $0.bottom <= 370.001 })
        XCTAssertEqual(gestures.scale, 0.9, accuracy: 0.001)
    }

    func testLandscapeControlsFillNinetyPercentOfTheRailAndStayCentered() {
        let frame = landscapeFrame(width: 894, height: 393, safe: .zero, density: 1)
        let rail = frame.game.left
        for zone in frame.zones.values {
            XCTAssertEqual(zone.width, 0.9 * rail, accuracy: 0.001)
        }
        let left = frame.zones[.leftRail]!
        XCTAssertEqual(left.left, frame.game.left - left.right, accuracy: 0.001)
        XCTAssertTrue(frame.yScale < frame.scale)
        XCTAssertTrue(frame.scale <= frame.yScale * 1.04 + 0.001)
        XCTAssertTrue(frame.zones.values.allSatisfy { $0.top >= 0 && $0.bottom <= 393.001 })
    }

    func testHiddenSystemBarGesturesDoNotShrinkTheRails() {
        let frame = landscapeFrame(width: 894, height: 393, safe: .zero, density: 1, gestures: Box(left: 0, top: 24, right: 40, bottom: 0))
        let left = frame.zones[.leftRail]!
        let right = frame.zones[.rightRail]!
        XCTAssertEqual((frame.game.left + frame.game.right) / 2, 447, accuracy: 0.001)
        XCTAssertEqual(left.width, right.width, accuracy: 0.001)
        XCTAssertEqual(left.width, 0.9 * frame.game.left, accuracy: 0.001)
        XCTAssertEqual(894 - right.right, right.left - frame.game.right, accuracy: 0.001)
    }

    func testPortraitTabletMovesTheControlClustersToTheEdges() {
        let frame = portraitFrame(width: 720, height: 1152, safe: Box(left: 0, top: 24, right: 0, bottom: 24), density: 1)
        let zone = frame.zones[.portrait]!
        XCTAssertEqual(frame.spread, zone.left, accuracy: 0.001)
        let layout = Dictionary(uniqueKeysWithValues: padLayout(kind: .snes, portrait: true).map { ($0.control, $0) })
        func box(_ control: PadControl) -> Box { frame.placementBox(layout[control]!, density: 1) }
        XCTAssertEqual(box(.l).left, 0, accuracy: 0.001)
        XCTAssertEqual(box(.r).right, 720, accuracy: 0.001)
        XCTAssertTrue(box(.dpad).left < 40)
        XCTAssertTrue(720 - box(.a).right < 40)
        let fastForward = box(.fastForward)
        XCTAssertEqual((fastForward.left + fastForward.right) / 2, 360, accuracy: 0.001)
        XCTAssertEqual(portraitFrame(width: 390, height: 844, safe: Box(left: 0, top: 54, right: 0, bottom: 34), density: 1).spread, 0, accuracy: 0.001)
    }

    func testLandscapeTabletCentersTheThumbControlsTwoFifthsUpFromTheBottom() {
        let frame = landscapeFrame(width: 1152, height: 720, safe: .zero, density: 1)
        XCTAssertEqual(frame.scale, 1, accuracy: 0.001)
        XCTAssertEqual(frame.game.left, 180, accuracy: 0.5)
        for (width, height) in [(1152, 720), (1376, 1032), (1024, 768), (960, 600)] {
            let frame = landscapeFrame(width: width, height: height, safe: .zero, density: 1)
            let layout = Dictionary(uniqueKeysWithValues: padLayout(kind: .snes, portrait: false).map { ($0.control, $0) })
            func box(_ control: PadControl) -> Box { frame.placementBox(layout[control]!, density: 1) }
            XCTAssertEqual((box(.dpad).top + box(.dpad).bottom) / 2, 0.6 * Float(height), accuracy: 0.01)
            XCTAssertEqual((box(.x).top + box(.b).bottom) / 2, 0.6 * Float(height), accuracy: 0.01)
        }
        let phone = landscapeFrame(width: 844, height: 390, safe: .zero, density: 1)
        let rail = phone.zones[.leftRail]!
        XCTAssertEqual(390 - rail.bottom, rail.top, accuracy: 0.001)
    }

    func testWidthLimitsScaleOnNarrowPortraitAndSplitScreenRetainsGame() {
        let narrow = portraitFrame(width: 320, height: 568, safe: Box(left: 0, top: 20, right: 0, bottom: 0), density: 1)
        XCTAssertEqual(narrow.scale, 320 / 390, accuracy: 0.001)
        let split = portraitFrame(width: 360, height: 480, safe: .zero, density: 1)
        XCTAssertTrue(split.game.height >= 480 / 4)
        assertFrame(split, width: 360, height: 480, checkOverlap: false)
    }

    func testControlsAndToolbarStayOutsideTheGameAtSupportedSizes() {
        let portraits: [(Int, Int, Box)] = [
            (390, 844, Box(left: 0, top: 54, right: 0, bottom: 34)),
            (360, 640, Box(left: 0, top: 24, right: 0, bottom: 0)),
            (412, 915, Box(left: 0, top: 24, right: 0, bottom: 48)),
            (360, 800, Box(left: 0, top: 24, right: 0, bottom: 48)),
            (320, 568, Box(left: 0, top: 20, right: 0, bottom: 0)),
            (800, 1280, Box(left: 0, top: 24, right: 0, bottom: 48)),
            (720, 1152, Box(left: 0, top: 24, right: 0, bottom: 24)),
            (834, 1194, Box(left: 0, top: 24, right: 0, bottom: 20)),
        ]
        for (w, h, safe) in portraits {
            assertFrame(portraitFrame(width: w, height: h, safe: safe, density: 1), width: w, height: h)
        }
        let landscapes: [(Int, Int)] = [
            (844, 390), (800, 360), (1024, 768), (1280, 800), (1152, 720), (640, 360), (1194, 834),
        ]
        for (w, h) in landscapes {
            assertFrame(landscapeFrame(width: w, height: h, safe: .zero, density: 1), width: w, height: h)
        }
        let safe = Box(left: 30, top: 0, right: 0, bottom: 0)
        assertFrame(
            landscapeFrame(width: 915, height: 412, safe: safe, density: 1, gestures: Box(left: 30, top: 0, right: 0, bottom: 20)),
            width: 915,
            height: 412
        )
    }

    func testGameFrameBoundsPreservesAspectRatio() {
        let snes = gameFrameBounds(frameWidth: 256, frameHeight: 224, viewWidth: 800, viewHeight: 600, displayAspect: 4.0 / 3.0)
        XCTAssertEqual(snes.width, 800, accuracy: 0.5)
        XCTAssertEqual(snes.height, 600, accuracy: 0.5)

        let gba = gameFrameBounds(frameWidth: 240, frameHeight: 160, viewWidth: 400, viewHeight: 300)
        XCTAssertEqual(gba.width, 400, accuracy: 0.5)
        XCTAssertEqual(gba.height, 400 * 160 / 240, accuracy: 0.5)
        XCTAssertEqual(gba.left, 0, accuracy: 0.5)
        XCTAssertEqual(gba.top, (300 - gba.height) / 2, accuracy: 0.5)
    }

    func testDpadMaskAndControlState() {
        XCTAssertEqual(dpadMask(x: 50, y: 50, width: 100, height: 100), 0)
        XCTAssertEqual(dpadMask(x: 50, y: 10, width: 100, height: 100), PadButtonBit.up.mask)
        XCTAssertEqual(dpadMask(x: 50, y: 90, width: 100, height: 100), PadButtonBit.down.mask)
        XCTAssertEqual(dpadMask(x: 10, y: 50, width: 100, height: 100), PadButtonBit.left.mask)
        XCTAssertEqual(dpadMask(x: 90, y: 50, width: 100, height: 100), PadButtonBit.right.mask)
        XCTAssertEqual(dpadMask(x: 90, y: 10, width: 100, height: 100), PadButtonBit.up.mask | PadButtonBit.right.mask)

        let controls = GameControlState()
        controls.set(source: "touch:A", mask: PadButtonBit.a.mask)
        controls.setBit(source: "controller:1", bit: PadButtonBit.b.rawValue, pressed: true)
        XCTAssertEqual(controls.buttons(), PadButtonBit.a.mask | PadButtonBit.b.mask)
        controls.clearTouch()
        XCTAssertEqual(controls.buttons(), PadButtonBit.b.mask)
        controls.clear()
        XCTAssertEqual(controls.buttons(), 0)
    }

    private func assertFrame(_ frame: ScreenFrame, width: Int, height: Int, checkOverlap: Bool = true) {
        XCTAssertTrue(abs(frame.game.width - frame.game.height * 4 / 3) <= 1)
        var boxes: [Box] = [frame.game]
        if let toolbar = frame.toolbar { boxes.append(toolbar) }
        boxes.append(contentsOf: frame.zones.values)
        for box in boxes {
            XCTAssertTrue(
                box.left >= -0.001 && box.top >= -0.001 && box.right <= Float(width) + 0.001 && box.bottom <= Float(height) + 0.001,
                "Out of bounds: \(box)"
            )
        }
        if checkOverlap {
            for i in 0..<boxes.count {
                for j in (i + 1)..<boxes.count {
                    let a = boxes[i]
                    let b = boxes[j]
                    let overlaps = min(a.right, b.right) - max(a.left, b.left) > 0.001
                        && min(a.bottom, b.bottom) - max(a.top, b.top) > 0.001
                    XCTAssertFalse(overlaps, "Overlap between \(a) and \(b)")
                }
            }
        }
    }
}
