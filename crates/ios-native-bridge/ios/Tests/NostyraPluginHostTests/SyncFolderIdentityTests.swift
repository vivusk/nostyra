import Foundation
import XCTest
@testable import NostyraPlugin

final class SyncFolderIdentityTests: XCTestCase {
    private let fm = FileManager.default
    private let bookmark = UUID()
    private var directory: URL!
    private var root: URL { directory.appendingPathComponent("sync") }
    private var marker: URL { root.appendingPathComponent("nostyra-cloud/folder-id") }
    private var sidecar: URL { directory.appendingPathComponent("owner.identity") }

    override func setUpWithError() throws {
        directory = fm.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        try fm.createDirectory(at: root, withIntermediateDirectories: true)
    }

    override func tearDownWithError() throws {
        try fm.removeItem(at: directory)
    }

    private func resolve(_ id: UUID? = nil, selectedIdentity: String? = nil) throws -> String {
        try SyncFolderIdentity.resolve(root: root, bookmarkId: id ?? bookmark,
            sidecar: sidecar, deadline: Date().addingTimeInterval(5), selectedIdentity: selectedIdentity)
    }

    func testExistingBookmarkSeedsMarkerAndSidecar() throws {
        XCTAssertEqual(try resolve(), bookmark.uuidString)
        for file in [marker, sidecar] {
            XCTAssertEqual(try String(contentsOf: file, encoding: .utf8), bookmark.uuidString + "\n")
        }
    }

    func testReplacementBookmarkReadsOriginalMarker() throws {
        let original = try resolve()
        try fm.removeItem(at: sidecar)
        XCTAssertEqual(try resolve(UUID()), original)
        XCTAssertEqual(SyncFolderIdentity.cachedIdentity(at: sidecar), original)
    }

    func testActiveLegacyBookmarkKeepsItsOwnerWhenAnotherInstallationSeededMarker() throws {
        let owner = try resolve()
        try fm.removeItem(at: sidecar)
        let legacy = UUID()
        XCTAssertEqual(try resolve(legacy, selectedIdentity: legacy.uuidString), legacy.uuidString)
        XCTAssertEqual(SyncFolderIdentity.cachedIdentity(at: sidecar), legacy.uuidString)
        XCTAssertEqual(try String(contentsOf: marker, encoding: .utf8), owner + "\n")
        try fm.removeItem(at: sidecar)
        XCTAssertEqual(try resolve(UUID(), selectedIdentity: legacy.uuidString), owner)
    }

    func testSidecarSurvivesMissingRoot() throws {
        let original = try resolve()
        try fm.removeItem(at: root)
        XCTAssertEqual(try resolve(UUID()), original)
        XCTAssertFalse(fm.fileExists(atPath: marker.path))
    }

    func testMalformedMarkerIsReplaced() throws {
        try fm.createDirectory(at: marker.deletingLastPathComponent(), withIntermediateDirectories: true)
        try Data("bad marker\n".utf8).write(to: marker)
        XCTAssertEqual(try resolve(), bookmark.uuidString)
        XCTAssertEqual(try String(contentsOf: marker, encoding: .utf8), bookmark.uuidString + "\n")
    }

    func testReadOnlyFolderKeepsBookmarkIdentityWithoutCachingIt() throws {
        let parent = marker.deletingLastPathComponent()
        try fm.createDirectory(at: parent, withIntermediateDirectories: true)
        try fm.setAttributes([.posixPermissions: 0o555], ofItemAtPath: parent.path)
        defer { try? fm.setAttributes([.posixPermissions: 0o755], ofItemAtPath: parent.path) }
        XCTAssertEqual(try resolve(), bookmark.uuidString)
        XCTAssertFalse(fm.fileExists(atPath: marker.path))
        XCTAssertFalse(fm.fileExists(atPath: sidecar.path))
    }

    func testUndownloadedMarkerDoesNotChangeOwner() throws {
        let parent = marker.deletingLastPathComponent()
        try fm.createDirectory(at: parent, withIntermediateDirectories: true)
        try Data().write(to: parent.appendingPathComponent(".folder-id.icloud"))
        XCTAssertThrowsError(try resolve()) { error in
            XCTAssertEqual(error as? SyncTreeError, .notDownloaded)
        }
        XCTAssertFalse(fm.fileExists(atPath: marker.path))
        XCTAssertFalse(fm.fileExists(atPath: sidecar.path))
    }

    func testPendingDownloadIsRequestedOnceAndAwaited() throws {
        var starts = 0
        var polls = 0
        try SyncFolderIdentity.waitForDownload(
            until: Date().addingTimeInterval(5), pollInterval: 0.001,
            isPending: { polls += 1; return polls < 4 }, start: { starts += 1 }
        )
        XCTAssertEqual(starts, 1)
        XCTAssertEqual(polls, 4)
    }

    func testDownloadThatNeverFinishesReportsNotDownloaded() {
        XCTAssertThrowsError(try SyncFolderIdentity.waitForDownload(
            until: Date().addingTimeInterval(0.02), pollInterval: 0.001, isPending: { true }, start: {}
        )) { error in
            XCTAssertEqual(error as? SyncTreeError, .notDownloaded)
        }
    }
}
