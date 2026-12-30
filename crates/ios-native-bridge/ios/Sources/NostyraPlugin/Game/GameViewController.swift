#if os(iOS)
#if canImport(NostyraFFI)
import NostyraGameLogic
#endif
import UIKit

/// Fullscreen native game view controller hosting Metal video, audio, touch controls,
/// hardware gamepad input, in-game menu sheet, slot picker, SNES rewind, fast-forward,
/// PS1 dual analog sticks, and iOS foreground/background lifecycle.
final class GameViewController: UIViewController {
    private static let fastForwardTapTimeoutMs: Int64 = 400

    private let args: GameLaunchArgs
    private let corePath: String
    /// Another grip of a Wii Remote brings another pad.
    private var profile: PadProfile
    private let gripChoice: WiiGripChoice
    private let onLaunchResult: (Result<Void, Error>) -> Void

    let controls = GameControlState()
    private let videoView = GameMetalView()
    private let audio = GameAudioOutput()
    private(set) lazy var emulation = GameEmulationThread(
        args: args,
        corePath: corePath,
        profile: profile,
        controls: controls,
        videoView: videoView,
        audio: audio
    )
    private lazy var toolbar = GameToolbarView(
        profile: profile,
        onToggleAnalog: { [weak self] in self?.toggleAnalog() }
    )
    private lazy var padOverlay = makePadOverlay()
    /// Over a second screen, or over a picture that a Wii Remote points at.
    private lazy var penView = makePenView()
    /// Of the game's last picture; empty before the first one.
    private var picture = PenPicture(width: 0, height: 0)
    private let editsStore = PadEditsStore()
    /// The player's changes to the pad as it is shown now, and where they are kept.
    private var edits = PadEdits()
    private var editsKey: String?
    private(set) var editor: PadEditorView?
    private lazy var screenViews = GameScreenViews(statesPath: args.states)
    private lazy var rewindOverlay = GameRewindOverlay(
        onStepBack: { [weak self] completion in
            self?.emulation.queueRewindStep(completion: completion)
        },
        onResumeHere: { [weak self] in
            self?.resumeGame()
        }
    )
    private let noticeBanner = GameNoticeBanner()
    private var controllerInput: GameControllerInput?
    /// The touch controls hide then. A test says it itself, whatever is connected to the Mac.
    lazy var hasController: () -> Bool = { [weak self] in self?.controllerInput?.hasConnectedController == true }

    private let saveRetryOverlay = UIView()
    private let saveRetryLabel = UILabel()
    private let saveRetryExitButton = UIButton(type: .system)

    private var lifecycleObservers: [NSObjectProtocol] = []
    private var backgroundSaveInFlight = false
    private var savedSinceResign = false
    private var launched = false
    private var launchReported = false
    private var exiting = false
    private var menuOpen = false
    private var rewindShown = false

    override var prefersHomeIndicatorAutoHidden: Bool { true }
    override var preferredScreenEdgesDeferringSystemGestures: UIRectEdge { .all }
    override var prefersStatusBarHidden: Bool { true }

    init(
        args: GameLaunchArgs,
        corePath: String,
        onLaunchResult: @escaping (Result<Void, Error>) -> Void
    ) {
        self.args = args
        self.corePath = corePath
        self.gripChoice = WiiGripChoice(statesPath: args.states)
        self.profile = padProfile(core: args.core, systemLabel: args.systemLabel, grip: gripChoice.grip)
        self.onLaunchResult = onLaunchResult
        super.init(nibName: nil, bundle: nil)
        modalPresentationStyle = .fullScreen
    }

    required init?(coder: NSCoder) {
        fatalError("init(coder:) has not been implemented")
    }

    deinit {
        let center = NotificationCenter.default
        for token in lifecycleObservers {
            center.removeObserver(token)
        }
        lifecycleObservers.removeAll()
        controllerInput?.stop()
    }

