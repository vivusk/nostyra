import Foundation
import XCTest
import zlib

final class SharedCoreStateTests: XCTestCase {
    private struct Fixture {
        let core: String
        let ext: String
        let legacy: String
        let counter: UInt8?

        var path: String {
            counter == nil ? core : "\(core)/\(ext)"
        }
    }

    private static let fixtures: [Fixture] = [
        Fixture(core: "snes9x", ext: "sfc", legacy: "Beetle Supafaust", counter: nil),
        Fixture(core: "genesis_plus_gx", ext: "gen", legacy: "BlastEm", counter: 59),
        Fixture(core: "genesis_plus_gx", ext: "sms", legacy: "Gearsystem", counter: 59),
    ]

    func testSharedSlotsAndRecovery() async throws {
        let bundle = Bundle(for: Self.self)
        try await Task.detached {
            try Self.runSharedSlotsAndRecovery(testBundle: bundle)
        }.value
    }

    func testLegacyNoticeOnce() async throws {
        let bundle = Bundle(for: Self.self)
        try await Task.detached {
            try Self.runLegacyNoticeOnce(testBundle: bundle)
        }.value
    }

    func testTwoSnesCoresShareTheSaveAndKeepTheirStates() async throws {
        let bundle = Bundle(for: Self.self)
        try await Task.detached {
            try Self.runTwoSnesCoresShareTheSaveAndKeepTheirStates(testBundle: bundle)
        }.value
    }

    func testResumePointKeepsNumberedSlotsSeparate() async throws {
        let bundle = Bundle(for: Self.self)
        try await Task.detached {
            try Self.runResumePointKeepsNumberedSlotsSeparate(testBundle: bundle)
        }.value
    }

    func testNesKeepsPrivateSlots() async throws {
        let bundle = Bundle(for: Self.self)
        try await Task.detached {
            try Self.runNesKeepsPrivateSlots(testBundle: bundle)
        }.value
    }

    func testLoadsDesktopAndAndroidFixturesAndRoundTripsOnIOS() async throws {
        let bundle = Bundle(for: Self.self)
        try await Task.detached {
            try Self.runLoadsDesktopAndAndroidFixtures(testBundle: bundle)
        }.value
    }

    // MARK: - Test implementations (each runs synchronously on one thread)

    private static func runSharedSlotsAndRecovery(testBundle: Bundle) throws {
        let root = makeTempDir("shared-slots")
        defer { try? FileManager.default.removeItem(at: root) }
        let save = root.appendingPathComponent("save")

        try withSession(testBundle: testBundle, root: root, core: "snes9x", ext: "sfc") {
            XCTAssertEqual(nostyra_game_state_slot_range(), 9)
            XCTAssertEqual(try stateCall(slot: 0, load: false), 1)
            XCTAssertEqual(try stateCall(slot: 9, load: false), 0x201)

            let jsonURL = save.appendingPathComponent("slot0.json")
            let stateURL = save.appendingPathComponent("slot0.state")
            let stateSize = try XCTUnwrap(
                FileManager.default.attributesOfItem(atPath: stateURL.path)[.size] as? NSNumber
            ).int64Value
            var header = try XCTUnwrap(
                JSONSerialization.jsonObject(with: Data(contentsOf: jsonURL)) as? [String: Any]
            )
            XCTAssertEqual(header["core_name"] as? String, "Snes9x")
            XCTAssertEqual((header["state_len"] as? NSNumber)?.int64Value, stateSize)

            XCTAssertEqual(try stateCall(slot: 0, load: true), 0x201)

            header["core_version"] = "older"
            try JSONSerialization.data(withJSONObject: header).write(to: jsonURL)
            XCTAssertEqual(try stateCall(slot: 0, load: true), 0x201)

            header["core_name"] = "bsnes"
            try JSONSerialization.data(withJSONObject: header).write(to: jsonURL)
            assertRejected(reason: "bsnes")

            let junk = Data([1, 2, 3])
            try junk.write(to: stateURL)
            header["core_name"] = "Snes9x"
            header["state_len"] = junk.count
            header["state_crc32"] = crc32Value(junk)
            try JSONSerialization.data(withJSONObject: header).write(to: jsonURL)
            assertRejected(reason: "could not load")
        }
    }

