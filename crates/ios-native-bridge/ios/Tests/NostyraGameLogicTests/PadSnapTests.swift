import XCTest
@testable import NostyraGameLogic

/// Matches Android `PadSnapTest.kt`.
final class PadSnapTests: XCTestCase {
    private let window = Box(left: 0, top: 0, right: 400, bottom: 800)

    private func square(_ x: Float, _ y: Float, _ side: Float = 60) -> Box {
        Box(left: x - side / 2, top: y - side / 2, right: x + side / 2, bottom: y + side / 2)
    }

    private func round(_ x: Float, _ y: Float) -> Solid { Solid(box: square(x, y), corner: 30) }

    func testNoPadHasControlsOnEachOther() {
        let sizes = [(393, 873), (873, 393), (360, 640), (640, 360), (720, 1152), (1152, 720), (690, 829), (829, 690)]
        for kind in PadKind.allCases { for (width, height) in sizes { for view in ScreenView.allCases {
            let layout = GameScreenLayout.compute(
                width: width, height: height, safe: .zero, gestures: .zero,
                profile: PadProfile(kind: kind, label: nil, accent: 0, displayAspect: nil), view: view, rewindAvailable: true
            )
            let solids = layout.allControls.map(\.solid)
            for a in solids.indices { for b in solids.indices where a < b {
                XCTAssertFalse(
                    solids[a].clashes(with: solids[b]),
                    "\(kind) \(width)x\(height) \(layout.allControls[a].placement.control) \(layout.allControls[b].placement.control)"
                )
            } }
        } } }
    }

    func testAButtonStopsAtTheEdgeOfAnother() throws {
        let other = round(200, 400)
        // On its row, it stays on the row.
        let beside = try XCTUnwrap(round(225, 403).placed(beside: [other], in: window, density: 1))
        XCTAssertEqual(beside.middleX, 260, accuracy: 1)
        XCTAssertEqual(beside.middleY, 400, accuracy: 0.01)
        // Elsewhere, it goes the shortest way out.
        let out = try XCTUnwrap(round(220, 420).placed(beside: [other], in: window, density: 1))
        XCTAssertEqual(hypot(out.middleX - 200, out.middleY - 400), 60, accuracy: 1)
        XCTAssertEqual(out.middleX - 200, out.middleY - 400, accuracy: 8)
        // Round buttons may lie closer than their boxes.
        XCTAssertFalse(round(245, 445).clashes(with: other))
    }

    func testAButtonJumpsOverWhatLiesAtTheEdgeOfTheWindow() throws {
        let other = Solid(box: square(30, 400), corner: 8)
        let placed = try XCTUnwrap(Solid(box: square(30, 420), corner: 8).placed(beside: [other], in: window, density: 1))
        XCTAssertFalse(Solid(box: placed, corner: 8).clashes(with: other))
        XCTAssertGreaterThanOrEqual(placed.left, 0)
        XCTAssertNil(Solid(box: window, corner: 8).placed(beside: [other], in: window, density: 1))
    }

    func testCloseToALineAButtonGoesToIt() {
        let others = [square(100, 100), square(300, 500)]
        let near = aligned(square(105, 494), with: others, in: window, density: 1)
        XCTAssertEqual(near, square(100, 500))
        XCTAssertEqual(snapGuides(of: near, with: others, in: window, density: 1), [
            SnapGuide(vertical: true, at: 100, from: 70, to: 530),
            SnapGuide(vertical: false, at: 500, from: 70, to: 330),
        ])
        let far = square(110, 480)
        XCTAssertEqual(aligned(far, with: others, in: window, density: 1), far)
        XCTAssertEqual(snapGuides(of: far, with: others, in: window, density: 1), [])
        // The middle of the window counts, too.
        XCTAssertEqual(aligned(square(196, 640), with: others, in: window, density: 1), square(200, 640))
        // On a denser screen the same way is more pixels.
        XCTAssertEqual(aligned(square(110, 640), with: others, in: window, density: 2), square(100, 640))
    }
}
