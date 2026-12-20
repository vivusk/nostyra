import XCTest
import Security

@_silgen_name("nostyra_spike_abi")
private func launcherABI() -> UInt32

final class HarnessSmokeTests: XCTestCase {
    func testHostedPlugin() throws {
        XCTAssertEqual(launcherABI(), 1)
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
