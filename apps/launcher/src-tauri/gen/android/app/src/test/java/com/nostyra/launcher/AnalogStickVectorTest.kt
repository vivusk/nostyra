package com.nostyra.launcher

import kotlin.math.hypot
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class AnalogStickVectorTest {
    @Test fun centerAndDeadZoneAreNeutral() {
        assertEquals(0 to 0, stickVector(0f, 0f, 100f))
        assertEquals(0 to 0, stickVector(4f, -4f, 100f))
    }

    @Test fun edgeUsesFullSignedRange() {
        assertEquals(STICK_MAX to 0, stickVector(100f, 0f, 100f))
        assertEquals(-STICK_MAX to 0, stickVector(-200f, 0f, 100f))
        assertEquals(0 to STICK_MAX, stickVector(0f, 100f, 100f))
    }

    @Test fun diagonalClampsToCircle() {
        val (x, y) = stickVector(200f, -200f, 100f)
        assertTrue(x > 0 && y < 0)
        assertTrue(hypot(x.toDouble(), y.toDouble()) <= STICK_MAX)
    }
}
