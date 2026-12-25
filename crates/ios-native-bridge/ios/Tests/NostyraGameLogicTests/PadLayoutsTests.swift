import XCTest
@testable import NostyraGameLogic

final class PadLayoutsTests: XCTestCase {
    func testAllLayoutsKeepTargetsInTheirZonesAndAvoidOverlap() {
        for kind in PadKind.allCases {
            for portrait in [true, false] {
                let places = padLayout(kind: kind, portrait: portrait)
                let distinctControls = Set(places.map(\.control))
                XCTAssertEqual(places.count, distinctControls.count)
                let width = portrait ? portraitWidth : railWidth
                let height = portrait ? portraitHeight : railHeight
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
