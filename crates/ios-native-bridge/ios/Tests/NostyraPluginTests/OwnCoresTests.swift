import UIKit
import XCTest

/// Nostyra's own cores as bundled, through the same C calls as the game screen.
final class OwnCoresTests: XCTestCase {
    private typealias Host = SharedCoreStateTests

    private struct Game {
        let ext: String
        let core: String
        /// Nil: the only one with this extension.
        var program: String?
        var name: String { program ?? ext }
        /// The PlayStation 2 draws on a thread of its own, so a picture comes a few frames later;
        /// its test program never touches the sound chip.
        var isLateAndSilent: Bool { core == "nostyra_ps2" }
    }

    private static let games = [
        ("sfc", "nostyra_snes"), ("nes", "nostyra_nes"), ("gb", "nostyra_gb"), ("gbc", "nostyra_gb"),
        ("gba", "nostyra_gba"), ("gen", "nostyra_sega"), ("sms", "nostyra_sega"),
        ("gg", "nostyra_sega"), ("sg", "nostyra_sega"), ("a26", "nostyra_atari"),
        ("a78", "nostyra_atari"), ("lnx", "nostyra_lynx"), ("cue", "nostyra_psx"),
        ("nds", "nostyra_nds"), ("z64", "nostyra_n64"),
        ("gdi", "nostyra_dreamcast"), ("iso", "nostyra_psp"),
    ].map { Game(ext: $0.0, core: $0.1) } + [
        Game(ext: "iso", core: "nostyra_ps2", program: "nostyra-test-ps2"),
        Game(ext: "dol", core: "nostyra_gamecube", program: "nostyra-test"),
        Game(ext: "dol", core: "nostyra_gamecube", program: "nostyra-test-wii"),
    ]

    func testEverySystemRendersAndRestoresAState() async throws {
        try await onOneThread(Self.runEverySystemRendersAndRestoresAState)
    }

    /// The game screen plays on a thread that ends with the game; the Rust runtime of a core
    /// still has something to do then, after the core was closed.
    func testAThreadThatPlayedCanEnd() async throws {
        let bundle = Bundle(for: Self.self)
        for game in Self.games {
            let root = Host.makeTempDir("thread-\(game.name)")
            defer { try? FileManager.default.removeItem(at: root) }
            try await Host.onGameThread {
                try Host.withSession(
                    testBundle: bundle, root: root, core: game.core, ext: game.ext, program: game.program
                ) {}
            }
        }
        // The last thread ends after its answer.
        try await Task.sleep(nanoseconds: 300_000_000)
    }

    func testOnlyTwoScreensHaveAPenAndALid() async throws {
        try await onOneThread { testBundle, root in
            for (ext, core) in [("nds", "nostyra_nds"), ("z64", "nostyra_n64"), ("nes", "nostyra_nes")] {
                let directory = root.appendingPathComponent(ext)
                try Host.withSession(testBundle: testBundle, root: directory, core: core, ext: ext) {
                    let dual = ext == "nds"
                    XCTAssertEqual(nostyra_game_pen(100, 60), dual, ext)
                    XCTAssertEqual(nostyra_game_lid(true), dual, ext)
                    for _ in 0..<4 { XCTAssertTrue(nostyra_game_frame(0, true, true), ext) }
                    XCTAssertEqual(nostyra_game_lid(false), dual, ext)
                }
            }
        }
    }

    /// The core of the GameCube and the Wii: the finger points at any pixel of its picture.
    func testOnlyTheCoreOfTheWiiHasGrips() async throws {
        try await onOneThread { testBundle, root in
            try Host.withSession(
                testBundle: testBundle, root: root.appendingPathComponent("wii"), core: "nostyra_gamecube", ext: "dol",
                program: "nostyra-test-wii"
            ) {
                for grip in WiiGrip.allCases {
                    XCTAssertTrue(nostyra_game_grip(UInt32(grip.rawValue)), grip.name)
                    XCTAssertTrue(nostyra_game_pen(320, 240), grip.name)
                    XCTAssertTrue(nostyra_game_frame(1 << 15, true, true), grip.name)
                    XCTAssertTrue(nostyra_game_pen(-1, -1), grip.name)
                    XCTAssertTrue(nostyra_game_frame(0, true, true), grip.name)
                }
                XCTAssertFalse(nostyra_game_grip(UInt32(WiiGrip.allCases.count)))
                XCTAssertFalse(nostyra_game_lid(true))
            }
            for (ext, core, program) in [("nds", "nostyra_nds", nil), ("iso", "nostyra_ps2", "nostyra-test-ps2")] {
                let directory = root.appendingPathComponent(ext)
                try Host.withSession(testBundle: testBundle, root: directory, core: core, ext: ext, program: program) {
                    XCTAssertFalse(nostyra_game_grip(0), core)
                }
            }
        }
    }

