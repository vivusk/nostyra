#if os(iOS)
import Tauri

final class NostyraPlugin: Plugin {
    let folders = RomBookmarkStore()
    let raCredentials = RaKeychainStore()
    let raCacheCipher = RaCacheCipher()
    var pendingPicker: Invoke?
}

@_cdecl("init_plugin_nostyra")
public func initPlugin() -> Plugin { NostyraPlugin() }
#endif
