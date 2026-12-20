#if os(iOS)
import UIKit

/// Non-blocking top banner for patch notices, legacy-state/core-change notices,
/// save-state feedback, recovered-save messages, and RetroAchievements notices.
final class GameNoticeBanner: UIView {
    private let label = UILabel()
    private var dismissTimer: Timer?
    private var queue: [(message: String, duration: TimeInterval)] = []
    private var showing = false

    override init(frame: CGRect) {
        super.init(frame: frame)
        backgroundColor = UIColor(red: 0.08, green: 0.09, blue: 0.12, alpha: 0.94)
        layer.cornerRadius = 12
        layer.borderWidth = 1
        layer.borderColor = PadStyle.color(PadStyle.border).cgColor
        alpha = 0
        isUserInteractionEnabled = false

        label.font = UIFont.systemFont(ofSize: 13, weight: .medium)
        label.textColor = PadStyle.color(PadStyle.text)
        label.textAlignment = .center
        label.numberOfLines = 3
        label.translatesAutoresizingMaskIntoConstraints = false
        addSubview(label)

        NSLayoutConstraint.activate([
            label.topAnchor.constraint(equalTo: topAnchor, constant: 8),
            label.bottomAnchor.constraint(equalTo: bottomAnchor, constant: -8),
            label.leadingAnchor.constraint(equalTo: leadingAnchor, constant: 14),
            label.trailingAnchor.constraint(equalTo: trailingAnchor, constant: -14),
        ])
    }

    required init?(coder: NSCoder) {
        fatalError("init(coder:) has not been implemented")
    }

    deinit {
        dismissTimer?.invalidate()
    }

    func show(_ message: String, duration: TimeInterval = 3.5) {
        guard !message.isEmpty else { return }
        if showing {
            queue.append((message, duration))
            return
        }
        presentNext(message: message, duration: duration)
    }

    private func presentNext(message: String, duration: TimeInterval) {
        showing = true
        dismissTimer?.invalidate()
        label.text = message
        UIView.animate(withDuration: 0.2) {
            self.alpha = 1
        }
        dismissTimer = Timer.scheduledTimer(withTimeInterval: duration, repeats: false) { [weak self] _ in
            guard let self else { return }
            if !self.queue.isEmpty {
                let next = self.queue.removeFirst()
                self.presentNext(message: next.message, duration: next.duration)
            } else {
                UIView.animate(withDuration: 0.25, animations: {
                    self.alpha = 0
                }, completion: { _ in
                    if !self.queue.isEmpty {
                        let next = self.queue.removeFirst()
                        self.presentNext(message: next.message, duration: next.duration)
                    } else {
                        self.showing = false
                    }
                })
            }
        }
    }
}
#endif
