package com.nostyra.launcher

import android.content.SharedPreferences

/** The player's choice of screen sizes, for each game and each way to hold the device. */
internal class GameScreenViews(private val preferences: SharedPreferences, private val gameKey: String) {
    operator fun get(portrait: Boolean) = ScreenView.stored(preferences.getString(key(portrait), null), portrait)

    fun choose(portrait: Boolean, view: ScreenView) = preferences.edit().putString(key(portrait), view.name).apply()

    private fun key(portrait: Boolean) = "$gameKey:${if (portrait) "portrait" else "landscape"}"
}
