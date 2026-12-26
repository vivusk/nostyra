package com.nostyra.launcher

/** The requested PS1 pad mode belongs to the session, including across Activity recreation. */
internal class GameAnalog {
    @Volatile var enabled = false
    private var applied = false

    // Called only by the emulation worker that owns the libretro core.
    fun beforeFrame(controls: GameControls) {
        val requested = enabled
        if (applied != requested && GameSession.nativeAnalogPad(requested)) applied = requested
        if (applied && requested) sendSticks(controls) else if (applied) GameSession.nativeSticks(0, 0, 0, 0)
    }
}

internal fun sendSticks(controls: GameControls) {
    val (lx, ly, rx, ry) = controls.sticks()
    GameSession.nativeSticks(lx, ly, rx, ry)
}

/** What a Nintendo DS has beside its buttons. Belongs to the session like [GameAnalog]. */
internal class GameDualScreen {
    /** The player folded the console. A game always starts with it open. */
    @Volatile var closed = false
    private var applied = false

    // Called only by the emulation worker that owns the libretro core.
    fun beforeFrame(controls: GameControls) {
        val requested = closed
        if (applied != requested && GameSession.nativeLid(requested)) applied = requested
        val (x, y) = controls.pen.next() ?: (-1 to -1)
        GameSession.nativePen(x, y)
    }
}