    override func viewDidLoad() {
        super.viewDidLoad()
        view.backgroundColor = PadStyle.color(PadStyle.screen)

        videoView.onResize = { [weak self] in self?.emulation.redraw() }
        view.addSubview(videoView)
        // Under the pad, which lets every touch beside its buttons through.
        if let penView { view.addSubview(penView) }
        view.addSubview(toolbar)
        view.addSubview(padOverlay)
        view.addSubview(rewindOverlay)
        setupSaveRetryOverlay()
        setupNoticeBanner()

        audio.onInterrupt = { [weak self] in
            DispatchQueue.main.async {
                self?.openMenu()
            }
        }

        controllerInput = GameControllerInput(
            controls: controls,
            isAnalogEnabled: { [weak self] in
                guard let self else { return false }
                return self.profile.kind.sticksAlwaysOn || self.profile.kind == .ps1 && self.emulation.analog.enabled
            },
            onConnectionChanged: { [weak self] _ in
                guard let self else { return }
                // A controller hides what the editor shows.
                if self.hasController() { self.closeEditor() }
                self.view.setNeedsLayout()
            },
            onMenuToggle: { [weak self] in
                guard let self else { return }
                if self.editor != nil { return self.closeEditor() }
                if let presented = self.presentedViewController {
                    presented.dismiss(animated: true)
                } else {
                    self.openMenu()
                }
            }
        )

        wireEmulationCallbacks()
        registerLifecycleObservers()
    }

    override func viewWillAppear(_ animated: Bool) {
        super.viewWillAppear(animated)
        videoView.setNeedsLayout()
    }

    override func viewDidAppear(_ animated: Bool) {
        super.viewDidAppear(animated)
        guard !launched else { return }
        launched = true
        UIApplication.shared.isIdleTimerDisabled = true
        if let patchNotice = args.patchNotice, !patchNotice.isEmpty {
            noticeBanner.show(patchNotice)
        }
        emulation.start()
    }

    override func viewDidDisappear(_ animated: Bool) {
        super.viewDidDisappear(animated)
        UIApplication.shared.isIdleTimerDisabled = false
        if isBeingDismissed || isMovingFromParent || navigationController?.isBeingDismissed == true {
            videoView.markSurfaceDetached()
        }
    }

    override func viewDidLayoutSubviews() {
        super.viewDidLayoutSubviews()
        let bounds = view.bounds
        let safe = view.safeAreaInsets
        let touchHidden = hasController()
        let portrait = bounds.height >= bounds.width
        let gesturesBox = Box(
            left: Float(safe.left),
            top: Float(safe.top),
            right: Float(safe.right),
            bottom: Float(safe.bottom)
        )
        let width = Int(bounds.width.rounded())
        let height = Int(bounds.height.rounded())
        let screenView = screenViews.view(portrait: portrait)
        let key = padEditsKey(kind: profile.kind, width: width, height: height, view: screenView)
        if key != editsKey {
            editsKey = key
            edits = editsStore[key]
        }
        let layout = GameScreenLayout.compute(
            width: width,
            height: height,
            safe: usedSafeArea(kind: profile.kind, width: width, height: height, insets: gesturesBox),
            gestures: gesturesBox,
            density: 1,
            profile: profile,
            view: screenView,
            touchControlsHidden: touchHidden,
            rewindAvailable: emulation.rewind.available,
            edits: edits,
            editing: editor != nil
        )

        videoView.frame = layout.frame.game.cgRect
        let screens = layout.frame.screens.map(\.cgRect)
        videoView.showScreens(screens.map { $0.offsetBy(dx: -videoView.frame.minX, dy: -videoView.frame.minY) })
        if profile.grip != nil, let aspect = profile.displayAspect {
            penView?.frame = layout.frame.picture(aspect: aspect).cgRect
        } else {
            penView?.frame = screens.last ?? .zero
        }
        if let toolbarBox = layout.frame.toolbar {
            toolbar.frame = toolbarBox.cgRect
            toolbar.isHidden = false
        } else {
            toolbar.isHidden = true
        }
        padOverlay.frame = bounds
        padOverlay.applyLayout(layout, touchHidden: touchHidden)
        editor?.frame = bounds
        editor?.show(layout, edits: edits, fixed: toolbar.buttonBoxes(in: view))
        rewindOverlay.frame = bounds
        saveRetryOverlay.frame = bounds
    }

