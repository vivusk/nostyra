package com.nostyra.launcher

import android.app.Activity
import android.content.SharedPreferences
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.util.AtomicFile
import java.io.File

/** At most 256 pixels each way, in the shape of the picture. */
internal fun thumbnailSize(width: Int, height: Int): Pair<Int, Int> {
    val longest = maxOf(width, height)
    if (longest <= 256) return width to height
    fun scaled(size: Int) = (size.toLong() * 256 / longest).toInt().coerceAtLeast(1)
    return scaled(width) to scaled(height)
}

internal class GameStates(private val preferences: SharedPreferences, private val gameKey: String) {
    companion object { const val RESUME_SLOT = -1 }

    private data class Frame(val pixels: IntArray, val width: Int, val height: Int)

    @Volatile private var frame: Frame? = null
    /** Width by height of the last picture. */
    val frameAspect: Float? get() = frame?.let { it.width.toFloat() / it.height }

    fun withLastFrame(show: (IntArray, Int, Int) -> Unit) {
        frame?.let { show(it.pixels, it.width, it.height) }
    }
    /** Per slot, named by the native side: two cores of a system keep their pictures apart. */
    @Volatile private var thumbnails: Map<Int, File> = emptyMap()

    fun rememberFrame(pixels: IntArray, width: Int, height: Int) {
        if (width > 0 && height > 0 && pixels.size == width * height) {
            frame = Frame(pixels, width, height)
        }
    }

    internal fun thumbnail(slot: Int): File? = thumbnails[slot]

    private fun saveThumbnail(slot: Int) {
        val path = thumbnail(slot) ?: return
        val file = AtomicFile(path)
        file.delete()
        val picture = frame ?: return
        val (width, height) = thumbnailSize(picture.width, picture.height)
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

    private var sheet: MenuSheet? = null
    private var sheetActivity: Activity? = null
    private var afterClose: (() -> Unit)? = null
    private var pickerSlots: List<SlotEntry> = emptyList()
    private var pickerLabel: String? = null
    @Volatile private var range = 0..5
    @Volatile private var occupied = 0
    @Volatile var picking = false
        private set
    @Volatile var selected = 0
        private set
    val selectedSaved: Boolean get() = occupied and (1 shl (selected - range.first)) != 0

    fun refresh() {
        val packed = GameSession.nativeStateSlotRange()
        range = (packed shr 8)..(packed and 0xff)
        thumbnails = (range + RESUME_SLOT).mapNotNull { slot ->
            GameSession.nativeStateThumbnail(slot)?.let { slot to File(it) }
        }.toMap()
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

    /** Opens the slot picker; [onClose] runs once it closes, whether or not a slot was picked. */
    fun pick(activity: Activity, label: String?, twoScreens: Boolean = false, onClose: () -> Unit) {
        if (sheet != null) return
        picking = true
        sheetActivity = activity
        afterClose = onClose
        pickerSlots = range.mapIndexed { index, slot ->
            val saved = occupied and (1 shl index) != 0
            val preview = if (saved) thumbnail(slot)?.let { BitmapFactory.decodeFile(it.path) } else null
            SlotEntry(slot, saved, preview, twoScreens)
        }
        pickerLabel = label
        val created = MenuSheet(activity) {
            sheet = null
            sheetActivity = null
            pickerSlots = emptyList()
            picking = false
            afterClose?.invoke()
            afterClose = null
        }
        sheet = created
        renderPicker(animate = true)
        created.show()
    }

    /** Rebuilds the picker, e.g. after rotation, keeping it open. */
    fun relayoutPicker(activity: Activity) {
        if (sheetActivity === activity) renderPicker(animate = false)
    }

    private fun renderPicker(animate: Boolean) {
        val sheet = sheet ?: return
        val panel = SlotPickerPanel(
            MenuViews(sheet.context), pickerLabel, pickerSlots, selected,
            select = { slot ->
                selected = slot
                preferences.edit().putInt(gameKey, slot).apply()
                sheet.dismiss()
            },
            close = { sheet.dismiss() },
        )
        sheet.setContent(panel.build(), animate)
    }

    fun dismissPicker(activity: Activity) {
        if (sheetActivity !== activity) return
        // The activity is going away: don't reopen anything on it.
        afterClose = null
        sheet?.dismiss()
    }
}
