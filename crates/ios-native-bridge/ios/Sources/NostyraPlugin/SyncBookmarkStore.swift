import Foundation

/// Persists security-scoped bookmarks for iOS Local folder cloud sync under
/// `Application Support/sync-bookmarks/`, addressed by `nostyra-sync://<uuid>`.
struct SyncBookmarkStore {
    static let scheme = "nostyra-sync://"
    let directory: URL

    init(
        directory: URL = FileManager.default
            .urls(for: .applicationSupportDirectory, in: .userDomainMask)[0]
            .appendingPathComponent("sync-bookmarks")
    ) {
        self.directory = directory
    }

    private func bookmarkFile(_ id: UUID) -> URL {
        directory.appendingPathComponent(id.uuidString + ".bookmark")
    }

    private func identityFile(_ id: UUID) -> URL {
        directory.appendingPathComponent(id.uuidString + ".identity")
    }

    func save(_ root: URL) throws -> String {
        let scoped = root.startAccessingSecurityScopedResource()
        defer { if scoped { root.stopAccessingSecurityScopedResource() } }
        guard try root.resourceValues(forKeys: [.isDirectoryKey]).isDirectory == true else {
            throw SyncTreeError.denied
        }
        try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
        let files = (try? FileManager.default.contentsOfDirectory(at: directory, includingPropertiesForKeys: nil)) ?? []
        let canonical = root.resolvingSymlinksInPath().standardizedFileURL.path
        let id = files.lazy.compactMap { file -> UUID? in
            guard file.pathExtension == "bookmark",
                  let id = UUID(uuidString: file.deletingPathExtension().lastPathComponent),
                  let existing = try? self.resolve(file).root,
                  existing.resolvingSymlinksInPath().standardizedFileURL.path == canonical
            else { return nil }
            return id
        }.first ?? UUID()
        let data = try root.bookmarkData(options: .minimalBookmark)
        try data.write(to: bookmarkFile(id), options: .atomic)
        return Self.scheme + id.uuidString
    }

    func list() -> [String] {
        guard let files = try? FileManager.default.contentsOfDirectory(at: directory, includingPropertiesForKeys: nil) else {
            return []
        }
        return files.compactMap { file -> String? in
            guard file.pathExtension == "bookmark",
                  let id = UUID(uuidString: file.deletingPathExtension().lastPathComponent)
            else { return nil }
            return Self.scheme + id.uuidString
        }.sorted()
    }

    func remove(_ uri: String) throws {
        let id = try parseId(uri)
        for file in [bookmarkFile(id), identityFile(id)] {
            if FileManager.default.fileExists(atPath: file.path) {
                try FileManager.default.removeItem(at: file)
            }
        }
    }

    func check(_ uri: String, selectedIdentity: String? = nil)
        -> (identity: String, label: String, granted: Bool, downloading: Bool) {
        guard let id = try? parseId(uri) else {
            return (identity: "", label: "", granted: false, downloading: false)
        }
        let file = bookmarkFile(id)
        let sidecar = identityFile(id)
        guard let (root, stale) = try? resolve(file) else {
            return (identity: SyncFolderIdentity.cachedIdentity(at: sidecar) ?? "", label: "",
                    granted: false, downloading: false)
        }
        let scoped = root.startAccessingSecurityScopedResource()
        defer { if scoped { root.stopAccessingSecurityScopedResource() } }
        let isDir = (try? root.resourceValues(forKeys: [.isDirectoryKey]).isDirectory) == true
        if isDir && stale {
            if let refreshed = try? root.bookmarkData(options: .minimalBookmark) {
                try? refreshed.write(to: file, options: .atomic)
            }
        }
        var identity: String?
        var downloading = false
        if isDir {
            do {
                identity = try SyncFolderIdentity.resolve(
                    root: root, bookmarkId: id, sidecar: sidecar, deadline: Date().addingTimeInterval(10),
                    selectedIdentity: selectedIdentity
                )
            } catch {
                downloading = error as? SyncTreeError == .notDownloaded
            }
        }
        return (
            identity: identity ?? SyncFolderIdentity.cachedIdentity(at: sidecar) ?? "",
            label: root.lastPathComponent,
            granted: identity != nil,
            downloading: downloading
        )
    }

    func access<T>(_ uri: String, _ body: (URL) throws -> T) throws -> T {
        let id = try parseId(uri)
        let file = bookmarkFile(id)
        let (root, stale) = try resolve(file)
        let scoped = root.startAccessingSecurityScopedResource()
        defer { if scoped { root.stopAccessingSecurityScopedResource() } }
        guard (try? root.resourceValues(forKeys: [.isDirectoryKey]).isDirectory) == true else {
            throw SyncTreeError.denied
        }
        if stale {
            if let refreshed = try? root.bookmarkData(options: .minimalBookmark) {
                try? refreshed.write(to: file, options: .atomic)
            }
        }
        return try body(root)
    }

    private func parseId(_ uri: String) throws -> UUID {
        guard uri.hasPrefix(Self.scheme) else { throw SyncTreeError.denied }
        let raw = String(uri.dropFirst(Self.scheme.count))
        guard !raw.contains("/"), let id = UUID(uuidString: raw) else {
            throw SyncTreeError.denied
        }
        return id
    }

    private func resolve(_ file: URL) throws -> (root: URL, stale: Bool) {
        var stale = false
        guard let data = try? Data(contentsOf: file),
              let root = try? URL(
                resolvingBookmarkData: data,
                options: .withoutUI,
                relativeTo: nil,
                bookmarkDataIsStale: &stale
              )
        else {
            throw SyncTreeError.denied
        }
        return (root, stale)
    }
}
