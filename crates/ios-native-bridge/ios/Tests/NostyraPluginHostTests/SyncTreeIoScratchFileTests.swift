import Foundation
import XCTest
@testable import NostyraPlugin

final class SyncTreeIoScratchFileTests: XCTestCase {
    private let fm = FileManager.default
    private var base: URL!
    private var scratch: URL { base.appendingPathComponent("sync-tree") }

    override func setUpWithError() throws {
        // Foundation reports /var/..., while Rust passes the real /private/var/... path.
        base = fm.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        try fm.createDirectory(at: scratch.appendingPathComponent("job"), withIntermediateDirectories: true)
        try XCTSkipUnless(base.path.hasPrefix("/var/"))
    }

    override func tearDownWithError() throws {
        try fm.removeItem(at: base)
    }

    func testMissingDestinationIsAcceptedWithAndWithoutPrivatePrefix() throws {
        for prefix in ["", "/private"] {
            let path = prefix + scratch.path + "/job/0"
            XCTAssertEqual(try SyncTreeIo.validateScratchFile(path, in: scratch).lastPathComponent, "0")
        }
    }

    func testExportWritesToNewPrivateScratchFile() throws {
        let root = base.appendingPathComponent("cloud")
        try fm.createDirectory(at: root, withIntermediateDirectories: true)
        try Data("index".utf8).write(to: root.appendingPathComponent("index.json"))
        let dest = try SyncTreeIo.validateScratchFile("/private" + scratch.path + "/job/0", in: scratch)
        let size = try SyncTreeIo.exportFile(
            root: root, path: "index.json", dest: dest, limit: nil, deadline: Date().addingTimeInterval(5)
        )
        XCTAssertEqual(size, 5)
        XCTAssertEqual(try Data(contentsOf: dest), Data("index".utf8))
    }

    func testPathsOutsideScratchAreDenied() throws {
        let link = scratch.appendingPathComponent("link")
        try fm.createSymbolicLink(at: link, withDestinationURL: base.appendingPathComponent("escape"))
        let dirLink = scratch.appendingPathComponent("dir")
        try fm.createSymbolicLink(at: dirLink, withDestinationURL: base)
        for path in [scratch.path + "/../escape", scratch.path + "/job/..", scratch.path,
                     link.path, dirLink.path + "/escape", "/private" + base.path + "/escape"] {
            XCTAssertThrowsError(try SyncTreeIo.validateScratchFile(path, in: scratch), path) { error in
                XCTAssertEqual(error as? SyncTreeError, .denied)
            }
        }
    }
}
