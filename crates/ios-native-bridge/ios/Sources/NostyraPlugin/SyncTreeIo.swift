import Foundation

enum SyncTreeError: String, Error, Equatable {
    case notFound = "not_found"
    case denied = "denied"
    case full = "full"
    case timeout = "timeout"
    case io = "io"
}

struct SyncTreeEntry: Encodable, Equatable {
    let name: String
    let dir: Bool
}

/// Coordinated, atomic file operations for iOS Local folder cloud sync.
/// Uses `NSFileCoordinator` for iCloud Drive / File Provider safety, respects
/// operation deadlines, and replaces target files atomically via `replaceItemAt`.
enum SyncTreeIo {
    private static let chunkSize = 65_536
    private static let defaultBundleId = "com.nostyra.launcher"

    /// Matches Tauri's `app.path().app_cache_dir().join("sync-tree")` on iOS:
    /// `<Container>/Library/Caches/<bundleId>/sync-tree`.
    static func scratchDirectory(
        cachesDir: URL = FileManager.default.urls(for: .cachesDirectory, in: .userDomainMask)[0],
        bundleId: String? = Bundle.main.bundleIdentifier
    ) -> URL {
        let id = bundleId.flatMap { $0.isEmpty ? nil : $0 } ?? defaultBundleId
        return cachesDir
            .appendingPathComponent(id)
            .appendingPathComponent("sync-tree")
    }

    static func validateScratchFile(_ path: String, in scratchDir: URL) throws -> URL {
        try FileManager.default.createDirectory(at: scratchDir, withIntermediateDirectories: true)
        let scratch = scratchDir.resolvingSymlinksInPath().standardizedFileURL
        let candidate = URL(fileURLWithPath: path).resolvingSymlinksInPath().standardizedFileURL
        guard candidate.pathComponents.starts(with: scratch.pathComponents),
              candidate.pathComponents.count > scratch.pathComponents.count else {
            throw SyncTreeError.denied
        }
        return candidate
    }

    static func mapError(_ error: Error) -> SyncTreeError {
        if let syncError = error as? SyncTreeError {
            return syncError
        }
        let nsError = error as NSError
        if nsError.domain == NSCocoaErrorDomain {
            switch nsError.code {
            case NSFileNoSuchFileError, NSFileReadNoSuchFileError:
                return .notFound
            case NSFileReadNoPermissionError, NSFileWriteNoPermissionError:
                return .denied
            case NSFileWriteOutOfSpaceError:
                return .full
            case NSUserCancelledError:
                return .timeout
            default:
                break
            }
        }
        if nsError.domain == NSPOSIXErrorDomain {
            switch nsError.code {
            case Int(ENOENT):
                return .notFound
            case Int(EACCES), Int(EPERM):
                return .denied
            case Int(ENOSPC):
                return .full
            default:
                break
            }
        }
        if let underlying = nsError.userInfo[NSUnderlyingErrorKey] as? Error {
            return mapError(underlying)
        }
        return .io
    }

    static func resolvePath(_ relativePath: String, under root: URL) throws -> URL {
        let rootStd = root.resolvingSymlinksInPath().standardizedFileURL
        let rootParts = rootStd.pathComponents
        let segments = relativePath.split(separator: "/", omittingEmptySubsequences: true)
        var current = rootStd
        for seg in segments {
            let name = String(seg)
            guard !name.isEmpty, name != ".", name != "..", !name.contains("\0") else {
                throw SyncTreeError.denied
            }
            current.appendPathComponent(name)
            if (try? current.resourceValues(forKeys: [.isSymbolicLinkKey]).isSymbolicLink) == true {
                throw SyncTreeError.denied
            }
        }
        let targetStd = current.resolvingSymlinksInPath().standardizedFileURL
        guard targetStd.pathComponents.starts(with: rootParts) else {
            throw SyncTreeError.denied
        }
        return current
    }

