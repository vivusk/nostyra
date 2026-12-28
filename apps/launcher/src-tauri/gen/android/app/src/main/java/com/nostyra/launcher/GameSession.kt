package com.nostyra.launcher

/** The native core is owned by the thread calling these methods. */
object GameSession {
    init { System.loadLibrary("nostyra_launcher_lib") }
    @JvmStatic external fun nativeOpen(core: String, rom: String, system: String, save: String, journal: String, states: String): Boolean
    @JvmStatic external fun nativeFrame(buttons: Int, video: Boolean, audio: Boolean): IntArray?
    @JvmStatic external fun nativeAnalogPad(enabled: Boolean): Boolean
    @JvmStatic external fun nativeSticks(lx: Int, ly: Int, rx: Int, ry: Int)
    /** The pen on a pixel of the touch screen, or a finger on one of the picture that a Wii Remote
     *  points at; below zero: off it. False: this core has none. */
    @JvmStatic external fun nativePen(x: Int, y: Int): Boolean
    /** Folds the console or unfolds it. False: it has no lid. */
    @JvmStatic external fun nativeLid(closed: Boolean): Boolean
    /** How the player holds a Wii Remote from now on: a place in the core's list, see [WiiGrip].
     *  False: this core has no such choice. */
    @JvmStatic external fun nativeGrip(index: Int): Boolean
    /** What the game wants of its two motors now: strong in the upper 16 bits, weak in the lower. */
    @JvmStatic external fun nativeRumble(): Int
    @JvmStatic external fun nativeAchievementNotice(): String?
    @JvmStatic external fun nativeAchievementIdle()
    @JvmStatic external fun nativeRecovered(): Boolean
    @JvmStatic external fun nativeWidth(): Int
    @JvmStatic external fun nativeHeight(): Int
    @JvmStatic external fun nativeFps(): Double
    @JvmStatic external fun nativeRate(): Double
    @JvmStatic external fun nativeAudio(): ShortArray
    /** Picture file of a slot, null for one that does not exist. */
    @JvmStatic external fun nativeStateThumbnail(slot: Int): String?
    @JvmStatic external fun nativeStateSlotRange(): Int
    @JvmStatic external fun nativeStateNotice(): String?
    @JvmStatic external fun nativeStateSlots(): Int
    @JvmStatic external fun nativeState(slot: Int, load: Boolean): Int
    internal const val REWIND_DISABLED = -1
    internal const val REWIND_EXHAUSTED = 0
    internal const val REWIND_RESTORED = 1
    @JvmStatic external fun nativeRewindEnable(megabytes: Int): Boolean
    @JvmStatic external fun nativeRewindCapture(): Boolean
    @JvmStatic external fun nativeRewindStep(): Int
    @JvmStatic external fun nativeFlush(): Boolean
    @JvmStatic external fun nativeClose(startedAt: Long = 0, durationS: Long = 0)
}

/** Used only by debug builds. The corresponding JNI entry is absent in release builds. */
object AchievementTestDriver {
    @JvmStatic external fun run(core: String, rom: String, fixtures: String, root: String, system: String): String
}

/** Used by instrumented tests to inspect events reported by the real core. */
object GameSessionTestDriver {
    @JvmStatic external fun takeCoreMessages(): String
    @JvmStatic external fun systemRam(): ByteArray?
}
