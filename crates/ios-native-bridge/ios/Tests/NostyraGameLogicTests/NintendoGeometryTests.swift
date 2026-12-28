import XCTest
@testable import NostyraGameLogic

/// The same displays and numbers as Android `NintendoGeometryTest.kt`.
final class NintendoGeometryTests: XCTestCase {
    private struct Display {
        let width: Int
        let height: Int
        let safe: Box

        init(_ width: Int, _ height: Int, _ left: Float = 0, _ top: Float = 0, _ right: Float = 0, _ bottom: Float = 0) {
            self.width = width
            self.height = height
            safe = Box(left: left, top: top, right: right, bottom: bottom)
        }

        var portrait: Bool { width <= height }
    }

    private let phones = [
        Display(393, 873, 0, 30, 0, 48), Display(360, 640, 0, 24, 0, 0), Display(360, 800, 0, 24, 0, 48),
        Display(390, 844, 0, 54, 0, 34), Display(320, 568, 0, 20, 0, 0),
        Display(873, 393), Display(844, 390), Display(800, 360), Display(640, 360), Display(568, 320),
        Display(844, 390, 59, 0, 59, 21),
    ]
    private let tablets = [
        // Xiaomi Pad 6 Pro.
        Display(720, 1152, 0, 24, 0, 24), Display(1152, 720),
        // Galaxy Z Fold4, unfolded.
        Display(690, 829, 0, 24, 0, 24), Display(829, 690, 0, 24, 0, 24),
        // iPhone Duo: outside with its strip at the right, and unfolded.
        Display(466, 678, 0, 0, 84, 34), Display(669, 951, 0, 24, 0, 34), Display(951, 669, 0, 24, 0, 21),
        Display(744, 1133, 0, 24, 0, 20), Display(1133, 744, 0, 24, 0, 20),
        Display(768, 1024), Display(1024, 768), Display(1376, 1032),
    ]
    /// Half of a phone or a tablet.
    private let windows = [Display(393, 420, 0, 30, 0, 0), Display(393, 320), Display(570, 720)]

    private func layout(
        _ core: String, _ display: Display, _ view: ScreenView = .equal, hidden: Bool = false, grip: WiiGrip? = nil
    ) -> GameScreenLayout {
        GameScreenLayout.compute(
            width: display.width, height: display.height, safe: display.safe, gestures: display.safe, density: 1,
            profile: padProfile(core: core, systemLabel: grip.map { _ in "Wii" }, grip: grip ?? .nunchuk),
            view: view, touchControlsHidden: hidden
        )
    }

    func testBothScreensAreFourToThreeAndNothingLiesOnThem() {
        for (small, display) in (phones + tablets).map({ (false, $0) }) + windows.map({ (true, $0) }) {
            for view in ScreenView.order(portrait: display.portrait) {
                let name = "\(display) \(view)"
                let layout = layout("nostyra_nds", display, view)
                XCTAssertEqual(layout.frame.screens.count, 2, name)
                for screen in layout.frame.screens {
                    XCTAssertEqual(screen.width, screen.height * 4 / 3, accuracy: 0.01, name)
                    let least: Float = small || view == .lowerLarge || view == .upperLarge ? 80 : 120
                    XCTAssertGreaterThanOrEqual(screen.width, least, name)
                    XCTAssertTrue(isIn(screen, layout.frame.game), name)
                }
                XCTAssertFalse(overlap(layout.frame.screens[0], layout.frame.screens[1]), name)
                assertControls(name, display, layout, layout.frame.screens)
            }
        }
    }

    func testControlsWithOneStickStayOutsideTheGame() {
        let cores = ["nostyra_n64", "nostyra_dreamcast", "nostyra_psp", "nostyra_gamecube"]
        let games: [(String, WiiGrip?)] = cores.map { ($0, nil) } + WiiGrip.allCases.map { ("nostyra_gamecube", $0) }
        for (core, grip) in games {
            for display in phones + tablets + windows {
                let layout = layout(core, display, grip: grip)
                XCTAssertTrue(layout.frame.screens.isEmpty)
                assertControls("\(core) \(String(describing: grip)) \(display)", display, layout, [layout.frame.game])
            }
        }
    }

