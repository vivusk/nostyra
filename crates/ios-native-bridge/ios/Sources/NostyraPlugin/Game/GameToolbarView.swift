#if os(iOS)
#if canImport(NostyraFFI)
import NostyraGameLogic
#endif
import UIKit

/// What stands at the left of the row below the picture: the system, and the PS1 Analog switch.
/// The buttons of the row are controls of the pad.
final class GameToolbarView: UIView {
    private let profile: PadProfile
    private let chipContainer = UIView()
    private let chipDot = UIView()
    private let chipLabel = UILabel()
    private var analogButton: UIButton?

    private let onToggleAnalog: () -> Void

    init(
        profile: PadProfile,
        onToggleAnalog: @escaping () -> Void
    ) {
        self.profile = profile
        self.onToggleAnalog = onToggleAnalog
        super.init(frame: .zero)
        backgroundColor = .clear

        setupLeftChips()
    }

    required init?(coder: NSCoder) {
        fatalError("init(coder:) has not been implemented")
    }

    /// Where its own button lies, in the coordinates of `view`.
    func buttonBoxes(in view: UIView) -> [Box] {
        guard !isHidden, let analogButton else { return [] }
        layoutIfNeeded()
        let frame = analogButton.convert(analogButton.bounds, to: view)
        return [Box(left: Float(frame.minX), top: Float(frame.minY), right: Float(frame.maxX), bottom: Float(frame.maxY))]
    }

    func showAnalog(_ enabled: Bool) {
        guard let button = analogButton else { return }
        let accentColor = PadStyle.color(profile.accent)
        let color = enabled ? accentColor : PadStyle.color(PadStyle.softText)
        button.setTitleColor(color, for: .normal)
        button.layer.borderColor = (enabled ? accentColor : PadStyle.color(PadStyle.border)).cgColor
        button.accessibilityLabel = enabled ? "Analog mode, on" : "Analog mode, off"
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

    @objc private func handleToggleAnalog() { onToggleAnalog() }
}
#endif
