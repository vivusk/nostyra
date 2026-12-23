import Foundation

/// Keeps the save owner stable even when the security-scoped bookmark is replaced.
enum SyncFolderIdentity {
    static func cachedIdentity(at sidecar: URL) -> String? {
        try? readIdentity(at: sidecar)
    }

    static func resolve(
        root: URL, bookmarkId: UUID, sidecar: URL, deadline: Date, selectedIdentity: String? = nil
    ) throws -> String {
        if let cached = cachedIdentity(at: sidecar) {
            return cached
        }

        let marker = try SyncTreeIo.resolvePath("nostyra-cloud/folder-id", under: root)
        // Leave time to read the marker once it arrives.
        try waitForDownload(
            until: deadline.addingTimeInterval(-1),
            isPending: { isDownloadPending(marker) },
            start: { try FileManager.default.startDownloadingUbiquitousItem(at: marker) }
        )
        let existing: String?
        do {
            existing = try SyncTreeIo.withCoordinator(deadline: deadline) { coordinator in
                var coordinationError: NSError?
                var result: Result<String?, Error>?
                coordinator.coordinate(readingItemAt: marker, options: .withoutChanges, error: &coordinationError) { url in
                    result = Result {
                        try requireDownloaded(url)
                        return try readIdentity(at: url)
                    }
                }
                if let coordinationError { throw coordinationError }
                guard let result else { throw SyncTreeError.timeout }
                return try result.get()
            }
        } catch SyncTreeError.notFound {
            existing = nil
        }

        let identity: String
        if let existing {
            // Another device may have seeded the marker first. Keep this installation's
            // active legacy owner without changing the marker for future selections.
            identity = selectedIdentity == bookmarkId.uuidString ? bookmarkId.uuidString : existing
        } else {
            identity = bookmarkId.uuidString
            do {
                try SyncTreeIo.withCoordinator(deadline: deadline) { coordinator in
                    var coordinationError: NSError?
                    var result: Result<Void, Error>?
                    coordinator.coordinate(writingItemAt: marker, options: .forReplacing, error: &coordinationError) { url in
                        result = Result {
                            try FileManager.default.createDirectory(
                                at: url.deletingLastPathComponent(), withIntermediateDirectories: true
                            )
                            try write(identity, to: url)
                        }
                    }
                    if let coordinationError { throw coordinationError }
                    guard let result else { throw SyncTreeError.timeout }
                    try result.get()
                }
            } catch {
                // Keep the old owner and retry later without caching an unwritten marker.
                return identity
            }
        }

        try? write(identity, to: sidecar)
        return identity
    }

    private static func readIdentity(at url: URL) throws -> String? {
        let values = try url.resourceValues(forKeys: [.isRegularFileKey, .isSymbolicLinkKey])
        guard values.isRegularFile == true, values.isSymbolicLink != true else { return nil }
        let reader = try FileHandle(forReadingFrom: url)
        defer { try? reader.close() }
        // A marker is a UUID and a newline. Bound reads from a user-selected folder.
        let prefix = try reader.read(upToCount: 64) ?? Data()
        guard prefix.count < 64, let value = String(data: prefix, encoding: .utf8) else {
            return nil
        }
        return UUID(uuidString: value.trimmingCharacters(in: .whitespacesAndNewlines))?.uuidString
    }

    private static func write(_ identity: String, to url: URL) throws {
        try Data((identity + "\n").utf8).write(to: url, options: .atomic)
    }

    private static func requireDownloaded(_ url: URL) throws {
        if isDownloadPending(url) { throw SyncTreeError.notDownloaded }
    }

    private static func isDownloadPending(_ url: URL) -> Bool {
        let placeholder = url.deletingLastPathComponent().appendingPathComponent(".folder-id.icloud")
        // URL caches resource values, which would hide the end of a download while polling.
        var fresh = url
        fresh.removeAllCachedResourceValues()
        let values = try? fresh.resourceValues(forKeys: [.ubiquitousItemDownloadingStatusKey])
        return FileManager.default.fileExists(atPath: placeholder.path)
            || values?.ubiquitousItemDownloadingStatus.map({ $0 != .current }) == true
    }

    /// iCloud does not fetch the marker by itself, so request it before waiting.
    static func waitForDownload(
        until deadline: Date, pollInterval: TimeInterval = 0.1,
        isPending: () -> Bool, start: () throws -> Void
    ) throws {
        guard isPending() else { return }
        do { try start() } catch { throw SyncTreeError.notDownloaded }
        while isPending() {
            guard Date() < deadline else { throw SyncTreeError.notDownloaded }
            Thread.sleep(forTimeInterval: pollInterval)
        }
    }
}
