import XCTest

final class RomDocumentListingTests: XCTestCase {
    func testRemovesOnlyAbandonedStagingEntries() throws {
        let manager = FileManager.default
        let root = manager.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        defer { try? manager.removeItem(at: root) }
        let folder = root.appendingPathComponent("staged")
        let play = folder.appendingPathComponent(UUID().uuidString + ".play")
        try manager.createDirectory(at: play, withIntermediateDirectories: true)
        try Data([1]).write(to: play.appendingPathComponent("content.rom"))
        let temp = folder.appendingPathComponent(UUID().uuidString + ".tmp")
        try Data([2]).write(to: temp)
        let keep = ["unrelated.play", UUID().uuidString + ".play", UUID().uuidString + ".other"]
        for file in keep { try Data().write(to: folder.appendingPathComponent(file)) }
        let link = folder.appendingPathComponent(UUID().uuidString + ".play")
        try manager.createSymbolicLink(at: link, withDestinationURL: root)
        RomFileStaging.removeOrphans(in: folder)
        XCTAssertEqual(Set(try manager.contentsOfDirectory(atPath: folder.path)), Set(keep + [link.lastPathComponent]))
    }

    func testRecursiveScanSiblingsAndLimits() throws {
        let manager = FileManager.default
        let root = manager.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        let dir = root.appendingPathComponent("games")
        let nested = dir.appendingPathComponent("test folder")
        try manager.createDirectory(at: nested, withIntermediateDirectories: true)
        defer { try? manager.removeItem(at: root) }
        let store = RomBookmarkStore(directory: root)
        let uri = try store.save(dir)
        let data = Data([1, 2, 3])
        try data.write(to: nested.appendingPathComponent("a #%.NES"))
        try data.write(to: nested.appendingPathComponent("a #%.ips"))
        try data.write(to: dir.appendingPathComponent(".cloud.nes.icloud"))
        let list = try RomDocumentListing.list(store, uri: uri, extensions: ["nes"])
        XCTAssertEqual(list.files.count, 2)
        let cloud = try XCTUnwrap(list.files.first { $0.name == "cloud.nes" })
        XCTAssertNil(cloud.size)
        let file = try XCTUnwrap(list.files.first { $0.name == "a #%.NES" })
        XCTAssertEqual(file.uri, uri + "/test%20folder/a%20%23%25.NES")
        XCTAssertEqual(file.size, 3)
        let siblings = try RomDocumentListing.list(store, uri: file.uri, extensions: nil)
        XCTAssertEqual(siblings.name, file.name)
        XCTAssertEqual(siblings.files.count, 2)
        XCTAssertTrue(siblings.files.allSatisfy { $0.parent == file.parent })
        XCTAssertThrowsError(try RomFileStaging.stage(store, uri: file.uri, limit: 2))
        let copy = try RomFileStaging.stage(store, uri: file.uri, limit: 3)
        defer { try? manager.removeItem(at: copy) }
        XCTAssertEqual(try Data(contentsOf: copy), data)
    }
}
