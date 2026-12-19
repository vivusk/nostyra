package com.nostyra.launcher

import kotlin.math.hypot
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class PadLayoutsTest {
    @Test fun allLayoutsKeepTargetsInTheirZonesAndAvoidOverlap() {
        for (kind in PadKind.entries) for (portrait in listOf(true, false)) {
            val places = padLayout(kind, portrait)
            assertEquals(places.size, places.map { it.control }.distinct().size)
            val width = if (portrait) PORTRAIT_WIDTH else RAIL_WIDTH
            val height = if (portrait) PORTRAIT_HEIGHT else RAIL_HEIGHT
            for ((index, place) in places.withIndex()) {
                val box = place.hitBox()
                val minHeight = if (kind == PadKind.PS1 && portrait &&
                    place.control in listOf(PadControl.SELECT, PadControl.START)) 40 else 44
                assertTrue("$kind $portrait ${place.control}", box.width >= 44 && box.height >= minHeight)
                assertTrue(box.left >= 0 && box.top >= 0 && box.right <= width && box.bottom <= height)
                for (other in places.drop(index + 1).filter { it.zone == place.zone }) {
                    assertTrue("$kind $portrait ${place.control} overlaps ${other.control}", !overlap(place, other))
                }
            }
        }
    }

    private fun Placement.hitBox() = Box(x, y - hitPadY, x + w, y + h + hitPadY)

    private fun overlap(a: Placement, b: Placement): Boolean {
        if (a.shape == PadShape.ROUND && b.shape == PadShape.ROUND) {
            return hypot(a.x + a.w / 2 - b.x - b.w / 2, a.y + a.h / 2 - b.y - b.h / 2) < (a.w + b.w) / 2
        }
        val first = a.hitBox()
        val second = b.hitBox()
        return first.left < second.right && second.left < first.right &&
            first.top < second.bottom && second.top < first.bottom
    }
}