    /// Under the finger that points lies the picture alone, without its black bars.
    func testAWiiRemotePointsAtTheWholePictureAndNothingElse() {
        for display in phones + tablets + windows {
            for (hidden, grip) in [(false, WiiGrip.nunchuk), (false, .remote), (true, .remote)] {
                let layout = layout("nostyra_gamecube", display, hidden: hidden, grip: grip)
                let game = layout.frame.game
                let picture = layout.frame.picture(aspect: 16.0 / 9.0)
                let name = "\(display) \(grip)"
                XCTAssertEqual(picture.width, picture.height * 16 / 9, accuracy: 0.01, name)
                XCTAssertTrue(isIn(picture, game), name)
                XCTAssertTrue(abs(picture.width - game.width) < 0.01 || abs(picture.height - game.height) < 0.01, name)
                XCTAssertEqual(picture.left - game.left, game.right - picture.right, accuracy: 0.01, name)
                XCTAssertEqual(picture.top - game.top, game.bottom - picture.bottom, accuracy: 0.01, name)
            }
        }
    }

    /// With a controller connected the pen still needs the lower screen.
    func testBothScreensAreThereWithoutTouchControls() {
        for display in phones + tablets + windows {
            for view in ScreenView.order(portrait: display.portrait) {
                let name = "\(display) \(view)"
                let hidden = layout("nostyra_nds", display, view, hidden: true)
                let shown = layout("nostyra_nds", display, view)
                XCTAssertEqual(hidden.frame.screens.count, 2, name)
                XCTAssertTrue(hidden.controls.isEmpty)
                XCTAssertGreaterThanOrEqual(hidden.frame.game.height, shown.frame.game.height - 0.01, name)
                for screen in hidden.frame.screens {
                    XCTAssertEqual(screen.width, screen.height * 4 / 3, accuracy: 0.01, name)
                }
                assertControls(name, display, hidden, hidden.frame.screens)
            }
        }
    }

    private func assertControls(_ name: String, _ display: Display, _ layout: GameScreenLayout, _ screens: [Box]) {
        let safe = display.safe
        let window = Box(
            left: safe.left, top: safe.top,
            right: Float(display.width) - safe.right, bottom: Float(display.height) - safe.bottom
        )
        for screen in screens { XCTAssertTrue(isIn(screen, window), "\(name) \(screen)") }
        for (index, item) in layout.controls.enumerated() {
            let control = item.placement.control
            XCTAssertTrue(isIn(item.box, window), "\(name) \(control) \(item.box) outside")
            for area in screens + [layout.frame.toolbar].compactMap({ $0 }) {
                XCTAssertFalse(overlap(item.box, area), "\(name) \(control) on \(area)")
            }
            for other in layout.controls.dropFirst(index + 1) {
                XCTAssertFalse(touchBoth(item, other), "\(name) \(control) on \(other.placement.control)")
            }
        }
        if let bar = layout.frame.toolbar {
            XCTAssertTrue(isIn(bar, window) && !screens.contains { overlap($0, bar) }, "\(name) toolbar")
        }
    }

    private func touchBoth(_ a: GameScreenControlLayout, _ b: GameScreenControlLayout) -> Bool {
        guard a.placement.shape == .round, b.placement.shape == .round else { return overlap(a.box, b.box) }
        let x = (a.box.left + a.box.right - b.box.left - b.box.right) / 2
        let y = (a.box.top + a.box.bottom - b.box.top - b.box.bottom) / 2
        return hypot(x, y) < (a.box.width + b.box.width) / 2 - 0.5
    }

    private func isIn(_ box: Box, _ area: Box) -> Bool {
        box.left >= area.left - 0.01 && box.top >= area.top - 0.01
            && box.right <= area.right + 0.01 && box.bottom <= area.bottom + 0.01
    }

    private func overlap(_ a: Box, _ b: Box) -> Bool {
        min(a.right, b.right) - max(a.left, b.left) > 0.01 && min(a.bottom, b.bottom) - max(a.top, b.top) > 0.01
    }

    /// The sizes that both platforms agree on.
    func testScreensHaveTheAgreedSizes() {
        func widths(_ display: Display, _ view: ScreenView) -> [Int] {
            layout("nostyra_nds", display, view).frame.screens.map { Int($0.width.rounded()) }
        }
        XCTAssertEqual(widths(phones[0], .equal), [350, 350])
        XCTAssertEqual(widths(phones[0], .full), [385, 385])
        let wide = Display(873, 393)
        XCTAssertEqual(widths(wide, .equal), [267, 267])
        XCTAssertEqual(widths(wide, .lowerLarge), [174, 361])
        XCTAssertEqual(widths(wide, .upperLarge), [361, 174])
        XCTAssertEqual(widths(Display(1152, 720), .equal), [396, 396])
        XCTAssertEqual(widths(Display(829, 690, 0, 24, 0, 24), .equal), [415, 415])
    }