    private static func checkDeadline(_ deadline: Date) throws {
        if Date() >= deadline {
            throw SyncTreeError.timeout
        }
    }

    private static func withCoordinator<T>(
        deadline: Date,
        _ work: (NSFileCoordinator) throws -> T
    ) throws -> T {
        try checkDeadline(deadline)
        let coordinator = NSFileCoordinator(filePresenter: nil)
        let remaining = deadline.timeIntervalSinceNow
        if remaining <= 0 {
            throw SyncTreeError.timeout
        }
        let cancelItem = DispatchWorkItem {
            coordinator.cancel()
        }
        DispatchQueue.global(qos: .utility).asyncAfter(
            deadline: .now() + remaining,
            execute: cancelItem
        )
        defer { cancelItem.cancel() }
        do {
            return try work(coordinator)
        } catch {
            if Date() >= deadline {
                throw SyncTreeError.timeout
            }
            throw mapError(error)
        }
    }

    static func list(root: URL, path: String, deadline: Date) throws -> [SyncTreeEntry] {
        let target = try resolvePath(path, under: root)
        return try withCoordinator(deadline: deadline) { coordinator in
            var coordError: NSError?
            var result: Result<[SyncTreeEntry], Error>?
            coordinator.coordinate(readingItemAt: target, options: [], error: &coordError) { url in
                result = Result {
                    try checkDeadline(deadline)
                    var isDir: ObjCBool = false
                    guard FileManager.default.fileExists(atPath: url.path, isDirectory: &isDir) else {
                        throw SyncTreeError.notFound
                    }
                    guard isDir.boolValue else {
                        throw SyncTreeError.io
                    }
                    let children = try FileManager.default.contentsOfDirectory(
                        at: url,
                        includingPropertiesForKeys: [.isDirectoryKey, .isSymbolicLinkKey],
                        options: []
                    )
                    var entries: [SyncTreeEntry] = []
                    entries.reserveCapacity(children.count)
                    for child in children {
                        try checkDeadline(deadline)
                        let values = try? child.resourceValues(forKeys: [.isDirectoryKey, .isSymbolicLinkKey])
                        if values?.isSymbolicLink == true {
                            continue
                        }
                        entries.append(SyncTreeEntry(
                            name: child.lastPathComponent,
                            dir: values?.isDirectory == true
                        ))
                    }
                    return entries
                }
            }
            if let coordError = coordError {
                throw mapError(coordError)
            }
            guard let result = result else {
                throw SyncTreeError.timeout
            }
            return try result.get()
        }
    }

    static func exportFile(
        root: URL,
        path: String,
        dest: URL,
        limit: UInt64?,
        deadline: Date
    ) throws -> UInt64 {
        let source = try resolvePath(path, under: root)
        return try withCoordinator(deadline: deadline) { coordinator in
            var coordError: NSError?
            var result: Result<UInt64, Error>?
            coordinator.coordinate(readingItemAt: source, options: [], error: &coordError) { url in
                result = Result {
                    try checkDeadline(deadline)
                    var isDir: ObjCBool = false
                    guard FileManager.default.fileExists(atPath: url.path, isDirectory: &isDir) else {
                        throw SyncTreeError.notFound
                    }
                    guard !isDir.boolValue else {
                        throw SyncTreeError.io
                    }
                    let reader = try FileHandle(forReadingFrom: url)
                    defer { try? reader.close() }
                    let parent = dest.deletingLastPathComponent()
                    try FileManager.default.createDirectory(at: parent, withIntermediateDirectories: true)
                    if !FileManager.default.createFile(atPath: dest.path, contents: nil) {
                        throw SyncTreeError.io
                    }
                    let writer = try FileHandle(forWritingTo: dest)
                    var total: UInt64 = 0
                    do {
                        while true {
                            try checkDeadline(deadline)
                            let chunk = try reader.read(upToCount: chunkSize) ?? Data()
                            if chunk.isEmpty {
                                break
                            }
                            try checkDeadline(deadline)
                            total += UInt64(chunk.count)
                            if let limit = limit, total > limit {
                                throw SyncTreeError.io
                            }
                            try writer.write(contentsOf: chunk)
                        }
                        try writer.close()
                        return total
                    } catch {
                        try? writer.close()
                        try? FileManager.default.removeItem(at: dest)
                        throw error
                    }
                }
            }
            if let coordError = coordError {
                throw mapError(coordError)
            }
            guard let result = result else {
                throw SyncTreeError.timeout
            }
            return try result.get()
        }
    }

