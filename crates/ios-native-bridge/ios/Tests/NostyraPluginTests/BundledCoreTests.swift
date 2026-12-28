import XCTest

final class BundledCoreTests: XCTestCase {
    func testBundledCores() async throws {
        // The physical-device XCTest runner can block when its stderr pipe fills.
        // Save the full log as a test attachment and restore stderr on every exit.
        let output = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        defer { try? FileManager.default.removeItem(at: output) }
        let log = open(output.path, O_WRONLY | O_CREAT | O_EXCL, 0o600)
        guard log >= 0 else { return XCTFail("Could not create core log") }
        defer { close(log) }
        let saved = dup(STDERR_FILENO)
        guard saved >= 0 else { return XCTFail("Could not duplicate stderr") }
        defer { close(saved) }
        guard dup2(log, STDERR_FILENO) >= 0 else { return XCTFail("Could not capture core log") }
        defer {
            dup2(saved, STDERR_FILENO)
            let attachment = XCTAttachment(contentsOfFile: output)
            attachment.lifetime = .keepAlways
            add(attachment)
        }
        // Keep UIKit responsive while one thread owns each session.
        let testBundle = Bundle(for: Self.self)
        try await SharedCoreStateTests.onGameThread { try Self.runCores(testBundle: testBundle) }
    }

    private static func runCores(testBundle: Bundle) throws {
        let frameworks = try XCTUnwrap(Bundle.main.privateFrameworksURL)
        let assets = try XCTUnwrap(Bundle.main.resourceURL).appendingPathComponent("assets/core-notices")
        let files = try FileManager.default.contentsOfDirectory(atPath: assets.path)
        XCTAssertTrue(files.contains("NOTICE.txt"))
        XCTAssertTrue(files.contains("LICENSE-Nostyra.txt"))
        XCTAssertTrue(files.contains("LICENSE-NotoSans.txt"))
        let cores = [
            ("mgba", ".gba"), ("mesen", ".nes"), ("snes9x", ".sfc"),
            ("genesis_plus_gx", ".gen"), ("stella", ".a26"), ("prosystem", ".a78"),
            ("handy", ".lnx"), ("pcsx-rearmed", "-psx.cue"),
            ("nostyra_snes", ".sfc"), ("nostyra_nes", ".nes"), ("nostyra_gb", ".gb"),
            ("nostyra_gba", ".gba"), ("nostyra_sega", ".gen"), ("nostyra_atari", ".a78"),
            ("nostyra_lynx", ".lnx"), ("nostyra_psx", "-psx.cue"),
            ("nostyra_nds", ".nds"), ("nostyra_n64", ".z64"),
            ("nostyra_dreamcast", "-dc.gdi"), ("nostyra_psp", "-psp.iso"),
            ("nostyra_gamecube", ".dol"), ("nostyra_ps2", "-ps2.iso")
        ]
        // The test host also holds the frameworks of XCTest.
        let bundled = try FileManager.default.contentsOfDirectory(atPath: frameworks.path)
            .filter { $0.hasSuffix("_libretro.framework") }
        XCTAssertEqual(bundled.sorted(), cores.map { "\($0.0)_libretro.framework" }.sorted())
        let notice = try String(contentsOf: assets.appendingPathComponent("NOTICE.txt"), encoding: .utf8)
        XCTAssertTrue(notice.contains("Nostyra cores"))
        for (id, suffix) in cores {
            // Our own cores are under the licence of the app.
            let licence = id.hasPrefix("nostyra_") ? "Nostyra" : id
            XCTAssertTrue(files.contains("LICENSE-\(licence).txt"), id)
            let name = "\(id)_libretro"
            let core = frameworks.appendingPathComponent("\(name).framework/\(name)")
            let rom = try XCTUnwrap(testBundle.resourceURL).appendingPathComponent("nostyra-test\(suffix)")
            let root = FileManager.default.temporaryDirectory.appendingPathComponent(id + UUID().uuidString)
            defer {
                nostyra_game_close(0, 0)
                try? FileManager.default.removeItem(at: root)
            }
            guard nostyra_game_open(core.path, rom.path, root.appendingPathComponent("system").path,
                                    root.appendingPathComponent("save").path,
                                    root.appendingPathComponent("journal").path,
                                    root.appendingPathComponent("states").path) else {
                if let error = nostyra_game_take_error() {
                    defer { nostyra_string_free(error) }
                    XCTFail("\(id) failed to open: \(String(cString: error))")
                } else {
                    XCTFail("\(id) failed to open")
                }
                continue
            }
            for frame in 1...600 {
                guard nostyra_game_frame(0, true, true) else {
                    return XCTFail("\(id) failed at frame \(frame)")
                }
            }
            FileHandle.standardError.write(Data("\(id) ran 600 frames\n".utf8))
        }
    }
}
