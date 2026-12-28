import UIKit
import XCTest

/// The real game screen of a Nintendo DS, matching Android `GameDualScreenTest.kt`: its size
/// button, a rotation, and the choice it keeps.
@MainActor
final class GameScreenTests: XCTestCase {
    private var root: URL!

    override func setUp() async throws {
        root = SharedCoreStateTests.makeTempDir("game-screen-test")
        try FileManager.default.createDirectory(at: root, withIntermediateDirectories: true)
    }

    override func tearDown() async throws {
        for key in UserDefaults.standard.dictionaryRepresentation().keys where key.contains(root.lastPathComponent) {
            UserDefaults.standard.removeObject(forKey: key)
        }
        try? FileManager.default.removeItem(at: root)
    }

    private var states: String { root.appendingPathComponent("nds/\(root.lastPathComponent)").path }

    func open(
        _ core: String, _ ext: String, label: String? = nil, program: String = "nostyra-test"
    ) async throws -> GameViewController {
        let rom = root.appendingPathComponent("content.\(ext)")
        if !FileManager.default.fileExists(atPath: rom.path) {
            let source = try XCTUnwrap(Bundle(for: Self.self).url(forResource: program, withExtension: ext))
            try FileManager.default.copyItem(at: source, to: rom)
        }
        let name = "\(core)_libretro"
        let library = try XCTUnwrap(Bundle.main.privateFrameworksURL).appendingPathComponent("\(name).framework/\(name)")
        let args = GameLaunchArgs(
            core: core, systemLabel: label ?? ext, autoSave: false, rom: rom.path,
            system: root.appendingPathComponent("system").path, save: root.appendingPathComponent("save").path,
            journal: root.appendingPathComponent("journal").path, states: states
        )
        let game = GameViewController(args: args, corePath: library.path) { result in
            if case .failure(let error) = result { XCTFail("\(error)") }
        }
        game.hasController = { false }
        let scene = try XCTUnwrap(UIApplication.shared.connectedScenes.compactMap { $0 as? UIWindowScene }.first)
        let host = try XCTUnwrap(scene.windows.compactMap(\.rootViewController).first)
        host.present(game, animated: false)
        try await wait("no frame") { game.emulation.renderedFrames > 2 }
        return game
    }

    func close(_ game: GameViewController) async throws {
        game.emulation.requestExit()
        try await wait("the game did not end") { game.presentingViewController == nil }
    }

    func wait(_ message: String, _ check: @escaping () -> Bool) async throws {
        for _ in 0..<300 {
            if check() { return }
            try await Task.sleep(nanoseconds: 50_000_000)
        }
        XCTFail(message)
        throw CancellationError()
    }

    func views<T: UIView>(_ type: T.Type, in view: UIView) -> [T] {
        ((view as? T).map { [$0] } ?? []) + view.subviews.flatMap { views(type, in: $0) }
    }

    private func pen(_ game: GameViewController) throws -> CGRect {
        game.view.layoutIfNeeded()
        return try XCTUnwrap(views(PenView.self, in: game.view).first).frame
    }

    private func portrait(_ game: GameViewController) -> Bool { game.view.bounds.height >= game.view.bounds.width }

    private func pressSizeButton(_ game: GameViewController) throws { try press(.screenSize, game) }

    /// The button in the toolbar, or the one among the controls.
    func press(_ control: PadControl, _ game: GameViewController) throws {
        let label = control.label
        let toolbar = try XCTUnwrap(views(GameToolbarView.self, in: game.view).first)
        if !toolbar.isHidden {
            let button = try XCTUnwrap(views(UIButton.self, in: toolbar).first { $0.accessibilityLabel == label })
            button.sendActions(for: .touchUpInside)
            return
        }
        let overlay = try XCTUnwrap(views(GamePadOverlayView.self, in: game.view).first)
        let button = try XCTUnwrap(views(PadButtonView.self, in: overlay).first { $0.accessibilityLabel == label })
        let finger = FakeFinger(button.convert(CGPoint(x: button.bounds.midX, y: button.bounds.midY), to: overlay), in: overlay)
        overlay.touchesBegan([finger], with: nil)
        overlay.touchesEnded([finger], with: nil)
    }

