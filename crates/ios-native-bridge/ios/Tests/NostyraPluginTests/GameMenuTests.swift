import UIKit
import XCTest

/// The pause menu shows all of itself at once, upright and on its side.
extension GameScreenTests {
    func testTheWholeMenuShowsWithoutScrolling() async throws {
        let game = try await open("nostyra_nes", "nes", label: "NES")
        try await checkMenu(game, "menu-upright")
        if UIDevice.current.userInterfaceIdiom != .pad {
            try await turn(game, portrait: false)
            try await checkMenu(game, "menu-on-its-side")
            try await turn(game, portrait: true)
        }
        try await close(game)
    }

    /// With every row that one console can have.
    private func checkMenu(_ game: GameViewController, _ name: String) async throws {
        let state = GameMenuState(
            label: "PS1", slot: 0, slotSaved: true, speed: .normal, analog: true, lidClosed: nil, grip: nil,
            controlsEditable: true, rewindAvailable: true, benchmarkAvailable: false, benchmarkRemainingSeconds: nil
        )
        let menu = GameMenuSheetViewController(state: state, actions: GameMenuActions(
            resume: {}, save: {}, load: {}, pickSlot: {}, selectSpeed: { _ in }, toggleAnalog: {}, toggleLid: {},
            selectGrip: { _ in }, editControls: {}, openRewind: {}, startBenchmark: {}, exit: {}
        ))
        game.present(menu, animated: false)
        try await Task.sleep(nanoseconds: 500_000_000)
        let window = try XCTUnwrap(menu.view.window)
        let image = UIGraphicsImageRenderer(bounds: window.bounds).image { _ in
            window.drawHierarchy(in: window.bounds, afterScreenUpdates: true)
        }
        let attachment = XCTAttachment(image: image)
        attachment.lifetime = .keepAlways
        attachment.name = name
        add(attachment)

        let scroll = try XCTUnwrap(views(UIScrollView.self, in: menu.view).first)
        XCTAssertLessThanOrEqual(scroll.contentSize.height, scroll.bounds.height + 0.5, name)
        XCTAssertTrue(window.bounds.contains(scroll.convert(scroll.bounds, to: window)), name)
        menu.dismiss(animated: false)
        try await wait("the menu did not close") { game.presentedViewController == nil }
    }
}
