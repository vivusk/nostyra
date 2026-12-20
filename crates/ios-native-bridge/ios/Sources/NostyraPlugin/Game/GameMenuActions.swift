#if os(iOS)
import Foundation
import NostyraGameLogic

/// Current state rendered by `GameMenuSheetViewController`.
/// `analog` is `nil` when the active pad profile has no analog mode.
struct GameMenuState {
    var label: String?
    var slot: Int32
    var slotSaved: Bool
    var speed: PlaybackSpeed
    var analog: Bool?
    var rewindAvailable: Bool
    var benchmarkAvailable: Bool
    var benchmarkRemainingSeconds: TimeInterval?
}

/// Callbacks triggered by `GameMenuSheetViewController`.
struct GameMenuActions {
    let resume: () -> Void
    let save: () -> Void
    let load: () -> Void
    let pickSlot: () -> Void
    let selectSpeed: (PlaybackSpeed) -> Void
    let toggleAnalog: () -> Void
    let openRewind: () -> Void
    let startBenchmark: () -> Void
    let exit: () -> Void
}
#endif
