package com.nostyra.launcher

import kotlin.math.abs
import kotlin.math.hypot
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

/** The same displays and numbers as NintendoGeometryTests.swift. */
class NintendoGeometryTest {
    private data class Display(val width: Int, val height: Int, val safe: Box = Box.ZERO)

    private val phones = listOf(
        Display(393, 873, Box(0f, 30f, 0f, 48f)),
        Display(360, 640, Box(0f, 24f, 0f, 0f)),
        Display(360, 800, Box(0f, 24f, 0f, 48f)),
        Display(390, 844, Box(0f, 54f, 0f, 34f)),
        Display(320, 568, Box(0f, 20f, 0f, 0f)),
        Display(873, 393), Display(844, 390), Display(800, 360), Display(640, 360), Display(568, 320),
        Display(844, 390, Box(59f, 0f, 59f, 21f)),
    )
    private val tablets = listOf(
        // Xiaomi Pad 6 Pro.
        Display(720, 1152, Box(0f, 24f, 0f, 24f)), Display(1152, 720),
        // Galaxy Z Fold4, unfolded.
        Display(690, 829, Box(0f, 24f, 0f, 24f)), Display(829, 690, Box(0f, 24f, 0f, 24f)),
        // iPhone Duo: outside with its strip at the right, and unfolded.
        Display(466, 678, Box(0f, 0f, 84f, 34f)), Display(669, 951, Box(0f, 24f, 0f, 34f)),
        Display(951, 669, Box(0f, 24f, 0f, 21f)),
        Display(744, 1133, Box(0f, 24f, 0f, 20f)), Display(1133, 744, Box(0f, 24f, 0f, 20f)),
        Display(768, 1024), Display(1024, 768), Display(1376, 1032),
    )
    /** Half of a phone or a tablet. */
    private val windows = listOf(Display(393, 420, Box(0f, 30f, 0f, 0f)), Display(393, 320), Display(570, 720))

    private fun frame(kind: PadKind, display: Display, view: ScreenView): ScreenFrame {
        val (width, height, safe) = display
        val portrait = width <= height
        return if (controlsBelow(kind, width, height)) {
            if (kind == PadKind.DS) dualFrameAbovePad(width, height, safe, 1f, view, beside = !portrait)
            else portraitFrame(width, height, safe, 1f, fitPad = kind.fitsLowWindows)
        } else {
            if (kind == PadKind.DS) dualRailFrame(width, height, safe, 1f, view)
            else landscapeFrame(width, height, safe, 1f)
        }
    }

    private fun views(display: Display) = ScreenView.order(display.width <= display.height)

    @Test fun bothScreensAreFourToThreeAndNothingLiesOnThem() {
        for (display in phones + tablets + windows) for (view in views(display)) {
            val name = "$display $view"
            val frame = frame(PadKind.DS, display, view)
            assertEquals(name, 2, frame.screens.size)
            for (screen in frame.screens) {
                assertEquals(name, screen.width, screen.height * 4 / 3, .01f)
                assertTrue(name, screen.width >= if (display in windows || view.name.endsWith("LARGE")) 80 else 120)
                assertTrue(name, screen.isIn(frame.game))
            }
            assertTrue(name, !overlap(frame.screens[0], frame.screens[1]))
            assertControls(name, PadKind.DS, display, view, frame, frame.screens)
        }
    }

    @Test fun controlsStayOutsideTheGameInLowWindowsToo() {
        for (kind in PadKind.entries.filter { it.fitsLowWindows }) for (display in phones + tablets + windows) {
            val frame = frame(kind, display, ScreenView.EQUAL)
            assertTrue(frame.screens.isEmpty())
            assertControls("$kind $display", kind, display, ScreenView.EQUAL, frame, listOf(frame.game))
        }
    }

    private fun assertControls(
        name: String, kind: PadKind, display: Display, view: ScreenView, frame: ScreenFrame, screens: List<Box>,
    ) {
        val (width, height, safe) = display
        val window = Box(safe.left, safe.top, width - safe.right, height - safe.bottom)
        val places = padLayout(kind, controlsBelow(kind, width, height), view)
        val boxes = places.map { it to frame.placementBox(it, 1f) }
        for (screen in screens) assertTrue("$name $screen", screen.isIn(window))
        for ((index, entry) in boxes.withIndex()) {
            val (place, box) = entry
            assertTrue("$name ${place.control} $box outside", box.isIn(window))
            for (area in screens + listOfNotNull(frame.toolbar)) {
                assertTrue("$name ${place.control} on $area", !overlap(box, area))
            }
            for ((other, otherBox) in boxes.drop(index + 1)) {
                assertTrue("$name ${place.control} on ${other.control}", !touchBoth(place, box, other, otherBox))
            }
        }
        frame.toolbar?.let { bar ->
            assertTrue("$name toolbar", bar.isIn(window) && screens.none { overlap(it, bar) })
        }
    }

