package com.nostyra.launcher

import kotlin.math.abs
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class GameScreenGeometryTest {
    @Test fun referenceFramesMatchThePortraitAndLandscapeMockups() {
        val portrait = portraitFrame(390, 844, Box(0f, 54f, 0f, 34f), 1f)
        assertEquals(Box(0f, 54f, 390f, 346.5f), portrait.game)
        assertEquals(350.5f, portrait.toolbar!!.top, .001f)
        assertEquals(Box(0f, 406f, 390f, 810f), portrait.zones.getValue(Zone.PORTRAIT))
        assertEquals(1f, portrait.scale, .001f)

        val landscape = landscapeFrame(844, 390, Box.ZERO, 1f)
        assertEquals(Box(162f, 0f, 682f, 390f), landscape.game)
        assertEquals(.9f, landscape.scale, .001f)
        val smallPortrait = portraitFrame(360, 640, Box(0f, 24f, 0f, 0f), 1f)
        assertEquals(.85f, smallPortrait.scale, .001f)
        assertEquals(299f, smallPortrait.game.width, 1f)
        assertEquals(224f, smallPortrait.game.height, 1f)
    }

    @Test fun railsRespectCutoutsGesturesAndTabletAspect() {
        val cutout = landscapeFrame(844, 390, Box(30f, 0f, 0f, 0f), 1f)
        assertEquals(437f, (cutout.game.left + cutout.game.right) / 2, .001f)
        assertEquals(cutout.game.left - 30, 844 - cutout.game.right, .001f)
        assertTrue(cutout.scale < 1f)
        val left = cutout.zones.getValue(Zone.LEFT_RAIL)
        assertEquals(left.left - 30, cutout.game.left - left.right, .001f)
        val tablet = landscapeFrame(1024, 768, Box.ZERO, 1f)
        assertTrue(tablet.game.height < 768)
        assertEquals(1f, tablet.scale, .001f)

        val gestures = landscapeFrame(844, 390, Box.ZERO, 1f, Box(0f, 0f, 0f, 20f))
        assertTrue(gestures.zones.values.all { it.bottom <= 370.001f })
        assertEquals(.9f, gestures.scale, .001f)
    }

    @Test fun landscapeControlsFillNinetyPercentOfTheRailAndStayCentered() {
        // 894x393 dp phone: the rails are wider than the height allows, so positions compress.
        val frame = landscapeFrame(894, 393, Box.ZERO, 1f)
        val rail = frame.game.left
        for (zone in frame.zones.values) assertEquals(.9f * rail, zone.width, .001f)
        val left = frame.zones.getValue(Zone.LEFT_RAIL)
        assertEquals(left.left, frame.game.left - left.right, .001f)
        assertTrue(frame.yScale < frame.scale)
        assertTrue(frame.scale <= frame.yScale * 1.04f + .001f)
        assertTrue(frame.zones.values.all { it.top >= 0f && it.bottom <= 393.001f })
    }

    @Test fun hiddenSystemBarGesturesDoNotShrinkTheRails() {
        // TECNO LJ6 landscape: status bar gestures on top, 3-button nav bar gestures on the right.
        val frame = landscapeFrame(894, 393, Box.ZERO, 1f, Box(0f, 24f, 40f, 0f))
        val left = frame.zones.getValue(Zone.LEFT_RAIL)
        val right = frame.zones.getValue(Zone.RIGHT_RAIL)
        assertEquals(447f, (frame.game.left + frame.game.right) / 2, .001f)
        assertEquals(left.width, right.width, .001f)
        assertEquals(.9f * frame.game.left, left.width, .001f)
        assertEquals(894f - right.right, right.left - frame.game.right, .001f)
    }

    @Test fun portraitTabletMovesTheControlClustersToTheEdges() {
        // Xiaomi Pad 6 class: 720x1152 dp.
        val frame = portraitFrame(720, 1152, Box(0f, 24f, 0f, 24f), 1f)
        val zone = frame.zones.getValue(Zone.PORTRAIT)
        assertEquals(zone.left, frame.spread, .001f)
        val layout = padLayout(PadKind.SNES, portrait = true).associateBy { it.control }
        fun box(control: PadControl) = frame.placementBox(layout.getValue(control), 1f)
        assertEquals(0f, box(PadControl.L).left, .001f)
        assertEquals(720f, box(PadControl.R).right, .001f)
        assertTrue(box(PadControl.DPAD).left < 40f)
        assertTrue(720f - box(PadControl.A).right < 40f)
        // Centered controls stay centered.
        val fastForward = box(PadControl.FAST_FORWARD)
        assertEquals(360f, (fastForward.left + fastForward.right) / 2, .001f)
        // Phones keep the centered pad.
        assertEquals(0f, portraitFrame(390, 844, Box(0f, 54f, 0f, 34f), 1f).spread, .001f)
    }

    @Test fun landscapeTabletCentersTheThumbControlsTwoFifthsUpFromTheBottom() {
        val frame = landscapeFrame(1152, 720, Box.ZERO, 1f)
        assertEquals(1f, frame.scale, .001f)
        assertEquals(180f, frame.game.left, .5f)
        for ((width, height) in listOf(1152 to 720, 1376 to 1032, 1024 to 768, 960 to 600)) {
            val tablet = landscapeFrame(width, height, Box.ZERO, 1f)
            val layout = padLayout(PadKind.SNES, portrait = false).associateBy { it.control }
            fun box(control: PadControl) = tablet.placementBox(layout.getValue(control), 1f)
            assertEquals(.6f * height, (box(PadControl.DPAD).top + box(PadControl.DPAD).bottom) / 2, .01f)
            assertEquals(.6f * height, (box(PadControl.X).top + box(PadControl.B).bottom) / 2, .01f)
        }
        // Phones keep the rails centered on the height.
        val phone = landscapeFrame(844, 390, Box.ZERO, 1f)
        val rail = phone.zones.getValue(Zone.LEFT_RAIL)
        assertEquals(390f - rail.bottom, rail.top, .001f)
    }

    @Test fun aWidePictureLiesInTheMiddleOfItsArea() {
        assertEquals(Box(0f, 37.5f, 400f, 262.5f), pictureBox(Box(0f, 0f, 400f, 300f), 16f / 9f))
        assertEquals(Box(10f, 20f, 410f, 320f), pictureBox(Box(10f, 20f, 410f, 320f), 4f / 3f))
        assertEquals(Box(100f, 0f, 500f, 300f), pictureBox(Box(0f, 0f, 600f, 300f), 4f / 3f))
    }

    @Test fun widthLimitsScaleOnNarrowPortraitAndSplitScreenRetainsGame() {
        val narrow = portraitFrame(320, 568, Box(0f, 20f, 0f, 0f), 1f)
        assertEquals(320f / 390f, narrow.scale, .001f)
        val split = portraitFrame(360, 480, Box.ZERO, 1f)
        assertTrue(split.game.height >= 480f / 4)
        assertFrame(split, 360, 480, checkOverlap = false)
    }

    @Test fun controlsAndToolbarStayOutsideTheGameAtSupportedSizes() {
        val portraits = listOf(
            Triple(390, 844, Box(0f, 54f, 0f, 34f)),
            Triple(360, 640, Box(0f, 24f, 0f, 0f)),
            Triple(412, 915, Box(0f, 24f, 0f, 48f)),
            Triple(360, 800, Box(0f, 24f, 0f, 48f)),
            Triple(320, 568, Box(0f, 20f, 0f, 0f)),
            Triple(800, 1280, Box(0f, 24f, 0f, 48f)),
            Triple(720, 1152, Box(0f, 24f, 0f, 24f)),
        )
        for ((w, h, safe) in portraits) assertFrame(portraitFrame(w, h, safe, 1f), w, h)
        val landscapes = listOf(844 to 390, 800 to 360, 1024 to 768, 1280 to 800, 1152 to 720, 640 to 360)
        for ((w, h) in landscapes) assertFrame(landscapeFrame(w, h, Box.ZERO, 1f), w, h)
        val safe = Box(30f, 0f, 0f, 0f)
        assertFrame(landscapeFrame(915, 412, safe, 1f, safe.copy(bottom = 20f)), 915, 412)
    }

    private fun assertFrame(frame: ScreenFrame, width: Int, height: Int, checkOverlap: Boolean = true) {
        assertTrue(abs(frame.game.width - frame.game.height * 4 / 3) <= 1f)
        val boxes = listOfNotNull(frame.game, frame.toolbar) + frame.zones.values
        for (box in boxes) {
            assertTrue(box.toString(), box.left >= -.001f && box.top >= -.001f &&
                box.right <= width + .001f && box.bottom <= height + .001f)
        }
        if (checkOverlap) boxes.forEachIndexed { index, a ->
            assertTrue(boxes.drop(index + 1).none { b ->
                minOf(a.right, b.right) - maxOf(a.left, b.left) > .001f &&
                    minOf(a.bottom, b.bottom) - maxOf(a.top, b.top) > .001f
            })
        }
    }
}
