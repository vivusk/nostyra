import XCTest

final class RomBookmarkStoreTests: XCTestCase {
    func testRepeatedSelectionKeepsIdentityAcrossLaunches() throws {
        let manager = FileManager.default
        let root = manager.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        defer { try? manager.removeItem(at: root) }
        let first = root.appendingPathComponent("one/games")
        let second = root.appendingPathComponent("two/games")
        for folder in [first, second] {
            try manager.createDirectory(at: folder, withIntermediateDirectories: true)
        }
        let uri = try RomBookmarkStore(directory: root).save(first)
        let store = RomBookmarkStore(directory: root)
        XCTAssertNotEqual(try store.save(second), uri)
        XCTAssertEqual(try store.save(first), uri)
    }

    func testPersistenceAndBoundaries() throws {
        let manager = FileManager.default
        let root = manager.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        let dir = root.appendingPathComponent("games")
        try manager.createDirectory(at: dir, withIntermediateDirectories: true)
        defer { try? manager.removeItem(at: root) }
        let uri = try RomBookmarkStore(directory: root).save(dir)
        let store = RomBookmarkStore(directory: root)
        try store.access(uri) { _, target in XCTAssertEqual(target.lastPathComponent, "games") }
        try manager.createSymbolicLink(at: dir.appendingPathComponent("escape"), withDestinationURL: root)
        for suffix in ["/../outside", "/%2e%2E", "/encoded%2Fslash", "/escape/item", "/%00", "//name"] {
            XCTAssertThrowsError(try store.access(uri + suffix) { _, _ in true })
        }
        try manager.removeItem(at: dir)
        XCTAssertThrowsError(try store.access(uri) { _, _ in true })
        try store.remove(uri)
        XCTAssertThrowsError(try store.access(uri) { _, _ in true })
    }
}
