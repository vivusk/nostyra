#if os(iOS)
import UIKit

/// Floating rewind scrubber bar for SNES, shown when opening Rewind from the in-game menu.
/// Emulation stays paused while this bar is visible; holding Rewind or dragging the scrubber
/// steps backward through the rewind ring on the emulation thread and previews each frame live.
final class GameRewindOverlay: UIView {
    private static let accent = PadStyle.color(0xff8c7dff)
    private static let onAccent = PadStyle.color(0xff0d0e14)

    private let onStepBack: (@escaping (Bool) -> Void) -> Void
    private let onResumeHere: () -> Void

    private let bar = UIView()
    private let statusLabel = UILabel()
    private let holdButton = UIButton(type: .system)
    private let stepButton = UIButton(type: .system)
    private let resumeButton = UIButton(type: .system)

    private var repeatTimer: Timer?
    private var stepPending = false
    private var stepsRewound = 0
    private var exhausted = false

    init(
        onStepBack: @escaping (@escaping (Bool) -> Void) -> Void,
        onResumeHere: @escaping () -> Void
    ) {
        self.onStepBack = onStepBack
        self.onResumeHere = onResumeHere
        super.init(frame: .zero)
        isHidden = true
        backgroundColor = .clear
        setupUI()
    }

    required init?(coder: NSCoder) {
        fatalError("init(coder:) has not been implemented")
    }

    deinit {
        stopRepeat()
    }

    func show() {
        stepsRewound = 0
        exhausted = false
        updateStatus()
        isHidden = false
    }

    func hide() {
        stopRepeat()
        isHidden = true
    }

    private func setupUI() {
        bar.backgroundColor = UIColor(red: 0.08, green: 0.09, blue: 0.12, alpha: 0.94)
        bar.layer.cornerRadius = 16
        bar.layer.borderWidth = 1
        bar.layer.borderColor = PadStyle.color(PadStyle.border).cgColor
        bar.translatesAutoresizingMaskIntoConstraints = false
        addSubview(bar)

        statusLabel.font = UIFont.monospacedDigitSystemFont(ofSize: 13, weight: .semibold)
        statusLabel.textColor = PadStyle.color(PadStyle.text)
        statusLabel.textAlignment = .center

        var holdConfig = UIButton.Configuration.filled()
        holdConfig.title = "Hold to rewind"
        holdConfig.image = UIImage(systemName: "backward.fill")
        holdConfig.imagePadding = 6
        holdConfig.baseBackgroundColor = PadStyle.color(PadStyle.control)
        holdConfig.baseForegroundColor = PadStyle.color(PadStyle.text)
        holdConfig.cornerStyle = .medium
        holdButton.configuration = holdConfig
        holdButton.addTarget(self, action: #selector(handleHoldStart), for: .touchDown)
        holdButton.addTarget(self, action: #selector(handleHoldEnd), for: [.touchUpInside, .touchUpOutside, .touchCancel])

        var stepConfig = UIButton.Configuration.filled()
        stepConfig.image = UIImage(systemName: "backward.frame.fill")
        stepConfig.baseBackgroundColor = PadStyle.color(PadStyle.control)
        stepConfig.baseForegroundColor = PadStyle.color(PadStyle.text)
        stepConfig.cornerStyle = .medium
        stepButton.configuration = stepConfig
        stepButton.accessibilityLabel = "Step back"
        stepButton.addTarget(self, action: #selector(handleSingleStep), for: .touchUpInside)

        var resumeConfig = UIButton.Configuration.filled()
        resumeConfig.title = "Resume"
        resumeConfig.image = UIImage(systemName: "play.fill")
        resumeConfig.imagePadding = 6
        resumeConfig.baseBackgroundColor = Self.accent
        resumeConfig.baseForegroundColor = Self.onAccent
        resumeConfig.cornerStyle = .medium
        resumeButton.configuration = resumeConfig
        resumeButton.addTarget(self, action: #selector(handleResume), for: .touchUpInside)

        let buttons = UIStackView(arrangedSubviews: [holdButton, stepButton, resumeButton])
        buttons.axis = .horizontal
        buttons.spacing = 8
        buttons.distribution = .fill

        let stack = UIStackView(arrangedSubviews: [statusLabel, buttons])
        stack.axis = .vertical
        stack.spacing = 10
        stack.translatesAutoresizingMaskIntoConstraints = false
        bar.addSubview(stack)

        NSLayoutConstraint.activate([
            bar.leadingAnchor.constraint(greaterThanOrEqualTo: safeAreaLayoutGuide.leadingAnchor, constant: 16),
            bar.trailingAnchor.constraint(lessThanOrEqualTo: safeAreaLayoutGuide.trailingAnchor, constant: -16),
            bar.centerXAnchor.constraint(equalTo: centerXAnchor),
            bar.bottomAnchor.constraint(equalTo: safeAreaLayoutGuide.bottomAnchor, constant: -16),

            stack.topAnchor.constraint(equalTo: bar.topAnchor, constant: 12),
            stack.leadingAnchor.constraint(equalTo: bar.leadingAnchor, constant: 14),
            stack.trailingAnchor.constraint(equalTo: bar.trailingAnchor, constant: -14),
            stack.bottomAnchor.constraint(equalTo: bar.bottomAnchor, constant: -12),
            holdButton.heightAnchor.constraint(equalToConstant: 44),
            stepButton.heightAnchor.constraint(equalToConstant: 44),
            stepButton.widthAnchor.constraint(equalToConstant: 48),
            resumeButton.heightAnchor.constraint(equalToConstant: 44),
        ])
    }

    private func updateStatus() {
        // Rewind captures every 4 frames (~15 snapshots/sec at 60 fps).
        let seconds = Double(stepsRewound) * 4.0 / 60.0
        if exhausted {
            statusLabel.text = String(format: "Rewind · start of buffer (-%.1fs)", seconds)
        } else if stepsRewound == 0 {
            statusLabel.text = "Rewind · hold or tap to step back"
        } else {
            statusLabel.text = String(format: "Rewind · -%.1fs", seconds)
        }
    }

    private func triggerStep() {
        guard !stepPending else { return }
        stepPending = true
        onStepBack { [weak self] restored in
            DispatchQueue.main.async {
                guard let self else { return }
                self.stepPending = false
                guard !self.isHidden else { return }
                if restored {
                    self.stepsRewound += 1
                    self.exhausted = false
                } else {
                    self.exhausted = true
                    self.stopRepeat()
                }
                self.updateStatus()
            }
        }
    }

    private func stopRepeat() {
        repeatTimer?.invalidate()
        repeatTimer = nil
    }

    @objc private func handleHoldStart() {
        stopRepeat()
        triggerStep()
        repeatTimer = Timer.scheduledTimer(withTimeInterval: 1.0 / 30.0, repeats: true) { [weak self] _ in
            self?.triggerStep()
        }
    }

    @objc private func handleHoldEnd() {
        stopRepeat()
    }

    @objc private func handleSingleStep() {
        triggerStep()
    }

    @objc private func handleResume() {
        hide()
        onResumeHere()
    }
}
#endif
