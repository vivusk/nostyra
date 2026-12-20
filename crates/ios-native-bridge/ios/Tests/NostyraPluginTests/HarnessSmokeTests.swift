import XCTest
import Security

final class HarnessSmokeTests: XCTestCase {
    func testGameSession() throws {
        let root = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        defer { try? FileManager.default.removeItem(at: root) }
        XCTAssertFalse(nostyra_game_open(nil, nil, nil, nil, nil, nil))
        nostyra_string_free(try XCTUnwrap(nostyra_game_take_error()))
        XCTAssertNil(nostyra_game_take_error())
        let core = try XCTUnwrap(SpikePaths.core)
        let rom = try XCTUnwrap(SpikePaths.rom)
        defer { nostyra_game_close(0, 0) }
        guard nostyra_game_open(core, rom, root.appendingPathComponent("system").path,
                                root.appendingPathComponent("save").path,
                                root.appendingPathComponent("journal").path,
                                root.appendingPathComponent("states").path) else {
            return XCTFail("Unable to load the bundled test game")
        }
        XCTAssertGreaterThan(nostyra_game_fps(), 0)
        XCTAssertGreaterThan(nostyra_game_sample_rate(), 0)
        var width: UInt32 = 0, height: UInt32 = 0, count = 0
        for _ in 0..<30 { XCTAssertTrue(nostyra_game_frame(0, true, true)) }
        XCTAssertNotNil(nostyra_game_pixels(&width, &height))
        XCTAssertGreaterThan(width * height, 0)
        XCTAssertNotNil(nostyra_game_audio(&count))
        XCTAssertGreaterThan(count, 0)
        XCTAssertTrue(nostyra_game_flush())
        XCTAssertNil(nostyra_game_take_error())
    }

    func testHostedPlugin() throws {
        XCTAssertNotNil(SpikePaths.rom)
        let path = try XCTUnwrap(SpikePaths.core)
        let core = try XCTUnwrap(dlopen(path, RTLD_NOW | RTLD_LOCAL))
        defer { dlclose(core) }
        XCTAssertNotNil(dlsym(core, "retro_run"))

        let query: [String: Any] = [
            kSecClass as String: kSecClassGenericPassword,
            kSecAttrService as String: "com.nostyra.launcher.harness",
            kSecAttrAccount as String: UUID().uuidString
        ]
        let value = Data(UUID().uuidString.utf8)
        var add = query
        add[kSecValueData as String] = value
        XCTAssertEqual(SecItemAdd(add as CFDictionary, nil), errSecSuccess)
        defer { SecItemDelete(query as CFDictionary) }
        var lookup = query
        lookup[kSecReturnData as String] = true
        var read: CFTypeRef?
        XCTAssertEqual(SecItemCopyMatching(lookup as CFDictionary, &read), errSecSuccess)
        XCTAssertEqual(read as? Data, value)
    }
}
