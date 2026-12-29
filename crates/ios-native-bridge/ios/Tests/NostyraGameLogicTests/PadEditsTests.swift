import XCTest
@testable import NostyraGameLogic

/// Matches Android `PadEditsTest.kt`.
final class PadEditsTests: XCTestCase {
    private func edits(_ change: (inout PadEdits) -> Void) -> PadEdits {
        var edits = PadEdits()
        change(&edits)
        return edits
    }

    func testChangesAreReadBackAsTheyWereKept() {
        let changed = edits {
            $0.picture = Shift(x: 0.1, y: -0.25)
            $0.pictureScale = 1.35
            $0.move(.dpad, by: Shift(x: -0.05, y: 0.125))
            $0.move(.menu, by: Shift(x: 0.5, y: 0))
            $0.toggle(.l)
            $0.toggle(.saveState)
        }
        XCTAssertEqual(PadEdits(stored: changed.stored), changed)
        XCTAssertEqual(PadEdits().stored, "")
        XCTAssertEqual(PadEdits(stored: nil), PadEdits())
        let defaults = UserDefaults(suiteName: "pad-edits-tests")!
        defaults.removePersistentDomain(forName: "pad-edits-tests")
        let store = PadEditsStore(defaults: defaults)
        store["a"] = changed
        XCTAssertEqual(store["a"], changed)
        XCTAssertEqual(store["b"], PadEdits())
        store["a"] = PadEdits()
        XCTAssertNil(defaults.string(forKey: "pad-edits:a"))
    }

    func testWhatCannotBeReadIsLeftOut() {
        let text = "new=0.1,0.2;hidden=new;hidden=menu;a=0.5;b=0.1,nan;;picture=0,0,99;x=0.1,0.2,0.3;l=inf,0.25"
        let read = PadEdits(stored: text)
        XCTAssertEqual(read.moved, [.b: Shift(x: 0.1, y: 0), .l: Shift(x: 0, y: 0.25)])
        XCTAssertTrue(read.hidden.isEmpty)
        XCTAssertEqual(read.pictureScale, 3)
    }

    func testMenuIsNeverHiddenAndTheEyeShowsAButtonAgain() {
        XCTAssertEqual(edits { $0.toggle(.menu) }, PadEdits())
        XCTAssertEqual(edits { $0.toggle(.a); $0.toggle(.a) }, PadEdits())
    }

    private func layout(
        _ kind: PadKind, _ width: Int, _ height: Int, _ edits: PadEdits = PadEdits(), editing: Bool = false, rewind: Bool = true
    ) -> GameScreenLayout {
        GameScreenLayout.compute(
            width: width, height: height, safe: .zero, gestures: .zero,
            profile: PadProfile(kind: kind, label: nil, accent: 0, displayAspect: nil),
            rewindAvailable: rewind, edits: edits, editing: editing
        )
    }

    func testEveryButtonOfEveryPadStaysInReachInEveryWindow() {
        let sizes = [(393, 873), (873, 393), (360, 640), (640, 360), (720, 1152), (1152, 720), (690, 829), (829, 690)]
        for kind in PadKind.allCases { for (width, height) in sizes { for shift in [Shift(x: 2, y: -2), Shift(x: -2, y: 2), Shift(x: 0.3, y: 0.3)] {
            let changed = edits { edits in PadControl.allCases.forEach { edits.move($0, by: shift) } }
            let plain = layout(kind, width, height)
            let moved = layout(kind, width, height, changed)
            XCTAssertEqual(moved.allControls.map(\.placement.control), plain.allControls.map(\.placement.control))
            XCTAssertEqual(moved.allControls.map(\.defaultBox), plain.allControls.map(\.box))
            for item in moved.allControls {
                XCTAssertTrue(
                    item.box.left >= 0 && item.box.top >= 0 && item.box.right <= Float(width) + 0.01 && item.box.bottom <= Float(height) + 0.01,
                    "\(kind) \(width) \(item.placement.control) \(item.box)"
                )
                XCTAssertFalse(item.inToolbar)
            }
        } } }
    }

    func testAHiddenButtonIsThereOnlyInTheEditor() {
        let changed = edits { $0.toggle(.l); $0.toggle(.saveState) }
        for (width, height) in [(390, 844), (844, 390)] {
            let all = Set(layout(.snes, width, height).allControls.map(\.placement.control))
            let played = Set(layout(.snes, width, height, changed).allControls.map(\.placement.control))
            XCTAssertEqual(all.subtracting(played), [.l, .saveState])
            let editor = layout(.snes, width, height, changed, editing: true).allControls
            XCTAssertEqual(Set(editor.map(\.placement.control)), all)
            XCTAssertEqual(editor.first { $0.placement.control == .l }?.alpha, 0.3)
        }
    }

