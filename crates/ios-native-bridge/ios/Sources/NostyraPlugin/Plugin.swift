#if os(iOS)
import AuthenticationServices
import Tauri
import UIKit

enum PickerKind {
    case rom
    case sync
}

final class NostyraPlugin: Plugin {
    let folders = RomBookmarkStore()
    let syncFolders = SyncBookmarkStore()
    let raCredentials = RaKeychainStore()
    let raCacheCipher = RaCacheCipher()
    let driveTokens = DriveTokenKeychain()
    var pendingPicker: Invoke?
    var pendingPickerKind: PickerKind = .rom
    var activeAuthSession: ASWebAuthenticationSession?
    let backgroundTaskLock = NSLock()
    var nextBackgroundTaskId: UInt64 = 1
    var backgroundTasks: [UInt64: UIBackgroundTaskIdentifier] = [:]
}

@_cdecl("init_plugin_nostyra")
public func initPlugin() -> Plugin {
    _ = RomFileStaging.cache
    return NostyraPlugin()
}
#endif