    private static func runLegacyNoticeOnce(testBundle: Bundle) throws {
        for f in fixtures {
            let root = makeTempDir("legacy-notice-\(f.ext)")
            defer { try? FileManager.default.removeItem(at: root) }
            let states = root.appendingPathComponent("states")
            try FileManager.default.createDirectory(at: states, withIntermediateDirectories: true)

            let body = Data([42])
            let headerObj: [String: Any] = [
                "core_name": f.legacy,
                "core_version": "old",
                "created_at": 1,
                "state_len": body.count,
                "state_crc32": crc32Value(body),
            ]
            let headerBytes = try JSONSerialization.data(withJSONObject: headerObj)
            var sizeLE = UInt32(headerBytes.count).littleEndian
            var payload = Data("NSTYA\u{01}".utf8)
            payload.append(Data(bytes: &sizeLE, count: 4))
            payload.append(headerBytes)
            payload.append(body)

            let oldFile = states.appendingPathComponent("slot1.state")
            try payload.write(to: oldFile)

            try withSession(testBundle: testBundle, root: root, core: f.core, ext: f.ext) {
                let notice = takeStateNotice() ?? ""
                XCTAssertTrue(notice.contains(f.legacy), "Expected legacy notice containing \(f.legacy), got: \(notice)")
                XCTAssertNil(takeStateNotice())
                XCTAssertEqual(nostyra_game_state_slots(), 0)
            }
            try withSession(testBundle: testBundle, root: root, core: f.core, ext: f.ext) {
                XCTAssertNil(takeStateNotice())
            }
            XCTAssertTrue(FileManager.default.fileExists(atPath: oldFile.path))
        }
    }

    /// Switching the core of a system: one in-game save, separate states.
    private static func runTwoSnesCoresShareTheSaveAndKeepTheirStates(testBundle: Bundle) throws {
        let root = makeTempDir("two-snes-cores")
        defer { try? FileManager.default.removeItem(at: root) }
        let save = root.appendingPathComponent("save")
        let sram = save.appendingPathComponent("save.srm")
        func boots() throws -> UInt8 {
            XCTAssertTrue(nostyra_game_flush())
            return try Data(contentsOf: sram)[0]
        }
        try FileManager.default.createDirectory(at: save, withIntermediateDirectories: true)
        var initial = Data(count: 2048)
        initial[0] = 7
        try initial.write(to: sram)

        try withSession(testBundle: testBundle, root: root, core: "snes9x", ext: "sfc") {
            XCTAssertEqual(try boots(), 8)
            XCTAssertEqual(try stateCall(slot: 1, load: false), 2)
        }
        let files = ["slot1.state", "slot1.json"].map { save.appendingPathComponent($0) }
        let before = try files.map { try Data(contentsOf: $0) }
        try withSession(testBundle: testBundle, root: root, core: "nostyra_snes", ext: "sfc") {
            XCTAssertEqual(try boots(), 9)
            XCTAssertEqual(nostyra_game_state_slots(), 0)
            XCTAssertEqual(try stateCall(slot: 1, load: false), 2)
            XCTAssertEqual(try stateCall(slot: 2, load: false), 6)
        }
        XCTAssertEqual(try files.map { try Data(contentsOf: $0) }, before)
        let copy = save.appendingPathComponent("save.srm.before-import-nostyra_snes")
        XCTAssertTrue(FileManager.default.fileExists(atPath: copy.path))
        try withSession(testBundle: testBundle, root: root, core: "snes9x", ext: "sfc") {
            XCTAssertEqual(try boots(), 10)
            XCTAssertEqual(nostyra_game_state_slots(), 2)
            XCTAssertEqual(try stateCall(slot: 1, load: true), 2)
            XCTAssertEqual(try boots(), 8)
        }
        XCTAssertTrue(FileManager.default.fileExists(atPath: save.appendingPathComponent("nostyra-slot1.state").path))
    }

    private static func runResumePointKeepsNumberedSlotsSeparate(testBundle: Bundle) throws {
        let root = makeTempDir("resume-point")
        defer { try? FileManager.default.removeItem(at: root) }
        let states = root.appendingPathComponent("states")

        try withSession(testBundle: testBundle, root: root, core: "mesen", ext: "nes") {
            XCTAssertEqual(try stateCall(slot: -1, load: false), 0)
            XCTAssertTrue(FileManager.default.fileExists(atPath: states.appendingPathComponent("auto.state").path))
            XCTAssertEqual(try stateCall(slot: -1, load: true), 0)
        }
    }