    override func viewWillTransition(to size: CGSize, with coordinator: UIViewControllerTransitionCoordinator) {
        super.viewWillTransition(to: size, with: coordinator)
        releaseTouches()
        coordinator.animate(alongsideTransition: { _ in
            self.view.setNeedsLayout()
            self.view.layoutIfNeeded()
        })
    }

    // MARK: - Emulation wiring

    private func wireEmulationCallbacks() {
        emulation.onOpenResult = { [weak self] result in
            DispatchQueue.main.async {
                guard let self else { return }
                switch result {
                case .success:
                    self.reportLaunchOnce(.success(()))
                case .failure(let message):
                    self.reportLaunchOnce(.failure(NSError(
                        domain: "com.nostyra.launcher",
                        code: 1,
                        userInfo: [NSLocalizedDescriptionKey: message]
                    )))
                }
            }
        }

        emulation.onNotice = { [weak self] message in
            DispatchQueue.main.async {
                self?.noticeBanner.show(message)
            }
        }

        emulation.onRewindAvailabilityChanged = { [weak self] in
            DispatchQueue.main.async {
                self?.refreshRewindUI()
            }
        }

        emulation.onPictureChanged = { [weak self] picture in
            DispatchQueue.main.async {
                guard let self else { return }
                self.picture = picture
                self.penView?.picture = picture
            }
        }

        emulation.onSaveBlockedChanged = { [weak self] blocked in
            DispatchQueue.main.async {
                guard let self else { return }
                self.saveRetryOverlay.isHidden = !blocked
                if blocked {
                    UIApplication.shared.isIdleTimerDisabled = false
                }
            }
        }

        emulation.onFinish = { [weak self] in
            DispatchQueue.main.async {
                guard let self else { return }
                UIApplication.shared.isIdleTimerDisabled = false
                self.controllerInput?.stop()
                if self.presentedViewController != nil {
                    self.dismiss(animated: false) {
                        if self.presentingViewController != nil {
                            self.dismiss(animated: true)
                        }
                    }
                } else if self.presentingViewController != nil {
                    self.dismiss(animated: true)
                }
            }
        }
    }

    private func reportLaunchOnce(_ result: Result<Void, Error>) {
        guard !launchReported else { return }
        launchReported = true
        onLaunchResult(result)
    }

    // MARK: - Menu, Slot Picker, Rewind, Fast-forward, Analog

    private func openMenu() {
        guard !menuOpen, editor == nil, presentedViewController == nil, !emulation.waitingForSaveRetry else { return }
        menuOpen = true
        pauseForUI()

        let menuState = GameMenuState(
            label: profile.label,
            slot: emulation.states.selected,
            slotSaved: emulation.states.selectedSaved,
            speed: emulation.speed.base,
            analog: profile.kind == .ps1 ? emulation.analog.enabled : nil,
            lidClosed: profile.kind == .ds ? emulation.dualScreen.closed : nil,
            grip: profile.grip,
            controlsEditable: !hasController(),
            rewindAvailable: emulation.rewind.available,
            benchmarkAvailable: GameBenchmarkRun.isAvailable,
            benchmarkRemainingSeconds: emulation.benchmarkRemainingSeconds
        )

        let actions = GameMenuActions(
            resume: { [weak self] in
                self?.menuOpen = false
                self?.resumeGame()
            },
            save: { [weak self] in
                guard let self else { return }
                self.menuOpen = false
                self.emulation.queueSaveState(slot: self.emulation.states.selected)
                self.resumeGame()
            },
            load: { [weak self] in
                guard let self else { return }
                self.menuOpen = false
                self.emulation.queueLoadState(slot: self.emulation.states.selected)
                self.resumeGame()
            },
            pickSlot: { [weak self] in
                self?.menuOpen = false
                self?.openSlotPicker()
            },
            selectSpeed: { [weak self] speed in
                guard let self else { return }
                self.emulation.speed.select(speed)
                self.refreshSpeedUI()
            },
            toggleAnalog: { [weak self] in
                self?.toggleAnalog()
            },
            toggleLid: { [weak self] in
                self?.emulation.dualScreen.closed.toggle()
            },
            selectGrip: { [weak self] grip in
                self?.selectGrip(grip)
            },
            editControls: { [weak self] in
                self?.menuOpen = false
                self?.openEditor()
            },
            openRewind: { [weak self] in
                self?.menuOpen = false
                self?.openRewindOverlay()
            },
            startBenchmark: { [weak self] in
                guard let self else { return }
                self.menuOpen = false
                self.emulation.startBenchmark()
                self.refreshSpeedUI()
                self.resumeGame()
            },
            exit: { [weak self] in
                self?.menuOpen = false
                self?.requestExit()
            }
        )

        let sheet = GameMenuSheetViewController(state: menuState, actions: actions)
        present(sheet, animated: true)
    }