    func testTheToolbarHasItsButtonsAtTheRightEdge() {
        let places = toolbarPlaces(kind: .snes, toolbar: Box(left: 0, top: 300, right: 390, bottom: 344), density: 1)
        XCTAssertEqual(places.map(\.control), [.rewind, .saveState, .loadState, .menu])
        XCTAssertEqual(places[3].box, Box(left: 338, top: 300, right: 382, bottom: 344))
        XCTAssertEqual(places[2].box, Box(left: 292, top: 300, right: 336, bottom: 344))
        XCTAssertEqual(toolbarControls(kind: .ds).count, 6)
        XCTAssertFalse(layout(.snes, 390, 844, rewind: false).allControls.contains { $0.placement.control == .rewind })
        XCTAssertTrue(layout(.snes, 844, 390).toolbarControls.isEmpty)
    }

    func testAControllerLeavesOnlyTheToolbarInItsPlace() {
        let changed = edits { $0.toggle(.saveState); $0.pictureScale = 0.5; $0.move(.menu, by: Shift(x: -0.5, y: 0.5)) }
        func hidden(_ edits: PadEdits) -> GameScreenLayout {
            GameScreenLayout.compute(
                width: 844, height: 390, safe: .zero, profile: padProfile(core: nil, systemLabel: "SNES"),
                touchControlsHidden: true, edits: edits
            )
        }
        XCTAssertEqual(hidden(changed), hidden(PadEdits()))
        XCTAssertEqual(hidden(changed).allControls.map(\.placement.control), [.saveState, .loadState, .menu])
    }

    private let display = Box(left: 0, top: 0, right: 800, bottom: 360)
    private let game = Box(left: 160, top: 0, right: 640, bottom: 360)

    private func frame(_ game: Box, _ screens: [Box] = []) -> ScreenFrame {
        ScreenFrame(game: game, toolbar: nil, zones: [:], scale: 1, screens: screens)
    }

    func testThePictureGrowsAsFarAsTheWindowAndNoFurther() {
        XCTAssertEqual(frame(game).withPicture(PadEdits(), in: display).game, game)
        XCTAssertEqual(
            frame(game).withPicture(edits { $0.pictureScale = 0.5 }, in: display).game,
            Box(left: 280, top: 90, right: 520, bottom: 270)
        )
        // The height is used up, but a wide picture still becomes wider.
        let large = frame(game).withPicture(edits { $0.pictureScale = 1.5 }, in: display)
        XCTAssertEqual(large.game, Box(left: 40, top: 0, right: 760, bottom: 360))
        XCTAssertGreaterThan(large.picture(aspect: 16 / 9).width, frame(game).picture(aspect: 16 / 9).width)
        let phone = layout(.snes, 844, 390)
        XCTAssertFalse(phone.pictureGrows(to: 1.05, from: PadEdits(), aspect: 4 / 3))
        XCTAssertTrue(phone.pictureGrows(to: 1.05, from: PadEdits(), aspect: 3 / 2))
    }

    func testThePictureMovesByItsMiddle() {
        let target = Box(left: 0, top: 100, right: 240, bottom: 280)
        let changed = edits { $0.pictureScale = 0.5; $0.picture = game.centerShift(to: target, in: display) }
        let moved = frame(game).withPicture(changed, in: display).game
        XCTAssertEqual(moved.left, target.left, accuracy: 0.01)
        XCTAssertEqual(moved.top, target.top, accuracy: 0.01)
    }

    func testTwoScreensKeepTheirPlacesBesideEachOther() {
        let screens = [Box(left: 100, top: 50, right: 400, bottom: 275), Box(left: 400, top: 50, right: 700, bottom: 275)]
        let large = frame(Box(left: 100, top: 50, right: 700, bottom: 275), screens)
            .withPicture(edits { $0.pictureScale = 3 }, in: display)
        XCTAssertEqual(large.game, Box(left: 0, top: 12.5, right: 800, bottom: 312.5))
        XCTAssertEqual(large.screens[1], Box(left: 400, top: 12.5, right: 800, bottom: 312.5))
    }

    func testSystemsWithTheSamePadShareTheirChanges() {
        func key(_ label: String, _ width: Int = 390, _ height: Int = 844) -> String {
            padEditsKey(kind: padProfile(core: nil, systemLabel: label).kind, width: width, height: height, view: .equal)
        }
        XCTAssertEqual(key("NES"), key("GBC"))
        XCTAssertNotEqual(key("NES"), key("SNES"))
        XCTAssertNotEqual(key("NES"), key("NES", 844, 390))
        XCTAssertNotEqual(key("NES"), key("NES", 744, 1133))
        XCTAssertNotEqual(
            padEditsKey(kind: .ds, width: 390, height: 844, view: .equal),
            padEditsKey(kind: .ds, width: 390, height: 844, view: .full)
        )
    }
}
