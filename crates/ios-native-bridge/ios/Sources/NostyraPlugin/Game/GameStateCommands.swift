#if os(iOS)
import CoreGraphics
import Foundation
import NostyraFFI
import NostyraGameLogic
import UIKit

/// Snapshot of one save slot for the slot picker UI.
struct SlotEntry {
    let slot: Int32
    let saved: Bool
    let modifiedDate: Date?
    let thumbnailURL: URL?
}

/// Manages save-state slot metadata, PNG thumbnails, and slot persistence.
/// All `nostyra_game_*` FFI calls run exclusively on the emulation thread.
final class GameStateCommands {
    static let resumeSlot: Int32 = -1

    private struct CapturedFrame {
        let pixels: [UInt32]
        let width: Int
        let height: Int
    }

    private let defaults: UserDefaults
    private let gameKey: String
    private let lock = NSLock()

    private var lastFrame: CapturedFrame?
    private var directoryURL: URL?
    private var _range: ClosedRange<Int32> = 0...5
    private var _occupied: Int32 = 0
    private var _selected: Int32 = 0

    init(statesPath: String, defaults: UserDefaults = .standard) {
        self.defaults = defaults
        let url = URL(fileURLWithPath: statesPath)
        let parent = url.deletingLastPathComponent().lastPathComponent
        self.gameKey = "save-state-slots:\(parent)/\(url.lastPathComponent)"
    }

    var selected: Int32 {
        lock.lock()
        defer { lock.unlock() }
        return _selected
    }

    var range: ClosedRange<Int32> {
        lock.lock()
        defer { lock.unlock() }
        return _range
    }

    var selectedSaved: Bool {
        lock.lock()
        defer { lock.unlock() }
        let bit = _selected - _range.lowerBound
        guard bit >= 0 && bit < 31 else { return false }
        return (_occupied & (1 << bit)) != 0
    }

    func select(slot: Int32) {
        lock.lock()
        let clamped = _range.contains(slot) ? slot : _range.lowerBound
        _selected = clamped
        lock.unlock()
        defaults.set(Int(clamped), forKey: gameKey)
    }

    /// Emulation thread only: stores the latest rendered ARGB/XRGB frame for PNG thumbnails.
    func rememberFrame(pixels: UnsafePointer<UInt32>, width: Int, height: Int) {
        guard width > 0, height > 0 else { return }
        let count = width * height
        let copy = Array(UnsafeBufferPointer(start: pixels, count: count))
        lock.lock()
        lastFrame = CapturedFrame(pixels: copy, width: width, height: height)
        lock.unlock()
    }

    func clearRememberedFrame() {
        lock.lock()
        lastFrame = nil
        lock.unlock()
    }

    /// Emulation thread only: refreshes state directory, slot range, and occupied bitmask from Rust.
    func refresh() {
        var dir: URL?
        if let ptr = nostyra_game_state_directory() {
            let path = String(cString: ptr)
            nostyra_string_free(ptr)
            if !path.isEmpty {
                dir = URL(fileURLWithPath: path, isDirectory: true)
            }
        }
        let packed = nostyra_game_state_slot_range()
        let lower = (packed >> 8) & 0xff
        let upper = packed & 0xff
        let validRange = lower <= upper ? (lower...upper) : (0...5)
        let occ = nostyra_game_state_slots()

        let stored = defaults.object(forKey: gameKey) as? Int
        let initialSelected: Int32
        if let stored, validRange.contains(Int32(stored)) {
            initialSelected = Int32(stored)
        } else {
            initialSelected = validRange.lowerBound
        }

        lock.lock()
        directoryURL = dir
        _range = validRange
        _occupied = occ
        _selected = initialSelected
        lock.unlock()
    }

