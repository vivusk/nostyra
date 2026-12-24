import XCTest

final class GameLifecycleTests: XCTestCase {
    func testInitialSaveFlushForeignCloseAndReadOnlyRetry() async throws {
        let bundle = Bundle(for: Self.self)
        try await Task.detached {
            try Self.runReadOnlyRetryScenario(testBundle: bundle)
        }.value
    }

    func testInterruptedCheckpointReportsRecoveredOnNextOpen() async throws {
        let bundle = Bundle(for: Self.self)
        try await Task.detached {
            try Self.runRecoveryScenario(testBundle: bundle)
        }.value
    }

    private static func runReadOnlyRetryScenario(testBundle: Bundle) throws {
        let frameworks = try XCTUnwrap(Bundle.main.privateFrameworksURL)
        let coreURL = frameworks.appendingPathComponent("mesen_libretro.framework/mesen_libretro")
        let romURL = try XCTUnwrap(testBundle.url(forResource: "nostyra-test", withExtension: "nes"))

        let root = FileManager.default.temporaryDirectory
            .appendingPathComponent("game-lifecycle-test-\(UUID().uuidString)")
        let saveDir = root.appendingPathComponent("save")
        let systemDir = root.appendingPathComponent("system")
        let journalDir = root.appendingPathComponent("journal")
        let statesDir = root.appendingPathComponent("states")
        try FileManager.default.createDirectory(at: saveDir, withIntermediateDirectories: true)

        defer {
            try? FileManager.default.setAttributes([.posixPermissions: 0o755], ofItemAtPath: saveDir.path)
            try? FileManager.default.removeItem(at: root)
        }

        let saveFile = saveDir.appendingPathComponent("save.srm")
        var initial = Data(count: 8192)
        initial[0] = 7
        initial[1] = 0xa5
        try initial.write(to: saveFile)

        // Make save directory read-only before opening so checkpoint/flush fails.
        try FileManager.default.setAttributes([.posixPermissions: 0o555], ofItemAtPath: saveDir.path)

        defer { nostyra_game_close(0, 0) }
        XCTAssertTrue(nostyra_game_open(
            coreURL.path,
            romURL.path,
            systemDir.path,
            saveDir.path,
            journalDir.path,
            statesDir.path
        ))
        XCTAssertFalse(nostyra_game_recovered())

        // Run enough frames for the NES test ROM to increment battery RAM.
        for _ in 0..<30 {
            XCTAssertTrue(nostyra_game_frame(0, true, true))
        }

        // An unrelated thread must not close or unload the active session.
        let foreignDone = DispatchSemaphore(value: 0)
        Thread.detachNewThread {
            nostyra_game_close(0, 0)
            foreignDone.signal()
        }
        foreignDone.wait()
        XCTAssertTrue(nostyra_game_frame(0, true, true))

        // Flush fails while saveDir is read-only and leaves save.srm untouched.
        XCTAssertFalse(nostyra_game_flush())
        if let err = nostyra_game_take_error() {
            nostyra_string_free(err)
        } else {
            XCTFail("Expected error message after failed flush")
        }
        XCTAssertEqual(try Data(contentsOf: saveFile), initial)

        // Restore write permissions and retry flush: dirty SRAM persists.
        try FileManager.default.setAttributes([.posixPermissions: 0o755], ofItemAtPath: saveDir.path)
        XCTAssertTrue(nostyra_game_flush())
        XCTAssertNil(nostyra_game_take_error())

        let updated = try Data(contentsOf: saveFile)
        XCTAssertEqual(updated[0], 8)
        XCTAssertEqual(updated[1], 0xa5)
    }

    private static func runRecoveryScenario(testBundle: Bundle) throws {
        let frameworks = try XCTUnwrap(Bundle.main.privateFrameworksURL)
        let coreURL = frameworks.appendingPathComponent("mesen_libretro.framework/mesen_libretro")
        let romURL = try XCTUnwrap(testBundle.url(forResource: "nostyra-test", withExtension: "nes"))

        let root = FileManager.default.temporaryDirectory
            .appendingPathComponent("game-recovery-test-\(UUID().uuidString)")
        let saveDir = root.appendingPathComponent("save")
        let systemDir = root.appendingPathComponent("system")
        let journalDir = root.appendingPathComponent("journal")
        let statesDir = root.appendingPathComponent("states")
        try FileManager.default.createDirectory(at: saveDir, withIntermediateDirectories: true)
        try FileManager.default.createDirectory(at: journalDir, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: root) }

        // Simulate an interrupted checkpoint: the marker says that the journal holds the
        // whole save.srm (and that there was no clock), save/ has another one.
        var oldSave = Data(count: 8192)
        oldSave[0] = 3
        oldSave[1] = 0xa5
        try oldSave.write(to: saveDir.appendingPathComponent("save.srm"))

        var journalSave = Data(count: 8192)
        journalSave[0] = 10
        journalSave[1] = 0xa5
        try journalSave.write(to: journalDir.appendingPathComponent("save.srm"))
        // The marker of the first app versions: one byte each for save.srm and rtc.bin.
        try Data([1, 0]).write(to: journalDir.appendingPathComponent("pending"))

        defer { nostyra_game_close(0, 0) }
        XCTAssertTrue(nostyra_game_open(
            coreURL.path,
            romURL.path,
            systemDir.path,
            saveDir.path,
            journalDir.path,
            statesDir.path
        ))
        XCTAssertTrue(nostyra_game_recovered(), "Expected recovery flag when journal had pending save")

        for _ in 0..<30 {
            XCTAssertTrue(nostyra_game_frame(0, true, true))
        }
        XCTAssertTrue(nostyra_game_flush())

        let persisted = try Data(contentsOf: saveDir.appendingPathComponent("save.srm"))
        XCTAssertEqual(persisted[0], 11, "Recovered save (10) should increment to 11 after boot")
        XCTAssertEqual(persisted[1], 0xa5)
    }
}
