#if os(iOS)
import NostyraGameLogic
import UIKit

/// Fullscreen native game view controller hosting Metal video, audio, touch controls,
/// hardware gamepad input, pause/exit overlay, and iOS foreground/background lifecycle.
final class GameViewController: UIViewController {
    private let args: GameLaunchArgs
    private let corePath: String
    private let profile: PadProfile
    private let onLaunchResult: (Result<Void, Error>) -> Void

    private let controls = GameControlState()
    private let videoView = GameMetalView()
    private let audio = GameAudioOutput()
    private lazy var emulation = GameEmulationThread(
        args: args,
        corePath: corePath,
        displayAspect: profile.displayAspect,
        controls: controls,
        videoView: videoView,
        audio: audio
    )
    private lazy var toolbar = GameToolbarView(
        profile: profile,
        onPauseToggle: { [weak self] in self?.togglePause() },
        onExit: { [weak self] in self?.requestExit() }
    )
    private lazy var padOverlay = GamePadOverlayView(
        profile: profile,
        controls: controls,
        onPauseTap: { [weak self] in self?.togglePause() },
        onExitTap: { [weak self] in self?.requestExit() }
    )
    private var controllerInput: GameControllerInput?

    private let pauseOverlay = UIView()
    private let pauseTitleLabel = UILabel()
    private let resumeButton = UIButton(type: .system)
    private let pauseExitButton = UIButton(type: .system)
    private let toastLabel = UILabel()

