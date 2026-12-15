package com.nostyra.launcher

import android.app.Activity
import android.app.AlertDialog

internal class GameMenu {
    private var dialog: AlertDialog? = null
    private var dialogActivity: Activity? = null

    @Volatile var open = false
        private set

    fun show(activity: Activity, items: List<GameMenuItem>) {
        if (dialog != null) return
        open = true
        dialogActivity = activity
        dialog = AlertDialog.Builder(activity)
            .setTitle("Game menu")
            .setItems(items.map(GameMenuItem::label).toTypedArray()) { _, index -> items[index].action() }
            .setOnDismissListener {
                dialog = null
                dialogActivity = null
                open = false
            }
            .show()
    }

    fun dismiss(activity: Activity) {
        if (dialogActivity === activity) dialog?.dismiss()
    }
}

internal data class GameMenuItem(val label: String, val action: () -> Unit)

internal fun gameMenuItems(
    slot: Int,
    save: () -> Unit,
    load: () -> Unit,
    pickSlot: () -> Unit,
    pickSpeed: () -> Unit,
    exit: () -> Unit,
    analog: GameMenuItem? = null,
) = listOfNotNull(
    GameMenuItem("Resume") {},
    GameMenuItem("Save state (slot $slot)", save),
    GameMenuItem("Load state (slot $slot)", load),
    GameMenuItem("Change slot…", pickSlot),
    GameMenuItem("Game speed…", pickSpeed),
    analog,
    GameMenuItem("Exit game", exit),
)