    /// The game is paused already, by the menu.
    func openEditor() {
        guard editor == nil, !hasController() else { return resumeGame() }
        let editor = PadEditorView(
            kind: profile.kind,
            pictureAspect: { [weak self] in
                guard let self else { return 4 / 3 }
                if let aspect = self.profile.displayAspect { return aspect }
                return self.picture.height > 0 ? Float(self.picture.width) / Float(self.picture.height) : 4 / 3
            },
            onChange: { [weak self] edits, finished in
                guard let self, let key = self.editsKey else { return }
                self.edits = edits
                if finished { self.editsStore[key] = edits }
                self.view.setNeedsLayout()
            },
            onDone: { [weak self] in self?.closeEditor() }
        )
        self.editor = editor
        view.insertSubview(editor, aboveSubview: padOverlay)
        view.setNeedsLayout()
    }

    /// Back to the menu, as from the slot picker.
    private func closeEditor() {
        guard let editor else { return }
        editor.removeFromSuperview()
        self.editor = nil
        view.setNeedsLayout()
        openMenu()
    }

    private func openSlotPicker() {
        let entries = emulation.states.slotEntries()
        let picker = GameSlotPickerViewController(
            systemLabel: profile.label,
            slots: entries,
            selectedSlot: emulation.states.selected,
            onSelect: { [weak self] slot in
                self?.emulation.states.select(slot: slot)
            },
            onClose: { [weak self] in
                self?.openMenu()
            }
        )
        present(picker, animated: true)
    }

    private func openRewindOverlay() {
        guard emulation.rewind.available else {
            resumeGame()
            return
        }
        pauseForUI()
        rewindOverlay.show()
    }

    private func quickSave() {
        guard !emulation.waitingForSaveRetry else { return }
        emulation.queueSaveState(slot: emulation.states.selected)
    }

    private func quickLoad() {
        guard !emulation.waitingForSaveRetry else { return }
        emulation.queueLoadState(slot: emulation.states.selected)
    }

    private func pressFastForward() {
        emulation.speed.press()
        refreshSpeedUI()
    }

    private func releaseFastForward(heldMillis: Int64) {
        emulation.speed.release(heldMillis: heldMillis, tapTimeoutMillis: Self.fastForwardTapTimeoutMs)
        refreshSpeedUI()
    }

    private func cancelFastForward() {
        emulation.speed.cancelHold()
        refreshSpeedUI()
    }

    private func holdRewind(_ held: Bool) {
        emulation.rewind.hold(held)
        refreshRewindUI()
    }

    /// The fingers may lie over something else in a moment: each has to come down again.
    private func releaseTouches() {
        padOverlay.cancelAllTouches()
        penView?.cancel()
        controls.clearTouch()
        cancelHoldActions()
    }

    private func showNextView() {
        releaseTouches()
        let portrait = view.bounds.height >= view.bounds.width
        screenViews.choose(screenViews.view(portrait: portrait).next(portrait: portrait), portrait: portrait)
        view.setNeedsLayout()
    }

