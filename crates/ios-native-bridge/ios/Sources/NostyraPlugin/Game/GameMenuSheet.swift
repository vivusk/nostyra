#if os(iOS)
#if canImport(NostyraFFI)
import NostyraGameLogic
#endif
import UIKit

/// Native iOS in-game pause menu presented as a `UISheetPresentationController` sheet on iPhone
/// and a form sheet on iPad (adapts cleanly to iPad Split View).
final class GameMenuSheetViewController: UIViewController {
    private static let accent = PadStyle.color(0xff8c7dff)
    private static let cardBg = PadStyle.color(0xff14161f)
    private static let danger = PadStyle.color(0xffff7a85)
    private static let dangerFill = PadStyle.color(0x1fff7a85)
    private static let onAccent = PadStyle.color(0xff0d0e14)

    private var state: GameMenuState
    private let actions: GameMenuActions
    private var didInvokeTerminalAction = false

    private let scrollView = UIScrollView()
    private let stack = UIStackView()
    private let subtitleLabel = UILabel()
    private let saveDetailLabel = UILabel()
    private let loadTile = UIControl()
    private let loadDetailLabel = UILabel()
    private let slotValueLabel = UILabel()
    private let speedSegment = UISegmentedControl(items: PlaybackSpeed.selectable.map(\.label))
    private let analogSwitch = UISwitch()
    private let lidSwitch = UISwitch()
    private let gripRow = GameMenuDetailRow(title: "Controls")
    private var analogRowView: UIView?

    init(state: GameMenuState, actions: GameMenuActions) {
        self.state = state
        self.actions = actions
        super.init(nibName: nil, bundle: nil)

        if UIDevice.current.userInterfaceIdiom == .pad {
            modalPresentationStyle = .formSheet
            preferredContentSize = CGSize(width: 440, height: 560)
        } else {
            modalPresentationStyle = .pageSheet
            if let sheet = sheetPresentationController {
                sheet.detents = [.medium(), .large()]
                sheet.prefersGrabberVisible = true
                sheet.preferredCornerRadius = 21
            }
        }
    }

    required init?(coder: NSCoder) {
        fatalError("init(coder:) has not been implemented")
    }

    override func viewDidLoad() {
        super.viewDidLoad()
        view.backgroundColor = Self.cardBg
        overrideUserInterfaceStyle = .dark

        setupLayout()
        applyState()
    }

    override func viewDidDisappear(_ animated: Bool) {
        super.viewDidDisappear(animated)
        if isBeingDismissed && !didInvokeTerminalAction {
            actions.resume()
        }
    }

