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
        assertEquals(1f, landscape.scale, .001f)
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
        val tablet = landscapeFrame(1024, 768, Box.ZERO, 1f)
        assertTrue(tablet.game.height < 768)
        assertEquals(.85f, tablet.scale, .001f)

        val gestures = landscapeFrame(844, 390, Box.ZERO, 1f, Box(0f, 0f, 0f, 20f))
        assertTrue(gestures.zones.values.all { it.bottom <= 370.001f })
        assertEquals(370f / 390f, gestures.scale, .001f)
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
        )
        for ((w, h, safe) in portraits) assertFrame(portraitFrame(w, h, safe, 1f), w, h)
        val landscapes = listOf(844 to 390, 800 to 360, 1024 to 768, 1280 to 800, 640 to 360)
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
