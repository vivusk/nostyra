package com.nostyra.launcher

import android.app.Activity
import android.app.AlertDialog
import android.content.SharedPreferences
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.graphics.drawable.BitmapDrawable
import android.util.AtomicFile
import android.view.View
import android.view.ViewGroup
import android.widget.ArrayAdapter
import android.widget.CheckedTextView
import java.io.File

internal class GameStates(private val preferences: SharedPreferences, private val gameKey: String) {
    companion object { const val RESUME_SLOT = -1 }

    private data class Frame(val pixels: IntArray, val width: Int, val height: Int)

    private var frame: Frame? = null
    @Volatile private var directory: File? = null

    fun rememberFrame(pixels: IntArray, width: Int, height: Int) {
        if (width > 0 && height > 0 && pixels.size == width * height) {
            frame = Frame(pixels, width, height)
        }
    }

    private fun thumbnail(slot: Int): File? =
        directory?.let { File(it, if (slot == RESUME_SLOT) "auto.png" else "slot$slot.png") }

    private fun saveThumbnail(slot: Int) {
        val path = thumbnail(slot) ?: return
        val file = AtomicFile(path)
        file.delete()
        val picture = frame ?: return
        val width = minOf(256, picture.width)
        val height = (picture.height.toLong() * width / picture.width).toInt().coerceIn(1, 256)
        val original = Bitmap.createBitmap(picture.pixels, picture.width, picture.height, Bitmap.Config.ARGB_8888)
        val preview = Bitmap.createScaledBitmap(original, width, height, true)
        try {
            val output = file.startWrite()
            try {
                if (preview.compress(Bitmap.CompressFormat.PNG, 100, output)) file.finishWrite(output)
                else file.failWrite(output)
            } catch (error: Exception) {
                file.failWrite(output)
                throw error
            }
        } finally {
            if (preview !== original) preview.recycle()
            original.recycle()
        }
    }

    private var dialog: AlertDialog? = null
    private var dialogActivity: Activity? = null
    @Volatile private var range = 0..5
    @Volatile private var occupied = 0
    @Volatile var picking = false
        private set
    @Volatile var selected = 0
        private set

    fun refresh() {
        directory = GameSession.nativeStateDirectory()?.let(::File)
        val packed = GameSession.nativeStateSlotRange()
        range = (packed shr 8)..(packed and 0xff)
        selected = preferences.getInt(gameKey, range.first).takeIf { it in range } ?: range.first
        occupied = GameSession.nativeStateSlots()
    }

    fun save(slot: Int) {
        occupied = GameSession.nativeState(slot, false)
        try { saveThumbnail(slot) }
        catch (error: Exception) { android.util.Log.w("Nostyra", "Could not save state preview", error) }
    }

    fun perform(slot: Int, load: Boolean): String = try {
        if (load) {
            occupied = GameSession.nativeState(slot, true)
            frame = null
        } else {
            save(slot)
        }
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
        val previews = slots.indices.map { index ->
            if (occupied and (1 shl index) == 0) null
            else thumbnail(index + first)?.let { BitmapFactory.decodeFile(it.path) }
        }
        val adapter = object : ArrayAdapter<String>(activity, android.R.layout.select_dialog_singlechoice, slots) {
            override fun getView(position: Int, convertView: View?, parent: ViewGroup): View {
                val row = super.getView(position, convertView, parent) as CheckedTextView
                val image = previews[position]?.let { BitmapDrawable(activity.resources, it) }
                if (image != null) {
                    val width = (72 * activity.resources.displayMetrics.density).toInt()
                    image.setBounds(0, 0, width, (width * image.intrinsicHeight / image.intrinsicWidth).coerceAtMost(width))
                }
                row.compoundDrawablePadding = (12 * activity.resources.displayMetrics.density).toInt()
                row.setCompoundDrawablesRelative(image, null, null, null)
                return row
            }
        }
        dialog = AlertDialog.Builder(activity)
            .setTitle("Pick save state")
            .setSingleChoiceItems(adapter, selected - first) { dialog, index ->
                selected = index + first
                preferences.edit().putInt(gameKey, selected).apply()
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