    private var lifecycleObservers: [NSObjectProtocol] = []
    private var launched = false
    private var launchReported = false
    private var exiting = false
    private var toastTimer: Timer?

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
        self.profile = padProfile(core: args.core, systemLabel: args.systemLabel)
        self.onLaunchResult = onLaunchResult
        super.init(nibName: nil, bundle: nil)
        modalPresentationStyle = .fullScreen
    }

    required init?(coder: NSCoder) {
        fatalError("init(coder:) has not been implemented")
    }

    deinit {
        toastTimer?.invalidate()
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

        view.addSubview(videoView)
        view.addSubview(padOverlay)
        view.addSubview(toolbar)
        setupPauseOverlay()
        setupToast()

        audio.onInterrupt = { [weak self] in
            DispatchQueue.main.async {
                self?.pauseGame(showOverlay: true)
            }
        }

        controllerInput = GameControllerInput(
            controls: controls,
            onConnectionChanged: { [weak self] _ in
                self?.view.setNeedsLayout()
            },
            onPauseToggle: { [weak self] in
                self?.togglePause()
            }
        )

        wireEmulationCallbacks()
        registerLifecycleObservers()
    }

    override func viewDidAppear(_ animated: Bool) {
        super.viewDidAppear(animated)
        guard !launched else { return }
        launched = true
        UIApplication.shared.isIdleTimerDisabled = true
        if let patchNotice = args.patchNotice, !patchNotice.isEmpty {
            showToast(patchNotice)
        }
        emulation.start()
    }

    override func viewDidDisappear(_ animated: Bool) {
        super.viewDidDisappear(animated)
        UIApplication.shared.isIdleTimerDisabled = false
        videoView.markSurfaceDetached()
    }

    override func viewDidLayoutSubviews() {
        super.viewDidLayoutSubviews()
        let bounds = view.bounds
        let safe = view.safeAreaInsets
        let touchHidden = controllerInput?.hasConnectedController == true
        let portrait = bounds.height >= bounds.width
        let safeBox = Box(
            left: Float(safe.left),
            top: Float(portrait ? safe.top : 0),
            right: Float(safe.right),
            bottom: Float(portrait ? safe.bottom : 0)
        )
        let gesturesBox = Box(
            left: Float(safe.left),
            top: Float(safe.top),
            right: Float(safe.right),
            bottom: Float(safe.bottom)
        )
        let layout = GameScreenLayout.compute(
            width: Int(bounds.width.rounded()),
            height: Int(bounds.height.rounded()),
            safe: safeBox,
            gestures: gesturesBox,
            density: 1,
            profile: profile,
            touchControlsHidden: touchHidden
        )

        videoView.frame = layout.frame.game.cgRect
        if let toolbarBox = layout.frame.toolbar {
            toolbar.frame = toolbarBox.cgRect
            toolbar.isHidden = false
        } else {
            toolbar.isHidden = true
        }
        padOverlay.frame = bounds
        padOverlay.applyLayout(layout, touchHidden: touchHidden)
        pauseOverlay.frame = bounds
    }

    override func viewWillTransition(to size: CGSize, with coordinator: UIViewControllerTransitionCoordinator) {
        super.viewWillTransition(to: size, with: coordinator)
        padOverlay.cancelAllTouches()
        controls.clearTouch()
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
                self?.showToast(message)
            }
        }

        emulation.onSaveBlockedChanged = { [weak self] blocked in
            DispatchQueue.main.async {
                guard let self else { return }
                if blocked {
                    self.pauseTitleLabel.text = "Save failed — tap Exit to retry"
                    self.resumeButton.isHidden = true
                    self.pauseOverlay.isHidden = false
                    UIApplication.shared.isIdleTimerDisabled = false
                } else {
                    self.pauseTitleLabel.text = "Paused"
                    self.resumeButton.isHidden = false
                }
            }
        }

        emulation.onFinish = { [weak self] in
            DispatchQueue.main.async {
                guard let self else { return }
                UIApplication.shared.isIdleTimerDisabled = false
                self.controllerInput?.stop()
                if self.presentingViewController != nil {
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

    // MARK: - Pause / Resume / Exit

    private func togglePause() {
        if emulation.waitingForSaveRetry {
            return
        }
        if emulation.isPaused {
            resumeGame()
        } else {
            pauseGame(showOverlay: true)
        }
    }

    private func pauseGame(showOverlay: Bool) {
        emulation.setPaused(true)
        padOverlay.cancelAllTouches()
        controls.clear()
        toolbar.setPaused(true)
        UIApplication.shared.isIdleTimerDisabled = false
        if showOverlay {
            pauseTitleLabel.text = emulation.waitingForSaveRetry ? "Save failed — tap Exit to retry" : "Paused"
            resumeButton.isHidden = emulation.waitingForSaveRetry
            pauseOverlay.isHidden = false
        }
    }

    private func resumeGame() {
        guard !emulation.waitingForSaveRetry else { return }
        pauseOverlay.isHidden = true
        toolbar.setPaused(false)
        emulation.setPaused(false)
        UIApplication.shared.isIdleTimerDisabled = true
    }

    private func requestExit() {
        padOverlay.cancelAllTouches()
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
            self.pauseGame(showOverlay: true)
            self.emulation.flushSync(timeout: 2.0)
        })

        lifecycleObservers.append(center.addObserver(
            forName: UIApplication.didEnterBackgroundNotification,
            object: nil,
            queue: .main
        ) { [weak self] _ in
            guard let self else { return }
            let app = UIApplication.shared
            var taskId = UIBackgroundTaskIdentifier.invalid
            taskId = app.beginBackgroundTask(withName: "nostyra-save-flush") {
                if taskId != .invalid {
                    app.endBackgroundTask(taskId)
                    taskId = .invalid
                }
            }
            self.emulation.flushSync(timeout: 2.0)
            if taskId != .invalid {
                app.endBackgroundTask(taskId)
                taskId = .invalid
            }
        })

        lifecycleObservers.append(center.addObserver(
            forName: UIApplication.didBecomeActiveNotification,
            object: nil,
            queue: .main
        ) { [weak self] _ in
            guard let self, self.launched else { return }
            // Stay paused after returning from background/interruption; user taps Resume.
            if self.emulation.isPaused {
                self.pauseOverlay.isHidden = false
            }
        })
    }

    // MARK: - Pause Overlay & Toast UI

    private func setupPauseOverlay() {
        pauseOverlay.backgroundColor = UIColor(white: 0, alpha: 0.72)
        pauseOverlay.isHidden = true

        let card = UIStackView()
        card.axis = .vertical
        card.spacing = 12
        card.alignment = .fill
        card.layoutMargins = UIEdgeInsets(top: 20, left: 24, bottom: 20, right: 24)
        card.isLayoutMarginsRelativeArrangement = true
        card.backgroundColor = PadStyle.color(PadStyle.chip)
        card.layer.cornerRadius = 16
        card.translatesAutoresizingMaskIntoConstraints = false

        pauseTitleLabel.text = "Paused"
        pauseTitleLabel.font = UIFont.systemFont(ofSize: 18, weight: .bold)
        pauseTitleLabel.textColor = PadStyle.color(PadStyle.text)
        pauseTitleLabel.textAlignment = .center
        pauseTitleLabel.numberOfLines = 0

        configureOverlayButton(resumeButton, title: "Resume", background: PadStyle.color(profile.accent))
        resumeButton.addTarget(self, action: #selector(handleResumeTap), for: .touchUpInside)

        configureOverlayButton(pauseExitButton, title: "Exit game", background: PadStyle.color(PadStyle.control))
        pauseExitButton.addTarget(self, action: #selector(handleExitTap), for: .touchUpInside)

        card.addArrangedSubview(pauseTitleLabel)
        card.addArrangedSubview(resumeButton)
        card.addArrangedSubview(pauseExitButton)
        pauseOverlay.addSubview(card)
        view.addSubview(pauseOverlay)

        NSLayoutConstraint.activate([
            card.centerXAnchor.constraint(equalTo: pauseOverlay.centerXAnchor),
            card.centerYAnchor.constraint(equalTo: pauseOverlay.centerYAnchor),
            card.widthAnchor.constraint(greaterThanOrEqualToConstant: 240),
            card.widthAnchor.constraint(lessThanOrEqualTo: pauseOverlay.widthAnchor, constant: -48),
            resumeButton.heightAnchor.constraint(equalToConstant: 44),
            pauseExitButton.heightAnchor.constraint(equalToConstant: 44),
        ])
    }

    private func configureOverlayButton(_ button: UIButton, title: String, background: UIColor) {
        button.setTitle(title, for: .normal)
        button.setTitleColor(PadStyle.color(PadStyle.text), for: .normal)
        button.titleLabel?.font = UIFont.systemFont(ofSize: 16, weight: .semibold)
        button.backgroundColor = background
        button.layer.cornerRadius = 10
    }

    private func setupToast() {
        toastLabel.backgroundColor = UIColor(white: 0.08, alpha: 0.92)
        toastLabel.textColor = PadStyle.color(PadStyle.text)
        toastLabel.font = UIFont.systemFont(ofSize: 13, weight: .medium)
        toastLabel.textAlignment = .center
        toastLabel.numberOfLines = 0
        toastLabel.layer.cornerRadius = 10
        toastLabel.clipsToBounds = true
        toastLabel.alpha = 0
        toastLabel.translatesAutoresizingMaskIntoConstraints = false
        view.addSubview(toastLabel)

        NSLayoutConstraint.activate([
            toastLabel.topAnchor.constraint(equalTo: view.safeAreaLayoutGuide.topAnchor, constant: 12),
            toastLabel.centerXAnchor.constraint(equalTo: view.centerXAnchor),
            toastLabel.widthAnchor.constraint(lessThanOrEqualTo: view.widthAnchor, constant: -32),
        ])
    }

    private func showToast(_ message: String) {
        toastTimer?.invalidate()
        toastLabel.text = "  \(message)  "
        UIView.animate(withDuration: 0.2) {
            self.toastLabel.alpha = 1
        }
        toastTimer = Timer.scheduledTimer(withTimeInterval: 3.5, repeats: false) { [weak self] _ in
            UIView.animate(withDuration: 0.25) {
                self?.toastLabel.alpha = 0
            }
        }
    }

    @objc private func handleResumeTap() {
        resumeGame()
    }

    @objc private func handleExitTap() {
        requestExit()
    }
}
#endif