    private static func runNesKeepsPrivateSlots(testBundle: Bundle) throws {
        let root = makeTempDir("nes-private-slots")
        defer { try? FileManager.default.removeItem(at: root) }
        let states = root.appendingPathComponent("states")

        try withSession(testBundle: testBundle, root: root, core: "mesen", ext: "nes") {
            XCTAssertEqual(nostyra_game_state_slot_range(), 5)
            XCTAssertEqual(try stateCall(slot: 0, load: false), 1)
            XCTAssertEqual(try stateCall(slot: 0, load: true), 1)
            XCTAssertEqual(try stateCall(slot: 1, load: false), 3)
            XCTAssertTrue(FileManager.default.fileExists(atPath: states.appendingPathComponent("slot1.state").path))
            XCTAssertEqual(try stateCall(slot: 1, load: true), 3)
        }
    }

    private static func runLoadsDesktopAndAndroidFixtures(testBundle: Bundle) throws {
        let resourceRoot = try XCTUnwrap(testBundle.resourceURL)
        for f in fixtures {
            for source in ["desktop", "android"] {
                let root = makeTempDir("fixture-\(f.core)-\(f.ext)-\(source)")
                defer { try? FileManager.default.removeItem(at: root) }
                let save = root.appendingPathComponent("save")
                try FileManager.default.createDirectory(at: save, withIntermediateDirectories: true)

                for file in ["slot1.state", "slot1.json"] {
                    let src = resourceRoot.appendingPathComponent("states/\(f.path)/\(source)/\(file)")
                    XCTAssertTrue(
                        FileManager.default.fileExists(atPath: src.path),
                        "Missing fixture \(src.path)"
                    )
                    try FileManager.default.copyItem(at: src, to: save.appendingPathComponent(file))
                }

                let initialFrames = f.counter == nil ? 60 : 1
                try withSession(testBundle: testBundle, root: root, core: f.core, ext: f.ext, frames: initialFrames) {
                    if let expectedCounter = f.counter {
                        XCTAssertNotEqual(systemRamCounter(), expectedCounter)
                        XCTAssertEqual(try stateCall(slot: 1, load: true), 2)
                        XCTAssertEqual(systemRamCounter(), expectedCounter)
                        for _ in 0..<30 {
                            XCTAssertTrue(nostyra_game_frame(0, true, false))
                        }
                        XCTAssertEqual(systemRamCounter(), expectedCounter &+ 30)

                        // Save a new state on iOS in slot 2, advance, then reload and verify counter.
                        let savedCounter = systemRamCounter()
                        XCTAssertEqual(try stateCall(slot: 2, load: false), 6)
                        for _ in 0..<15 {
                            XCTAssertTrue(nostyra_game_frame(0, true, false))
                        }
                        XCTAssertNotEqual(systemRamCounter(), savedCounter)
                        XCTAssertEqual(try stateCall(slot: 2, load: true), 6)
                        XCTAssertEqual(systemRamCounter(), savedCounter)
                        return
                    }

                    let ramURL = save.appendingPathComponent("save.srm")
                    XCTAssertTrue(nostyra_game_flush())
                    // Snes9x initializes fresh SRAM to 0x60 before the ROM increments it.
                    XCTAssertEqual(try Data(contentsOf: ramURL)[0], 0x61)
                    XCTAssertEqual(try stateCall(slot: 1, load: true), 2)
                    XCTAssertTrue(nostyra_game_flush())
                    XCTAssertEqual(try Data(contentsOf: ramURL)[0], 0x41)
                    for _ in 0..<30 {
                        XCTAssertTrue(nostyra_game_frame(0, true, false))
                    }

                    // Round-trip save and reload on iOS in slot 2.
                    XCTAssertEqual(try stateCall(slot: 2, load: false), 6)
                    XCTAssertEqual(try stateCall(slot: 2, load: true), 6)
                    XCTAssertTrue(nostyra_game_frame(0, true, false))
                }
            }
        }
    }

    // MARK: - Helpers (also used by OwnCoresTests)