    private func makePadOverlay() -> GamePadOverlayView {
        GamePadOverlayView(
            profile: profile,
            controls: controls,
            onMenuTap: { [weak self] in self?.openMenu() },
            onQuickSaveTap: { [weak self] in self?.quickSave() },
            onQuickLoadTap: { [weak self] in self?.quickLoad() },
            onFastForwardPress: { [weak self] in self?.pressFastForward() },
            onFastForwardRelease: { [weak self] heldMs in self?.releaseFastForward(heldMillis: heldMs) },
            onFastForwardCancel: { [weak self] in self?.cancelFastForward() },
            onNextViewTap: { [weak self] in self?.showNextView() },
            onRewindHold: { [weak self] held in self?.holdRewind(held) }
        )
    }

    private func makePenView() -> PenView? {
        if profile.kind == .ds { return PenView(pen: controls.pen) }
        guard profile.grip?.points == true else { return nil }
        return PenView(pen: controls.pen, picture: picture, label: "Picture, touch to point")
    }

    private func selectGrip(_ grip: WiiGrip) {
        releaseTouches()
        gripChoice.choose(grip)
        emulation.wiiRemote?.grip = grip
        profile = padProfile(core: args.core, systemLabel: args.systemLabel, grip: grip)
        padOverlay.removeFromSuperview()
        penView?.removeFromSuperview()
        padOverlay = makePadOverlay()
        penView = makePenView()
        // In the same order as in `viewDidLoad`.
        view.insertSubview(padOverlay, aboveSubview: toolbar)
        if let penView { view.insertSubview(penView, aboveSubview: videoView) }
        refreshSpeedUI()
        view.setNeedsLayout()
    }

    private func toggleAnalog() {
        releaseTouches()
        let next = !emulation.analog.enabled
        emulation.analog.enabled = next
        toolbar.showAnalog(next)
        padOverlay.showAnalog(next)
        controllerInput?.refresh()
    }

    private func cancelHoldActions() {
        emulation.speed.cancelHold()
        emulation.rewind.hold(false)
        refreshSpeedUI()
        refreshRewindUI()
    }

    private func refreshSpeedUI() {
        padOverlay.showFastForward(emulation.speed.fastForward)
    }

    private func refreshRewindUI() {
        padOverlay.showRewind(held: emulation.rewind.active)
        let available = emulation.rewind.available
        if available != rewindShown {
            rewindShown = available
            view.setNeedsLayout()
        }
    }

    private func pauseForUI() {
        emulation.setPaused(true)
        releaseTouches()
        controls.clear()
        UIApplication.shared.isIdleTimerDisabled = false
    }

    private func resumeGame() {
        guard !emulation.waitingForSaveRetry else { return }
        rewindOverlay.hide()
        controllerInput?.refresh()
        emulation.setPaused(false)
        UIApplication.shared.isIdleTimerDisabled = true
    }

    private func requestExit() {
        releaseTouches()
        controls.clear()
        if !exiting || emulation.waitingForSaveRetry {
            exiting = true
            emulation.requestExit()
        }
    }

    // MARK: - App Lifecycle

    private func registerLifecycleObservers() {
        let center = NotificationCenter.default

        lifecycleObservers.append(center.addObserver(
            forName: UIApplication.willResignActiveNotification,
            object: nil,
            queue: .main
        ) { [weak self] _ in
            guard let self else { return }
            self.pauseForUI()
            self.flushAndAutoSaveInBackgroundTask()
        })

        lifecycleObservers.append(center.addObserver(
            forName: UIApplication.didEnterBackgroundNotification,
            object: nil,
            queue: .main
        ) { [weak self] _ in
            guard let self else { return }
            self.flushAndAutoSaveInBackgroundTask()
        })

        lifecycleObservers.append(center.addObserver(
            forName: UIApplication.didBecomeActiveNotification,
            object: nil,
            queue: .main
        ) { [weak self] _ in
            guard let self else { return }
            self.savedSinceResign = false
            guard self.launched else { return }
            // Stay paused after returning from background/interruption; present menu so user taps Resume.
            if self.emulation.isPaused && !self.menuOpen && self.editor == nil && self.presentedViewController == nil && self.rewindOverlay.isHidden && !self.emulation.waitingForSaveRetry {
                self.openMenu()
            }
        })
    }

