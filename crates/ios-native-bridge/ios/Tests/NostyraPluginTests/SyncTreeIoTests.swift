import XCTest

final class SyncTreeIoTests: XCTestCase {
    private var root: URL!
    private var scratch: URL!

    override func setUpWithError() throws {
        let fm = FileManager.default
        let base = fm.temporaryDirectory.appendingPathComponent("SyncTreeIoTests-\(UUID().uuidString)")
        root = base.appendingPathComponent("sync-root")
        scratch = base.appendingPathComponent("scratch")
        try fm.createDirectory(at: root, withIntermediateDirectories: true)
        try fm.createDirectory(at: scratch, withIntermediateDirectories: true)
    }

    override func tearDownWithError() throws {
        if let base = root?.deletingLastPathComponent() {
            try? FileManager.default.removeItem(at: base)
        }
    }

    func testImportListExportAndAtomicReplace() throws {
        let deadline = Date().addingTimeInterval(10)
        let src1 = scratch.appendingPathComponent("v1.bin")
        let payload1 = Data("hello world v1".utf8)
        try payload1.write(to: src1)

        let written1 = try SyncTreeIo.importFile(
            root: root,
            path: "nostyra-cloud/v1/saves/snes/game/sram.bin",
            source: src1,
            deadline: deadline
        )
        XCTAssertEqual(written1, UInt64(payload1.count))

        // List nested directory
        let top = try SyncTreeIo.list(root: root, path: "", deadline: deadline)
        XCTAssertEqual(top, [SyncTreeEntry(name: "nostyra-cloud", dir: true)])
        let gameDir = try SyncTreeIo.list(root: root, path: "nostyra-cloud/v1/saves/snes/game", deadline: deadline)
        XCTAssertEqual(gameDir, [SyncTreeEntry(name: "sram.bin", dir: false)])

        // Export within limit
        let out1 = scratch.appendingPathComponent("out1.bin")
        let exported = try SyncTreeIo.exportFile(
            root: root,
            path: "nostyra-cloud/v1/saves/snes/game/sram.bin",
            dest: out1,
            limit: 64,
            deadline: deadline
        )
        XCTAssertEqual(exported, UInt64(payload1.count))
        XCTAssertEqual(try Data(contentsOf: out1), payload1)

        // Export over limit must fail and not leave partial file
        let outOver = scratch.appendingPathComponent("out-over.bin")
        XCTAssertThrowsError(try SyncTreeIo.exportFile(
            root: root,
            path: "nostyra-cloud/v1/saves/snes/game/sram.bin",
            dest: outOver,
            limit: 4,
            deadline: deadline
        )) { error in
            XCTAssertEqual(error as? SyncTreeError, .io)
        }
        XCTAssertFalse(FileManager.default.fileExists(atPath: outOver.path))

        // Atomic overwrite leaves no temp files behind
        let src2 = scratch.appendingPathComponent("v2.bin")
        let payload2 = Data("updated save payload v2!".utf8)
        try payload2.write(to: src2)
        let written2 = try SyncTreeIo.importFile(
            root: root,
            path: "nostyra-cloud/v1/saves/snes/game/sram.bin",
            source: src2,
            deadline: deadline
        )
        XCTAssertEqual(written2, UInt64(payload2.count))
        let afterReplace = try SyncTreeIo.list(root: root, path: "nostyra-cloud/v1/saves/snes/game", deadline: deadline)
        XCTAssertEqual(afterReplace, [SyncTreeEntry(name: "sram.bin", dir: false)])

        let out2 = scratch.appendingPathComponent("out2.bin")
        _ = try SyncTreeIo.exportFile(
            root: root,
            path: "nostyra-cloud/v1/saves/snes/game/sram.bin",
            dest: out2,
            limit: nil,
            deadline: deadline
        )
        XCTAssertEqual(try Data(contentsOf: out2), payload2)
    }

    func testDeleteRecursiveAndMissingIsOk() throws {
        let deadline = Date().addingTimeInterval(10)
        let src = scratch.appendingPathComponent("f.bin")
        try Data("abc".utf8).write(to: src)
        _ = try SyncTreeIo.importFile(root: root, path: "dir/sub/f.bin", source: src, deadline: deadline)

        // Non-recursive delete of non-empty dir fails
        XCTAssertThrowsError(try SyncTreeIo.delete(root: root, path: "dir", recursive: false, deadline: deadline))

        // Recursive delete removes tree
        try SyncTreeIo.delete(root: root, path: "dir", recursive: true, deadline: deadline)
        XCTAssertEqual(try SyncTreeIo.list(root: root, path: "", deadline: deadline), [])

        // Deleting already-missing path succeeds
        XCTAssertNoThrow(try SyncTreeIo.delete(root: root, path: "dir/missing", recursive: false, deadline: deadline))
    }

    func testExpiredDeadlineMapsToTimeoutAndTraversalRejected() throws {
        let past = Date().addingTimeInterval(-1)
        XCTAssertThrowsError(try SyncTreeIo.list(root: root, path: "", deadline: past)) { error in
            XCTAssertEqual(error as? SyncTreeError, .timeout)
        }
        let future = Date().addingTimeInterval(10)
        XCTAssertThrowsError(try SyncTreeIo.list(root: root, path: "../outside", deadline: future)) { error in
            XCTAssertEqual(error as? SyncTreeError, .denied)
        }
        XCTAssertThrowsError(try SyncTreeIo.list(root: root, path: "nonexistent", deadline: future)) { error in
            XCTAssertEqual(error as? SyncTreeError, .notFound)
        }
    }

    func testScratchDirectoryMatchesTauriAppCacheDirAndRejectsOutsidePaths() throws {
        let caches = root.deletingLastPathComponent().appendingPathComponent("Caches")
        let scratchDir = SyncTreeIo.scratchDirectory(
            cachesDir: caches,
            bundleId: "com.nostyra.launcher"
        )
        XCTAssertEqual(
            scratchDir.standardizedFileURL.path,
            caches.appendingPathComponent("com.nostyra.launcher/sync-tree").standardizedFileURL.path
        )

        let validFile = scratchDir.appendingPathComponent("probe.tmp").path
        let validated = try SyncTreeIo.validateScratchFile(validFile, in: scratchDir)
        XCTAssertEqual(validated.lastPathComponent, "probe.tmp")

        // Path without bundle ID segment must be rejected
        let missingBundleIdPath = caches.appendingPathComponent("sync-tree/probe.tmp").path
        XCTAssertThrowsError(try SyncTreeIo.validateScratchFile(missingBundleIdPath, in: scratchDir)) { error in
            XCTAssertEqual(error as? SyncTreeError, .denied)
        }

        // Traversal outside scratch dir must be rejected
        let traversalPath = scratchDir.appendingPathComponent("../escape.tmp").path
        XCTAssertThrowsError(try SyncTreeIo.validateScratchFile(traversalPath, in: scratchDir)) { error in
            XCTAssertEqual(error as? SyncTreeError, .denied)
        }
    }
}
