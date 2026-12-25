import Foundation
import XCTest

/// What Nostyra's PlayStation core does otherwise than PCSX ReARMed, and what both share.
final class OwnPlayStationCoreTests: XCTestCase {
    private static let disc = "nostyra-test-psx.cue"
    private static let cardProgram = "nostyra-test-psx-cards.exe"
    private static let cards = ["save.srm", "pcsx-card2.mcd"]
    private static let cross: UInt32 = 1

    func testStartsWithoutABiosAndTheSticksSwitchWithoutAChord() async throws {
        try await onOneThread { bundle, root in
            try Self.withSession(bundle, root, core: "nostyra_psx", game: Self.disc) {
                Self.run(0, frames: 90)
                XCTAssertEqual(Self.take(nostyra_game_take_core_messages()) ?? "", "")
                XCTAssertFalse(nostyra_game_rewind_enable(32), "4 MB for every step")
                XCTAssertEqual(try Self.state(load: false), 2)
                for sticks in [true, false] {
                    XCTAssertTrue(nostyra_game_analog_pad(sticks))
                    nostyra_game_sticks(32767, -32767, 0, 0)
                    XCTAssertTrue(Self.crossIsGreen(), "sticks \(sticks)")
                    XCTAssertEqual(try Self.state(load: true), 2)
                    XCTAssertTrue(Self.crossIsGreen(), "sticks \(sticks) after a state")
                }
            }
        }
    }

    /// iOS may end the app after the flush at `willResignActive`: later is too late for card 2.
    ///
    /// The bundled PCSX ReARMed never writes card 2: `libretro.c` was built with a MAXPATHLEN of
    /// 1024 and `sio.c` with 256, so the second one finds no file name in `Config`. It only reads
    /// the card. When a new build of it writes 1, 2, 3, 4 on both cards, as on Android, this test
    /// has to expect that.
    func testCardsAreOnDiskAfterAFlushAndPassBetweenTheCores() async throws {
        try await onOneThread { bundle, root in
            let sessions: [(core: String, saved: [UInt8])] = [
                ("pcsx-rearmed", [1, 0]), ("nostyra_psx", [2, 1]),
                ("pcsx-rearmed", [3, 1]), ("nostyra_psx", [4, 2]),
            ]
            for (index, session) in sessions.enumerated() {
                let name = "\(session.core), session \(index + 1)"
                try Self.withSession(bundle, root, core: session.core, game: Self.cardProgram) {
                    Self.run(0, frames: 60)
                    Self.run(Self.cross, frames: 5)
                    Self.run(0, frames: 60)
                    XCTAssertTrue(nostyra_game_flush())
                    XCTAssertEqual(try Self.savedNumbers(root), session.saved, "\(name), before the end")
                }
                XCTAssertEqual(try Self.savedNumbers(root), session.saved, name)
            }
            // What each core found when it first played after the other one.
            for (core, found) in [("nostyra_psx", [1, 0]), ("pcsx-rearmed", [2, 1])] as [(String, [UInt8])] {
                XCTAssertEqual(try Self.savedNumbers(root, suffix: ".before-import-\(core)"), found, core)
            }
        }
    }

    func testADamagedSecondCardIsToldOnceAndStaysAsItIs() async throws {
        try await onOneThread { bundle, root in
            let damaged = Data("damaged".utf8)
            let save = root.appendingPathComponent("save")
            let card = save.appendingPathComponent(Self.cards[1])
            try FileManager.default.createDirectory(at: save, withIntermediateDirectories: true)
            try damaged.write(to: card)
            try Self.withSession(bundle, root, core: "nostyra_psx", game: Self.cardProgram) {
                let notice = SharedCoreStateTests.takeStateNotice() ?? ""
                XCTAssertTrue(notice.contains("pcsx-card2.mcd cannot be read"), notice)
                XCTAssertNil(SharedCoreStateTests.takeStateNotice())
                Self.run(0, frames: 60)
                Self.run(Self.cross, frames: 5)
                Self.run(0, frames: 60)
                XCTAssertTrue(nostyra_game_flush())
            }
            XCTAssertEqual(try Data(contentsOf: card), damaged)
            let first = try Data(contentsOf: save.appendingPathComponent(Self.cards[0]))
            XCTAssertEqual(first[0x2000], 1, "card 1 is saved all the same")
        }
    }