    private func flushAndAutoSaveInBackgroundTask() {
        guard !savedSinceResign else { return }
        savedSinceResign = true
        guard !backgroundSaveInFlight else { return }
        backgroundSaveInFlight = true

        let app = UIApplication.shared
        var taskId = UIBackgroundTaskIdentifier.invalid
        var finished = false
        // Expiration and save completion both finalize on the main queue.
        let finish: () -> Void = { [weak self] in
            guard !finished else { return }
            finished = true
            if taskId != .invalid {
                let activeTask = taskId
                taskId = .invalid
                app.endBackgroundTask(activeTask)
            }
            self?.backgroundSaveInFlight = false
        }
        taskId = app.beginBackgroundTask(withName: "nostyra-save-flush", expirationHandler: finish)
        emulation.flushAndAutoSave { _ in
            DispatchQueue.main.async(execute: finish)
        }
    }

    // MARK: - Save-Retry Overlay & Notice Banner

    private func setupSaveRetryOverlay() {
        saveRetryOverlay.backgroundColor = UIColor(white: 0, alpha: 0.78)
        saveRetryOverlay.isHidden = true

        let card = UIStackView()
        card.axis = .vertical
        card.spacing = 12
        card.alignment = .fill
        card.layoutMargins = UIEdgeInsets(top: 20, left: 24, bottom: 20, right: 24)
        card.isLayoutMarginsRelativeArrangement = true
        card.backgroundColor = PadStyle.color(PadStyle.chip)
        card.layer.cornerRadius = 16
        card.translatesAutoresizingMaskIntoConstraints = false

        saveRetryLabel.text = "Save failed. Tap \(GameEmulationThread.saveRetryExitTitle) to save again."
        saveRetryLabel.font = UIFont.systemFont(ofSize: 16, weight: .bold)
        saveRetryLabel.textColor = PadStyle.color(PadStyle.text)
        saveRetryLabel.textAlignment = .center
        saveRetryLabel.numberOfLines = 0

        saveRetryExitButton.setTitle(GameEmulationThread.saveRetryExitTitle, for: .normal)
        saveRetryExitButton.setTitleColor(PadStyle.color(PadStyle.text), for: .normal)
        saveRetryExitButton.titleLabel?.font = UIFont.systemFont(ofSize: 16, weight: .semibold)
        saveRetryExitButton.backgroundColor = PadStyle.color(0xffff7a85)
        saveRetryExitButton.layer.cornerRadius = 10
        saveRetryExitButton.addTarget(self, action: #selector(handleRetryExitTap), for: .touchUpInside)

        card.addArrangedSubview(saveRetryLabel)
        card.addArrangedSubview(saveRetryExitButton)
        saveRetryOverlay.addSubview(card)
        view.addSubview(saveRetryOverlay)

        NSLayoutConstraint.activate([
            card.centerXAnchor.constraint(equalTo: saveRetryOverlay.centerXAnchor),
            card.centerYAnchor.constraint(equalTo: saveRetryOverlay.centerYAnchor),
            card.widthAnchor.constraint(greaterThanOrEqualToConstant: 240),
            card.widthAnchor.constraint(lessThanOrEqualTo: saveRetryOverlay.widthAnchor, constant: -48),
            saveRetryExitButton.heightAnchor.constraint(equalToConstant: 44),
        ])
    }

    private func setupNoticeBanner() {
        noticeBanner.translatesAutoresizingMaskIntoConstraints = false
        view.addSubview(noticeBanner)

        NSLayoutConstraint.activate([
            noticeBanner.topAnchor.constraint(equalTo: view.safeAreaLayoutGuide.topAnchor, constant: 12),
            noticeBanner.centerXAnchor.constraint(equalTo: view.centerXAnchor),
            noticeBanner.widthAnchor.constraint(lessThanOrEqualTo: view.widthAnchor, constant: -32),
        ])
    }

    @objc private func handleRetryExitTap() {
        requestExit()
    }
}
#endif
