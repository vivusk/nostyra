import XCTest
@testable import NostyraGameLogic

/// The pads of the GameCube, the Wii and the PlayStation 2.
final class WiiAndPs2PadTests: XCTestCase {
    private func bits(_ kind: PadKind, _ portrait: Bool) -> [Int] {
        padLayout(kind: kind, portrait: portrait).compactMap(\.control.bit).sorted()
    }

    /// What stands on the button with each bit.
    private func labels(_ kind: PadKind, _ portrait: Bool) -> [Int: String] {
        let buttons = padLayout(kind: kind, portrait: portrait).map(\.control).filter { $0.bit != nil }
        return Dictionary(uniqueKeysWithValues: buttons.map { ($0.bit ?? -1, $0.label(for: kind)) })
    }

    private func sticks(_ kind: PadKind, _ portrait: Bool) -> [String] {
        padLayout(kind: kind, portrait: portrait).map(\.control)
            .filter { $0 == .stickL || $0 == .stickR }.map { "\($0) \($0.label(for: kind))" }.sorted()
    }

    func testTheWiiAndTheGameCubeShareACoreButNotAPad() {
        for core in ["nostyra_gamecube", "/Frameworks/nostyra_gamecube_libretro.framework/nostyra_gamecube_libretro"] {
            for label in ["GC", "", "wii", "Nintendo Wii U", nil] {
                for grip in WiiGrip.allCases {
                    let profile = padProfile(core: core, systemLabel: label, grip: grip)
                    XCTAssertEqual(profile.kind, .gameCube, "\(label ?? "none")")
                    XCTAssertNil(profile.grip)
                    XCTAssertEqual(profile.displayAspect ?? 0, 4.0 / 3.0, accuracy: 0.001)
                }
            }
            let kinds = WiiGrip.allCases.map { grip -> PadKind in
                let profile = padProfile(core: core, systemLabel: "Wii", grip: grip)
                XCTAssertEqual(profile.grip, grip)
                XCTAssertEqual(profile.displayAspect ?? 0, 16.0 / 9.0, accuracy: 0.001)
                XCTAssertTrue(profile.kind.sticksAlwaysOn)
                return profile.kind
            }
            XCTAssertEqual(kinds, [.wiiNunchuk, .wiiRemote, .wiiSideways, .gameCube])
            XCTAssertEqual(padProfile(core: core, systemLabel: "Wii").grip, .nunchuk)
        }
        // The label alone makes no Wii.
        XCTAssertNil(padProfile(core: "nostyra_n64", systemLabel: "Wii", grip: .remote).grip)
    }

    func testPs2HasThePadOfThePs1WithSticksThatAreAlwaysOn() {
        let ps1 = padProfile(core: "nostyra_psx", systemLabel: "PS2")
        for core in ["nostyra_ps2", "/Frameworks/nostyra_ps2_libretro.framework/nostyra_ps2_libretro"] {
            let ps2 = padProfile(core: core, systemLabel: "PS2")
            XCTAssertEqual(ps2.kind, .ps2)
            XCTAssertEqual(ps2.accent, ps1.accent)
            XCTAssertEqual(ps2.displayAspect, ps1.displayAspect)
            XCTAssertEqual(ps2.controls, ps1.controls)
            XCTAssertTrue(ps2.kind.sticksAlwaysOn && !ps1.kind.sticksAlwaysOn)
            XCTAssertTrue(ps2.kind.sticksClick && ps1.kind.sticksClick)
        }
        for portrait in [true, false] {
            let places = padLayout(kind: .ps2, portrait: portrait)
            XCTAssertEqual(places, padLayout(kind: .ps1, portrait: portrait))
            for place in places {
                XCTAssertEqual(place.control.label(for: .ps2), place.control.label(for: .ps1))
                XCTAssertEqual(place.control.spokenLabel(for: .ps2), place.control.spokenLabel(for: .ps1))
                XCTAssertEqual(
                    GameScreenLayout.styleSpec(for: place, unit: 1, portrait: portrait, kind: .ps2),
                    GameScreenLayout.styleSpec(for: place, unit: 1, portrait: portrait, kind: .ps1)
                )
            }
        }
    }

