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

    @Test fun pickerHighlightsBaseAndSelectingClearsTheToggle() {
        speed.select(PlaybackSpeed.FIVE)
        gesture(50, PlaybackSpeed.UNLIMITED)
        assertEquals(PlaybackSpeed.FIVE.ordinal, speed.pickerIndex)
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
}
