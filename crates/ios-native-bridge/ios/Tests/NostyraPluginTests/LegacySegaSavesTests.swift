import XCTest

final class LegacySegaSavesTests: XCTestCase {
    func testPreviousBetaSaves() async throws {
        let bundle = Bundle(for: Self.self)
        try await Task.detached {
            try Self.runLegacySegaSaves(testBundle: bundle)
        }.value
    }

    private static func runLegacySegaSaves(testBundle: Bundle) throws {
        let frameworks = try XCTUnwrap(Bundle.main.privateFrameworksURL)
        let library = frameworks.appendingPathComponent("genesis_plus_gx_libretro.framework/genesis_plus_gx_libretro")
        let root = FileManager.default.temporaryDirectory
            .appendingPathComponent("legacy-sega-\(UUID().uuidString)")
        defer { try? FileManager.default.removeItem(at: root) }

        for (ext, legacyCore) in [("gen", "blastem"), ("sms", "gearsystem"), ("gg", "gearsystem")] {
            let dir = root.appendingPathComponent(ext)
            let saveDir = dir.appendingPathComponent("save")
            let systemDir = dir.appendingPathComponent("system")
            let journalDir = dir.appendingPathComponent("journal")
            let statesDir = dir.appendingPathComponent("states")
            try FileManager.default.createDirectory(at: saveDir, withIntermediateDirectories: true)

            let fixtureURL = try XCTUnwrap(
                testBundle.url(forResource: "\(legacyCore)-\(ext)", withExtension: "srm"),
                "Missing legacy save fixture \(legacyCore)-\(ext).srm"
            )
            let original = try Data(contentsOf: fixtureURL)
            let saveFile = saveDir.appendingPathComponent("save.srm")
            try original.write(to: saveFile)

            let romFixtureURL = try XCTUnwrap(
                testBundle.url(forResource: "nostyra-test", withExtension: ext),
                "Missing test ROM nostyra-test.\(ext)"
            )
            let romURL = dir.appendingPathComponent("content.\(ext)")
            try FileManager.default.copyItem(at: romFixtureURL, to: romURL)

            defer { nostyra_game_close(0, 0) }
            XCTAssertTrue(
                nostyra_game_open(
                    library.path,
                    romURL.path,
                    systemDir.path,
                    saveDir.path,
                    journalDir.path,
                    statesDir.path
                ),
                "\(ext) open failed"
            )

            var rendered = false
            for _ in 0..<8 {
                XCTAssertTrue(nostyra_game_frame(0, true, true), "\(ext) frame failed")
                var w: UInt32 = 0
                var h: UInt32 = 0
                if nostyra_game_pixels(&w, &h) != nil && w > 0 && h > 0 {
                    rendered = true
                }
            }
            XCTAssertTrue(rendered, "\(ext) did not render a frame")
            XCTAssertTrue(nostyra_game_flush(), "\(ext) flush failed")

            if ext == "gen" {
                // Only Android had a beta with BlastEm, so only Android keeps a copy (fd53b0a).
                let backup = saveDir.appendingPathComponent("save.srm.before-import-blastem")
                XCTAssertFalse(FileManager.default.fileExists(atPath: backup.path))
            } else {
                XCTAssertEqual(try Data(contentsOf: saveFile), Data([0x42, 0xa5]), "\(ext) migrated SRAM mismatch")
            }
        }
    }
}
