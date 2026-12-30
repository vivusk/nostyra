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
        finger.at.x += 8
        finger.at.y += 150
        screen.editor.touchesMoved([finger], with: nil)
        screen.editor.touchesEnded([finger], with: nil)
        screen.view.layoutIfNeeded()
        let moved = try XCTUnwrap(buttons(screen.view)[.a]).frame
        // It may have gone to a line close by.
        XCTAssertEqual(moved.minX, before.minX + 8, accuracy: 7)
        XCTAssertNotEqual(moved.minY, before.minY, accuracy: 20)
        picture(screen, "ps2-portrait")

        screen.view.frame.size = CGSize(width: portrait.height, height: portrait.width)
        screen.view.layoutIfNeeded()
        XCTAssertEqual(screen.editor.edits, PadEdits(), "landscape was not changed")
        picture(screen, "ps2-landscape")

        let again = open("nostyra_ps2", "PS2", portrait)
        XCTAssertEqual(try XCTUnwrap(buttons(again.view)[.a]).frame.minX, moved.minX, accuracy: 0.1)
    }

    func testAButtonLinesUpAndNeverCoversAnother() throws {
        let screen = open("nostyra_ps2", "PS2", CGSize(width: 402, height: 874))
        let all = buttons(screen.view)
        let circle = try XCTUnwrap(all[.a]).frame
        let triangle = try XCTUnwrap(all[.x]).frame
        let finger = FakeFinger(CGPoint(x: circle.midX, y: circle.midY), in: screen.editor)
        screen.editor.touchesBegan([finger], with: nil)
        // Every place on the way over the other buttons.
        for step in 0...40 {
            finger.at = CGPoint(x: circle.midX - CGFloat(step) * 5, y: circle.midY - CGFloat(step))
            screen.editor.touchesMoved([finger], with: nil)
            screen.view.layoutIfNeeded()
            let now = try XCTUnwrap(buttons(screen.view)[.a]).frame
            for (control, other) in buttons(screen.view) where [.x, .y, .b].contains(control) {
                let distance = hypot(now.midX - other.frame.midX, now.midY - other.frame.midY)
                XCTAssertGreaterThan(distance, now.width - 1, "\(control) at \(step)")
            }
        }
        // Above triangle and cross, a little beside their line.
        finger.at = CGPoint(x: triangle.midX + 4, y: 402)
        screen.editor.touchesMoved([finger], with: nil)
        screen.view.layoutIfNeeded()
        XCTAssertEqual(try XCTUnwrap(buttons(screen.view)[.a]).frame.midX, triangle.midX, accuracy: 0.5)
        picture(screen, "in-line")
        screen.editor.touchesEnded([finger], with: nil)
    }

    func testAShownButtonLeavesAPlaceThatWasTaken() throws {
        let screen = open("nostyra_nes", "NES", CGSize(width: 402, height: 874))
        func frame(_ control: PadControl) throws -> CGRect {
            screen.view.layoutIfNeeded()
            return try XCTUnwrap(buttons(screen.view)[control]).frame
        }
        func press(_ name: String) throws {
            func find(_ view: UIView) -> UIButton? {
                if let button = view as? UIButton, button.accessibilityLabel == name { return button }
                return view.subviews.lazy.compactMap(find).first
            }
            try XCTUnwrap(find(screen.editor), name).sendActions(for: .primaryActionTriggered)
        }
        func drag(_ from: CGPoint, to: CGPoint) {
            let finger = FakeFinger(from, in: screen.editor)
            screen.editor.touchesBegan([finger], with: nil)
            finger.at = to
            screen.editor.touchesMoved([finger], with: nil)
            screen.editor.touchesEnded([finger], with: nil)
        }
        let a = try frame(.a), b = try frame(.b)
        drag(CGPoint(x: a.midX, y: a.midY), to: CGPoint(x: a.midX, y: a.midY))
        try press("Hide A")
        drag(CGPoint(x: b.midX, y: b.midY), to: CGPoint(x: a.midX, y: a.midY))
        XCTAssertEqual(try frame(.b).midX, a.midX, accuracy: 0.5)
        // The other one is selected. Another tap selects the hidden one below it.
        drag(CGPoint(x: a.midX, y: a.midY), to: CGPoint(x: a.midX, y: a.midY))
        try press("Show A")
        XCTAssertFalse(screen.editor.edits.hidden.contains(.a))
        let shown = try frame(.a), other = try frame(.b)
        XCTAssertGreaterThan(hypot(shown.midX - other.midX, shown.midY - other.midY), a.width - 1)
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