    func testGameCubePadHasEveryButtonAroundALargeA() throws {
        for portrait in [true, false] {
            // There is no Select.
            XCTAssertEqual(labels(.gameCube, portrait), [
                0: "B", 1: "Y", 3: "Start", 8: "A", 9: "X", 11: "Z", 12: "L", 13: "R",
            ])
            XCTAssertEqual(sticks(.gameCube, portrait), ["stickL ", "stickR C"])
            let places = padLayout(kind: .gameCube, portrait: portrait)
            func place(_ control: PadControl) throws -> Placement {
                try XCTUnwrap(places.first { $0.control == control })
            }
            let (a, b, x, y) = (try place(.a), try place(.b), try place(.x), try place(.y))
            func middle(_ place: Placement) -> (x: Float, y: Float) { (place.x + place.w / 2, place.y + place.h / 2) }
            XCTAssertTrue([b, x, y].allSatisfy { $0.w < a.w })
            XCTAssertTrue(middle(b).x < middle(a).x && middle(b).y > middle(a).y)
            XCTAssertTrue(middle(x).x > middle(a).x && middle(y).y < middle(a).y)
            XCTAssertEqual(
                [a, b, x, y].map { $0.control.color(for: .gameCube) }, [0xff7fd7a8, 0xffff8f8f, 0xffe9eaf2, 0xffe9eaf2]
            )
        }
    }

    /// The bits are those that the core reads in `wii/hands.rs`.
    func testEveryGripHasTheButtonsOfWhatThePlayerHolds() {
        for portrait in [true, false] {
            let remote = [0: "B", 2: "2", 3: "1", 8: "A", 10: "−", 11: "+", 13: "Shake", 15: "Home"]
            XCTAssertEqual(labels(.wiiRemote, portrait), remote)
            XCTAssertEqual(
                labels(.wiiNunchuk, portrait), remote.merging([1: "Z", 9: "C", 12: "Shake"]) { one, _ in one })
            XCTAssertEqual(labels(.wiiSideways, portrait), [
                0: "1", 1: "B", 2: "−", 3: "+", 8: "2", 9: "A", 12: "Shake", 13: "Shake", 15: "Home",
            ])
            XCTAssertEqual(sticks(.wiiNunchuk, portrait), ["stickL "])
            XCTAssertEqual(sticks(.wiiRemote, portrait), [])
            XCTAssertEqual(sticks(.wiiSideways, portrait), ["stickR Tilt"])
            for kind in [PadKind.wiiNunchuk, .wiiRemote, .wiiSideways] {
                XCTAssertTrue(padLayout(kind: kind, portrait: portrait).contains { $0.control == .dpad })
            }
        }
        XCTAssertEqual(PadControl.l2.spokenLabel(for: .wiiNunchuk), "Shake the Nunchuk")
        for kind in [PadKind.wiiNunchuk, .wiiRemote, .wiiSideways] {
            XCTAssertEqual(PadControl.r2.spokenLabel(for: kind), "Shake the Remote")
            XCTAssertEqual(PadControl.a.color(for: kind), kind.accent)
        }
    }

    /// HOME opens a menu of the console: a thumb that slides from button to button may press it
    /// as it may press Start.
    func testHomeIsAButtonAndNotAStick() {
        XCTAssertEqual(PadControl.home.bit, PadButtonBit.r3.rawValue)
        XCTAssertTrue(PadControl.home.takesSlidingFinger)
        XCTAssertFalse(bits(.gameCube, true).contains(PadButtonBit.r3.rawValue))
    }

    func testGripsGoRoundAndOnlyTwoPoint() {
        XCTAssertEqual(WiiGrip.allCases.map(\.rawValue), [0, 1, 2, 3])
        XCTAssertEqual(WiiGrip.allCases.map(\.next), [.remote, .sideways, .gameCube, .nunchuk])
        XCTAssertEqual(WiiGrip.allCases.map(\.points), [true, true, false, false])
    }

    func testTheGripIsKeptForEachGame() throws {
        let suite = "WiiAndPs2PadTests.\(UUID().uuidString)"
        let defaults = try XCTUnwrap(UserDefaults(suiteName: suite))
        defer { defaults.removePersistentDomain(forName: suite) }
        func choice(_ path: String) -> WiiGripChoice { WiiGripChoice(statesPath: path, defaults: defaults) }
        XCTAssertEqual(choice("/data/states/wii/Kart").grip, .nunchuk)
        for grip in WiiGrip.allCases {
            choice("/data/states/wii/Kart").choose(grip)
            XCTAssertEqual(choice("/moved/states/wii/Kart").grip, grip)
            XCTAssertEqual(choice("/data/states/wii/Sports").grip, .nunchuk)
        }
        // What a later version may have written.
        for value in [7, -1, "remote"] as [Any] {
            defaults.set(value, forKey: "wii-grip:wii/Kart")
            XCTAssertEqual(choice("/data/states/wii/Kart").grip, .nunchuk)
        }
    }
}