    static func importFile(
        root: URL,
        path: String,
        source: URL,
        deadline: Date
    ) throws -> UInt64 {
        let target = try resolvePath(path, under: root)
        let rootStd = root.resolvingSymlinksInPath().standardizedFileURL
        guard target.resolvingSymlinksInPath().standardizedFileURL != rootStd else {
            throw SyncTreeError.denied
        }
        return try withCoordinator(deadline: deadline) { coordinator in
            var coordError: NSError?
            var result: Result<UInt64, Error>?
            coordinator.coordinate(writingItemAt: target, options: .forReplacing, error: &coordError) { url in
                result = Result {
                    try checkDeadline(deadline)
                    let parent = url.deletingLastPathComponent()
                    try FileManager.default.createDirectory(at: parent, withIntermediateDirectories: true)
                    let tempURL = parent.appendingPathComponent(".nostyra-tmp-\(UUID().uuidString)")
                    let reader = try FileHandle(forReadingFrom: source)
                    defer { try? reader.close() }
                    if !FileManager.default.createFile(atPath: tempURL.path, contents: nil) {
                        throw SyncTreeError.io
                    }
                    let writer = try FileHandle(forWritingTo: tempURL)
                    do {
                        while true {
                            try checkDeadline(deadline)
                            let chunk = try reader.read(upToCount: chunkSize) ?? Data()
                            if chunk.isEmpty {
                                break
                            }
                            try checkDeadline(deadline)
                            try writer.write(contentsOf: chunk)
                        }
                        try writer.synchronize()
                        try writer.close()
                        try checkDeadline(deadline)
                        _ = try FileManager.default.replaceItemAt(url, withItemAt: tempURL)
                        let attrs = try FileManager.default.attributesOfItem(atPath: url.path)
                        guard let size = attrs[.size] as? NSNumber else {
                            throw SyncTreeError.io
                        }
                        return size.uint64Value
                    } catch {
                        try? writer.close()
                        try? FileManager.default.removeItem(at: tempURL)
                        throw error
                    }
                }
            }
            if let coordError = coordError {
                throw mapError(coordError)
            }
            guard let result = result else {
                throw SyncTreeError.timeout
            }
            return try result.get()
        }
    }

    static func delete(root: URL, path: String, recursive: Bool, deadline: Date) throws {
        let target = try resolvePath(path, under: root)
        let rootStd = root.resolvingSymlinksInPath().standardizedFileURL
        guard target.resolvingSymlinksInPath().standardizedFileURL != rootStd else {
            throw SyncTreeError.denied
        }
        try withCoordinator(deadline: deadline) { coordinator in
            var coordError: NSError?
            var result: Result<Void, Error>?
            coordinator.coordinate(writingItemAt: target, options: .forDeleting, error: &coordError) { url in
                result = Result {
                    try checkDeadline(deadline)
                    var isDir: ObjCBool = false
                    guard FileManager.default.fileExists(atPath: url.path, isDirectory: &isDir) else {
                        return
                    }
                    if isDir.boolValue && !recursive {
                        let contents = try FileManager.default.contentsOfDirectory(atPath: url.path)
                        if !contents.isEmpty {
                            throw SyncTreeError.io
                        }
                    }
                    try FileManager.default.removeItem(at: url)
                }
            }
            if let coordError = coordError {
                throw mapError(coordError)
            }
            guard let result = result else {
                throw SyncTreeError.timeout
            }
            try result.get()
        }
    }
}
