#if os(iOS)
import UIKit

/// Grid-based save slot picker showing each slot's thumbnail, status, and saved timestamp.
final class GameSlotPickerViewController: UIViewController, UICollectionViewDataSource, UICollectionViewDelegateFlowLayout {
    private static let accent = PadStyle.color(0xff8c7dff)
    private static let cardBg = PadStyle.color(0xff14161f)
    private static let cellId = "SlotCell"

    private let systemLabel: String?
    private let slots: [SlotEntry]
    private let selectedSlot: Int32
    private let onSelect: (Int32) -> Void
    private let onClose: () -> Void
    private var didFinish = false

    private lazy var collectionView: UICollectionView = {
        let layout = UICollectionViewFlowLayout()
        layout.minimumInteritemSpacing = 12
        layout.minimumLineSpacing = 12
        layout.sectionInset = UIEdgeInsets(top: 12, left: 20, bottom: 24, right: 20)
        let cv = UICollectionView(frame: .zero, collectionViewLayout: layout)
        cv.backgroundColor = .clear
        cv.dataSource = self
        cv.delegate = self
        cv.register(SlotPickerCell.self, forCellWithReuseIdentifier: Self.cellId)
        cv.translatesAutoresizingMaskIntoConstraints = false
        return cv
    }()

    init(
        systemLabel: String?,
        slots: [SlotEntry],
        selectedSlot: Int32,
        onSelect: @escaping (Int32) -> Void,
        onClose: @escaping () -> Void
    ) {
        self.systemLabel = systemLabel
        self.slots = slots
        self.selectedSlot = selectedSlot
        self.onSelect = onSelect
        self.onClose = onClose
        super.init(nibName: nil, bundle: nil)

        if UIDevice.current.userInterfaceIdiom == .pad {
            modalPresentationStyle = .formSheet
            preferredContentSize = CGSize(width: 540, height: 580)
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

        let header = buildHeader()
        header.translatesAutoresizingMaskIntoConstraints = false
        view.addSubview(header)
        view.addSubview(collectionView)

        NSLayoutConstraint.activate([
            header.topAnchor.constraint(equalTo: view.safeAreaLayoutGuide.topAnchor, constant: 20),
            header.leadingAnchor.constraint(equalTo: view.safeAreaLayoutGuide.leadingAnchor, constant: 20),
            header.trailingAnchor.constraint(equalTo: view.safeAreaLayoutGuide.trailingAnchor, constant: -20),

            collectionView.topAnchor.constraint(equalTo: header.bottomAnchor, constant: 8),
            collectionView.leadingAnchor.constraint(equalTo: view.safeAreaLayoutGuide.leadingAnchor),
            collectionView.trailingAnchor.constraint(equalTo: view.safeAreaLayoutGuide.trailingAnchor),
            collectionView.bottomAnchor.constraint(equalTo: view.safeAreaLayoutGuide.bottomAnchor),
        ])
    }

    override func viewDidDisappear(_ animated: Bool) {
        super.viewDidDisappear(animated)
        if isBeingDismissed && !didFinish {
            onClose()
        }
    }

    override func viewWillTransition(to size: CGSize, with coordinator: UIViewControllerTransitionCoordinator) {
        super.viewWillTransition(to: size, with: coordinator)
        coordinator.animate(alongsideTransition: { _ in
            self.collectionView.collectionViewLayout.invalidateLayout()
        })
    }

    private func buildHeader() -> UIView {
        let eyebrow = UILabel()
        eyebrow.text = (systemLabel ?? "Nostyra").uppercased()
        eyebrow.font = UIFont.systemFont(ofSize: 11, weight: .bold)
        eyebrow.textColor = Self.accent

        let heading = UILabel()
        heading.text = "Save slots"
        heading.font = UIFont.systemFont(ofSize: 22, weight: .bold)
        heading.textColor = PadStyle.color(PadStyle.text)

        let subtitle = UILabel()
        subtitle.text = "Save and load use the slot you pick"
        subtitle.font = UIFont.systemFont(ofSize: 13, weight: .regular)
        subtitle.textColor = PadStyle.color(PadStyle.softText)

        let titles = UIStackView(arrangedSubviews: [eyebrow, heading, subtitle])
        titles.axis = .vertical
        titles.spacing = 2

        let close = UIButton(type: .system)
        close.setImage(
            UIImage(systemName: "xmark", withConfiguration: UIImage.SymbolConfiguration(pointSize: 15, weight: .bold)),
            for: .normal
        )
        close.tintColor = Self.accent
        close.backgroundColor = PadStyle.color(0x298c7dff)
        close.layer.cornerRadius = 18
        close.accessibilityLabel = "Close slot picker"
        close.addTarget(self, action: #selector(handleClose), for: .touchUpInside)
        close.translatesAutoresizingMaskIntoConstraints = false
        NSLayoutConstraint.activate([
            close.widthAnchor.constraint(equalToConstant: 36),
            close.heightAnchor.constraint(equalToConstant: 36),
        ])

        let row = UIStackView(arrangedSubviews: [titles, close])
        row.axis = .horizontal
        row.alignment = .top
        row.spacing = 12
        return row
    }

    @objc private func handleClose() {
        didFinish = true
        dismiss(animated: true) { [onClose] in
            onClose()
        }
    }

    // MARK: - UICollectionViewDataSource & DelegateFlowLayout

    func collectionView(_ collectionView: UICollectionView, numberOfItemsInSection section: Int) -> Int {
        slots.count
    }

    func collectionView(_ collectionView: UICollectionView, cellForItemAt indexPath: IndexPath) -> UICollectionViewCell {
        let cell = collectionView.dequeueReusableCell(withReuseIdentifier: Self.cellId, for: indexPath) as! SlotPickerCell
        let entry = slots[indexPath.item]
        cell.configure(entry: entry, isCurrent: entry.slot == selectedSlot)
        return cell
    }

    func collectionView(_ collectionView: UICollectionView, didSelectItemAt indexPath: IndexPath) {
        let chosen = slots[indexPath.item].slot
        didFinish = true
        dismiss(animated: true) { [onSelect, onClose] in
            onSelect(chosen)
            onClose()
        }
    }

    func collectionView(
        _ collectionView: UICollectionView,
        layout collectionViewLayout: UICollectionViewLayout,
        sizeForItemAt indexPath: IndexPath
    ) -> CGSize {
        let availableWidth = max(200, collectionView.bounds.width - 40)
        let columns: CGFloat = availableWidth >= 460 ? 3 : 2
        let spacing: CGFloat = 12
        let itemWidth = floor((availableWidth - spacing * (columns - 1)) / columns)
        let previewHeight = floor((itemWidth - 16) * 0.75)
        return CGSize(width: itemWidth, height: previewHeight + 56)
    }
}

private final class SlotPickerCell: UICollectionViewCell {
    private static let accent = PadStyle.color(0xff8c7dff)
    private static let dateFormatter: DateFormatter = {
        let f = DateFormatter()
        f.dateStyle = .short
        f.timeStyle = .short
        return f
    }()

    private let previewContainer = UIView()
    private let previewImage = UIImageView()
    private let placeholderIcon = UIImageView()
    private let currentBadge = UILabel()
    private let titleLabel = UILabel()
    private let detailLabel = UILabel()

    override init(frame: CGRect) {
        super.init(frame: frame)
        contentView.layer.cornerRadius = 13
        contentView.layer.borderWidth = 1.5

        previewContainer.layer.cornerRadius = 8
        previewContainer.clipsToBounds = true
        previewContainer.backgroundColor = PadStyle.color(PadStyle.chip)
        previewContainer.translatesAutoresizingMaskIntoConstraints = false

        previewImage.contentMode = .scaleAspectFill
        previewImage.clipsToBounds = true
        previewImage.translatesAutoresizingMaskIntoConstraints = false

        placeholderIcon.image = UIImage(
            systemName: "square.grid.2x2",
            withConfiguration: UIImage.SymbolConfiguration(pointSize: 22, weight: .regular)
        )
        placeholderIcon.tintColor = PadStyle.color(PadStyle.arrow)
        placeholderIcon.translatesAutoresizingMaskIntoConstraints = false

        currentBadge.text = " CURRENT "
        currentBadge.font = UIFont.systemFont(ofSize: 9, weight: .bold)
        currentBadge.textColor = PadStyle.color(0xff0d0e14)
        currentBadge.backgroundColor = Self.accent
        currentBadge.layer.cornerRadius = 5
        currentBadge.clipsToBounds = true
        currentBadge.translatesAutoresizingMaskIntoConstraints = false

        titleLabel.font = UIFont.systemFont(ofSize: 13, weight: .bold)
        titleLabel.textColor = PadStyle.color(PadStyle.text)
        titleLabel.translatesAutoresizingMaskIntoConstraints = false

        detailLabel.font = UIFont.systemFont(ofSize: 11, weight: .regular)
        detailLabel.textColor = PadStyle.color(PadStyle.softText)
        detailLabel.translatesAutoresizingMaskIntoConstraints = false

        previewContainer.addSubview(placeholderIcon)
        previewContainer.addSubview(previewImage)
        previewContainer.addSubview(currentBadge)
        contentView.addSubview(previewContainer)
        contentView.addSubview(titleLabel)
        contentView.addSubview(detailLabel)

        NSLayoutConstraint.activate([
            previewContainer.topAnchor.constraint(equalTo: contentView.topAnchor, constant: 8),
            previewContainer.leadingAnchor.constraint(equalTo: contentView.leadingAnchor, constant: 8),
            previewContainer.trailingAnchor.constraint(equalTo: contentView.trailingAnchor, constant: -8),
            previewContainer.heightAnchor.constraint(equalTo: previewContainer.widthAnchor, multiplier: 0.75),

            previewImage.topAnchor.constraint(equalTo: previewContainer.topAnchor),
            previewImage.leadingAnchor.constraint(equalTo: previewContainer.leadingAnchor),
            previewImage.trailingAnchor.constraint(equalTo: previewContainer.trailingAnchor),
            previewImage.bottomAnchor.constraint(equalTo: previewContainer.bottomAnchor),

            placeholderIcon.centerXAnchor.constraint(equalTo: previewContainer.centerXAnchor),
            placeholderIcon.centerYAnchor.constraint(equalTo: previewContainer.centerYAnchor),

            currentBadge.topAnchor.constraint(equalTo: previewContainer.topAnchor, constant: 6),
            currentBadge.leadingAnchor.constraint(equalTo: previewContainer.leadingAnchor, constant: 6),
            currentBadge.heightAnchor.constraint(equalToConstant: 16),

            titleLabel.topAnchor.constraint(equalTo: previewContainer.bottomAnchor, constant: 8),
            titleLabel.leadingAnchor.constraint(equalTo: contentView.leadingAnchor, constant: 10),
            titleLabel.trailingAnchor.constraint(equalTo: contentView.trailingAnchor, constant: -10),

            detailLabel.topAnchor.constraint(equalTo: titleLabel.bottomAnchor, constant: 2),
            detailLabel.leadingAnchor.constraint(equalTo: contentView.leadingAnchor, constant: 10),
            detailLabel.trailingAnchor.constraint(equalTo: contentView.trailingAnchor, constant: -10),
        ])
    }

    required init?(coder: NSCoder) {
        fatalError("init(coder:) has not been implemented")
    }

    func configure(entry: SlotEntry, isCurrent: Bool) {
        contentView.backgroundColor = isCurrent ? PadStyle.color(0xff26253b) : PadStyle.color(PadStyle.control)
        contentView.layer.borderColor = (isCurrent ? Self.accent : UIColor.clear).cgColor
        currentBadge.isHidden = !isCurrent

        titleLabel.text = "Slot \(entry.slot)"
        if entry.saved {
            if let date = entry.modifiedDate {
                detailLabel.text = Self.dateFormatter.string(from: date)
            } else {
                detailLabel.text = "Saved"
            }
            detailLabel.textColor = PadStyle.color(PadStyle.softText)
        } else {
            detailLabel.text = "Empty"
            detailLabel.textColor = PadStyle.color(PadStyle.arrow)
        }

        if let url = entry.thumbnailURL, let image = UIImage(contentsOfFile: url.path) {
            previewImage.image = image
            previewImage.isHidden = false
            placeholderIcon.isHidden = true
        } else {
            previewImage.image = nil
            previewImage.isHidden = true
            placeholderIcon.isHidden = false
        }
    }
}
#endif
