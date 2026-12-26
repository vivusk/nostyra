import Foundation

enum RomFileStaging {
    // Static initialization runs once per process, before any concurrent staging.
    static let cache: URL = {
        let folder = FileManager.default.urls(for: .cachesDirectory, in: .userDomainMask)[0]
            .appendingPathComponent("staged")
        removeOrphans(in: folder)
        return folder
    }()

    static func removeOrphans(in folder: URL) {
        let manager = FileManager.default
        guard let root = try? folder.resourceValues(forKeys: [.isDirectoryKey, .isSymbolicLinkKey]),
              root.isDirectory == true, root.isSymbolicLink == false,
              let entries = try? manager.contentsOfDirectory(at: folder, includingPropertiesForKeys: nil)
        else { return }
        for entry in entries {
            guard UUID(uuidString: entry.deletingPathExtension().lastPathComponent) != nil,
                  let type = try? entry.resourceValues(forKeys: [.isRegularFileKey, .isDirectoryKey, .isSymbolicLinkKey]),
                  type.isSymbolicLink == false else { continue }
            if (entry.pathExtension == "tmp" && type.isRegularFile == true) ||
                (entry.pathExtension == "play" && type.isDirectory == true) {
                try? manager.removeItem(at: entry)
            }
        }
    }

    static func stage(_ store: RomBookmarkStore, uri: String, limit: UInt64) throws -> URL {
        try store.access(uri) { root, file in
            guard file != root else { throw RomFolderError.invalid }
            let manager = FileManager.default
            if manager.isUbiquitousItem(at: file) { try manager.startDownloadingUbiquitousItem(at: file) }
            return try coordinatedRead(file) { url in
                try RomBookmarkStore.validate(url, under: root)
                try check(url, limit: limit)
                try manager.createDirectory(at: cache, withIntermediateDirectories: true)
                let dest = cache.appendingPathComponent(UUID().uuidString + ".tmp")
                do {
                    try manager.copyItem(at: url, to: dest)
                    try check(dest, limit: limit)
                    return dest
                } catch {
                    try? manager.removeItem(at: dest)
                    // A clone needs none; a disc from another volume is copied.
                    let isFull = (error as? CocoaError)?.code == .fileWriteOutOfSpace
                    throw isFull ? RomFolderError.noSpace : error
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
