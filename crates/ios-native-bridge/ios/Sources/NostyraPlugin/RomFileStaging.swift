import Foundation

enum RomFileStaging {
    static func stage(_ store: RomBookmarkStore, uri: String, limit: UInt64) throws -> URL {
        try store.access(uri) { root, file in
            guard file != root else { throw RomFolderError.invalid }
            let manager = FileManager.default
            if manager.isUbiquitousItem(at: file) { try manager.startDownloadingUbiquitousItem(at: file) }
            return try coordinatedRead(file) { url in
                try RomBookmarkStore.validate(url, under: root)
                try check(url, limit: limit)
                let cache = FileManager.default.urls(for: .cachesDirectory, in: .userDomainMask)[0].appendingPathComponent("staged")
                try manager.createDirectory(at: cache, withIntermediateDirectories: true)
                let dest = cache.appendingPathComponent(UUID().uuidString + ".tmp")
                do {
                    try manager.copyItem(at: url, to: dest)
                    try check(dest, limit: limit)
                    return dest
                } catch {
                    try? manager.removeItem(at: dest)
                    throw error
                }
            }
        }
    }

    private static func check(_ url: URL, limit: UInt64) throws {
        let values = try url.resourceValues(forKeys: [.fileSizeKey, .isRegularFileKey, .isSymbolicLinkKey])
        guard values.isRegularFile == true, values.isSymbolicLink != true, let size = values.fileSize
        else { throw RomFolderError.invalid }
        guard size >= 0, UInt64(size) <= limit else { throw RomFolderError.tooLarge }
    }
}
