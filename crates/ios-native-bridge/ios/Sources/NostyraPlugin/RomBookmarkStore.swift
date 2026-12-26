import Foundation

enum RomFolderError: String, Error {
    case unavailable = "Folder unavailable. Remove it in Settings and choose it again in Files."
    case invalid = "Invalid ROM document."
    case tooLarge = "This file exceeds the size limit."
    case noSpace = "Not enough free space on this device for a copy of this game."
    case read = "Cannot read the file. Check the download in Files and rescan."
}

struct RomBookmarkStore {
    static let scheme = "nostyra-folder://"
    let directory: URL

    init(directory: URL = FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask)[0].appendingPathComponent("rom-bookmarks")) {
        self.directory = directory
    }

    private func bookmark(_ id: UUID) -> URL {
        directory.appendingPathComponent(id.uuidString + ".bookmark")
    }

    func save(_ root: URL) throws -> String {
        let scoped = root.startAccessingSecurityScopedResource()
        defer { if scoped { root.stopAccessingSecurityScopedResource() } }
        guard try root.resourceValues(forKeys: [.isDirectoryKey]).isDirectory == true else {
            throw RomFolderError.unavailable
        }
        try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
        let files = try FileManager.default.contentsOfDirectory(at: directory, includingPropertiesForKeys: nil)
        let path = root.resolvingSymlinksInPath().standardizedFileURL.path
        let id = files.lazy.compactMap { file -> UUID? in
            guard file.pathExtension == "bookmark",
                  let id = UUID(uuidString: file.deletingPathExtension().lastPathComponent),
                  let existing = try? self.resolve(file).root,
                  existing.resolvingSymlinksInPath().standardizedFileURL.path == path
            else { return nil }
            return id
        }.first ?? UUID()
        try root.bookmarkData(options: .minimalBookmark).write(to: bookmark(id), options: .atomic)
        return Self.scheme + id.uuidString
    }

    func remove(_ uri: String) throws {
        let (id, path) = try parse(uri)
        guard path.isEmpty else { throw RomFolderError.invalid }
        try FileManager.default.removeItem(at: bookmark(id))
    }

    private func parse(_ uri: String) throws -> (UUID, [String]) {
        guard uri.hasPrefix(Self.scheme) else { throw RomFolderError.invalid }
        let parts = uri.dropFirst(Self.scheme.count).split(separator: "/", omittingEmptySubsequences: false)
        guard let first = parts.first, let id = UUID(uuidString: String(first)) else {
            throw RomFolderError.invalid
        }
        return (id, try parts.dropFirst().map {
            guard let name = $0.removingPercentEncoding, !name.isEmpty, name != ".", name != "..",
                  !name.contains("/"), !name.contains("\0") else { throw RomFolderError.invalid }
            return name
        })
    }

    private func resolve(_ file: URL) throws -> (root: URL, stale: Bool) {
        var stale = false
        guard let data = try? Data(contentsOf: file),
              let root = try? URL(resolvingBookmarkData: data, options: .withoutUI,
                                  relativeTo: nil, bookmarkDataIsStale: &stale)
        else { throw RomFolderError.unavailable }
        return (root, stale)
    }

    func access<T>(_ uri: String, _ body: (URL, URL) throws -> T) throws -> T {
        let (id, path) = try parse(uri)
        let file = bookmark(id)
        let (root, stale) = try resolve(file)
        let scoped = root.startAccessingSecurityScopedResource()
        defer { if scoped { root.stopAccessingSecurityScopedResource() } }
        guard (try? root.resourceValues(forKeys: [.isDirectoryKey]).isDirectory) == true else {
            throw RomFolderError.unavailable
        }
        if stale {
            try root.bookmarkData(options: .minimalBookmark).write(to: file, options: .atomic)
        }
        var target = root
        for part in path {
            target.appendPathComponent(part)
            if (try? target.resourceValues(forKeys: [.isSymbolicLinkKey]).isSymbolicLink) == true {
                throw RomFolderError.invalid
            }
        }
        try Self.validate(target, under: root)
        return try body(root, target)
    }

    static func validate(_ url: URL, under root: URL) throws {
        guard url.resolvingSymlinksInPath().standardizedFileURL.pathComponents.starts(
            with: root.resolvingSymlinksInPath().standardizedFileURL.pathComponents
        ) else { throw RomFolderError.invalid }
    }
}
