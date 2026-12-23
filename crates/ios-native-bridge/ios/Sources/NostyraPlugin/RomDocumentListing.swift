import Foundation

struct RomDocument: Encodable {
    let uri: String
    let name: String
    let parent: String
    let size: Int?
    let modified: Date?
}

struct RomDocumentListing: Encodable {
    let files: [RomDocument]
    let name: String?

    static func list(_ store: RomBookmarkStore, uri: String, extensions: [String]?) throws -> Self {
        let allowed = extensions.map { Set($0.map { $0.lowercased() }) }
        return try store.access(uri) { root, target in
            let siblings = allowed == nil
            guard siblings != (target == root) else { throw RomFolderError.invalid }
            let dir = siblings ? target.deletingLastPathComponent() : root
            let parent = siblings ? uri.split(separator: "/", omittingEmptySubsequences: false).dropLast().joined(separator: "/") : uri
            return try coordinatedRead(dir, options: .withoutChanges) { url in
                try RomBookmarkStore.validate(url, under: root)
                var files: [RomDocument] = []
                let keys: Set<URLResourceKey> = [.isRegularFileKey, .isSymbolicLinkKey,
                    .fileSizeKey, .contentModificationDateKey, .ubiquitousItemDownloadingStatusKey]
                var failed = false
                guard let entries = FileManager.default.enumerator(
                    at: url, includingPropertiesForKeys: Array(keys),
                    options: siblings ? [.skipsSubdirectoryDescendants] : [],
                    errorHandler: { _, _ in failed = true; return false }
                ) else { throw RomFolderError.unavailable }
                for case let file as URL in entries {
                    guard let values = try? file.resourceValues(forKeys: keys) else { continue }
                    guard values.isSymbolicLink != true else { entries.skipDescendants(); continue }
                    guard values.isRegularFile == true else { continue }
                    var name = file.lastPathComponent
                    let placeholder = name.hasPrefix(".") && name.hasSuffix(".icloud")
                    if placeholder { name = String(name.dropFirst().dropLast(7)) }
                    if let allowed, !allowed.contains((name as NSString).pathExtension.lowercased()) { continue }
                    let parts = file.deletingLastPathComponent().pathComponents.dropFirst(url.pathComponents.count)
                    let folder = parts.reduce(parent) { $0 + "/" + encode($1) }
                    let remote = placeholder || values.ubiquitousItemDownloadingStatus.map { $0 != .current } == true
                    files.append(RomDocument(uri: folder + "/" + encode(name), name: name,
                        parent: folder, size: remote ? nil : values.fileSize, modified: values.contentModificationDate))
                }
                if failed { throw RomFolderError.unavailable }
                return Self(files: files, name: siblings ? target.lastPathComponent : nil)
            }
        }
    }

    private static func encode(_ name: String) -> String {
        name.addingPercentEncoding(withAllowedCharacters: .alphanumerics.union(CharacterSet(charactersIn: "-._~"))) ?? ""
    }
}

func coordinatedRead<T>(_ file: URL, options: NSFileCoordinator.ReadingOptions = [],
                        read: (URL) throws -> T) throws -> T {
    var error: NSError?
    var result: Result<T, Error>?
    NSFileCoordinator().coordinate(readingItemAt: file, options: options, error: &error) { url in
        result = Result { try read(url) }
    }
    guard let result, error == nil else { throw RomFolderError.read }
    return try result.get()
}
