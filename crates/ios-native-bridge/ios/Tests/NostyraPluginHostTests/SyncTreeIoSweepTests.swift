import Foundation
import XCTest
@testable import NostyraPlugin

final class SyncTreeIoSweepTests: XCTestCase {
    func testListingSweepsOnlyStaleTemporaryFilesAndHidesFreshOnes() throws {
        let fm = FileManager.default
        let root = fm.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        try fm.createDirectory(at: root, withIntermediateDirectories: true)
        defer { try? fm.removeItem(at: root) }
        let old = root.appendingPathComponent(".nostyra-tmp-\(UUID().uuidString)")
        let fresh = root.appendingPathComponent(".nostyra-tmp-\(UUID().uuidString)")
        let saved = root.appendingPathComponent("manifest.json")
        for file in [old, fresh, saved] {
            try Data("sync".utf8).write(to: file)
        }
        let stale: [FileAttributeKey: Any] = [.modificationDate: Date().addingTimeInterval(-3700)]
        try fm.setAttributes(stale, ofItemAtPath: old.path)
        try fm.setAttributes(stale, ofItemAtPath: saved.path)
        let entries = try SyncTreeIo.list(root: root, path: "", deadline: Date().addingTimeInterval(5))
        XCTAssertEqual(entries.map(\.name), ["manifest.json"])
        XCTAssertFalse(fm.fileExists(atPath: old.path))
        XCTAssertTrue(fm.fileExists(atPath: fresh.path))
        XCTAssertTrue(fm.fileExists(atPath: saved.path))
    }

    func testImportSweepsTemporaryFilesWithoutDeletingDirectoriesOrLinks() throws {
        let fm = FileManager.default
        let root = fm.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        try fm.createDirectory(at: root, withIntermediateDirectories: true)
        defer { try? fm.removeItem(at: root) }
        let source = root.appendingPathComponent("source")
        let target = root.appendingPathComponent("target")
        let old = root.appendingPathComponent(".nostyra-tmp-\(UUID().uuidString)")
        let directory = root.appendingPathComponent(".nostyra-tmp-\(UUID().uuidString)")
        let link = root.appendingPathComponent(".nostyra-tmp-\(UUID().uuidString)")
        for file in [source, target, old] {
            try Data("sync".utf8).write(to: file)
        }
        try fm.createDirectory(at: directory, withIntermediateDirectories: false)
        try fm.createSymbolicLink(at: link, withDestinationURL: source)
        let stale: [FileAttributeKey: Any] = [.modificationDate: Date().addingTimeInterval(-3700)]
        for item in [old, directory, source] {
            try fm.setAttributes(stale, ofItemAtPath: item.path)
        }

        XCTAssertEqual(try SyncTreeIo.importFile(
            root: root, path: "target", source: source, deadline: Date().addingTimeInterval(5)
        ), 4)
        XCTAssertFalse(fm.fileExists(atPath: old.path))
        XCTAssertTrue(fm.fileExists(atPath: directory.path))
        XCTAssertTrue(fm.fileExists(atPath: link.path))
    }
}