    func testTheMotorTurnsWhileTheGameWantsIt() async throws {
        try await onOneThread { bundle, root in
            try Self.withSession(bundle, root, core: "nostyra_psx", game: Self.cardProgram) {
                for (buttons, expected) in [(0, 0), (Self.cross, 0xffff), (0, 0)] as [(UInt32, UInt32)] {
                    Self.run(buttons, frames: 60)
                    XCTAssertEqual(nostyra_game_rumble(), expected)
                }
            }
        }
    }

    func testARefusedStateShowsTheReasonOfTheCore() async throws {
        try await onOneThread { bundle, root in
            try Self.withSession(bundle, root, core: "nostyra_psx", game: Self.cardProgram) {
                Self.run(0, frames: 60)
                XCTAssertEqual(try Self.state(load: false), 2)
            }
            try Self.withSession(bundle, root, core: "nostyra_psx", game: Self.disc) {
                Self.run(0, frames: 60)
                XCTAssertThrowsError(try Self.state(load: true)) { error in
                    XCTAssertEqual(error.localizedDescription, "This save state was made with another disc.")
                }
                Self.run(0, frames: 1)
            }
        }
    }

    // MARK: - Helpers

    /// A session belongs to the thread that opened it.
    private func onOneThread(_ test: @escaping @Sendable (Bundle, URL) throws -> Void) async throws {
        let bundle = Bundle(for: Self.self)
        try await Task.detached {
            let root = SharedCoreStateTests.makeTempDir("own-ps1")
            defer { try? FileManager.default.removeItem(at: root) }
            for name in [Self.disc, "nostyra-test-psx.bin", Self.cardProgram] {
                try FileManager.default.createDirectory(at: root, withIntermediateDirectories: true)
                let file = try XCTUnwrap(bundle.resourceURL).appendingPathComponent(name)
                try FileManager.default.copyItem(at: file, to: root.appendingPathComponent(name))
            }
            try test(bundle, root)
        }.value
    }

    private static func withSession(
        _ bundle: Bundle, _ root: URL, core: String, game: String, check: () throws -> Void
    ) throws {
        let library = try XCTUnwrap(Bundle.main.privateFrameworksURL)
            .appendingPathComponent("\(core)_libretro.framework/\(core)_libretro")
        func folder(_ name: String) -> String { root.appendingPathComponent(name).path }
        defer { nostyra_game_close(0, 0) }
        let opened = nostyra_game_open(
            library.path, folder(game), folder("system"), folder("save"), folder("journal"), folder("states"))
        XCTAssertTrue(opened, "\(core): \(take(nostyra_game_take_error()) ?? "unknown")")
        try check()
    }

    private static func run(_ buttons: UInt32, frames: Int) {
        for _ in 0..<frames { XCTAssertTrue(nostyra_game_frame(buttons, true, false)) }
    }

    private static func crossIsGreen() -> Bool {
        (1...10).contains { _ in
            var width: UInt32 = 0
            var height: UInt32 = 0
            guard nostyra_game_frame(cross, true, false),
                  let pixels = nostyra_game_pixels(&width, &height) else { return false }
            let picture = UnsafeBufferPointer(start: pixels, count: Int(width * height))
            return picture.contains { $0 & 0xff00 != 0 }
        }
    }

    private static func savedNumbers(_ root: URL, suffix: String = "") throws -> [UInt8] {
        try cards.map { try Data(contentsOf: root.appendingPathComponent("save/\($0)\(suffix)"))[0x2000] }
    }

    private static func state(load: Bool) throws -> Int32 {
        try SharedCoreStateTests.stateCall(slot: 1, load: load)
    }

    private static func take(_ text: UnsafeMutablePointer<CChar>?) -> String? {
        guard let text else { return nil }
        defer { nostyra_string_free(text) }
        return String(cString: text)
    }
}
