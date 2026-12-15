package com.nostyra.launcher

/** Owns rewind timing on the emulation thread and accepts hold changes from the UI. */
internal class GameRewind(private val availabilityChanged: () -> Unit) {
    @Volatile var available = false
        private set
    @Volatile private var held = false
    private var framesSinceCapture = 0
    val active: Boolean get() = available && held

    fun open(requested: Boolean) {
        available = requested && GameSession.nativeRewindEnable(32)
        availabilityChanged()
    }

    fun hold(pressed: Boolean) {
        held = pressed && available
    }

    private fun disable() {
        available = false
        held = false
        availabilityChanged()
    }

    fun afterFrame(rate: PlaybackSpeed) {
        if (!available) return
        if (rate != PlaybackSpeed.NORMAL) {
            framesSinceCapture = 0
            return
        }
        if (++framesSinceCapture == 2) {
            framesSinceCapture = 0
            if (!GameSession.nativeRewindCapture()) disable()
        }
    }

    fun step(): IntArray? {
        framesSinceCapture = 0
        return when (GameSession.nativeRewindStep()) {
            GameSession.REWIND_RESTORED -> GameSession.nativeFrame(0, video = true, audio = false)
            GameSession.REWIND_EXHAUSTED -> null
            else -> {
                disable()
                null
            }
        }
    }
}
