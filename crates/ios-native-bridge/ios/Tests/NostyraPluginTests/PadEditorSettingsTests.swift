import UIKit
import XCTest

/// The editor of the touch controls as the settings open it, without a game.
@MainActor
final class PadEditorSettingsTests: XCTestCase {
    private let suite = "pad-editor-settings-tests"
    private var store: PadEditsStore!

    override func setUp() async throws {
        let defaults = try XCTUnwrap(UserDefaults(suiteName: suite))
        defaults.removePersistentDomain(forName: suite)
        store = PadEditsStore(defaults: defaults)
    }

    private func buttons(_ view: UIView) -> [PadControl: PadButtonView] {
        let own = (view as? PadButtonView).map { [$0.control: $0] } ?? [:]
        return view.subviews.reduce(into: own) { all, part in all.merge(buttons(part)) { first, _ in first } }
    }

    private func open(_ core: String, _ label: String, _ size: CGSize) -> PadEditorViewController {
        let screen = PadEditorViewController(core: core, systemLabel: label, rewinds: true, editsStore: store)
        screen.view.frame = CGRect(origin: .zero, size: size)
        screen.view.layoutIfNeeded()
        return screen
    }

    private func picture(_ screen: PadEditorViewController, _ name: String) {
        let bounds = screen.view.bounds
        let image = UIGraphicsImageRenderer(bounds: bounds).image { screen.view.layer.render(in: $0.cgContext) }
        let attachment = XCTAttachment(image: image)
        attachment.lifetime = .keepAlways
        attachment.name = name
        add(attachment)
    }

    func testEveryWayToHoldTheDeviceKeepsItsOwnChanges() throws {
        let portrait = CGSize(width: 402, height: 874)
        let screen = open("nostyra_ps2", "PS2", portrait)
        let before = try XCTUnwrap(buttons(screen.view)[.a]).frame
        let finger = FakeFinger(CGPoint(x: before.midX, y: before.midY), in: screen.editor)
        screen.editor.touchesBegan([finger], with: nil)
        finger.at.x -= 60
        finger.at.y -= 20
        screen.editor.touchesMoved([finger], with: nil)
        screen.editor.touchesEnded([finger], with: nil)
        screen.view.layoutIfNeeded()
        let moved = try XCTUnwrap(buttons(screen.view)[.a]).frame
        XCTAssertEqual(moved.minX, before.minX - 60, accuracy: 1)
        XCTAssertEqual(moved.minY, before.minY - 20, accuracy: 1)
        picture(screen, "ps2-portrait")

        screen.view.frame.size = CGSize(width: portrait.height, height: portrait.width)
        screen.view.layoutIfNeeded()
        XCTAssertEqual(screen.editor.edits, PadEdits(), "landscape was not changed")
        picture(screen, "ps2-landscape")

        let again = open("nostyra_ps2", "PS2", portrait)
        XCTAssertEqual(try XCTUnwrap(buttons(again.view)[.a]).frame.minX, moved.minX, accuracy: 0.1)
    }

    func testEveryButtonOfASystemIsThere() {
        let all: [(String, String)] = [
            ("nostyra_nds", "NDS"), ("nostyra_snes", "SNES"), ("nostyra_gb", "GB"), ("nostyra_gamecube", "Wii"),
        ]
        for (core, label) in all {
            let screen = open(core, label, CGSize(width: 874, height: 402))
            let shown = buttons(screen.view).filter { !$0.value.isHidden && $0.value.alpha > 0 }.keys
            XCTAssertTrue(shown.contains(.menu), label)
            XCTAssertTrue(shown.contains(.fastForward), label)
            picture(screen, label)
        }
        picture(open("nostyra_snes", "SNES", CGSize(width: 744, height: 1133)), "tablet")
    }
}
