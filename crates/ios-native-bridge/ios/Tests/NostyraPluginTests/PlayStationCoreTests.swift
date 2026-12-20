import Foundation
import XCTest

final class PlayStationCoreTests: XCTestCase {
    func testInterlacedFramesKeepPlayStationAspectRatio() {
        let bounds = gameFrameBounds(
            frameWidth: 320,
            frameHeight: 480,
            viewWidth: 1080,
            viewHeight: 1300,
            fillHeight: false,
            displayAspect: 4.0 / 3.0
        )
        XCTAssertEqual(bounds.width / bounds.height, 4.0 / 3.0, accuracy: 0.001)
    }

    func testDualShockModeKeepsDigitalButtonsAndStates() async throws {
        let bundle = Bundle(for: Self.self)
        try await Task.detached {
            try Self.runDualShockModeKeepsDigitalButtonsAndStates(testBundle: bundle)
        }.value
    }

    func testPackagedCoreRendersDiscAndPersistsState() async throws {
        let bundle = Bundle(for: Self.self)
        try await Task.detached {
            try Self.runPackagedCoreRendersDiscAndPersistsState(testBundle: bundle)
        }.value
    }

    // MARK: - Test implementations

    private static func runDualShockModeKeepsDigitalButtonsAndStates(testBundle: Bundle) throws {
        let root = FileManager.default.temporaryDirectory
            .appendingPathComponent("ps1-dualshock-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: root, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: root) }

        try copyTestDisc(from: testBundle, to: root)
        let coreURL = try psxCoreURL()

        defer { nostyra_game_close(0, 0) }
        XCTAssertTrue(nostyra_game_open(
            coreURL.path,
            root.appendingPathComponent("nostyra-test-psx.cue").path,
            root.appendingPathComponent("system").path,
            root.appendingPathComponent("save").path,
            root.appendingPathComponent("journal").path,
            root.appendingPathComponent("states").path
        ), "Failed to open PS1 core: \(takeError() ?? "unknown")")

        for _ in 0..<90 {
            XCTAssertTrue(nostyra_game_frame(0, true, false))
        }
        XCTAssertEqual(try stateCall(slot: 1, load: false), 2)
        XCTAssertTrue(nostyra_game_analog_pad(true))
        nostyra_game_sticks(32767, -32767, 0, 0)
        XCTAssertTrue(crossTurnsFrameGreen(), "Cross did not reach the DualShock")
        assertCoreEnabledAnalog()

        for _ in 0..<4 {
            XCTAssertTrue(nostyra_game_frame(0, true, false))
        }
        XCTAssertFalse(framesHaveGreen(buttons: 0, frames: 1), "Releasing Cross did not clear green")

        XCTAssertEqual(try stateCall(slot: 2, load: false), 6)
        XCTAssertEqual(try stateCall(slot: 1, load: true), 6)
        XCTAssertTrue(crossTurnsFrameGreen(), "Cross did not reach the DualShock after restoring a digital state")
        assertCoreEnabledAnalog()

        XCTAssertTrue(nostyra_game_analog_pad(false))
        XCTAssertEqual(try stateCall(slot: 2, load: true), 6)
        XCTAssertTrue(crossTurnsFrameGreen(), "Cross did not reach the digital pad after restoring a DualShock state")
    }

    private static func runPackagedCoreRendersDiscAndPersistsState(testBundle: Bundle) throws {
        let root = FileManager.default.temporaryDirectory
            .appendingPathComponent("ps1-test-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: root, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: root) }

        try copyTestDisc(from: testBundle, to: root)
        let coreURL = try psxCoreURL()

        for (ext, frameCount) in [("cue", 600), ("bin", 90)] {
            let romURL: URL
            if ext == "bin" {
                let standalone = root.appendingPathComponent("standalone.bin")
                try FileManager.default.copyItem(
                    at: root.appendingPathComponent("nostyra-test-psx.bin"),
                    to: standalone
                )
                romURL = standalone
            } else {
                romURL = root.appendingPathComponent("nostyra-test-psx.cue")
            }

            defer { nostyra_game_close(0, 0) }
            XCTAssertTrue(nostyra_game_open(
                coreURL.path,
                romURL.path,
                root.appendingPathComponent("system").path,
                root.appendingPathComponent("save-\(ext)").path,
                root.appendingPathComponent("journal-\(ext)").path,
                root.appendingPathComponent("states-\(ext)").path
            ), "Failed to open PS1 \(ext): \(takeError() ?? "unknown")")

            var rendered = false
            for frame in 1...frameCount {
                XCTAssertTrue(nostyra_game_frame(0, true, true), "\(ext) failed at frame \(frame)")
                var w: UInt32 = 0
                var h: UInt32 = 0
                if let pixels = nostyra_game_pixels(&w, &h), w > 0, h > 0 {
                    let count = Int(w * h)
                    let buffer = UnsafeBufferPointer(start: pixels, count: count)
                    if buffer.contains(where: { $0 != 0xff000000 }) {
                        rendered = true
                    }
                }
            }
            XCTAssertTrue(rendered, "\(ext) did not render the test game")
            XCTAssertTrue(nostyra_game_flush())
            XCTAssertEqual(try stateCall(slot: 1, load: false), 2)
            XCTAssertEqual(try stateCall(slot: 1, load: true), 2)
        }
    }

    // MARK: - Helpers

    private static func psxCoreURL() throws -> URL {
        let frameworks = try XCTUnwrap(Bundle.main.privateFrameworksURL)
        return frameworks
            .appendingPathComponent("pcsx-rearmed_libretro.framework")
            .appendingPathComponent("pcsx-rearmed_libretro")
    }

    private static func copyTestDisc(from testBundle: Bundle, to root: URL) throws {
        for ext in ["cue", "bin"] {
            let src = try XCTUnwrap(
                testBundle.url(forResource: "nostyra-test-psx", withExtension: ext),
                "Missing nostyra-test-psx.\(ext) in test bundle"
            )
            try FileManager.default.copyItem(at: src, to: root.appendingPathComponent("nostyra-test-psx.\(ext)"))
        }
    }

    private static func assertCoreEnabledAnalog() {
        let messages = takeCoreMessages()
        XCTAssertTrue(
            messages.split(separator: "\n").contains("ANALOG ON"),
            "Core did not confirm analog mode: \(messages)"
        )
    }

    // The core simulates a 32-frame disconnect on a port change.
    private static func crossTurnsFrameGreen() -> Bool {
        framesHaveGreen(buttons: 1, frames: 90)
    }

    private static func framesHaveGreen(buttons: UInt32, frames: Int) -> Bool {
        var green = false
        for _ in 0..<frames {
            guard nostyra_game_frame(buttons, true, false) else { continue }
            var w: UInt32 = 0
            var h: UInt32 = 0
            if let pixels = nostyra_game_pixels(&w, &h), w > 0, h > 0 {
                let buf = UnsafeBufferPointer(start: pixels, count: Int(w * h))
                if buf.contains(where: { ($0 & 0x0000ff00) != 0 }) {
                    green = true
                }
            }
        }
        return green
    }

    private static func stateCall(slot: Int32, load: Bool) throws -> Int32 {
        _ = takeError()
        let mask = nostyra_game_state(slot, load)
        if let err = takeError() {
            throw NSError(domain: "PlayStationCoreTests", code: 1, userInfo: [NSLocalizedDescriptionKey: err])
        }
        return mask
    }

    private static func takeCoreMessages() -> String {
        guard let ptr = nostyra_game_take_core_messages() else { return "" }
        defer { nostyra_string_free(ptr) }
        return String(cString: ptr)
    }

    private static func takeError() -> String? {
        guard let ptr = nostyra_game_take_error() else { return nil }
        defer { nostyra_string_free(ptr) }
        return String(cString: ptr)
    }
}
