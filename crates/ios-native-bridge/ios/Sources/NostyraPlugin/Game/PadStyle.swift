#if os(iOS)
#if canImport(NostyraFFI)
import NostyraGameLogic
#endif
import UIKit

enum PadStyle {
    static let screen: UInt32 = 0xff0d0e14
    static let control: UInt32 = 0xff1d1f2b
    static let pressed: UInt32 = 0xff2a2d3d
    static let chip: UInt32 = 0xff181a24
    static let text: UInt32 = 0xffe9eaf2
    static let softText: UInt32 = 0xffa8aac0
    static let icon: UInt32 = 0xffc9cbe0
    static let arrow: UInt32 = 0xff7d809a
    static let border: UInt32 = 0x12ffffff
    static let shadow: UInt32 = 0x59000000

    static func color(_ argb: UInt32) -> UIColor {
        let a = CGFloat((argb >> 24) & 0xff) / 255.0
        let r = CGFloat((argb >> 16) & 0xff) / 255.0
        let g = CGFloat((argb >> 8) & 0xff) / 255.0
        let b = CGFloat(argb & 0xff) / 255.0
        return UIColor(red: r, green: g, blue: b, alpha: a)
    }

    static func outlinePath(in rect: CGRect, shape: PadShape, radius: CGFloat) -> UIBezierPath {
        var corners: UIRectCorner = .allCorners
        switch shape {
        case .edgeLeft:
            corners = [.topRight, .bottomRight]
        case .edgeRight:
            corners = [.topLeft, .bottomLeft]
        case .round, .pill, .rect:
            corners = .allCorners
        }
        return UIBezierPath(
            roundedRect: rect,
            byRoundingCorners: corners,
            cornerRadii: CGSize(width: radius, height: radius)
        )
    }

    static func drawSurface(
        in context: CGContext,
        path: UIBezierPath,
        bounds: CGRect,
        unit: CGFloat,
        fill: UInt32,
        border: UInt32 = PadStyle.border
    ) {
        context.saveGState()
        context.addPath(path.cgPath)
        context.setFillColor(color(fill).cgColor)
        context.fillPath()

        context.saveGState()
        context.addPath(path.cgPath)
        context.clip()
        context.setFillColor(color(shadow).cgColor)
        context.fill(CGRect(x: bounds.minX, y: bounds.maxY - 3 * unit, width: bounds.width, height: 3 * unit))
        context.restoreGState()

        context.addPath(path.cgPath)
        context.setStrokeColor(color(border).cgColor)
        context.setLineWidth(unit)
        context.strokePath()
        context.restoreGState()
    }
}
#endif