    func testScreensLieInTheOrderThatTheViewSays() {
        let wide = Display(873, 393)
        func screens(_ view: ScreenView) -> [Box] { layout("nostyra_nds", wide, view).frame.screens }
        XCTAssertLessThanOrEqual(screens(.equal)[0].right, screens(.equal)[1].left + 0.01)
        XCTAssertLessThanOrEqual(screens(.lowerLarge)[1].right, screens(.lowerLarge)[0].left + 0.01)
        XCTAssertLessThanOrEqual(screens(.upperLarge)[0].right, screens(.upperLarge)[1].left + 0.01)
        let upright = layout("nostyra_nds", phones[0]).frame.screens
        XCTAssertEqual(upright[0].bottom, upright[1].top, accuracy: 0.01)
        XCTAssertEqual(upright[0].left, upright[1].left, accuracy: 0.01)
        // The rails do not move when the sizes change.
        let rails = ScreenView.order(portrait: false).map { layout("nostyra_nds", wide, $0).frame.zones }
        for zones in rails {
            for (zone, box) in zones {
                XCTAssertEqual(rails[0][zone]?.left ?? -1, box.left, accuracy: 0.01)
                XCTAssertEqual(rails[0][zone]?.top ?? -1, box.top, accuracy: 0.01)
            }
        }
    }

    func testOnlyTwoScreensPutTheControlsBelowOnAnAlmostSquareDisplay() {
        XCTAssertTrue(controlsBelow(kind: .ds, width: 829, height: 690))
        for kind in PadKind.allCases {
            XCTAssertTrue(controlsBelow(kind: kind, width: 690, height: 829))
            XCTAssertFalse(controlsBelow(kind: kind, width: 873, height: 393))
            XCTAssertFalse(controlsBelow(kind: kind, width: 1024, height: 768))
            if kind != .ds { XCTAssertFalse(controlsBelow(kind: kind, width: 829, height: 690)) }
        }
    }

    /// Beside the game the bars do not count; below it they do, also in a wide window.
    func testSafeAreaCountsWhereTheControlsAreBelow() {
        let insets = Box(left: 5, top: 24, right: 6, bottom: 20)
        let sides = Box(left: 5, top: 0, right: 6, bottom: 0)
        func used(_ kind: PadKind, _ width: Int, _ height: Int) -> Box {
            usedSafeArea(kind: kind, width: width, height: height, insets: insets)
        }
        XCTAssertEqual(used(.ds, 829, 690), insets)
        XCTAssertEqual(used(.snes, 829, 690), sides)
        for kind in PadKind.allCases {
            XCTAssertEqual(used(kind, 690, 829), insets)
            XCTAssertEqual(used(kind, 1133, 744), sides)
        }
    }

    func testSizeButtonGoesRound() {
        func round(_ portrait: Bool) -> [ScreenView] {
            Array(sequence(first: ScreenView.equal) { $0.next(portrait: portrait) }.prefix(4))
        }
        XCTAssertEqual(round(true), [.equal, .full, .equal, .full])
        XCTAssertEqual(round(false), [.equal, .lowerLarge, .upperLarge, .equal])
    }

    func testChoiceIsKeptForEachGameAndEachWayToHoldTheDevice() throws {
        let suite = "NintendoGeometryTests.\(UUID().uuidString)"
        let defaults = try XCTUnwrap(UserDefaults(suiteName: suite))
        defer { defaults.removePersistentDomain(forName: suite) }
        let zelda = GameScreenViews(statesPath: "/data/states/nds/Zelda", defaults: defaults)
        XCTAssertEqual(zelda.view(portrait: true), .equal)
        XCTAssertEqual(zelda.view(portrait: false), .equal)
        zelda.choose(.full, portrait: true)
        zelda.choose(.lowerLarge, portrait: false)
        let again = GameScreenViews(statesPath: "/moved/states/nds/Zelda", defaults: defaults)
        XCTAssertEqual(again.view(portrait: true), .full)
        XCTAssertEqual(again.view(portrait: false), .lowerLarge)
        let other = GameScreenViews(statesPath: "/data/states/nds/Mario", defaults: defaults)
        XCTAssertEqual(other.view(portrait: true), .equal)
        XCTAssertEqual(other.view(portrait: false), .equal)
        // What an orientation does not have is the default there.
        for name in [nil, "", "lowerLarge"] {
            XCTAssertEqual(ScreenView.stored(name, portrait: true), .equal)
        }
    }
}
