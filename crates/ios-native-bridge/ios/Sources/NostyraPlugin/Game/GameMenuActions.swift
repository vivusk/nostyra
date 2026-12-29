#if os(iOS)
import Foundation
#if canImport(NostyraFFI)
import NostyraGameLogic
#endif

/// Current state rendered by `GameMenuSheetViewController`.
/// `nil`: the pad has no analog mode, the console no lid or no Wii Remote.
struct GameMenuState {
    var label: String?
    var slot: Int32
    var slotSaved: Bool
    var speed: PlaybackSpeed
    var analog: Bool?
    var lidClosed: Bool?
    var grip: WiiGrip?
    /// A controller hides the touch controls.
    var controlsEditable: Bool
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
    let toggleLid: () -> Void
    let selectGrip: (WiiGrip) -> Void
    let editControls: () -> Void
    let openRewind: () -> Void
    let startBenchmark: () -> Void
    let exit: () -> Void
}
#endif
