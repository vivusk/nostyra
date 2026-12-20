import XCTest

final class CartridgeCoresTests: XCTestCase {
    func testTwelveCartridgeSystemsRenderFramesAndAudio() async throws {
        let bundle = Bundle(for: Self.self)
        try await Task.detached {
            try Self.runCartridgeCores(testBundle: bundle)
        }.value
    }

    private static func runCartridgeCores(testBundle: Bundle) throws {
        let frameworks = try XCTUnwrap(Bundle.main.privateFrameworksURL)
        let systems: [(ext: String, core: String, batterySave: Bool)] = [
            ("nes", "mesen", true),
            ("sfc", "snes9x", true),
            ("gb", "mgba", false),
            ("gbc", "mgba", false),
            ("gba", "mgba", false),
            ("gen", "genesis_plus_gx", true),
            ("sms", "genesis_plus_gx", true),
            ("gg", "genesis_plus_gx", true),
            ("sg", "genesis_plus_gx", false),
            ("a26", "stella", false),
            ("a78", "prosystem", false),
            ("lnx", "handy", false),
        ]

        let root = FileManager.default.temporaryDirectory
            .appendingPathComponent("cartridge-cores-test-\(UUID().uuidString)")
        defer { try? FileManager.default.removeItem(at: root) }

        for entry in systems {
            let dir = root.appendingPathComponent(entry.ext)
            let saveDir = dir.appendingPathComponent("save")
            let systemDir = root.appendingPathComponent("system")
            let journalDir = dir.appendingPathComponent("journal")
            let statesDir = dir.appendingPathComponent("states")
            try FileManager.default.createDirectory(at: saveDir, withIntermediateDirectories: true)

            let coreName = "\(entry.core)_libretro"
            let coreURL = frameworks
                .appendingPathComponent("\(coreName).framework")
                .appendingPathComponent(coreName)
            let romURL = try XCTUnwrap(
                testBundle.url(forResource: "nostyra-test", withExtension: entry.ext),
                "Missing test ROM nostyra-test.\(entry.ext) in test bundle"
            )

            let saveFile = saveDir.appendingPathComponent("save.srm")
            if entry.batterySave {
                var initial = Data(count: entry.ext == "sfc" ? 2048 : (entry.ext == "nes" ? 8192 : 2))
                initial[0] = 7
                if entry.ext != "sfc" { initial[1] = 0xa5 }
                try initial.write(to: saveFile)
            }

            defer { nostyra_game_close(0, 0) }
            guard nostyra_game_open(
                coreURL.path,
                romURL.path,
                systemDir.path,
                saveDir.path,
                journalDir.path,
                statesDir.path
            ) else {
                let err = takeError() ?? "unknown error"
                XCTFail("\(entry.ext) (\(entry.core)) failed to open: \(err)")
                continue
            }

            XCTAssertGreaterThan(nostyra_game_fps(), 0, "\(entry.ext) fps")
            XCTAssertGreaterThan(nostyra_game_sample_rate(), 0, "\(entry.ext) sample rate")
            if entry.ext == "lnx" {
                XCTAssertEqual(nostyra_game_fps(), 60.0, accuracy: 0.05)
            }

            var maxWidth: UInt32 = 0
            var maxHeight: UInt32 = 0
            var totalAudioSamples = 0
            for frame in 1...300 {
                XCTAssertTrue(nostyra_game_frame(0, true, true), "\(entry.ext) failed at frame \(frame)")
                var w: UInt32 = 0
                var h: UInt32 = 0
                if nostyra_game_pixels(&w, &h) != nil {
                    maxWidth = max(maxWidth, w)
                    maxHeight = max(maxHeight, h)
                }
                var audioLen = 0
                if nostyra_game_audio(&audioLen) != nil {
                    totalAudioSamples += audioLen
                }
            }

            XCTAssertGreaterThan(maxWidth, 0, "\(entry.ext) produced no video width")
            XCTAssertGreaterThan(maxHeight, 0, "\(entry.ext) produced no video height")
            XCTAssertGreaterThan(totalAudioSamples, 0, "\(entry.ext) produced no audio samples")

            if entry.batterySave {
                XCTAssertTrue(nostyra_game_flush(), "\(entry.ext) flush failed")
                let sram = try Data(contentsOf: saveFile)
                XCTAssertEqual(sram[0], 8, "\(entry.ext) did not increment battery RAM counter")
                if entry.ext != "sfc" {
                    XCTAssertEqual(sram[1], 0xa5, "\(entry.ext) corrupted battery RAM marker")
                }
            }
        }
    }

    private static func takeError() -> String? {
        guard let ptr = nostyra_game_take_error() else { return nil }
        defer { nostyra_string_free(ptr) }
        return String(cString: ptr)
    }
}
