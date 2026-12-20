#if os(iOS)
import NostyraGameLogic
import UIKit

/// Minimal Phase 5 toolbar displaying the system chip, Pause/Resume button, and Exit button.
final class GameToolbarView: UIView {
    private let chipContainer = UIView()
    private let chipDot = UIView()
    private let chipLabel = UILabel()
    private let pauseButton = UIButton(type: .system)
    private let exitButton = UIButton(type: .system)

    private let onPauseToggle: () -> Void
    private let onExit: () -> Void

    init(profile: PadProfile, onPauseToggle: @escaping () -> Void, onExit: @escaping () -> Void) {
        self.onPauseToggle = onPauseToggle
        self.onExit = onExit
        super.init(frame: .zero)
        backgroundColor = .clear

        setupChip(profile: profile)
        setupButtons()
    }

    required init?(coder: NSCoder) {
        fatalError("init(coder:) has not been implemented")
    }

    func setPaused(_ paused: Bool) {
        let symbol = paused ? "play.fill" : "pause.fill"
        let title = paused ? "Resume" : "Pause"
        pauseButton.setImage(
            UIImage(systemName: symbol, withConfiguration: UIImage.SymbolConfiguration(pointSize: 16, weight: .semibold)),
            for: .normal
        )
        pauseButton.accessibilityLabel = title
    }

    private func setupChip(profile: PadProfile) {
        guard let label = profile.label else { return }
        chipContainer.backgroundColor = PadStyle.color(PadStyle.chip)
        chipContainer.layer.cornerRadius = 14
        chipContainer.translatesAutoresizingMaskIntoConstraints = false

        chipDot.backgroundColor = PadStyle.color(profile.accent)
        chipDot.layer.cornerRadius = 3
        chipDot.translatesAutoresizingMaskIntoConstraints = false

        chipLabel.text = label.uppercased()
        chipLabel.font = UIFont.systemFont(ofSize: 11, weight: .bold)
        chipLabel.textColor = PadStyle.color(0xff9a9cb0)
        chipLabel.translatesAutoresizingMaskIntoConstraints = false

        chipContainer.addSubview(chipDot)
        chipContainer.addSubview(chipLabel)
        addSubview(chipContainer)

        NSLayoutConstraint.activate([
            chipContainer.leadingAnchor.constraint(equalTo: leadingAnchor, constant: 12),
            chipContainer.centerYAnchor.constraint(equalTo: centerYAnchor),
            chipContainer.heightAnchor.constraint(equalToConstant: 28),

            chipDot.leadingAnchor.constraint(equalTo: chipContainer.leadingAnchor, constant: 12),
            chipDot.centerYAnchor.constraint(equalTo: chipContainer.centerYAnchor),
            chipDot.widthAnchor.constraint(equalToConstant: 6),
            chipDot.heightAnchor.constraint(equalToConstant: 6),

            chipLabel.leadingAnchor.constraint(equalTo: chipDot.trailingAnchor, constant: 8),
            chipLabel.trailingAnchor.constraint(equalTo: chipContainer.trailingAnchor, constant: -12),
            chipLabel.centerYAnchor.constraint(equalTo: chipContainer.centerYAnchor),
        ])
    }

    private func setupButtons() {
        let iconTint = PadStyle.color(PadStyle.icon)

        pauseButton.tintColor = iconTint
        pauseButton.translatesAutoresizingMaskIntoConstraints = false
        pauseButton.addTarget(self, action: #selector(handlePause), for: .touchUpInside)
        setPaused(false)

        exitButton.tintColor = iconTint
        exitButton.setImage(
            UIImage(systemName: "xmark", withConfiguration: UIImage.SymbolConfiguration(pointSize: 16, weight: .semibold)),
            for: .normal
        )
        exitButton.accessibilityLabel = "Exit game"
        exitButton.translatesAutoresizingMaskIntoConstraints = false
        exitButton.addTarget(self, action: #selector(handleExit), for: .touchUpInside)

        addSubview(pauseButton)
        addSubview(exitButton)

        NSLayoutConstraint.activate([
            exitButton.trailingAnchor.constraint(equalTo: trailingAnchor, constant: -8),
            exitButton.centerYAnchor.constraint(equalTo: centerYAnchor),
            exitButton.widthAnchor.constraint(equalToConstant: 44),
            exitButton.heightAnchor.constraint(equalToConstant: 44),

            pauseButton.trailingAnchor.constraint(equalTo: exitButton.leadingAnchor, constant: -4),
            pauseButton.centerYAnchor.constraint(equalTo: centerYAnchor),
            pauseButton.widthAnchor.constraint(equalToConstant: 44),
            pauseButton.heightAnchor.constraint(equalToConstant: 44),
        ])
    }

    @objc private func handlePause() {
        onPauseToggle()
    }

    @objc private func handleExit() {
        onExit()
    }
}
#endif
