package com.nostyra.launcher

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class GameSpeedTest {
    private val speed = GameSpeed()
    private val timeout = 400L

    private fun gesture(duration: Long, expected: PlaybackSpeed) {
        speed.press()
        assertTrue(speed.fastForward)
        assertEquals(PlaybackSpeed.UNLIMITED, speed.current)
        speed.release(duration, timeout)
        assertEquals(expected, speed.current)
    }

    @Test fun tapsToggleFastForwardAndRestorePickedSpeed() {
        speed.select(PlaybackSpeed.FIVE)
        gesture(50, PlaybackSpeed.UNLIMITED)
        assertTrue(speed.toggled)
        gesture(50, PlaybackSpeed.FIVE)
        assertFalse(speed.fastForward)
    }

    @Test fun holdsPreserveThePreviousToggleState() {
        speed.select(PlaybackSpeed.FIVE)
        gesture(timeout, PlaybackSpeed.FIVE)
        assertFalse(speed.toggled)
        gesture(50, PlaybackSpeed.UNLIMITED)
        gesture(2000, PlaybackSpeed.UNLIMITED)
        assertTrue(speed.toggled)
    }

    @Test fun fastForwardKeepsBaseAndSelectingClearsTheToggle() {
        speed.select(PlaybackSpeed.FIVE)
        gesture(50, PlaybackSpeed.UNLIMITED)
        assertEquals(PlaybackSpeed.FIVE, speed.base)
        speed.select(PlaybackSpeed.DOUBLE)
        assertFalse(speed.toggled)
        assertEquals(PlaybackSpeed.DOUBLE, speed.current)
    }

    @Test fun cancellingHoldKeepsToggleAndIgnoresLateRelease() {
        speed.select(PlaybackSpeed.FIVE)
        speed.press()
        speed.cancelHold()
        speed.release(50, timeout)
        assertFalse(speed.toggled)
        assertEquals(PlaybackSpeed.FIVE, speed.current)

        gesture(50, PlaybackSpeed.UNLIMITED)
        speed.press()
        speed.cancelHold()
        speed.release(50, timeout)
        assertTrue(speed.toggled)
        assertEquals(PlaybackSpeed.UNLIMITED, speed.current)
    }

    /** Plays [frames] frames of 20 ms and returns the sound that was left before each write, in ms.
     *  [stalls]: frames that take longer. */
    private fun soundLeft(frames: Int, stalls: Map<Int, Long>, soundNanos: Long): List<Long> {
        val ms = 1_000_000L
        val full = 200 * ms
        val clock = GameFrameClock()
        var now = 1_000 * ms
        var ready = full
        var played = now
        return List(frames) { frame ->
            val started = now
            now += (stalls[frame] ?: 5L) * ms
            ready = (ready - (now - played)).coerceAtLeast(0)
            played = now
            val left = ready
            ready += 20 * ms
            if (ready > full) {
                clock.reset()
                now += ready - full
                played = now
                ready = full
            }
            now += clock.waitNanos(started, now, 20 * ms, soundNanos)
            left / ms
        }
    }

    @Test fun aStallAtTheStartDoesNotCostTheSoundItsCushion() {
        val stalls = mapOf(17 to 90L, 22 to 85L, 26 to 85L)
        assertTrue(soundLeft(500, stalls, 200_000_000L).drop(60).all { it >= 160 })
        // What the clock did before: most of the cushion was gone for the whole game.
        assertTrue(soundLeft(500, stalls, 0L).drop(60).all { it < 100 })
    }

    @Test fun theCushionFillsUpAgainAfterTheSoundRanDry() {
        val left = soundLeft(500, mapOf(50 to 700L), 200_000_000L)
        assertEquals(0L, left[50])
        assertTrue(left.drop(80).all { it >= 160 })
    }

    @Test fun aLongStallIsNotPlayedBackInARush() {
        val ms = 1_000_000L
        val clock = GameFrameClock()
        clock.waitNanos(0, 0, 20 * ms, 200 * ms)
        // Two seconds late: only the sound that is missing is won back.
        var now = 2_000 * ms
        var rushed = 0
        while (true) {
            val wait = clock.waitNanos(now, now + 5 * ms, 20 * ms, 200 * ms)
            now += 5 * ms + wait
            if (wait > 0) break
            rushed++
        }
        assertTrue("$rushed", rushed in 10..14)
    }
}