    func testLynxSavesItsEepromInTheFileOfHandy() async throws {
        try await onOneThread(Self.runLynxSavesItsEepromInTheFileOfHandy)
    }

    func testStatesOfTheDefaultCoreAreNoBetaStates() async throws {
        try await onOneThread(Self.runStatesOfTheDefaultCoreAreNoBetaStates)
    }

    func testPicturesAndDatesStayWithTheirCore() async throws {
        try await onOneThread(Self.runPicturesAndDatesStayWithTheirCore)
    }

    private func onOneThread(_ test: @escaping @Sendable (Bundle, URL) throws -> Void) async throws {
        let bundle = Bundle(for: Self.self)
        try await Host.onGameThread {
            let root = Host.makeTempDir("own-cores")
            defer { try? FileManager.default.removeItem(at: root) }
            try test(bundle, root)
        }
    }

    private static func runEverySystemRendersAndRestoresAState(testBundle: Bundle, root: URL) throws {
        for game in games {
            let ext = game.name
            let directory = root.appendingPathComponent(ext)
            try Host.withSession(
                testBundle: testBundle, root: directory, core: game.core, ext: game.ext, program: game.program, frames: 120
            ) {
                XCTAssertGreaterThan(nostyra_game_fps(), 0, ext)
                XCTAssertGreaterThan(nostyra_game_sample_rate(), 0, ext)
                XCTAssertTrue(nostyra_game_frame(0, true, true), ext)
                var samples = 0
                let sound = nostyra_game_audio(&samples)
                XCTAssertTrue(game.isLateAndSilent || sound != nil && samples > 0, "\(ext) made no sound")

                XCTAssertEqual(nostyra_game_state_slot_range(), 9, ext)
                XCTAssertEqual(try Host.stateCall(slot: 1, load: false), 2, ext)
                if game.isLateAndSilent { _ = try nextPicture(ext, after: 0.1) }
                let next = try nextPicture(ext, after: game.isLateAndSilent ? 0.1 : 0)
                for _ in 0..<30 { XCTAssertTrue(nostyra_game_frame(0, true, true), ext) }
                if game.isLateAndSilent { XCTAssertNotEqual(try nextPicture(ext, after: 0.1), next, ext) }
                XCTAssertEqual(try Host.stateCall(slot: 1, load: true), 2, ext)
                var isBack = try nextPicture(ext) == next
                for _ in 0..<10 where game.isLateAndSilent && !isBack {
                    isBack = try nextPicture(ext, after: 0.05) == next
                }
                XCTAssertTrue(isBack, "\(ext) went on from another moment")
                XCTAssertEqual(nostyra_game_rewind_enable(32), ext == "sfc", ext)
            }
            for name in ["nostyra-slot1.state", "nostyra-slot1.json"] {
                XCTAssertTrue(exists(directory, "save/\(name)"), "\(ext) \(name)")
            }
            XCTAssertFalse(exists(directory, "save/slot1.state"), ext)
            XCTAssertFalse(exists(directory, "states/slot1.state"), ext)
        }
    }

    /// The test ROM never writes its EEPROM, but a state of this core holds the contents.
    private static func runLynxSavesItsEepromInTheFileOfHandy(testBundle: Bundle, root: URL) throws {
        let eeprom = root.appendingPathComponent("save/content.eeprom")
        let first = Data((0..<128).map { UInt8($0 * 3 % 256) ^ 1 })
        let second = Data((0..<128).map { UInt8(200 - $0) })
        func lynx(_ check: () throws -> Void) throws {
            try Host.withSession(testBundle: testBundle, root: root, core: "nostyra_lynx", ext: "lnx", check: check)
        }
        func restored(from slot: Int32) throws {
            try second.write(to: eeprom)
            try lynx {
                _ = try Host.stateCall(slot: slot, load: true)
                XCTAssertTrue(nostyra_game_flush())
            }
            XCTAssertEqual(try Data(contentsOf: eeprom), first, "slot \(slot)")
        }
        try FileManager.default.createDirectory(
            at: eeprom.deletingLastPathComponent(), withIntermediateDirectories: true)
        try first.write(to: eeprom)
        try lynx { _ = try Host.stateCall(slot: 1, load: false) }
        try restored(from: 1)
        // Opened again, the core has what the file says: a new state brings it back, too.
        try lynx { _ = try Host.stateCall(slot: 2, load: false) }
        try restored(from: 2)
        XCTAssertFalse(exists(root, "save/save.srm"))
    }

