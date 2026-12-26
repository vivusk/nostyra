import Foundation

/// PSP, matching Android `PadLayoutsPsp.kt`: as the Dreamcast, with the plain shoulder buttons L and R,
/// and with Select.
func pspLayout(below: Bool) -> [Placement] {
    stickAndFaceButtons(below: below, left: .l, right: .r, select: true)
}