    /// Emulation thread only: saves a state (numbered or `resumeSlot`) and writes its PNG thumbnail.
    @discardableResult
    func save(slot: Int32) throws -> Int32 {
        // Drain any stale error before invoking state FFI.
        if let stale = nostyra_game_take_error() {
            nostyra_string_free(stale)
        }
        let occ = nostyra_game_state(slot, false)
        if let errPtr = nostyra_game_take_error() {
            let msg = String(cString: errPtr)
            nostyra_string_free(errPtr)
            throw NSError(domain: "com.nostyra.launcher", code: 2, userInfo: [
                NSLocalizedDescriptionKey: msg.isEmpty ? "Could not save state." : msg,
            ])
        }
        lock.lock()
        _occupied = occ
        lock.unlock()
        saveThumbnail(slot: slot)
        return occ
    }

    /// Emulation thread only: loads or saves a slot and returns a user-facing status notice.
    func perform(slot: Int32, load: Bool) -> String {
        if let stale = nostyra_game_take_error() {
            nostyra_string_free(stale)
        }
        if load {
            let occ = nostyra_game_state(slot, true)
            if let errPtr = nostyra_game_take_error() {
                let msg = String(cString: errPtr)
                nostyra_string_free(errPtr)
                return "Could not load state: \(msg)"
            }
            lock.lock()
            _occupied = occ
            lastFrame = nil
            lock.unlock()
            return "Loaded slot \(slot)."
        } else {
            do {
                _ = try save(slot: slot)
                return "Saved to slot \(slot)."
            } catch {
                return "Could not save state: \(error.localizedDescription)"
            }
        }
    }

    /// Safe to call from the main thread to populate the slot picker UI.
    func slotEntries() -> [SlotEntry] {
        lock.lock()
        let dir = directoryURL
        let currentRange = _range
        let occ = _occupied
        lock.unlock()

        let fm = FileManager.default
        return currentRange.enumerated().map { index, slot in
            let saved = (occ & (1 << Int32(index))) != 0
            var modifiedDate: Date?
            var thumbURL: URL?
            if saved, let dir {
                let stateURL = dir.appendingPathComponent("slot\(slot).state")
                if let attrs = try? fm.attributesOfItem(atPath: stateURL.path) {
                    modifiedDate = attrs[.modificationDate] as? Date
                }
                let pngURL = dir.appendingPathComponent("slot\(slot).png")
                if fm.fileExists(atPath: pngURL.path) {
                    thumbURL = pngURL
                }
            }
            return SlotEntry(slot: slot, saved: saved, modifiedDate: modifiedDate, thumbnailURL: thumbURL)
        }
    }

    private func thumbnailURL(for slot: Int32) -> URL? {
        lock.lock()
        let dir = directoryURL
        lock.unlock()
        guard let dir else { return nil }
        let name = slot == Self.resumeSlot ? "auto.png" : "slot\(slot).png"
        return dir.appendingPathComponent(name)
    }

    private func saveThumbnail(slot: Int32) {
        guard let url = thumbnailURL(for: slot) else { return }
        let fm = FileManager.default
        try? fm.removeItem(at: url)

        lock.lock()
        let frame = lastFrame
        lock.unlock()
        guard let frame, frame.width > 0, frame.height > 0 else { return }

        let targetWidth = min(256, frame.width)
        let targetHeight = max(1, min(256, (frame.height * targetWidth) / frame.width))

        let colorSpace = CGColorSpaceCreateDeviceRGB()
        let bitmapInfo = CGBitmapInfo(
            rawValue: CGImageAlphaInfo.noneSkipFirst.rawValue | CGBitmapInfo.byteOrder32Little.rawValue
        )

        let data = frame.pixels.withUnsafeBytes { Data($0) }
        guard let provider = CGDataProvider(data: data as CFData),
              let sourceImage = CGImage(
                  width: frame.width,
                  height: frame.height,
                  bitsPerComponent: 8,
                  bitsPerPixel: 32,
                  bytesPerRow: frame.width * 4,
                  space: colorSpace,
                  bitmapInfo: bitmapInfo,
                  provider: provider,
                  decode: nil,
                  shouldInterpolate: true,
                  intent: .defaultIntent
              ) else {
            return
        }

        guard let ctx = CGContext(
            data: nil,
            width: targetWidth,
            height: targetHeight,
            bitsPerComponent: 8,
            bytesPerRow: targetWidth * 4,
            space: colorSpace,
            bitmapInfo: bitmapInfo.rawValue
        ) else {
            return
        }
        ctx.interpolationQuality = .medium
        ctx.draw(sourceImage, in: CGRect(x: 0, y: 0, width: targetWidth, height: targetHeight))
        guard let scaled = ctx.makeImage(),
              let pngData = UIImage(cgImage: scaled).pngData() else {
            return
        }
        try? fm.createDirectory(at: url.deletingLastPathComponent(), withIntermediateDirectories: true)
        try? pngData.write(to: url, options: .atomic)
    }
}

