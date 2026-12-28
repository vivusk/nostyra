package com.nostyra.launcher

import android.content.SharedPreferences

/** How the player holds a Wii Remote, in the order of the core's list. */
internal enum class WiiGrip(val title: String, val detail: String, val kind: PadKind) {
    NUNCHUK("Remote + Nunchuk", "Touch the picture to point", PadKind.WII),
    REMOTE("Remote", "Touch the picture to point", PadKind.WII_REMOTE),
    SIDEWAYS("Remote sideways", "Held in both hands, D-pad on the left", PadKind.WII_SIDEWAYS),
    GAMECUBE_PAD("GameCube pad", "For games that take one", PadKind.GAMECUBE);

    /** The Remote points at the picture, and a finger says where. */
    val points get() = this == NUNCHUK || this == REMOTE

    fun next() = entries[(ordinal + 1) % entries.size]

    companion object {
        fun stored(name: String?) = entries.firstOrNull { it.name == name } ?: NUNCHUK
    }
}

/** The player's choice for one game. */
internal class GameWiiGrip(private val preferences: SharedPreferences, private val gameKey: String) {
    var chosen: WiiGrip
        get() = WiiGrip.stored(preferences.getString(gameKey, null))
        set(grip) = preferences.edit().putString(gameKey, grip.name).apply()
}

/** What a Wii Remote has beside its buttons. Belongs to the session like [GameAnalog]. */
internal class GameWiiRemote {
    /** Null: the game is not for a Wii. */
    @Volatile var grip: WiiGrip? = null
    private var applied: WiiGrip? = null

    // Called only by the emulation worker that owns the libretro core.
    fun beforeFrame(controls: GameControls) {
        val requested = grip ?: return
        if (applied != requested && GameSession.nativeGrip(requested.ordinal)) applied = requested
        // The core stays at the last place when the finger lifts.
        val (x, y) = controls.pen.next() ?: (-1 to -1)
        GameSession.nativePen(picturePixel(x, GameSession.nativeWidth()), picturePixel(y, GameSession.nativeHeight()))
    }
}
