#if os(iOS)
import AuthenticationServices
import NostyraFFI
import Tauri
import UIKit
import WebKit

enum PickerKind {
    case rom
    case sync
}

final class NostyraPlugin: Plugin {
    private var foregroundObserver: NSObjectProtocol?

    override func load(webview: WKWebView) {
        super.load(webview: webview)
        guard foregroundObserver == nil else { return }
        foregroundObserver = NotificationCenter.default.addObserver(
            forName: UIApplication.willEnterForegroundNotification, object: nil, queue: .main
        ) { _ in
            DispatchQueue.global(qos: .utility).async {
                nostyra_app_will_enter_foreground()
            }
        }
    }

    deinit {
        if let foregroundObserver {
            NotificationCenter.default.removeObserver(foregroundObserver)
        }
    }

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
