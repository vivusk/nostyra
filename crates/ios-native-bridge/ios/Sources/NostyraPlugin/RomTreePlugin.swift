#if os(iOS)
import Tauri
import UIKit
import UniformTypeIdentifiers

private struct DocumentArgs: Decodable {
    let uri: String
    let extensions: [String]?
    let limit: UInt64?
}

private struct RaCredentialArgs: Decodable {
    let user: String
    let token: String
}

private struct RaCredentialsReply: Encodable {
    let user: String?
    let token: String?
}

private struct RaCacheArgs: Decodable {
    let data: String
}

private struct RaCacheReply: Encodable {
    let data: String
}

extension NostyraPlugin: UIDocumentPickerDelegate {
    @objc func chooseTree(_ invoke: Invoke) {
        DispatchQueue.main.async {
            guard self.pendingPicker == nil, let parent = self.manager.viewController,
                  parent.presentedViewController == nil else {
                invoke.reject("Close the current dialog first.")
                return
            }
            self.pendingPickerKind = .rom
            self.pendingPicker = invoke
            let picker = UIDocumentPickerViewController(forOpeningContentTypes: [.folder], asCopy: false)
            picker.delegate = self
            parent.present(picker, animated: true)
        }
    }

    func documentPickerWasCancelled(_ controller: UIDocumentPickerViewController) {
        if pendingPickerKind == .sync {
            finishSyncPicker(urls: nil)
            return
        }
        pendingPicker?.resolve([String: String]())
        pendingPicker = nil
    }

    func documentPicker(_ controller: UIDocumentPickerViewController, didPickDocumentsAt urls: [URL]) {
        if pendingPickerKind == .sync {
            finishSyncPicker(urls: urls)
            return
        }
        defer { pendingPicker = nil }
        guard let url = urls.first, let uri = try? folders.save(url) else {
            pendingPicker?.reject("Cannot save folder access. Try On My iPhone or iCloud Drive.")
            return
        }
        pendingPicker?.resolve(["uri": uri, "label": url.lastPathComponent])
    }

    private func perform<T: Encodable>(_ invoke: Invoke, _ work: @escaping (DocumentArgs) throws -> T) {
        DispatchQueue.global(qos: .userInitiated).async {
            do { invoke.resolve(try work(invoke.parseArgs(DocumentArgs.self))) }
            catch { invoke.reject((error as? RomFolderError ?? .unavailable).rawValue) }
        }
    }

    @objc func listTree(_ invoke: Invoke) {
        perform(invoke) { try RomDocumentListing.list(self.folders, uri: $0.uri, extensions: $0.extensions ?? []) }
    }

    @objc func listRomSiblings(_ invoke: Invoke) {
        perform(invoke) { try RomDocumentListing.list(self.folders, uri: $0.uri, extensions: nil) }
    }

    @objc func stageFile(_ invoke: Invoke) {
        perform(invoke) { args in
            let file = try RomFileStaging.stage(self.folders, uri: args.uri, limit: args.limit ?? 0)
            return ["path": file.path]
        }
    }

    @objc func removeTree(_ invoke: Invoke) {
        perform(invoke) { args in
            try self.folders.remove(args.uri)
            return true
        }
    }

    @objc func saveRaCredentials(_ invoke: Invoke) {
        DispatchQueue.global(qos: .userInitiated).async {
            do {
                let args = try invoke.parseArgs(RaCredentialArgs.self)
                try self.raCredentials.save(user: args.user, token: args.token)
                invoke.resolve([String: Bool]())
            } catch {
                invoke.reject("Cannot securely store RetroAchievements credentials")
            }
        }
    }

    @objc func loadRaCredentials(_ invoke: Invoke) {
        DispatchQueue.global(qos: .userInitiated).async {
            do {
                let creds = try self.raCredentials.load()
                invoke.resolve(RaCredentialsReply(user: creds?.user, token: creds?.token))
            } catch {
                invoke.reject("Cannot read RetroAchievements credentials")
            }
        }
    }

    @objc func clearRaCredentials(_ invoke: Invoke) {
        DispatchQueue.global(qos: .userInitiated).async {
            do {
                try self.raCredentials.clear()
                invoke.resolve([String: Bool]())
            } catch {
                invoke.reject("Cannot remove RetroAchievements credentials")
            }
        }
    }

    @objc func encryptRaCache(_ invoke: Invoke) {
        DispatchQueue.global(qos: .userInitiated).async {
            do {
                let args = try invoke.parseArgs(RaCacheArgs.self)
                let encrypted = try self.raCacheCipher.encrypt(args.data)
                invoke.resolve(RaCacheReply(data: encrypted))
            } catch {
                invoke.reject("Cannot encrypt achievement cache")
            }
        }
    }

    @objc func decryptRaCache(_ invoke: Invoke) {
        DispatchQueue.global(qos: .userInitiated).async {
            do {
                let args = try invoke.parseArgs(RaCacheArgs.self)
                let decrypted = try self.raCacheCipher.decrypt(args.data)
                invoke.resolve(RaCacheReply(data: decrypted))
            } catch {
                invoke.reject("Cannot decrypt achievement cache")
            }
        }
    }

    private struct EditControlsArgs: Decodable {
        let core: String
        let systemLabel: String
        let rewind: Bool
    }

    @objc func editControls(_ invoke: Invoke) {
        guard let args = try? invoke.parseArgs(EditControlsArgs.self) else {
            invoke.reject("Invalid control arguments.")
            return
        }
        DispatchQueue.main.async {
            guard let parent = self.manager.viewController, parent.presentedViewController == nil else {
                invoke.reject("Close the current dialog first.")
                return
            }
            parent.present(
                PadEditorViewController(core: args.core, systemLabel: args.systemLabel, rewinds: args.rewind),
                animated: true
            )
            invoke.resolve([String: Bool]())
        }
    }

    @objc func startGame(_ invoke: Invoke) {
        let args: GameLaunchArgs
        do {
            args = try invoke.parseArgs(GameLaunchArgs.self)
        } catch {
            invoke.reject("Invalid game launch arguments.")
            return
        }
        guard let corePath = args.resolvedCorePath(),
              FileManager.default.fileExists(atPath: corePath) else {
            invoke.reject("The core for this system is unavailable.")
            return
        }
        DispatchQueue.main.async {
            guard let parent = self.manager.viewController,
                  parent.presentedViewController == nil else {
                invoke.reject("Close the current dialog first.")
                return
            }
            let controller = GameViewController(args: args, corePath: corePath) { result in
                switch result {
                case .success:
                    invoke.resolve([String: Bool]())
                case .failure(let error):
                    invoke.reject(error.localizedDescription)
                }
            }
            parent.present(controller, animated: true)
        }
    }
}
#endif
