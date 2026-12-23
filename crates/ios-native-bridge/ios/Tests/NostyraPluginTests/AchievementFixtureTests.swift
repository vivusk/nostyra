import XCTest

final class AchievementFixtureTests: XCTestCase {
    func testCartridgeSystemsUnlockOfflineReplayOnce() async throws {
        // The physical-device XCTest runner can block when its stderr pipe fills.
        // Capture stderr to a temp file and attach it on exit, as in BundledCoreTests.
        let output = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        defer { try? FileManager.default.removeItem(at: output) }
        let log = open(output.path, O_WRONLY | O_CREAT | O_EXCL, 0o600)
        guard log >= 0 else { return XCTFail("Could not create fixture log") }
        defer { close(log) }
        let saved = dup(STDERR_FILENO)
        guard saved >= 0 else { return XCTFail("Could not duplicate stderr") }
        defer { close(saved) }
        guard dup2(log, STDERR_FILENO) >= 0 else { return XCTFail("Could not capture fixture log") }
        defer {
            dup2(saved, STDERR_FILENO)
            let attachment = XCTAttachment(contentsOfFile: output)
            attachment.lifetime = .keepAlways
            add(attachment)
        }

        let testBundle = Bundle(for: Self.self)
        let frameworks = try XCTUnwrap(Bundle.main.privateFrameworksURL)
        try await Task.detached {
            try Self.runCartridgeFixtures(testBundle: testBundle, frameworks: frameworks)
        }.value
    }

    private static func runCartridgeFixtures(testBundle: Bundle, frameworks: URL) throws {
        let temp = FileManager.default.temporaryDirectory
            .appendingPathComponent("achievements-fixture-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: temp, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: temp) }

        let resourceRoot = try XCTUnwrap(testBundle.resourceURL)
        let cases: [(system: String, ext: String, core: String)] = [
            ("nes", "nes", "mesen"),
            ("snes", "sfc", "snes9x"),
            ("gba", "gba", "mgba"),
            ("genesis", "gen", "genesis_plus_gx"),
            ("sms", "sms", "genesis_plus_gx"),
        ]

        for entry in cases {
            let rom = resourceRoot.appendingPathComponent("nostyra-test.\(entry.ext)")
            XCTAssertTrue(
                FileManager.default.fileExists(atPath: rom.path),
                "Missing test ROM for \(entry.system): \(rom.path)"
            )
            let fixtures = resourceRoot
                .appendingPathComponent("achievements")
                .appendingPathComponent(entry.system)
            XCTAssertTrue(
                FileManager.default.fileExists(
                    atPath: fixtures.appendingPathComponent("achievementsets.json").path
                ),
                "Missing achievementsets.json for \(entry.system)"
            )
            let root = temp.appendingPathComponent("root-\(entry.system)")
            let coreName = "\(entry.core)_libretro"
            let corePath = frameworks
                .appendingPathComponent("\(coreName).framework")
                .appendingPathComponent(coreName)
            XCTAssertTrue(
                FileManager.default.fileExists(atPath: corePath.path),
                "Missing core framework for \(entry.system): \(corePath.path)"
            )

            guard let raw = nostyra_test_achievement_run(
                corePath.path,
                rom.path,
                fixtures.path,
                root.path,
                entry.system
            ) else {
                XCTFail("\(entry.system): nostyra_test_achievement_run returned null")
                continue
            }
            defer { nostyra_string_free(raw) }
            let result = String(cString: raw)
            XCTAssertEqual(result, "ok", "\(entry.system): \(result)")
        }
    }

    func testCredentialsRemovedOnLogout() throws {
        let store = RaKeychainStore(
            service: "com.nostyra.launcher.test.logout.\(UUID().uuidString)",
            account: "credentials"
        )
        defer { try? store.clear() }

        try store.save(user: "FixtureUser", token: "fixture-token")
        let loaded = try XCTUnwrap(try store.load())
        XCTAssertEqual(loaded.user, "FixtureUser")
        XCTAssertEqual(loaded.token, "fixture-token")

        try store.clear()
        XCTAssertNil(try store.load())
    }
}