    private func setupLayout() {
        scrollView.translatesAutoresizingMaskIntoConstraints = false
        scrollView.alwaysBounceVertical = true
        view.addSubview(scrollView)

        stack.axis = .vertical
        stack.spacing = 13
        stack.alignment = .fill
        stack.translatesAutoresizingMaskIntoConstraints = false
        scrollView.addSubview(stack)

        NSLayoutConstraint.activate([
            scrollView.topAnchor.constraint(equalTo: view.safeAreaLayoutGuide.topAnchor),
            scrollView.leadingAnchor.constraint(equalTo: view.safeAreaLayoutGuide.leadingAnchor),
            scrollView.trailingAnchor.constraint(equalTo: view.safeAreaLayoutGuide.trailingAnchor),
            scrollView.bottomAnchor.constraint(equalTo: view.safeAreaLayoutGuide.bottomAnchor),

            stack.topAnchor.constraint(equalTo: scrollView.contentLayoutGuide.topAnchor, constant: 20),
            stack.leadingAnchor.constraint(equalTo: scrollView.frameLayoutGuide.leadingAnchor, constant: 21),
            stack.trailingAnchor.constraint(equalTo: scrollView.frameLayoutGuide.trailingAnchor, constant: -21),
            stack.bottomAnchor.constraint(equalTo: scrollView.contentLayoutGuide.bottomAnchor, constant: -24),
        ])

        stack.addArrangedSubview(buildHeader())
        stack.addArrangedSubview(buildMainButtons())
        stack.addArrangedSubview(buildStateTiles())
        stack.addArrangedSubview(buildSlotRow())
        if state.rewindAvailable {
            stack.addArrangedSubview(buildRewindRow())
        }
        if state.analog != nil {
            let row = buildSwitchRow(
                "Analog mode", detail: "Use the touch sticks", analogSwitch, #selector(handleAnalogToggle)
            )
            analogRowView = row
            stack.addArrangedSubview(row)
        }
        if state.lidClosed != nil {
            stack.addArrangedSubview(buildSwitchRow(
                "Close the lid", detail: "Some puzzles need it; open it again to go on",
                lidSwitch, #selector(handleLidToggle)
            ))
        }
        if state.grip != nil {
            gripRow.addTarget(self, action: #selector(handleNextGrip), for: .touchUpInside)
            stack.addArrangedSubview(gripRow)
        }
        if state.controlsEditable {
            let row = GameMenuDetailRow(title: "Edit controls")
            row.show(detail: "Move or hide buttons, resize the picture")
            row.addTarget(self, action: #selector(handleEditControls), for: .touchUpInside)
            stack.addArrangedSubview(row)
        }
        stack.addArrangedSubview(buildSpeedSection())
        if state.benchmarkAvailable {
            stack.addArrangedSubview(buildBenchmarkRow())
        }
    }

    /// Both at the top, to be seen without scrolling.
    private func buildMainButtons() -> UIView {
        let resume = buildPrimaryButton()
        let exit = buildExitButton()
        let row = UIStackView(arrangedSubviews: [resume, exit])
        row.spacing = 13
        resume.widthAnchor.constraint(equalTo: exit.widthAnchor, multiplier: 1.618).isActive = true
        return row
    }

    private func buildHeader() -> UIView {
        let eyebrow = UILabel()
        eyebrow.text = (state.label ?? "Nostyra").uppercased()
        eyebrow.font = UIFont.systemFont(ofSize: 11, weight: .bold)
        eyebrow.textColor = Self.accent

        let heading = UILabel()
        heading.text = "Paused"
        heading.font = UIFont.systemFont(ofSize: 24, weight: .bold)
        heading.textColor = PadStyle.color(PadStyle.text)

        subtitleLabel.font = UIFont.systemFont(ofSize: 13, weight: .regular)
        subtitleLabel.textColor = PadStyle.color(PadStyle.softText)

        let titles = UIStackView(arrangedSubviews: [eyebrow, heading, subtitleLabel])
        titles.axis = .vertical
        titles.spacing = 3

        let closeButton = UIButton(type: .system)
        closeButton.setImage(
            UIImage(systemName: "xmark", withConfiguration: UIImage.SymbolConfiguration(pointSize: 15, weight: .bold)),
            for: .normal
        )
        closeButton.tintColor = Self.accent
        closeButton.backgroundColor = PadStyle.color(0x298c7dff)
        closeButton.layer.cornerRadius = 18
        closeButton.accessibilityLabel = "Close menu"
        closeButton.addTarget(self, action: #selector(handleResume), for: .touchUpInside)
        closeButton.translatesAutoresizingMaskIntoConstraints = false
        NSLayoutConstraint.activate([
            closeButton.widthAnchor.constraint(equalToConstant: 36),
            closeButton.heightAnchor.constraint(equalToConstant: 36),
        ])

        let row = UIStackView(arrangedSubviews: [titles, closeButton])
        row.axis = .horizontal
        row.alignment = .top
        row.spacing = 12
        return row
    }

    private func buildPrimaryButton() -> UIView {
        let button = UIButton(type: .system)
        var config = UIButton.Configuration.filled()
        config.title = "Resume"
        config.image = UIImage(systemName: "play.fill")
        config.imagePadding = 8
        config.baseBackgroundColor = Self.accent
        config.baseForegroundColor = Self.onAccent
        config.cornerStyle = .medium
        config.titleTextAttributesTransformer = UIConfigurationTextAttributesTransformer { incoming in
            var out = incoming
            out.font = UIFont.systemFont(ofSize: 16, weight: .bold)
            return out
        }
        button.configuration = config
        button.heightAnchor.constraint(equalToConstant: 52).isActive = true
        button.addTarget(self, action: #selector(handleResume), for: .touchUpInside)
        return button
    }

    private func buildStateTiles() -> UIView {
        let saveTile = makeTile(
            title: "Save state",
            symbol: "square.and.arrow.down",
            detailLabel: saveDetailLabel,
            action: #selector(handleSave)
        )
        configureTile(
            loadTile,
            title: "Load state",
            symbol: "square.and.arrow.up",
            detailLabel: loadDetailLabel,
            action: #selector(handleLoad)
        )

        let row = UIStackView(arrangedSubviews: [saveTile, loadTile])
        row.axis = .horizontal
        row.distribution = .fillEqually
        row.spacing = 13
        row.heightAnchor.constraint(equalToConstant: 86).isActive = true
        return row
    }

    private func makeTile(title: String, symbol: String, detailLabel: UILabel, action: Selector) -> UIControl {
        let tile = UIControl()
        configureTile(tile, title: title, symbol: symbol, detailLabel: detailLabel, action: action)
        return tile
    }

    private func configureTile(
        _ tile: UIControl,
        title: String,
        symbol: String,
        detailLabel: UILabel,
        action: Selector
    ) {
        tile.backgroundColor = PadStyle.color(PadStyle.control)
        tile.layer.cornerRadius = 13
        tile.addTarget(self, action: action, for: .touchUpInside)

        let icon = UIImageView(image: UIImage(
            systemName: symbol,
            withConfiguration: UIImage.SymbolConfiguration(pointSize: 19, weight: .semibold)
        ))
        icon.tintColor = Self.accent
        icon.contentMode = .scaleAspectFit
        icon.isUserInteractionEnabled = false

        let titleLabel = UILabel()
        titleLabel.text = title
        titleLabel.font = UIFont.systemFont(ofSize: 13, weight: .bold)
        titleLabel.textColor = PadStyle.color(PadStyle.text)
        titleLabel.isUserInteractionEnabled = false

        detailLabel.font = UIFont.systemFont(ofSize: 12, weight: .regular)
        detailLabel.textColor = PadStyle.color(PadStyle.softText)
        detailLabel.isUserInteractionEnabled = false

        let content = UIStackView(arrangedSubviews: [icon, titleLabel, detailLabel])
        content.axis = .vertical
        content.alignment = .leading
        content.spacing = 4
        content.isUserInteractionEnabled = false
        content.translatesAutoresizingMaskIntoConstraints = false
        tile.addSubview(content)

        NSLayoutConstraint.activate([
            content.leadingAnchor.constraint(equalTo: tile.leadingAnchor, constant: 13),
            content.trailingAnchor.constraint(equalTo: tile.trailingAnchor, constant: -13),
            content.centerYAnchor.constraint(equalTo: tile.centerYAnchor),
        ])
    }

    private func buildSlotRow() -> UIView {
        let row = UIControl()
        row.backgroundColor = PadStyle.color(PadStyle.control)
        row.layer.cornerRadius = 13
        row.heightAnchor.constraint(equalToConstant: 52).isActive = true
        row.addTarget(self, action: #selector(handlePickSlot), for: .touchUpInside)

        let icon = UIImageView(image: UIImage(
            systemName: "square.grid.2x2",
            withConfiguration: UIImage.SymbolConfiguration(pointSize: 17, weight: .semibold)
        ))
        icon.tintColor = PadStyle.color(PadStyle.icon)

        let title = UILabel()
        title.text = "Save slot"
        title.font = UIFont.systemFont(ofSize: 14, weight: .semibold)
        title.textColor = PadStyle.color(PadStyle.text)

        slotValueLabel.font = UIFont.systemFont(ofSize: 13, weight: .regular)
        slotValueLabel.textColor = PadStyle.color(PadStyle.softText)

        let chevron = UIImageView(image: UIImage(
            systemName: "chevron.right",
            withConfiguration: UIImage.SymbolConfiguration(pointSize: 13, weight: .semibold)
        ))
        chevron.tintColor = PadStyle.color(PadStyle.arrow)

        let inner = UIStackView(arrangedSubviews: [icon, title, UIView(), slotValueLabel, chevron])
        inner.axis = .horizontal
        inner.alignment = .center
        inner.spacing = 10
        inner.isUserInteractionEnabled = false
        inner.translatesAutoresizingMaskIntoConstraints = false
        row.addSubview(inner)

        NSLayoutConstraint.activate([
            inner.leadingAnchor.constraint(equalTo: row.leadingAnchor, constant: 14),
            inner.trailingAnchor.constraint(equalTo: row.trailingAnchor, constant: -14),
            inner.centerYAnchor.constraint(equalTo: row.centerYAnchor),
        ])
        return row
    }

    private func buildRewindRow() -> UIView {
        let row = UIControl()
        row.backgroundColor = PadStyle.color(PadStyle.control)
        row.layer.cornerRadius = 13
        row.heightAnchor.constraint(equalToConstant: 52).isActive = true
        row.addTarget(self, action: #selector(handleRewind), for: .touchUpInside)

        let icon = UIImageView(image: UIImage(
            systemName: "backward.fill",
            withConfiguration: UIImage.SymbolConfiguration(pointSize: 17, weight: .semibold)
        ))
        icon.tintColor = Self.accent

        let title = UILabel()
        title.text = "Rewind"
        title.font = UIFont.systemFont(ofSize: 14, weight: .semibold)
        title.textColor = PadStyle.color(PadStyle.text)

        let chevron = UIImageView(image: UIImage(
            systemName: "chevron.right",
            withConfiguration: UIImage.SymbolConfiguration(pointSize: 13, weight: .semibold)
        ))
        chevron.tintColor = PadStyle.color(PadStyle.arrow)

        let inner = UIStackView(arrangedSubviews: [icon, title, UIView(), chevron])
        inner.axis = .horizontal
        inner.alignment = .center
        inner.spacing = 10
        inner.isUserInteractionEnabled = false
        inner.translatesAutoresizingMaskIntoConstraints = false
        row.addSubview(inner)

        NSLayoutConstraint.activate([
            inner.leadingAnchor.constraint(equalTo: row.leadingAnchor, constant: 14),
            inner.trailingAnchor.constraint(equalTo: row.trailingAnchor, constant: -14),
            inner.centerYAnchor.constraint(equalTo: row.centerYAnchor),
        ])
        return row
    }

    private func buildSwitchRow(_ name: String, detail: String, _ toggle: UISwitch, _ action: Selector) -> UIView {
        let container = UIView()
        container.backgroundColor = PadStyle.color(PadStyle.control)
        container.layer.cornerRadius = 13
        container.heightAnchor.constraint(greaterThanOrEqualToConstant: 56).isActive = true

        let title = UILabel()
        title.text = name
        title.font = UIFont.systemFont(ofSize: 14, weight: .semibold)
        title.textColor = PadStyle.color(PadStyle.text)

        let sub = UILabel()
        sub.text = detail
        sub.numberOfLines = 0
        sub.font = UIFont.systemFont(ofSize: 12, weight: .regular)
        sub.textColor = PadStyle.color(PadStyle.softText)

        let labels = UIStackView(arrangedSubviews: [title, sub])
        labels.axis = .vertical
        labels.spacing = 2

        toggle.accessibilityLabel = name
        toggle.onTintColor = Self.accent
        toggle.setContentCompressionResistancePriority(.required, for: .horizontal)
        toggle.addTarget(self, action: action, for: .valueChanged)

        let inner = UIStackView(arrangedSubviews: [labels, toggle])
        inner.axis = .horizontal
        inner.alignment = .center
        inner.spacing = 12
        inner.translatesAutoresizingMaskIntoConstraints = false
        container.addSubview(inner)

        NSLayoutConstraint.activate([
            inner.leadingAnchor.constraint(equalTo: container.leadingAnchor, constant: 14),
            inner.trailingAnchor.constraint(equalTo: container.trailingAnchor, constant: -14),
            inner.centerYAnchor.constraint(equalTo: container.centerYAnchor),
            inner.topAnchor.constraint(greaterThanOrEqualTo: container.topAnchor, constant: 8),
        ])
        return container
    }

    private func buildSpeedSection() -> UIView {
        let label = UILabel()
        label.text = "Game speed"
        label.font = UIFont.systemFont(ofSize: 13, weight: .bold)
        label.textColor = PadStyle.color(PadStyle.softText)

        speedSegment.selectedSegmentTintColor = Self.accent
        speedSegment.setTitleTextAttributes([
            .foregroundColor: PadStyle.color(PadStyle.softText),
            .font: UIFont.systemFont(ofSize: 13, weight: .semibold),
        ], for: .normal)
        speedSegment.setTitleTextAttributes([
            .foregroundColor: Self.onAccent,
            .font: UIFont.systemFont(ofSize: 13, weight: .bold),
        ], for: .selected)
        speedSegment.heightAnchor.constraint(equalToConstant: 40).isActive = true
        speedSegment.addTarget(self, action: #selector(handleSpeedChanged), for: .valueChanged)

        let section = UIStackView(arrangedSubviews: [label, speedSegment])
        section.axis = .vertical
        section.spacing = 8
        return section
    }

    private func buildBenchmarkRow() -> UIView {
        let row = UIControl()
        row.backgroundColor = PadStyle.color(PadStyle.control)
        row.layer.cornerRadius = 13
        row.heightAnchor.constraint(equalToConstant: 52).isActive = true

        let icon = UIImageView(image: UIImage(
            systemName: "timer",
            withConfiguration: UIImage.SymbolConfiguration(pointSize: 17, weight: .semibold)
        ))
        icon.tintColor = Self.accent

        let title = UILabel()
        title.font = UIFont.systemFont(ofSize: 14, weight: .semibold)
        title.textColor = PadStyle.color(PadStyle.text)

        if let remaining = state.benchmarkRemainingSeconds {
            let secs = max(0, Int(remaining.rounded(.up)))
            title.text = String(format: "Benchmark running (%dm %02ds left)", secs / 60, secs % 60)
            row.isEnabled = false
            row.alpha = 0.6
        } else {
            title.text = "Benchmark 10 min"
            row.addTarget(self, action: #selector(handleBenchmark), for: .touchUpInside)
        }

        let chevron = UIImageView(image: UIImage(
            systemName: "chevron.right",
            withConfiguration: UIImage.SymbolConfiguration(pointSize: 13, weight: .semibold)
        ))
        chevron.tintColor = PadStyle.color(PadStyle.arrow)

        let inner = UIStackView(arrangedSubviews: [icon, title, UIView(), chevron])
        inner.axis = .horizontal
        inner.alignment = .center
        inner.spacing = 10
        inner.isUserInteractionEnabled = false
        inner.translatesAutoresizingMaskIntoConstraints = false
        row.addSubview(inner)

        NSLayoutConstraint.activate([
            inner.leadingAnchor.constraint(equalTo: row.leadingAnchor, constant: 14),
            inner.trailingAnchor.constraint(equalTo: row.trailingAnchor, constant: -14),
            inner.centerYAnchor.constraint(equalTo: row.centerYAnchor),
        ])
        return row
    }

    private func buildExitButton() -> UIView {
        let button = UIButton(type: .system)
        var config = UIButton.Configuration.filled()
        config.title = "Exit"
        config.image = UIImage(systemName: "rectangle.portrait.and.arrow.right")
        config.imagePadding = 8
        config.baseBackgroundColor = Self.dangerFill
        config.baseForegroundColor = Self.danger
        config.cornerStyle = .medium
        config.titleTextAttributesTransformer = UIConfigurationTextAttributesTransformer { incoming in
            var out = incoming
            out.font = UIFont.systemFont(ofSize: 16, weight: .bold)
            return out
        }
        button.configuration = config
        button.heightAnchor.constraint(equalToConstant: 52).isActive = true
        button.accessibilityLabel = "Exit game"
        button.addTarget(self, action: #selector(handleExit), for: .touchUpInside)
        return button
    }

    private func applyState() {
        let savedText = state.slotSaved ? "Saved" : "Empty"
        subtitleLabel.text = "Slot \(state.slot) · \(savedText) · \(state.speed.label)"
        saveDetailLabel.text = "Slot \(state.slot)"
        loadDetailLabel.text = state.slotSaved ? "Slot \(state.slot)" : "Slot \(state.slot) is empty"
        loadTile.isEnabled = state.slotSaved
        loadTile.alpha = state.slotSaved ? 1.0 : 0.4
        slotValueLabel.text = "Slot \(state.slot)"

        if let idx = PlaybackSpeed.selectable.firstIndex(of: state.speed) {
            speedSegment.selectedSegmentIndex = idx
        }
        if let analog = state.analog {
            analogSwitch.isOn = analog
        }
        if let closed = state.lidClosed {
            lidSwitch.isOn = closed
        }
        if let grip = state.grip {
            gripRow.show(detail: grip.detail, value: grip.name)
        }
    }

    // MARK: - Actions

    @objc private func handleResume() {
        didInvokeTerminalAction = true
        dismiss(animated: true) { [actions] in
            actions.resume()
        }
    }

    @objc private func handleSave() {
        if state.slotSaved {
            let alert = UIAlertController(
                title: "Overwrite Slot \(state.slot)?",
                message: "This replaces the existing save state in Slot \(state.slot).",
                preferredStyle: .alert
            )
            alert.addAction(UIAlertAction(title: "Cancel", style: .cancel))
            alert.addAction(UIAlertAction(title: "Overwrite", style: .destructive) { [weak self] _ in
                self?.commitSave()
            })
            present(alert, animated: true)
        } else {
            commitSave()
        }
    }

    private func commitSave() {
        didInvokeTerminalAction = true
        dismiss(animated: true) { [actions] in
            actions.save()
        }
    }

    @objc private func handleLoad() {
        guard state.slotSaved else { return }
        didInvokeTerminalAction = true
        dismiss(animated: true) { [actions] in
            actions.load()
        }
    }

    @objc private func handlePickSlot() {
        didInvokeTerminalAction = true
        dismiss(animated: true) { [actions] in
            actions.pickSlot()
        }
    }

    @objc private func handleEditControls() {
        didInvokeTerminalAction = true
        dismiss(animated: true) { [actions] in
            actions.editControls()
        }
    }

    @objc private func handleRewind() {
        didInvokeTerminalAction = true
        dismiss(animated: true) { [actions] in
            actions.openRewind()
        }
    }

    @objc private func handleSpeedChanged() {
        let index = speedSegment.selectedSegmentIndex
        guard index >= 0 && index < PlaybackSpeed.selectable.count else { return }
        let chosen = PlaybackSpeed.selectable[index]
        state.speed = chosen
        actions.selectSpeed(chosen)
        applyState()
    }

    @objc private func handleAnalogToggle() {
        actions.toggleAnalog()
        if let current = state.analog {
            state.analog = !current
            applyState()
        }
    }

    @objc private func handleLidToggle() {
        actions.toggleLid()
        if let current = state.lidClosed {
            state.lidClosed = !current
            applyState()
        }
    }

    @objc private func handleNextGrip() {
        guard let next = state.grip?.next else { return }
        state.grip = next
        actions.selectGrip(next)
        applyState()
    }

    @objc private func handleBenchmark() {
        didInvokeTerminalAction = true
        dismiss(animated: true) { [actions] in
            actions.startBenchmark()
        }
    }

    @objc private func handleExit() {
        didInvokeTerminalAction = true
        dismiss(animated: true) { [actions] in
            actions.exit()
        }
    }
}
#endif
