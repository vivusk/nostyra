#if os(iOS)
#if canImport(NostyraFFI)
import NostyraGameLogic
#endif

extension PadControl {
    /// Drawn instead of the label.
    var symbolName: String? {
        switch self {
        case .menu: return "line.3.horizontal"
        case .saveState: return "square.and.arrow.down"
        case .loadState: return "square.and.arrow.up"
        case .fastForward: return "forward.fill"
        case .rewind: return "backward.fill"
        case .screenSize: return "arrow.up.left.and.arrow.down.right"
        case .mic: return "mic.fill"
        case .cUp: return "arrowtriangle.up.fill"
        case .cDown: return "arrowtriangle.down.fill"
        case .cLeft: return "arrowtriangle.left.fill"
        case .cRight: return "arrowtriangle.right.fill"
        default: return nil
        }
    }
}
#endif