    private fun touchBoth(a: Placement, first: Box, b: Placement, second: Box): Boolean {
        if (a.shape != PadShape.ROUND || b.shape != PadShape.ROUND) return overlap(first, second)
        val x = (first.left + first.right - second.left - second.right) / 2
        val y = (first.top + first.bottom - second.top - second.bottom) / 2
        return hypot(x, y) < (first.width + second.width) / 2 - .5f
    }

    private fun Box.isIn(area: Box) = left >= area.left - .01f && top >= area.top - .01f &&
        right <= area.right + .01f && bottom <= area.bottom + .01f

    private fun overlap(a: Box, b: Box) = minOf(a.right, b.right) - maxOf(a.left, b.left) > .01f &&
        minOf(a.bottom, b.bottom) - maxOf(a.top, b.top) > .01f

    /** The sizes that both platforms agree on. */
    @Test fun screensHaveTheAgreedSizes() {
        fun widths(display: Display, view: ScreenView) =
            frame(PadKind.DS, display, view).screens.map { Math.round(it.width) }
        val phone = phones[0]
        assertEquals(listOf(350, 350), widths(phone, ScreenView.EQUAL))
        assertEquals(listOf(385, 385), widths(phone, ScreenView.FULL))
        val wide = Display(873, 393)
        assertEquals(listOf(267, 267), widths(wide, ScreenView.EQUAL))
        assertEquals(listOf(174, 361), widths(wide, ScreenView.LOWER_LARGE))
        assertEquals(listOf(361, 174), widths(wide, ScreenView.UPPER_LARGE))
        assertEquals(listOf(396, 396), widths(Display(1152, 720), ScreenView.EQUAL))
        assertEquals(listOf(415, 415), widths(Display(829, 690, Box(0f, 24f, 0f, 24f)), ScreenView.EQUAL))
    }

    @Test fun screensLieInTheOrderThatTheViewSays() {
        val wide = Display(873, 393)
        fun screens(view: ScreenView) = frame(PadKind.DS, wide, view).screens
        assertTrue(screens(ScreenView.EQUAL).let { (upper, lower) -> upper.right <= lower.left + .01f })
        assertTrue(screens(ScreenView.LOWER_LARGE).let { (upper, lower) -> lower.right <= upper.left + .01f })
        assertTrue(screens(ScreenView.UPPER_LARGE).let { (upper, lower) -> upper.right <= lower.left + .01f })
        val (upper, lower) = frame(PadKind.DS, phones[0], ScreenView.EQUAL).screens
        assertEquals(upper.bottom, lower.top, .01f)
        assertTrue(abs(upper.left - lower.left) < .01f)
        // The rails do not move when the sizes change.
        val rails = ScreenView.order(false).map { frame(PadKind.DS, wide, it).zones }
        for (zones in rails) for ((zone, box) in zones) {
            assertEquals(rails[0].getValue(zone).left, box.left, .01f)
            assertEquals(rails[0].getValue(zone).top, box.top, .01f)
        }
    }

    @Test fun onlyTwoScreensPutTheControlsBelowOnAnAlmostSquareDisplay() {
        assertTrue(controlsBelow(PadKind.DS, 829, 690))
        for (kind in PadKind.entries) {
            assertTrue(controlsBelow(kind, 690, 829))
            assertTrue(!controlsBelow(kind, 873, 393) && !controlsBelow(kind, 1024, 768))
            if (kind != PadKind.DS) assertTrue(!controlsBelow(kind, 829, 690))
        }
    }

    @Test fun sizeButtonGoesRoundAndTheChoiceSurvives() {
        fun round(portrait: Boolean) = generateSequence(ScreenView.EQUAL) { it.next(portrait) }.take(4).toList()
        assertEquals(listOf(ScreenView.EQUAL, ScreenView.FULL, ScreenView.EQUAL, ScreenView.FULL), round(true))
        assertEquals(
            listOf(ScreenView.EQUAL, ScreenView.LOWER_LARGE, ScreenView.UPPER_LARGE, ScreenView.EQUAL), round(false),
        )
        assertEquals(ScreenView.LOWER_LARGE, ScreenView.stored("LOWER_LARGE", portrait = false))
        for (name in listOf(null, "", "LOWER_LARGE")) {
            assertEquals(ScreenView.EQUAL, ScreenView.stored(name, portrait = true))
        }
    }
}
