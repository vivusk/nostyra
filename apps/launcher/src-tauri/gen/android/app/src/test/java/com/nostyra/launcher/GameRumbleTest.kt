package com.nostyra.launcher

import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class GameRumbleTest {
    /** Writes down the orders; null is a stop. */
    private class Recorder : Motors {
        val orders = mutableListOf<MotorStrength?>()
        override fun turn(strength: MotorStrength) { orders += strength }
        override fun stop() { orders += null }
    }

    private val motors = Recorder()
    private val rumble = GameRumble(motors)
    private val both = MotorStrength(0x8000, 0x4000)
    private val packed = 0x8000_4000L.toInt()

    @Test fun tellsChangesAtOnceAndNothingInBetween() {
        rumble.afterFrame(0, 0)
        rumble.afterFrame(packed, 0)
        rumble.afterFrame(packed, 17)
        rumble.afterFrame(0xffff, 33)
        rumble.afterFrame(0, 50)
        rumble.afterFrame(0, 5000)
        assertEquals(listOf(both, MotorStrength(0, 0xffff), null), motors.orders)
    }

    @Test fun renewsALongRumbleBeforeItsEffectEnds() {
        val times = mutableListOf<Long>()
        for (now in 0L..2000L step 17) {
            val before = motors.orders.size
            rumble.afterFrame(packed, now)
            if (motors.orders.size > before) times += now
        }
        assertTrue(times.size > 3)
        times.zipWithNext { order, next ->
            assertTrue(next - order in GameRumble.RENEW_MS until GameRumble.EFFECT_MS)
        }
    }

    @Test fun aPauseStopsOnceAndTheGameGoesOnAtOnce() {
        rumble.stop()
        rumble.afterFrame(packed, 0)
        rumble.stop()
        rumble.stop()
        rumble.afterFrame(packed, 1)
        assertEquals(listOf(both, null, both), motors.orders)
    }

    @Test fun oneMotorFeelsTheWeakOneHalf() {
        assertEquals(0x8000, both.combined)
        assertEquals(0x7fff, MotorStrength(0x1000, 0xffff).combined)
        assertEquals(255, amplitude(0xffff))
        assertEquals("never 0: Android refuses it", 1, amplitude(1))
    }
}
