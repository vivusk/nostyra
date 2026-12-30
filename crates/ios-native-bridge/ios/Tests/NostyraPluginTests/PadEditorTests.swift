import UIKit
import XCTest

/// The editor of the touch controls, from the menu of a game and back.
extension GameScreenTests {
    private func label(_ name: String, in view: UIView) -> UIButton? {
        views(UIButton.self, in: view).first { $0.accessibilityLabel == name || $0.currentTitle == name }
    }

    private func drag(_ editor: PadEditorView, from: CGPoint, by: CGPoint) {
        let finger = FakeFinger(from, in: editor)
        editor.touchesBegan([finger], with: nil)
        finger.at = CGPoint(x: from.x + by.x, y: from.y + by.y)
        editor.touchesMoved([finger], with: nil)
        editor.touchesEnded([finger], with: nil)
    }

    private func button(_ control: PadControl, _ game: GameViewController) throws -> PadButtonView {
        game.view.layoutIfNeeded()
        return try XCTUnwrap(views(PadButtonView.self, in: game.view).first { $0.control == control })
    }

    func testExitShowsWithoutScrollingTheMenu() async throws {
        let game = try await open("nostyra_nes", "nes", label: "NES")
        try press(.menu, game)
        try await wait("no menu") { game.presentedViewController is GameMenuSheetViewController }
        let menu = try XCTUnwrap(game.presentedViewController)
        try await wait("the menu did not open") { !menu.isBeingPresented }
        try await Task.sleep(nanoseconds: 300_000_000)
        let window = try XCTUnwrap(menu.view.window)
        let exit = try XCTUnwrap(label("Exit game", in: menu.view))
        let frame = exit.convert(exit.bounds, to: window)
        XCTAssertTrue(window.bounds.contains(frame), "\(frame)")
        XCTAssertLessThanOrEqual(try XCTUnwrap(exit.titleLabel).intrinsicContentSize.width, exit.bounds.width)
        let image = UIGraphicsImageRenderer(bounds: window.bounds).image { _ in
            window.drawHierarchy(in: window.bounds, afterScreenUpdates: true)
        }
        let attachment = XCTAttachment(image: image)
        attachment.lifetime = .keepAlways
        attachment.name = "menu"
        add(attachment)
        try await close(game)
    }

    func testAButtonIsMovedHiddenAndPutBack() async throws {
        for key in UserDefaults.standard.dictionaryRepresentation().keys where key.hasPrefix("pad-edits:") {
            UserDefaults.standard.removeObject(forKey: key)
        }
        var game = try await open("nostyra_nes", "nes", label: "NES")
        try press(.menu, game)
        try await wait("no menu") { game.presentedViewController is GameMenuSheetViewController }
        let menu = try XCTUnwrap(game.presentedViewController)
        try await wait("the menu did not open") { !menu.isBeingPresented }
        let row = try XCTUnwrap(views(GameMenuDetailRow.self, in: menu.view).first { $0.accessibilityLabel == "Edit controls" })
        row.sendActions(for: .touchUpInside)
        try await wait("no editor") { game.editor != nil }
        let editor = try XCTUnwrap(game.editor)
        try await Task.sleep(nanoseconds: 100_000_000)
        let frames = game.emulation.renderedFrames

        let before = try button(.a, game).frame
        drag(editor, from: CGPoint(x: before.midX, y: before.midY), by: CGPoint(x: -40, y: -30))
        let after = try button(.a, game).frame
        // It may have gone to a line close by.
        XCTAssertEqual(after.minX, before.minX - 40, accuracy: 7)
        XCTAssertEqual(after.minY, before.minY - 30, accuracy: 7)
        try XCTUnwrap(label("Hide A", in: editor)).sendActions(for: .primaryActionTriggered)
        XCTAssertEqual(try button(.a, game).alpha, 0.3, accuracy: 0.01)
        let bar = try button(.menu, game).frame
        drag(editor, from: CGPoint(x: bar.midX, y: bar.midY), by: .zero)
        XCTAssertNil(label("Hide Menu", in: editor))

        let picture = views(GameMetalView.self, in: game.view)[0].frame
        drag(editor, from: CGPoint(x: picture.midX - picture.width * 0.3, y: picture.minY + 12), by: .zero)
        try XCTUnwrap(label("Smaller picture", in: editor)).sendActions(for: .primaryActionTriggered)
        game.view.layoutIfNeeded()
        XCTAssertEqual(views(GameMetalView.self, in: game.view)[0].frame.width, picture.width * 0.95, accuracy: 1)
        XCTAssertEqual(game.emulation.renderedFrames, frames, "the game waits")
        let image = UIGraphicsImageRenderer(bounds: game.view.bounds).image { _ in
            game.view.drawHierarchy(in: game.view.bounds, afterScreenUpdates: true)
        }
        let attachment = XCTAttachment(image: image)
        attachment.lifetime = .keepAlways
        attachment.name = "editor"
        add(attachment)

        try XCTUnwrap(label("Done", in: editor)).sendActions(for: .primaryActionTriggered)
        try await wait("no menu again") { game.presentedViewController is GameMenuSheetViewController }
        XCTAssertNil(game.editor)
        XCTAssertTrue(try button(.a, game).isHidden)
        try await close(game)

        // The Game Boy has the same pad.
        game = try await open("nostyra_nes", "nes", label: "GB")
        XCTAssertTrue(try button(.a, game).isHidden)
        game.openEditor()
        let again = try XCTUnwrap(game.editor)
        game.view.layoutIfNeeded()
        try XCTUnwrap(label("Reset", in: again)).sendActions(for: .primaryActionTriggered)
        XCTAssertEqual(try button(.a, game).frame, before)
        XCTAssertFalse(try button(.a, game).isHidden)
        XCTAssertNotNil(label("Undo", in: again))
        try await close(game)
    }
}
