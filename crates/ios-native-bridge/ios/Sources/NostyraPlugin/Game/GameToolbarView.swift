#if os(iOS)
#if canImport(NostyraFFI)
import NostyraGameLogic
#endif
import UIKit

/// Portrait top toolbar displaying the system chip, PS1 Analog toggle chip,
/// SNES hold-to-rewind button, quick save, quick load, and menu button.
final class GameToolbarView: UIView {
    private let profile: PadProfile
    private let chipContainer = UIView()
    private let chipDot = UIView()
    private let chipLabel = UILabel()
    private var analogButton: UIButton?

    private let rewindButton = UIButton(type: .system)
    private let saveButton = UIButton(type: .system)
    private let loadButton = UIButton(type: .system)
    private let menuButton = UIButton(type: .system)
    private let screenSizeButton = UIButton(type: .system)
    private let micButton = UIButton(type: .system)

    private let onQuickSave: () -> Void
    private let onQuickLoad: () -> Void
    private let onMenu: () -> Void
    private let onToggleAnalog: () -> Void
    private let onRewindHold: (Bool) -> Void
    private let onNextView: () -> Void
    private let onMicHold: (Bool) -> Void

    init(
        profile: PadProfile,
        onQuickSave: @escaping () -> Void,
        onQuickLoad: @escaping () -> Void,
        onMenu: @escaping () -> Void,
        onToggleAnalog: @escaping () -> Void,
        onRewindHold: @escaping (Bool) -> Void,
        onNextView: @escaping () -> Void,
        onMicHold: @escaping (Bool) -> Void
    ) {
        self.profile = profile
        self.onQuickSave = onQuickSave
        self.onQuickLoad = onQuickLoad
        self.onMenu = onMenu
        self.onToggleAnalog = onToggleAnalog
        self.onRewindHold = onRewindHold
        self.onNextView = onNextView
        self.onMicHold = onMicHold
        super.init(frame: .zero)
        backgroundColor = .clear

        setupLeftChips()
        setupActionButtons()
    }

    required init?(coder: NSCoder) {
        fatalError("init(coder:) has not been implemented")
    }

    func showAnalog(_ enabled: Bool) {
        guard let button = analogButton else { return }
        let accentColor = PadStyle.color(profile.accent)
        let color = enabled ? accentColor : PadStyle.color(PadStyle.softText)
        button.setTitleColor(color, for: .normal)
        button.layer.borderColor = (enabled ? accentColor : PadStyle.color(PadStyle.border)).cgColor
        button.accessibilityLabel = enabled ? "Analog mode, on" : "Analog mode, off"
    }

    func showRewind(available: Bool, held: Bool) {
        rewindButton.isHidden = !available
        rewindButton.tintColor = PadStyle.color(held ? profile.accent : PadStyle.icon)
    }

