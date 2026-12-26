import XCTest
@testable import NostyraGameLogic

final class PadLayoutsTests: XCTestCase {
    func testAllLayoutsKeepTargetsInTheirZonesAndAvoidOverlap() {
        for kind in PadKind.allCases {
            for (portrait, view) in [true, false].flatMap({ way in ScreenView.order(portrait: way).map { (way, $0) } }) {
                let places = padLayout(kind: kind, portrait: portrait, view: view)
                let distinctControls = Set(places.map(\.control))
                XCTAssertEqual(places.count, distinctControls.count)
                let width = portrait ? portraitWidth : railWidth
                let below = kind != .ds ? portraitHeight : view == .full ? dualFullHeight : dualPortraitHeight
                let height = portrait ? below : railHeight
                for (index, place) in places.enumerated() {
                    let box = hitBox(place)
                    let minHeight: Float = (kind == .ps1 && portrait && (place.control == .select || place.control == .start)) ? 40 : 44
                    XCTAssertTrue(
                        box.width >= 44 && box.height >= minHeight,
                        "\(kind) \(portrait) \(place.control): \(box)"
                    )
                    XCTAssertTrue(
                        box.left >= 0 && box.top >= 0 && box.right <= width && box.bottom <= height,
                        "\(kind) \(portrait) \(place.control) out of bounds: \(box)"
                    )
                    for other in places.dropFirst(index + 1) where other.zone == place.zone {
                        XCTAssertFalse(
                            overlap(place, other),
                            "\(kind) \(portrait) \(place.control) overlaps \(other.control)"
                        )
                    }
                }
            }
        }
    }

    func testPlayStationTriggersAreBuiltAndPlacedInBothOrientations() {
        let ps1 = padProfile(core: "pcsx-rearmed", systemLabel: nil)
        let snes = padProfile(core: "snes9x", systemLabel: nil)
        for trigger in [PadControl.l2, .r2] {
            XCTAssertTrue(ps1.controls.contains(trigger))
            XCTAssertNotNil(trigger.bit)
            XCTAssertFalse(snes.controls.contains(trigger))
            for portrait in [false, true] {
                XCTAssertTrue(padLayout(kind: ps1.kind, portrait: portrait).contains { $0.control == trigger })
            }
        }
    }

    func testNintendoPadsHaveEveryButtonOfTheirConsole() {
        func bits(_ kind: PadKind, _ portrait: Bool, _ view: ScreenView = .equal) -> [Int] {
            padLayout(kind: kind, portrait: portrait, view: view).compactMap(\.control.bit).sorted()
        }
        let microphone = 14
        for view in [ScreenView.equal, .full] {
            XCTAssertEqual(bits(.ds, true, view), [0, 1, 2, 3, 8, 9, 10, 11])
        }
        XCTAssertEqual(bits(.ds, false), [0, 1, 2, 3, 8, 9, 10, 11, microphone])
        for portrait in [true, false] {
            // A, B, Start, L, R, Z and the C buttons above a RetroPad.
            XCTAssertEqual(bits(.n64, portrait), [0, 1, 3, 10, 11, 12, 16, 17, 18, 19])
            let places = padLayout(kind: .n64, portrait: portrait)
            XCTAssertTrue(places.contains { $0.control == .stickL } && places.contains { $0.control == .dpad })
            // Z, the stick and a C button at once: two thumbs and a finger.
            XCTAssertTrue(places.contains { $0.control == .l2 && ($0.zone == .leftRail || portrait && $0.x == 0) })
        }
        XCTAssertEqual([PadControl.l2, .b, .y].map { $0.label(for: .n64) }, ["Z", "A", "B"])
    }

    func testDreamcastPadHasEveryButtonWhereTheConsoleHasIt() throws {
        for portrait in [true, false] {
            let places = padLayout(kind: .dreamcast, portrait: portrait)
            // A, X, Start, B, Y and the triggers. There is no Select.
            XCTAssertEqual(places.compactMap(\.control.bit).sorted(), [0, 1, 3, 8, 9, 12, 13])
            XCTAssertTrue(places.contains { $0.control == .stickL } && places.contains { $0.control == .dpad })
            func place(_ label: String) throws -> Placement {
                try XCTUnwrap(places.first { $0.control.bit != nil && $0.control.label(for: .dreamcast) == label })
            }
            let (a, b, x, y) = (try place("A"), try place("B"), try place("X"), try place("Y"))
            XCTAssertTrue(y.y < x.y && x.y == b.y && b.y < a.y)
            XCTAssertTrue(x.x < a.x && a.x == y.x && a.x < b.x)
            XCTAssertEqual([a, b, x, y].map(\.control), [.b, .a, .y, .x])
            let colors = [a, b, x, y].map {
                GameScreenLayout.styleSpec(for: $0, unit: 1, portrait: portrait, kind: .dreamcast).labelColor
            }
            XCTAssertEqual(colors, [0xffff8f8f, 0xff8fa8ff, 0xfff5c86b, 0xff7fd7a8])
        }
    }

