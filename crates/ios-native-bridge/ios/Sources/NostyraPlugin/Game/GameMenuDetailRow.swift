#if os(iOS)
#if canImport(NostyraFFI)
import NostyraGameLogic
#endif
import UIKit

/// A row of the pause menu with a line that explains it, and with what is chosen.
final class GameMenuDetailRow: UIControl {
    private let detailLabel = UILabel()
    private let valueLabel = UILabel()

    init(title name: String) {
        super.init(frame: .zero)
        backgroundColor = PadStyle.color(PadStyle.control)
        layer.cornerRadius = 13
        heightAnchor.constraint(greaterThanOrEqualToConstant: 56).isActive = true

        let title = UILabel()
        title.text = name
        title.font = UIFont.systemFont(ofSize: 14, weight: .semibold)
        title.textColor = PadStyle.color(PadStyle.text)

        detailLabel.numberOfLines = 0
        detailLabel.font = UIFont.systemFont(ofSize: 12, weight: .regular)
        detailLabel.textColor = PadStyle.color(PadStyle.softText)

        let labels = UIStackView(arrangedSubviews: [title, detailLabel])
        labels.axis = .vertical
        labels.spacing = 2

        valueLabel.font = UIFont.systemFont(ofSize: 13, weight: .regular)
        valueLabel.textColor = PadStyle.color(PadStyle.softText)

        let chevron = UIImageView(image: UIImage(
            systemName: "chevron.right",
            withConfiguration: UIImage.SymbolConfiguration(pointSize: 13, weight: .semibold)
        ))
        chevron.tintColor = PadStyle.color(PadStyle.arrow)
        // The detail wraps instead.
        for view in [valueLabel, chevron] {
            view.setContentCompressionResistancePriority(.required, for: .horizontal)
            view.setContentHuggingPriority(.required, for: .horizontal)
        }

        let inner = UIStackView(arrangedSubviews: [labels, valueLabel, chevron])
        inner.axis = .horizontal
        inner.alignment = .center
        inner.spacing = 10
        inner.isUserInteractionEnabled = false
        inner.translatesAutoresizingMaskIntoConstraints = false
        addSubview(inner)
        NSLayoutConstraint.activate([
            inner.leadingAnchor.constraint(equalTo: leadingAnchor, constant: 14),
            inner.trailingAnchor.constraint(equalTo: trailingAnchor, constant: -14),
            inner.centerYAnchor.constraint(equalTo: centerYAnchor),
            inner.topAnchor.constraint(greaterThanOrEqualTo: topAnchor, constant: 8),
        ])

        isAccessibilityElement = true
        accessibilityTraits = .button
        accessibilityLabel = title.text
    }

    required init?(coder: NSCoder) {
        fatalError("init(coder:) has not been implemented")
    }

    func show(detail: String, value: String? = nil) {
        valueLabel.text = value
        detailLabel.text = detail
        accessibilityValue = [value, detail].compactMap { $0 }.joined(separator: ". ")
    }
}
#endif