    private func setupLeftChips() {
        var leadingAnchorRef = leadingAnchor
        var leadingConstant: CGFloat = 12

        if let label = profile.label {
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
                chipContainer.leadingAnchor.constraint(equalTo: leadingAnchorRef, constant: leadingConstant),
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

            leadingAnchorRef = chipContainer.trailingAnchor
            leadingConstant = 6
        }

        if profile.kind == .ps1 {
            let chip = UIButton(type: .system)
            chip.setTitle("ANALOG", for: .normal)
            chip.titleLabel?.font = UIFont.systemFont(ofSize: 11, weight: .bold)
            chip.contentEdgeInsets = UIEdgeInsets(top: 0, left: 10, bottom: 0, right: 10)
            chip.layer.cornerRadius = 14
            chip.layer.borderWidth = 1
            chip.translatesAutoresizingMaskIntoConstraints = false
            chip.addTarget(self, action: #selector(handleToggleAnalog), for: .touchUpInside)
            addSubview(chip)
            analogButton = chip

            NSLayoutConstraint.activate([
                chip.leadingAnchor.constraint(equalTo: leadingAnchorRef, constant: leadingConstant),
                chip.centerYAnchor.constraint(equalTo: centerYAnchor),
                chip.heightAnchor.constraint(equalToConstant: 28),
            ])
            showAnalog(false)
        }
    }

    private func setupActionButtons() {
        let iconTint = PadStyle.color(PadStyle.icon)
        let symConfig = UIImage.SymbolConfiguration(pointSize: 16, weight: .semibold)

        rewindButton.tintColor = iconTint
        rewindButton.setImage(UIImage(systemName: "backward.fill", withConfiguration: symConfig), for: .normal)
        rewindButton.accessibilityLabel = "Rewind"
        rewindButton.isHidden = true
        rewindButton.addTarget(self, action: #selector(handleRewindDown), for: .touchDown)
        rewindButton.addTarget(self, action: #selector(handleRewindUp), for: [.touchUpInside, .touchUpOutside, .touchCancel])

        saveButton.tintColor = iconTint
        saveButton.setImage(UIImage(systemName: "square.and.arrow.down", withConfiguration: symConfig), for: .normal)
        saveButton.accessibilityLabel = "Quick save"
        saveButton.addTarget(self, action: #selector(handleSave), for: .touchUpInside)

        loadButton.tintColor = iconTint
        loadButton.setImage(UIImage(systemName: "square.and.arrow.up", withConfiguration: symConfig), for: .normal)
        loadButton.accessibilityLabel = "Quick load"
        loadButton.addTarget(self, action: #selector(handleLoad), for: .touchUpInside)

        menuButton.tintColor = iconTint
        menuButton.setImage(UIImage(systemName: "line.3.horizontal", withConfiguration: symConfig), for: .normal)
        menuButton.accessibilityLabel = "Menu"
        menuButton.addTarget(self, action: #selector(handleMenu), for: .touchUpInside)

        for (button, control) in [(screenSizeButton, PadControl.screenSize), (micButton, .mic)] {
            button.tintColor = iconTint
            button.setImage(UIImage(systemName: control.symbolName ?? "", withConfiguration: symConfig), for: .normal)
            button.accessibilityLabel = control.label
        }
        screenSizeButton.addTarget(self, action: #selector(handleNextView), for: .touchUpInside)
        micButton.addTarget(self, action: #selector(handleMicDown), for: .touchDown)
        micButton.addTarget(self, action: #selector(handleMicUp), for: [.touchUpInside, .touchUpOutside, .touchCancel])

        let extra = profile.kind == .ds ? [screenSizeButton, micButton] : []
        let buttons = [rewindButton] + extra + [saveButton, loadButton, menuButton]
        let actions = UIStackView(arrangedSubviews: buttons)
        actions.axis = .horizontal
        actions.spacing = 2
        actions.alignment = .center
        actions.translatesAutoresizingMaskIntoConstraints = false
        addSubview(actions)

        for btn in buttons {
            btn.translatesAutoresizingMaskIntoConstraints = false
            NSLayoutConstraint.activate([
                btn.widthAnchor.constraint(equalToConstant: 44),
                btn.heightAnchor.constraint(equalToConstant: 44),
            ])
        }

        NSLayoutConstraint.activate([
            actions.trailingAnchor.constraint(equalTo: trailingAnchor, constant: -8),
            actions.centerYAnchor.constraint(equalTo: centerYAnchor),
        ])
    }

    @objc private func handleToggleAnalog() { onToggleAnalog() }
    @objc private func handleRewindDown() { onRewindHold(true) }
    @objc private func handleRewindUp() { onRewindHold(false) }
    @objc private func handleSave() { onQuickSave() }
    @objc private func handleLoad() { onQuickLoad() }
    @objc private func handleMenu() { onMenu() }
    @objc private func handleNextView() { onNextView() }
    @objc private func handleMicDown() { onMicHold(true) }
    @objc private func handleMicUp() { onMicHold(false) }
}
#endif
