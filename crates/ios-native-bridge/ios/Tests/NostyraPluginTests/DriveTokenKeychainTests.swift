import XCTest

final class DriveTokenKeychainTests: XCTestCase {
    private func makeStore() -> DriveTokenKeychain {
        DriveTokenKeychain(service: "com.nostyra.launcher.test.drive.\(UUID().uuidString)")
    }

    func testInterruptedSwitchAndSignOut() throws {
        let store = makeStore()
        defer { try? store.prune(keeping: []) }
        for id in ["active", "pending", "interrupted"] {
            try store.save(accountId: id, token: "token-" + id)
        }
        try store.prune(keeping: ["active", "pending"])
        XCTAssertNil(try store.load(accountId: "interrupted"))
        XCTAssertEqual(try store.load(accountId: "active"), "token-active")
        XCTAssertEqual(try store.load(accountId: "pending"), "token-pending")
        try store.prune(keeping: [])
        XCTAssertNil(try store.load(accountId: "active"))
        XCTAssertNil(try store.load(accountId: "pending"))
        XCTAssertNoThrow(try store.prune(keeping: []))
    }

    func testSaveLoadOverwriteAndClearPerAccount() throws {
        let store = makeStore()
        defer {
            try? store.clear(accountId: "perm-a")
            try? store.clear(accountId: "perm-b")
        }

        XCTAssertNil(try store.load(accountId: "perm-a"))

        try store.save(accountId: "perm-a", token: "refresh-token-a1")
        try store.save(accountId: "perm-b", token: "refresh-token-b1")
        XCTAssertEqual(try store.load(accountId: "perm-a"), "refresh-token-a1")
        XCTAssertEqual(try store.load(accountId: "perm-b"), "refresh-token-b1")

        // Overwrite existing account without disturbing other accounts.
        try store.save(accountId: "perm-a", token: "refresh-token-a2")
        XCTAssertEqual(try store.load(accountId: "perm-a"), "refresh-token-a2")
        XCTAssertEqual(try store.load(accountId: "perm-b"), "refresh-token-b1")

        // Clear one account; absent clear must succeed.
        try store.clear(accountId: "perm-a")
        XCTAssertNil(try store.load(accountId: "perm-a"))
        XCTAssertEqual(try store.load(accountId: "perm-b"), "refresh-token-b1")
        XCTAssertNoThrow(try store.clear(accountId: "perm-a"))
    }
}
