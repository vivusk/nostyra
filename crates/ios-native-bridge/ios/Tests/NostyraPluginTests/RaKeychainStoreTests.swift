import XCTest

final class RaKeychainStoreTests: XCTestCase {
    private func makeStore() -> RaKeychainStore {
        RaKeychainStore(
            service: "com.nostyra.launcher.test.ra.\(UUID().uuidString)",
            account: "credentials"
        )
    }

    func testSaveLoadClear() throws {
        let store = makeStore()
        defer { try? store.clear() }

        XCTAssertNil(try store.load())

        try store.save(user: "FixtureUser", token: "fixture-token-123")
        let loaded = try XCTUnwrap(try store.load())
        XCTAssertEqual(loaded.user, "FixtureUser")
        XCTAssertEqual(loaded.token, "fixture-token-123")

        try store.clear()
        XCTAssertNil(try store.load())

        // Clearing an already-absent item must succeed.
        XCTAssertNoThrow(try store.clear())
    }

    func testOverwriteAccount() throws {
        let store = makeStore()
        defer { try? store.clear() }

        try store.save(user: "FirstUser", token: "first-token")
        try store.save(user: "SecondUser", token: "second-token")

        let loaded = try XCTUnwrap(try store.load())
        XCTAssertEqual(loaded.user, "SecondUser")
        XCTAssertEqual(loaded.token, "second-token")
    }
}