    func testEveryControlOfEveryLayoutHasAView() {
        for kind in PadKind.allCases {
            for (portrait, view) in [true, false].flatMap({ way in ScreenView.order(portrait: way).map { (way, $0) } }) {
                let placed = Set(padLayout(kind: kind, portrait: portrait, view: view).map(\.control))
                XCTAssertTrue(placed.isSubset(of: PadProfile(kind: kind, label: nil, accent: 0, displayAspect: nil).controls), "\(kind) \(portrait) \(view)")
            }
        }
    }

    func testEachNintendoCoreHasItsOwnPad() {
        for name in ["nostyra_nds", "/Frameworks/nostyra_nds_libretro.framework/nostyra_nds_libretro"] {
            let ds = padProfile(core: name, systemLabel: "NDS")
            XCTAssertEqual(ds.kind, .ds)
            XCTAssertNil(ds.displayAspect)
        }
        let n64 = padProfile(core: "nostyra_n64", systemLabel: "N64")
        XCTAssertEqual(n64.kind, .n64)
        XCTAssertEqual(n64.displayAspect ?? 0, 4.0 / 3.0, accuracy: 0.001)
        let dreamcast = padProfile(core: "nostyra_dreamcast", systemLabel: "DC")
        XCTAssertEqual(dreamcast.kind, .dreamcast)
        XCTAssertEqual(dreamcast.displayAspect ?? 0, 4.0 / 3.0, accuracy: 0.001)
    }

    func testPadProfileMapsCoreIdsAndPaths() {
        let snes = padProfile(core: "snes9x", systemLabel: "SNES")
        XCTAssertEqual(snes.kind, .snes)
        XCTAssertEqual(snes.label, "SNES")
        XCTAssertEqual(snes.displayAspect ?? 0, 4.0 / 3.0, accuracy: 0.001)

        let ps1 = padProfile(core: "pcsx-rearmed", systemLabel: "PS1")
        XCTAssertEqual(ps1.kind, .ps1)
        XCTAssertEqual(ps1.displayAspect ?? 0, 4.0 / 3.0, accuracy: 0.001)

        let gba = padProfile(core: "mgba", systemLabel: "GBA")
        XCTAssertEqual(gba.kind, .snes)
        XCTAssertNil(gba.displayAspect)

        let ps1Path = padProfile(core: "/Frameworks/pcsx-rearmed_libretro.framework/pcsx-rearmed_libretro", systemLabel: " ")
        XCTAssertEqual(ps1Path.kind, .ps1)
        XCTAssertNil(ps1Path.label)
    }

    func testBothPlayStationCoresHaveTheSamePadAndScreen() {
        let expected = padProfile(core: "pcsx-rearmed", systemLabel: "PS1")
        for name in ["nostyra_psx", "/Frameworks/nostyra_psx_libretro.framework/nostyra_psx_libretro"] {
            XCTAssertEqual(padProfile(core: name, systemLabel: "PS1"), expected, name)
        }
    }

    func testBothSnesCoresFillAFourToThreeScreenAndOtherCoresDoNot() {
        for core in ["snes9x", "nostyra_snes"] {
            for name in [core, "/Frameworks/\(core)_libretro.framework/\(core)_libretro"] {
                let profile = padProfile(core: name, systemLabel: nil)
                XCTAssertEqual(profile.kind, .snes, name)
                XCTAssertEqual(profile.displayAspect ?? 0, 4.0 / 3.0, accuracy: 0.001, name)
            }
        }
        for core in ["mesen", "nostyra_nes", "nostyra_gba", "nostyra_lynx"] {
            XCTAssertNil(padProfile(core: core, systemLabel: nil).displayAspect, core)
        }
    }

    private func hitBox(_ place: Placement) -> Box {
        Box(left: place.x, top: place.y - place.hitPadY, right: place.x + place.w, bottom: place.y + place.h + place.hitPadY)
    }

    private func overlap(_ a: Placement, _ b: Placement) -> Bool {
        if a.shape == .round && b.shape == .round {
            return hypot(a.x + a.w / 2 - b.x - b.w / 2, a.y + a.h / 2 - b.y - b.h / 2) < (a.w + b.w) / 2
        }
        let first = hitBox(a)
        let second = hitBox(b)
        return first.left < second.right && second.left < first.right
            && first.top < second.bottom && second.top < first.bottom
    }
}