/// Manages PlayStation DualShock analog pad state across UI and emulation thread.
final class GameAnalogState: @unchecked Sendable {
    private let lock = NSLock()
    private var _enabled = false
    private var applied = false

    var enabled: Bool {
        get {
            lock.lock()
            defer { lock.unlock() }
            return _enabled
        }
        set {
            lock.lock()
            _enabled = newValue
            lock.unlock()
        }
    }

    /// Emulation thread only: syncs port device mode and analog stick axes before each frame.
    func beforeFrame(controls: GameControlState) {
        let requested = enabled
        if applied != requested && nostyra_game_analog_pad(requested) {
            applied = requested
            #if DEBUG
            NSLog("Nostyra PS1 analog pad device switched: enabled=%@", requested ? "true" : "false")
            #endif
        }
        if applied && requested {
            let (lx, ly, rx, ry) = controls.sticks()
            nostyra_game_sticks(lx, ly, rx, ry)
        } else if applied {
            nostyra_game_sticks(0, 0, 0, 0)
        }
    }
}

/// Manages SNES rewind capture and step timing on the emulation thread.
final class GameRewindState: @unchecked Sendable {
    private static let rewindExhausted: Int32 = 0
    private static let rewindRestored: Int32 = 1

    private let lock = NSLock()
    private let onAvailabilityChanged: () -> Void
    private var _available = false
    private var _held = false
    private var framesSinceCapture = 0

    init(onAvailabilityChanged: @escaping () -> Void) {
        self.onAvailabilityChanged = onAvailabilityChanged
    }

    var available: Bool {
        lock.lock()
        defer { lock.unlock() }
        return _available
    }

    var active: Bool {
        lock.lock()
        defer { lock.unlock() }
        return _available && _held
    }

    /// Emulation thread only.
    func open(requested: Bool) {
        let ok = requested && nostyra_game_rewind_enable(32)
        lock.lock()
        _available = ok
        _held = false
        lock.unlock()
        onAvailabilityChanged()
    }

    func hold(_ pressed: Bool) {
        lock.lock()
        _held = pressed && _available
        lock.unlock()
    }

    private func disable() {
        lock.lock()
        _available = false
        _held = false
        lock.unlock()
        onAvailabilityChanged()
    }

    /// Emulation thread only.
    func afterFrame(rate: PlaybackSpeed) {
        guard available else { return }
        if rate != .normal {
            framesSinceCapture = 0
            return
        }
        framesSinceCapture += 1
        if framesSinceCapture == 4 {
            framesSinceCapture = 0
            if !nostyra_game_rewind_capture() {
                disable()
            }
        }
    }

    /// Emulation thread only: restores one rewind snapshot and runs a preview frame without audio.
    /// Returns `true` if a frame was restored and rendered, `false` if history is exhausted or disabled.
    func step() -> Bool {
        framesSinceCapture = 0
        let result = nostyra_game_rewind_step()
        if result == Self.rewindRestored {
            return nostyra_game_frame(0, true, false)
        } else if result == Self.rewindExhausted {
            return false
        } else {
            disable()
            return false
        }
    }
}
#endif
