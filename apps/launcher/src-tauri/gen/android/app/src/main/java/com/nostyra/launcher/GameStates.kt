package com.nostyra.launcher

import android.app.Activity
import android.app.AlertDialog

internal class GameStates {
    private var dialog: AlertDialog? = null
    private var dialogActivity: Activity? = null
    @Volatile private var range = 1..5
    @Volatile private var occupied = 0
    @Volatile var picking = false
        private set
    var selected = 1
        private set

    fun refresh() {
        val packed = GameSession.nativeStateSlotRange()
        range = (packed shr 8)..(packed and 0xff)
        occupied = GameSession.nativeStateSlots()
    }

    fun perform(slot: Int, load: Boolean): String = try {
        occupied = GameSession.nativeState(slot, load)
        if (load) "Loaded slot $slot." else "Saved to slot $slot."
    } catch (error: Exception) {
        val action = if (load) "load" else "save"
        "Could not $action state: ${error.message}"
    }

    fun pick(activity: Activity, onSelected: (Int) -> Unit) {
        if (dialog != null) return
        picking = true
        dialogActivity = activity
        val first = range.first
        val slots = Array(range.count()) { index ->
            val status = if (occupied and (1 shl index) != 0) "Saved" else "Empty"
            "Slot ${index + first} · $status"
        }
        dialog = AlertDialog.Builder(activity)
            .setTitle("Pick save state")
            .setSingleChoiceItems(slots, selected - first) { dialog, index ->
                selected = index + first
                onSelected(selected)
                dialog.dismiss()
            }
            .setNegativeButton("Cancel", null)
            .setOnDismissListener {
                dialog = null
                dialogActivity = null
                picking = false
            }
            .show()
    }

    fun dismissPicker(activity: Activity) {
        if (dialogActivity === activity) dialog?.dismiss()
    }
}