    /// A session belongs to the thread that opened it, here one like that of the game screen.
    static func onGameThread(_ play: @escaping @Sendable () throws -> Void) async throws {
        try await withCheckedThrowingContinuation { (played: CheckedContinuation<Void, Error>) in
            let thread = Thread { played.resume(with: Result { try play() }) }
            thread.stackSize = GameEmulationThread.stackSize
            thread.start()
        }
    }

    static func makeTempDir(_ prefix: String) -> URL {
        FileManager.default.temporaryDirectory
            .appendingPathComponent("\(prefix)-\(UUID().uuidString)")
    }

    static func withSession(
        testBundle: Bundle,
        root: URL,
        core: String,
        ext: String,
        program: String? = nil,
        frames: Int = 8,
        check: () throws -> Void
    ) throws {
        try FileManager.default.createDirectory(at: root, withIntermediateDirectories: true)
        let romDest = root.appendingPathComponent("content.\(ext)")
        if !FileManager.default.fileExists(atPath: romDest.path) {
            let name = program ?? ["cue": "nostyra-test-psx", "gdi": "nostyra-test-dc", "iso": "nostyra-test-psp"][ext] ?? "nostyra-test"
            let romSrc = try XCTUnwrap(
                testBundle.url(forResource: name, withExtension: ext),
                "Missing test ROM \(name).\(ext)"
            )
            try FileManager.default.copyItem(at: romSrc, to: romDest)
            let tracks = [
                "cue": ["\(name).bin"],
                "gdi": ["\(name) (Track 1).bin", "\(name) (Track 2).raw", "\(name) (Track 3).bin"],
            ]
            for file in tracks[ext] ?? [] {
                let track = try XCTUnwrap(testBundle.url(forResource: file, withExtension: nil), file)
                try FileManager.default.copyItem(at: track, to: root.appendingPathComponent(file))
            }
        }
        let frameworks = try XCTUnwrap(Bundle.main.privateFrameworksURL)
        let coreName = "\(core)_libretro"
        let coreURL = frameworks
            .appendingPathComponent("\(coreName).framework")
            .appendingPathComponent(coreName)

        let systemDir = root.appendingPathComponent("system")
        let saveDir = root.appendingPathComponent("save")
        let journalDir = root.appendingPathComponent("journal")
        let statesDir = root.appendingPathComponent("states")

        defer { nostyra_game_close(0, 0) }
        let opened = nostyra_game_open(
            coreURL.path,
            romDest.path,
            systemDir.path,
            saveDir.path,
            journalDir.path,
            statesDir.path
        )
        XCTAssertTrue(opened, "Failed to open \(core) with \(ext): \(takeError() ?? "unknown")")
        for _ in 0..<frames {
            XCTAssertTrue(nostyra_game_frame(0, true, false))
        }
        try check()
    }

    static func stateCall(slot: Int32, load: Bool) throws -> Int32 {
        _ = takeError()
        let mask = nostyra_game_state(slot, load)
        if let err = takeError() {
            throw NSError(domain: "SharedCoreStateTests", code: 1, userInfo: [NSLocalizedDescriptionKey: err])
        }
        return mask
    }

    private static func assertRejected(reason: String) {
        _ = takeError()
        _ = nostyra_game_state(0, true)
        let err = takeError() ?? ""
        XCTAssertTrue(err.contains(reason), "Expected error containing '\(reason)', got '\(err)'")
        XCTAssertTrue(nostyra_game_frame(0, true, false))
    }

    private static func systemRamCounter() -> UInt8 {
        var len: Int = 0
        guard let ptr = nostyra_game_system_ram(&len), len > 0 else {
            XCTFail("Missing system RAM")
            return 0
        }
        return ptr[0]
    }

    static func takeStateNotice() -> String? {
        guard let ptr = nostyra_game_state_notice() else { return nil }
        defer { nostyra_string_free(ptr) }
        return String(cString: ptr)
    }

    private static func takeError() -> String? {
        guard let ptr = nostyra_game_take_error() else { return nil }
        defer { nostyra_string_free(ptr) }
        return String(cString: ptr)
    }

    private static func crc32Value(_ data: Data) -> UInt64 {
        let crc = data.withUnsafeBytes { buf -> uLong in
            guard let base = buf.bindMemory(to: Bytef.self).baseAddress else { return 0 }
            return crc32(0, base, uInt(buf.count))
        }
        return UInt64(crc)
    }
}
