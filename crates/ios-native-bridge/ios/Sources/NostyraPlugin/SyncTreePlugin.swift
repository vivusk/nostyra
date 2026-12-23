#if os(iOS)
import Foundation
import Tauri
import UIKit
import UniformTypeIdentifiers

private struct SyncTreeArgs: Decodable {
    let uri: String?
    let path: String?
    let dest: String?
    let source: String?
    let recursive: Bool?
    let keepRead: Bool?
    let limit: UInt64?
    let timeoutMs: UInt64?
    let selectedIdentity: String?
}

private struct SyncChoiceReply: Encodable {
    let uri: String?
}

private struct SyncTreesReply: Encodable {
    let uris: [String]
}

private struct SyncGrantReply: Encodable {
    let identity: String
    let label: String
    let granted: Bool
    let downloading: Bool
}

private struct SyncListingReply: Encodable {
    let entries: [SyncTreeEntry]
}

private struct SyncSizeReply: Encodable {
    let size: UInt64
}

private struct SyncErrorReply: Encodable {
    let error: String
}

extension NostyraPlugin {
    private var syncScratchDir: URL {
        SyncTreeIo.scratchDirectory()
    }

    private func privateScratchFile(_ path: String) throws -> URL {
        try SyncTreeIo.validateScratchFile(path, in: syncScratchDir)
    }

    private func syncDeadline(_ timeoutMs: UInt64?) -> Date {
        let ms = min(max(timeoutMs ?? 15_000, 1), 60_000)
        return Date().addingTimeInterval(Double(ms) / 1000.0)
    }

    @objc func chooseSyncTree(_ invoke: Invoke) {
        DispatchQueue.main.async {
            guard self.pendingPicker == nil, let parent = self.manager.viewController,
                  parent.presentedViewController == nil else {
                invoke.resolve(SyncErrorReply(error: SyncTreeError.io.rawValue))
                return
            }
            self.pendingPickerKind = .sync
            self.pendingPicker = invoke
            let picker = UIDocumentPickerViewController(forOpeningContentTypes: [.folder], asCopy: false)
            picker.delegate = self
            parent.present(picker, animated: true)
        }
    }

    func finishSyncPicker(urls: [URL]?) {
        defer { pendingPicker = nil }
        guard let invoke = pendingPicker else { return }
        guard let url = urls?.first else {
            invoke.resolve(SyncChoiceReply(uri: nil))
            return
        }
        do {
            let uri = try syncFolders.save(url)
            invoke.resolve(SyncChoiceReply(uri: uri))
        } catch {
            invoke.resolve(SyncErrorReply(error: SyncTreeIo.mapError(error).rawValue))
        }
    }

    @objc func persistedSyncTrees(_ invoke: Invoke) {
        DispatchQueue.global(qos: .userInitiated).async {
            invoke.resolve(SyncTreesReply(uris: self.syncFolders.list()))
        }
    }

    @objc func releaseSyncTree(_ invoke: Invoke) {
        DispatchQueue.global(qos: .userInitiated).async {
            do {
                let args = try invoke.parseArgs(SyncTreeArgs.self)
                guard let uri = args.uri else {
                    invoke.resolve(SyncErrorReply(error: SyncTreeError.denied.rawValue))
                    return
                }
                try self.syncFolders.remove(uri)
                invoke.resolve([String: Bool]())
            } catch {
                invoke.resolve(SyncErrorReply(error: SyncTreeIo.mapError(error).rawValue))
            }
        }
    }

    @objc func checkSyncTree(_ invoke: Invoke) {
        DispatchQueue.global(qos: .userInitiated).async {
            do {
                let args = try invoke.parseArgs(SyncTreeArgs.self)
                guard let uri = args.uri else {
                    invoke.resolve(SyncErrorReply(error: SyncTreeError.denied.rawValue))
                    return
                }
                let grant = self.syncFolders.check(uri, selectedIdentity: args.selectedIdentity)
                invoke.resolve(SyncGrantReply(
                    identity: grant.identity,
                    label: grant.label,
                    granted: grant.granted,
                    downloading: grant.downloading
                ))
            } catch {
                invoke.resolve(SyncErrorReply(error: SyncTreeIo.mapError(error).rawValue))
            }
        }
    }

    @objc func syncTreeList(_ invoke: Invoke) {
        runSyncOp(invoke) { args, root, deadline in
            let entries = try SyncTreeIo.list(root: root, path: args.path ?? "", deadline: deadline)
            return SyncListingReply(entries: entries)
        }
    }

    @objc func syncTreeExport(_ invoke: Invoke) {
        runSyncOp(invoke) { args, root, deadline in
            guard let destPath = args.dest else { throw SyncTreeError.io }
            let dest = try self.privateScratchFile(destPath)
            let size = try SyncTreeIo.exportFile(
                root: root,
                path: args.path ?? "",
                dest: dest,
                limit: args.limit,
                deadline: deadline
            )
            return SyncSizeReply(size: size)
        }
    }

    @objc func syncTreeImport(_ invoke: Invoke) {
        runSyncOp(invoke) { args, root, deadline in
            guard let sourcePath = args.source else { throw SyncTreeError.io }
            let source = try self.privateScratchFile(sourcePath)
            let size = try SyncTreeIo.importFile(
                root: root,
                path: args.path ?? "",
                source: source,
                deadline: deadline
            )
            return SyncSizeReply(size: size)
        }
    }

    @objc func syncTreeDelete(_ invoke: Invoke) {
        runSyncOp(invoke) { args, root, deadline in
            try SyncTreeIo.delete(
                root: root,
                path: args.path ?? "",
                recursive: args.recursive ?? false,
                deadline: deadline
            )
            return [String: Bool]()
        }
    }

    private func runSyncOp<T: Encodable>(
        _ invoke: Invoke,
        _ work: @escaping (SyncTreeArgs, URL, Date) throws -> T
    ) {
        DispatchQueue.global(qos: .userInitiated).async {
            do {
                let args = try invoke.parseArgs(SyncTreeArgs.self)
                guard let uri = args.uri else {
                    invoke.resolve(SyncErrorReply(error: SyncTreeError.denied.rawValue))
                    return
                }
                let deadline = self.syncDeadline(args.timeoutMs)
                let reply = try self.syncFolders.access(uri) { root in
                    try work(args, root, deadline)
                }
                invoke.resolve(reply)
            } catch {
                invoke.resolve(SyncErrorReply(error: SyncTreeIo.mapError(error).rawValue))
            }
        }
    }
}
#endif
