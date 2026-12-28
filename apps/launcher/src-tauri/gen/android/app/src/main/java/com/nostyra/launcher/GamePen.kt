package com.nostyra.launcher

/** Pixels of the lower screen of a Nintendo DS. */
internal const val PEN_WIDTH = 256
internal const val PEN_HEIGHT = 192

/** What a finger on the whole picture of a game is measured in: its size in pixels can change. */
internal const val POINTER_STEPS = 1 shl 14

/** The pixel under a finger in a view of this size; a finger beside it stays at the edge. */
internal fun penPixel(
    x: Float, y: Float, width: Int, height: Int, columns: Int = PEN_WIDTH, rows: Int = PEN_HEIGHT,
): Pair<Int, Int> {
    fun pixel(at: Float, size: Int, pixels: Int) =
        if (size <= 0) 0 else Math.floor(at.toDouble() / size * pixels).toInt().coerceIn(0, pixels - 1)
    return pixel(x, width, columns) to pixel(y, height, rows)
}

/** From [POINTER_STEPS] to a picture with this many pixels now; below zero: no finger, or no picture yet. */
internal fun picturePixel(step: Int, pixels: Int) = if (step < 0 || pixels <= 0) -1 else step * pixels / POINTER_STEPS

/** Where the pen is. The display sets it, the emulation reads it once per frame. */
internal class GamePen {
    private var at: Pair<Int, Int>? = null
    private var lifted = false
    private var frames = 0

    @Synchronized fun touch(pixel: Pair<Int, Int>) {
        if (at == null || lifted) frames = 0
        at = pixel
        lifted = false
    }

    /** A tap may be over before the game has looked: it sees the pen for [MIN_FRAMES] frames. */
    @Synchronized fun lift() {
        lifted = true
        if (frames >= MIN_FRAMES) at = null
    }

    @Synchronized fun cancel() {
        at = null
        lifted = false
    }

    /** For the next frame of the game; null: the pen is up. */
    @Synchronized fun next(): Pair<Int, Int>? {
        val now = at ?: return null
        frames++
        if (lifted && frames >= MIN_FRAMES) at = null
        return now
    }

    companion object {
        /** Many games look at the pen in every second frame. */
        const val MIN_FRAMES = 2
    }
}
