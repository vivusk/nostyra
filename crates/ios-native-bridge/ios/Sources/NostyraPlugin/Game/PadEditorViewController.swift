#if os(iOS)
#if canImport(NostyraFFI)
import NostyraGameLogic
#endif
import UIKit

/// The touch controls of a system, opened from the settings: no game runs. Matches Android
/// `PadEditorActivity.kt`.
final class PadEditorViewController: UIViewController {
    private let profile: PadProfile
    private let rewinds: Bool
    private let editsStore: PadEditsStore
    private var edits = PadEdits()
    private var editsKey: String?

    /// Where a game would show its picture.
    private let picture = UIView()
    private lazy var toolbar = GameToolbarView(profile: profile, onToggleAnalog: {})
    private lazy var padOverlay = GamePadOverlayView(
        profile: profile,
        controls: GameControlState(),
        onMenuTap: {},
        onQuickSaveTap: {},
        onQuickLoadTap: {},
        onFastForwardPress: {},
        onFastForwardRelease: { _ in },
        onFastForwardCancel: {},
        onNextViewTap: {}
    )
    private(set) lazy var editor = PadEditorView(
        kind: profile.kind,
        pictureAspect: { [profile] in profile.usualAspect },
        onChange: { [weak self] edits, finished in
            guard let self, let key = self.editsKey else { return }
            self.edits = edits
            if finished { self.editsStore[key] = edits }
            self.view.setNeedsLayout()
        },
        onDone: { [weak self] in self?.dismiss(animated: true) }
    )

    override var prefersHomeIndicatorAutoHidden: Bool { true }

    override var prefersStatusBarHidden: Bool { true }

    init(core: String, systemLabel: String, rewinds: Bool, editsStore: PadEditsStore = PadEditsStore()) {
        self.profile = padProfile(core: core, systemLabel: systemLabel)
        self.rewinds = rewinds
        self.editsStore = editsStore
        super.init(nibName: nil, bundle: nil)
        modalPresentationStyle = .fullScreen
    }

    required init?(coder: NSCoder) {
        fatalError("init(coder:) has not been implemented")
    }

    override func viewDidLoad() {
        super.viewDidLoad()
        view.backgroundColor = PadStyle.color(PadStyle.screen)
        picture.backgroundColor = PadStyle.color(PadStyle.control)
        toolbar.showAnalog(true)
        padOverlay.showAnalog(true)
        for part in [picture, toolbar, padOverlay, editor] { view.addSubview(part) }
    }

    override func viewDidLayoutSubviews() {
        super.viewDidLayoutSubviews()
        let bounds = view.bounds
        let insets = view.safeAreaInsets
        let safe = Box(
            left: Float(insets.left), top: Float(insets.top), right: Float(insets.right), bottom: Float(insets.bottom)
        )
        let width = Int(bounds.width.rounded())
        let height = Int(bounds.height.rounded())
        let key = padEditsKey(kind: profile.kind, width: width, height: height, view: .equal)
        if key != editsKey {
            editsKey = key
            edits = editsStore[key]
        }
        let layout = GameScreenLayout.compute(
            width: width,
            height: height,
            safe: usedSafeArea(kind: profile.kind, width: width, height: height, insets: safe),
            gestures: safe,
            density: 1,
            profile: profile,
            rewindAvailable: rewinds,
            edits: edits,
            editing: true
        )
        picture.frame = layout.pictureOutline(aspect: profile.usualAspect).cgRect
        toolbar.isHidden = layout.frame.toolbar == nil
        toolbar.frame = layout.frame.toolbar?.cgRect ?? .zero
        padOverlay.frame = bounds
        padOverlay.applyLayout(layout, touchHidden: false)
        editor.frame = bounds
        editor.show(layout, edits: edits, fixed: toolbar.buttonBoxes(in: view))
    }
}
#endif
