package com.nostyra.launcher

/** The requested PS1 pad mode belongs to the session, including across Activity recreation. */
internal class GameAnalog {
    @Volatile var enabled = false
    private var applied = false

    // Called only by the emulation worker that owns the libretro core.
    fun beforeFrame(controls: GameControls) {
        val requested = enabled
        if (applied != requested && GameSession.nativeAnalogPad(requested)) applied = requested
        if (applied && requested) {
            val (lx, ly, rx, ry) = controls.sticks()
            GameSession.nativeSticks(lx, ly, rx, ry)
        } else if (applied) {
            GameSession.nativeSticks(0, 0, 0, 0)
        }
    }
}