    private func turn(_ game: GameViewController, portrait: Bool) async throws {
        let scene = try XCTUnwrap(game.view.window?.windowScene)
        scene.requestGeometryUpdate(.iOS(interfaceOrientations: portrait ? .portrait : .landscapeRight))
        try await wait("the screen did not turn") { self.portrait(game) == portrait }
    }

    func testSizeButtonChangesTheScreensAndTheChoiceIsKept() async throws {
        var game = try await open("nostyra_nds", "nds")
        let before = try pen(game)
        XCTAssertGreaterThan(before.width, 0)
        try pressSizeButton(game)
        let chosen = try pen(game)
        XCTAssertNotEqual(chosen, before)
        try await close(game)

        game = try await open("nostyra_nds", "nds")
        XCTAssertEqual(try pen(game), chosen)
        try await close(game)
    }

    /// iPadOS turns only when the user turns the device.
    func testRotationLetsGoAndHasItsOwnChoice() async throws {
        try XCTSkipIf(UIDevice.current.userInterfaceIdiom == .pad)
        let game = try await open("nostyra_nds", "nds")
        let first = portrait(game)
        let before = try pen(game)
        try pressSizeButton(game)
        let chosen = try pen(game)
        game.controls.setBit(source: "touch:a", bit: PadButtonBit.a.rawValue, pressed: true)
        game.controls.pen.touch(PenPixel(x: 9, y: 9))
        try await turn(game, portrait: !first)
        XCTAssertEqual(game.controls.buttons(), 0)
        let views = GameScreenViews(statesPath: states)
        XCTAssertNotEqual(views.view(portrait: first), views.view(portrait: !first))
        try await turn(game, portrait: first)
        XCTAssertEqual(try pen(game), chosen)
        XCTAssertNotEqual(before, chosen)
        try await close(game)
    }

    /// Whoever plays with a controller still has the pen and the microphone.
    func testPenAndMicrophoneSurviveALayoutWithAController() async throws {
        let game = try await open("nostyra_nds", "nds")
        game.hasController = { true }
        game.view.setNeedsLayout()
        XCTAssertGreaterThan(try pen(game).width, 0)
        game.emulation.setPaused(true)
        try await Task.sleep(nanoseconds: 100_000_000)
        game.controls.setBit(source: "touch:mic", bit: PadButtonBit.l3.rawValue, pressed: true)
        game.controls.pen.touch(PenPixel(x: 9, y: 9))
        game.view.setNeedsLayout()
        game.view.layoutIfNeeded()
        XCTAssertEqual(game.controls.buttons(), 1 << PadButtonBit.l3.rawValue)
        XCTAssertEqual(game.controls.pen.next(), PenPixel(x: 9, y: 9))
        game.controls.clear()
        game.emulation.setPaused(false)
        try await close(game)
    }

    /// On the narrowest iPhones too.
    func testLidRowShowsItsWholeText() throws {
        let state = GameMenuState(
            label: "NDS", slot: 0, slotSaved: false, speed: .normal, analog: nil, lidClosed: false, grip: nil,
            rewindAvailable: false, benchmarkAvailable: false, benchmarkRemainingSeconds: nil
        )
        let actions = GameMenuActions(
            resume: {}, save: {}, load: {}, pickSlot: {}, selectSpeed: { _ in }, toggleAnalog: {}, toggleLid: {},
            selectGrip: { _ in }, openRewind: {}, startBenchmark: {}, exit: {}
        )
        let menu = GameMenuSheetViewController(state: state, actions: actions)
        for width in [375, 320] {
            menu.view.frame = CGRect(x: 0, y: 0, width: width, height: 667)
            menu.view.layoutIfNeeded()
            let label = try XCTUnwrap(views(UILabel.self, in: menu.view).first { $0.text?.hasPrefix("Some puzzles need it") == true })
            let needed = label.sizeThatFits(CGSize(width: label.bounds.width, height: .infinity))
            XCTAssertLessThanOrEqual(needed.height, label.bounds.height + 1, "\(width)")
            XCTAssertLessThanOrEqual(needed.width, label.bounds.width + 1, "\(width)")
            XCTAssertGreaterThan(label.bounds.width, 100)
        }
    }

    func testOnlyTheNintendoDsHasATouchScreen() async throws {
        let game = try await open("nostyra_n64", "z64")
        XCTAssertTrue(views(PenView.self, in: game.view).isEmpty)
        try await close(game)
    }
}
