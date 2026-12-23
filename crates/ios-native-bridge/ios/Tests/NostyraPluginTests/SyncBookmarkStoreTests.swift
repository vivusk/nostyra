import XCTest

final class SyncBookmarkStoreTests: XCTestCase {
    func testSaveDeduplicatesListCheckAndRemove() throws {
        let fm = FileManager.default
        let root = fm.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        defer { try? fm.removeItem(at: root) }

        let bookmarks = root.appendingPathComponent("sync-bookmarks")
        let folderA = root.appendingPathComponent("CloudA")
        let folderB = root.appendingPathComponent("CloudB")
        try fm.createDirectory(at: folderA, withIntermediateDirectories: true)
        try fm.createDirectory(at: folderB, withIntermediateDirectories: true)

        let store = SyncBookmarkStore(directory: bookmarks)
        let uriA = try store.save(folderA)
        XCTAssertTrue(uriA.hasPrefix(SyncBookmarkStore.scheme))
        XCTAssertEqual(try store.save(folderA), uriA, "Re-picking same folder must keep identity")

        let uriB = try store.save(folderB)
        XCTAssertNotEqual(uriA, uriB)
        XCTAssertEqual(Set(store.list()), Set([uriA, uriB]))

        let grant = store.check(uriA)
        XCTAssertTrue(grant.granted)
        XCTAssertEqual(grant.label, "CloudA")
        XCTAssertEqual(grant.identity, String(uriA.dropFirst(SyncBookmarkStore.scheme.count)))

        try store.access(uriA) { url in
            XCTAssertEqual(url.lastPathComponent, "CloudA")
        }

        try store.remove(uriA)
        XCTAssertEqual(store.list(), [uriB])
        XCTAssertFalse(store.check(uriA).granted)
        XCTAssertThrowsError(try store.access(uriA) { _ in true })

        let replacement = try store.save(folderA)
        XCTAssertNotEqual(replacement, uriA)
        XCTAssertTrue(store.check(replacement).granted)
        XCTAssertEqual(store.check(replacement).identity, grant.identity)

        // Removing a missing bookmark or rejecting invalid URIs.
        XCTAssertNoThrow(try store.remove(uriA))
        XCTAssertFalse(store.check("nostyra-folder://not-sync").granted)
        XCTAssertFalse(store.check("nostyra-sync://invalid-uuid").granted)
    }
}
