package com.nostyra.launcher

import kotlin.math.hypot
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/** Matches iOS `PadSnapTests.swift`. */
class PadSnapTest {
    private val window = Box(0f, 0f, 400f, 800f)

    private fun square(x: Float, y: Float) = Box(x - 30, y - 30, x + 30, y + 30)
    private fun round(x: Float, y: Float) = Solid(square(x, y), 30f)
    private val Box.x get() = (left + right) / 2
    private val Box.y get() = (top + bottom) / 2

    @Test fun noPadHasControlsOnEachOther() {
        val sizes = listOf(393 to 873, 873 to 393, 360 to 640, 640 to 360, 720 to 1152, 1152 to 720, 690 to 829, 829 to 690)
        for (kind in PadKind.entries) for ((width, height) in sizes) for (view in ScreenView.entries) for (density in listOf(1f, 2.75f)) {
            val (w, h) = (width * density).toInt() to (height * density).toInt()
            val below = controlsBelow(kind, w, h)
            val frame = when {
                kind == PadKind.DS && below -> dualFrameAbovePad(w, h, Box.ZERO, density, view, beside = w > h)
                kind == PadKind.DS -> dualRailFrame(w, h, Box.ZERO, density, view, Box.ZERO)
                below -> portraitFrame(w, h, Box.ZERO, density, fitPad = kind.fitsLowWindows)
                else -> landscapeFrame(w, h, Box.ZERO, density, Box.ZERO)
            }
            val solids = padLayout(kind, below, view).map { it.control to Solid.of(it.control, it.shape, frame.placementBox(it, density), density) } +
                frame.toolbar?.let { toolbarBoxes(kind, it, density) }.orEmpty().map { (control, box) -> control to Solid.of(control, null, box, density) }
            for ((index, a) in solids.withIndex()) for (b in solids.drop(index + 1)) {
                assertFalse("$kind $width $view ${a.first} ${b.first}", a.second.clashes(b.second, density))
            }
        }
    }

    @Test fun aButtonStopsAtTheEdgeOfAnother() {
        val other = round(200f, 400f)
        // On its row, it stays on the row.
        val beside = checkNotNull(round(225f, 403f).placedBeside(listOf(other), window, 1f))
        assertEquals(260f, beside.x, 1f)
        assertEquals(400f, beside.y, .01f)
        // Elsewhere, it goes the shortest way out.
        val out = checkNotNull(round(220f, 420f).placedBeside(listOf(other), window, 1f))
        assertEquals(60f, hypot(out.x - 200, out.y - 400), 1f)
        // Round buttons may lie closer than their boxes.
        assertFalse(round(245f, 445f).clashes(other, 1f))
        assertTrue(round(235f, 435f).clashes(other, 1f))
    }

    @Test fun aButtonStaysInTheWindowAndNeedsRoom() {
        val other = Solid(square(30f, 400f), 8f)
        val placed = checkNotNull(Solid(square(30f, 420f), 8f).placedBeside(listOf(other), window, 1f))
        assertFalse(Solid(placed, 8f).clashes(other, 1f))
        assertTrue(placed.left >= 0)
        assertNull(Solid(window, 8f).placedBeside(listOf(other), window, 1f))
    }

    @Test fun closeToALineAButtonGoesToIt() {
        val others = listOf(square(100f, 100f), square(300f, 500f))
        val near = square(105f, 494f).alignedWith(others, window, 1f)
        assertEquals(square(100f, 500f), near)
        assertEquals(
            listOf(SnapGuide(true, 100f, 70f, 530f), SnapGuide(false, 500f, 70f, 330f)),
            snapGuides(near, others, window, 1f),
        )
        val far = square(110f, 480f)
        assertEquals(far, far.alignedWith(others, window, 1f))
        assertEquals(emptyList<SnapGuide>(), snapGuides(far, others, window, 1f))
        // The middle of the window counts, too.
        assertEquals(square(200f, 640f), square(196f, 640f).alignedWith(others, window, 1f))
        // On a denser screen the same way is more pixels.
        assertEquals(square(100f, 640f), square(110f, 640f).alignedWith(others, window, 2f))
    }
}
