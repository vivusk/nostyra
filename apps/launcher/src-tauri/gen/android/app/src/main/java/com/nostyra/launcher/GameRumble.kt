package com.nostyra.launcher

/** How strong the two motors of a DualShock turn, 0 to 65535 each. */
internal data class MotorStrength(val strong: Int, val weak: Int) {
    val still: Boolean get() = strong == 0 && weak == 0
    /** For hardware with one motor. The weak motor is felt about half as much. */
    val combined: Int get() = maxOf(strong, weak / 2)

    companion object {
        /** From [GameSession.nativeRumble]. */
        fun unpack(value: Int) = MotorStrength(value ushr 16, value and 0xffff)
    }
}

/** Something that vibrates. */
internal interface Motors {
    /** Turns for [GameRumble.EFFECT_MS] unless told something else before. */
    fun turn(strength: MotorStrength)
    fun stop()
}

/**
 * Tells the motors what the game wants. Every order ends by itself, so a session that hangs or
 * is killed never leaves a device vibrating; one that goes on is renewed in time.
 * Called only by the emulation worker.
 */
internal class GameRumble(private val motors: Motors) {
    companion object {
        const val EFFECT_MS = 1000L
        const val RENEW_MS = 500L
    }
    private var told = MotorStrength(0, 0)
    private var toldAt = 0L

    fun afterFrame(wanted: Int, nowMs: Long) {
        val strength = MotorStrength.unpack(wanted)
        if (strength.still) return stop()
        if (strength == told && nowMs - toldAt < RENEW_MS) return
        motors.turn(strength)
        told = strength
        toldAt = nowMs
    }

    /** The game pauses, goes to the background or ends. */
    fun stop() {
        if (told.still) return
        motors.stop()
        told = MotorStrength(0, 0)
    }
}