    private static func runStatesOfTheDefaultCoreAreNoBetaStates(testBundle: Bundle, root: URL) throws {
        let old = root.appendingPathComponent("states/slot1.state")
        try Host.withSession(testBundle: testBundle, root: root, core: "mesen", ext: "nes") {
            XCTAssertEqual(try Host.stateCall(slot: 1, load: false), 2)
        }
        let container = try Data(contentsOf: old)
        try Host.withSession(testBundle: testBundle, root: root, core: "nostyra_nes", ext: "nes") {
            XCTAssertNil(Host.takeStateNotice())
            XCTAssertEqual(nostyra_game_state_slots(), 0)
        }
        XCTAssertEqual(try FileManager.default.contentsOfDirectory(atPath: root.path + "/states"), ["slot1.state"])
        XCTAssertEqual(try Data(contentsOf: old), container)
    }

    /// One save folder, two cores: the picture and the date in the slot list belong to the
    /// state of the core that plays.
    private static func runPicturesAndDatesStayWithTheirCore(testBundle: Bundle, root: URL) throws {
        let save = root.appendingPathComponent("save")
        let suite = "own-cores-test-\(UUID().uuidString)"
        let defaults = try XCTUnwrap(UserDefaults(suiteName: suite))
        defer { defaults.removePersistentDomain(forName: suite) }

        func savesPictures(core: String, prefix: String, stateDate: Date) throws {
            try Host.withSession(testBundle: testBundle, root: root, core: core, ext: "sfc") {
                let states = GameStateCommands(statesPath: root.path + "/states", defaults: defaults)
                states.refresh()
                XCTAssertFalse(states.slotEntries().contains { $0.saved }, core)
                var width: UInt32 = 0
                var height: UInt32 = 0
                let pixels = try XCTUnwrap(nostyra_game_pixels(&width, &height))
                states.rememberFrame(pixels: pixels, width: Int(width), height: Int(height))
                try states.save(slot: 1)
                try states.save(slot: GameStateCommands.resumeSlot)

                try FileManager.default.setAttributes(
                    [.modificationDate: stateDate],
                    ofItemAtPath: save.appendingPathComponent("\(prefix)slot1.state").path)
                let entry = try XCTUnwrap(states.slotEntries().first { $0.slot == 1 })
                XCTAssertTrue(entry.saved, core)
                XCTAssertEqual(entry.modifiedDate, stateDate, core)
                XCTAssertEqual(entry.thumbnailURL?.lastPathComponent, "\(prefix)slot1.png")
                XCTAssertEqual(states.slotEntries().filter { $0.thumbnailURL != nil }.count, 1, core)
                for name in ["slot1", "auto"] {
                    let picture = save.appendingPathComponent("\(prefix)\(name).png")
                    XCTAssertNotNil(UIImage(contentsOfFile: picture.path), picture.lastPathComponent)
                }
            }
        }

        try savesPictures(core: "snes9x", prefix: "", stateDate: Date(timeIntervalSince1970: 1_000_000_000))
        // Recognisable contents instead of a picture that may look the same.
        let pictures = ["slot1.png", "auto.png"].map { save.appendingPathComponent($0) }
        for picture in pictures { try Data(picture.lastPathComponent.utf8).write(to: picture) }
        try savesPictures(
            core: "nostyra_snes", prefix: "nostyra-", stateDate: Date(timeIntervalSince1970: 1_100_000_000))
        for picture in pictures {
            XCTAssertEqual(try Data(contentsOf: picture), Data(picture.lastPathComponent.utf8))
        }
    }

    private static func nextPicture(_ ext: String, after pause: TimeInterval = 0) throws -> [UInt32] {
        if pause > 0 { Thread.sleep(forTimeInterval: pause) }
        XCTAssertTrue(nostyra_game_frame(0, true, true), ext)
        var width: UInt32 = 0
        var height: UInt32 = 0
        let pixels = try XCTUnwrap(nostyra_game_pixels(&width, &height), "\(ext) did not render")
        XCTAssertGreaterThan(width * height, 0, ext)
        return Array(UnsafeBufferPointer(start: pixels, count: Int(width * height)))
    }

    private static func exists(_ directory: URL, _ name: String) -> Bool {
        FileManager.default.fileExists(atPath: directory.appendingPathComponent(name).path)
    }
}
