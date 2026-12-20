import Tauri
import WebKit

final class NostyraPlugin: Plugin {
    #if DEBUG
    override func load(webview: WKWebView) {
        guard NSClassFromString("XCTestCase") == nil else { return }
        DispatchQueue.main.asyncAfter(deadline: .now() + 1) { self.startSpike() }
    }

    private func startSpike() {
        guard let parent = manager.viewController, parent.presentedViewController == nil,
              let screen = SpikeScreen(spike: ()) else { return }
        parent.present(screen, animated: true)
    }
    #endif
}

@_cdecl("init_plugin_nostyra")
public func initPlugin() -> Plugin { NostyraPlugin() }
