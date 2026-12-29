import UIKit
import XCTest

/// The game screen of a Wii game: the row of the menu, the pad it brings, and the choice it keeps.
extension GameScreenTests {
    private func openWii() async throws -> GameViewController {
        try await open("nostyra_gamecube", "dol", label: "Wii", program: "nostyra-test-wii")
    }

    private func spoken(_ game: GameViewController) throws -> [String] {
        let overlays = views(GamePadOverlayView.self, in: game.view)
        XCTAssertEqual(overlays.count, 1)
        return try XCTUnwrap(overlays.first).subviews.filter { !$0.isHidden }.compactMap(\.accessibilityLabel)
    }

    private func pens(_ game: GameViewController) -> [PenView] {
        game.view.layoutIfNeeded()
        return views(PenView.self, in: game.view)
    }

    func testTheMenuOfAWiiGameChangesTheGripAndTheChoiceIsKept() async throws {
        var game = try await openWii()
        XCTAssertEqual(game.emulation.wiiRemote?.grip, .nunchuk)
        XCTAssertTrue(try spoken(game).contains("Shake the Nunchuk"))
        let pen = try XCTUnwrap(pens(game).first)
        XCTAssertEqual(pen.frame.width, pen.frame.height * 16 / 9, accuracy: 0.1)
        game.controls.setBit(source: "touch:a", bit: PadButtonBit.a.rawValue, pressed: true)

        try press(.menu, game)
        try await wait("no menu") { game.presentedViewController is GameMenuSheetViewController }
        let menu = try XCTUnwrap(game.presentedViewController)
        try await wait("the menu did not open") { !menu.isBeingPresented }
        let row = try XCTUnwrap(views(GameMenuDetailRow.self, in: menu.view).first { $0.accessibilityLabel == "Controls" })
        XCTAssertEqual(row.accessibilityValue, "Remote + Nunchuk. Touch the picture to point")
        row.sendActions(for: .touchUpInside)
        XCTAssertEqual(row.accessibilityValue, "Remote. Touch the picture to point")
        XCTAssertEqual(pens(game).count, 1)
        XCTAssertFalse(try spoken(game).contains("Shake the Nunchuk"))
        row.sendActions(for: .touchUpInside)
        XCTAssertEqual(row.accessibilityValue, "Remote sideways. Held in both hands, D-pad on the left")
        XCTAssertTrue(pens(game).isEmpty)
        XCTAssertTrue(try spoken(game).contains("Tilt the Remote"))
        XCTAssertEqual(game.controls.buttons(), 0)

        let done = try XCTUnwrap(views(UIButton.self, in: menu.view).first { $0.accessibilityLabel == "Close menu" })
        done.sendActions(for: .touchUpInside)
        let before = game.emulation.renderedFrames
        try await wait("the game did not go on") { game.emulation.renderedFrames > before + 2 }
        XCTAssertEqual(game.emulation.wiiRemote?.grip, .sideways)
        try await close(game)

        game = try await openWii()
        XCTAssertEqual(game.emulation.wiiRemote?.grip, .sideways)
        XCTAssertTrue(pens(game).isEmpty)
        XCTAssertTrue(try spoken(game).contains("Tilt the Remote"))
        try await close(game)
    }

    func testTheFingerPointsInThePixelsOfTheGame() async throws {
        let game = try await openWii()
        let pen = try XCTUnwrap(pens(game).first)
        try await wait("the size of the picture is unknown") { pen.picture.width >= 640 }
        game.emulation.setPaused(true)
        try await Task.sleep(nanoseconds: 100_000_000)
        let finger = FakeFinger(CGPoint(x: pen.bounds.midX, y: pen.bounds.midY), in: pen)
        pen.touchesBegan([finger], with: nil)
        XCTAssertEqual(
            game.controls.pen.next(), PenPixel(x: Int32(pen.picture.width / 2), y: Int32(pen.picture.height / 2)))
        // As when the game changes its picture under the finger.
        game.emulation.onPictureChanged?(PenPicture(width: 1000, height: 500))
        try await wait("the picture did not change") { pen.picture.width == 1000 }
        XCTAssertEqual(game.controls.pen.next(), PenPixel(x: 500, y: 250))
        pen.touchesEnded([finger], with: nil)
        game.emulation.setPaused(false)
        try await close(game)
    }

    /// The same core, but no Remote: neither the row nor a place to point at.
    func testAGameCubeGameHasNoGrips() async throws {
        let game = try await open("nostyra_gamecube", "dol", label: "GC")
        XCTAssertNil(game.emulation.wiiRemote)
        XCTAssertTrue(pens(game).isEmpty)
        XCTAssertTrue(try spoken(game).contains("C stick"))
        try press(.menu, game)
        try await wait("no menu") { game.presentedViewController is GameMenuSheetViewController }
        let menu = try XCTUnwrap(game.presentedViewController)
        try await wait("the menu did not open") { !menu.isBeingPresented }
        XCTAssertFalse(views(GameMenuDetailRow.self, in: menu.view).contains { $0.accessibilityLabel == "Controls" })
        try await close(game)
    }

    /// On the narrowest iPhones too.
    func testGripRowShowsItsWholeText() throws {
        let row = GameMenuDetailRow(title: "Controls")
        for width in [333, 278] {
            for grip in WiiGrip.allCases {
                row.show(detail: grip.detail, value: grip.name)
                let size = row.systemLayoutSizeFitting(
                    CGSize(width: width, height: 0), withHorizontalFittingPriority: .required,
                    verticalFittingPriority: .fittingSizeLevel
                )
                row.frame = CGRect(x: 0, y: 0, width: CGFloat(width), height: size.height)
                row.layoutIfNeeded()
                for label in views(UILabel.self, in: row) {
                    let needed = label.sizeThatFits(CGSize(width: label.bounds.width, height: .infinity))
                    XCTAssertLessThanOrEqual(needed.height, label.bounds.height + 1, "\(width) \(label.text ?? "")")
                    XCTAssertLessThanOrEqual(needed.width, label.bounds.width + 1, "\(width) \(label.text ?? "")")
                }
            }
        }
    }
}
