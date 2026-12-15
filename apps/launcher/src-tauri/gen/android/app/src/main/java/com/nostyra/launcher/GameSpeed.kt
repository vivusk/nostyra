package com.nostyra.launcher

import android.app.Activity
import android.app.AlertDialog

internal enum class PlaybackSpeed(
    val label: String,
    private val multiplier: Double?,
    val previewIntervalNanos: Long = 16_000_000L,
) {
    HALF("0.5x", 0.5),
    NORMAL("1x", 1.0),
    DOUBLE("2x", 2.0),
    FIVE("5x", 5.0),
    TEN("10x", 10.0, 33_000_000L),
    UNLIMITED("xxx", null, 33_000_000L);

    fun frameIntervalNanos(fps: Double): Long =
        multiplier?.let { (1_000_000_000.0 / (fps.coerceIn(1.0, 240.0) * it)).toLong() } ?: 0L
}

/** Anchors each deadline to the last one so late frames don't slow the whole game. */
internal class GameFrameClock {
    private var interval = 0L
    private var deadline = 0L
    private var batchSize = 1L
    private var remainingInBatch = 1L

    fun reset() {
        interval = 0L
        deadline = 0L
        remainingInBatch = 1L
    }

    fun waitNanos(started: Long, now: Long, frameInterval: Long): Long {
        if (frameInterval <= 0) {
            reset()
            return 0L
        }
        // Bound catch-up after a stall, a pause, or a speed change.
        if (frameInterval != interval || started - deadline > maxOf(frameInterval * 3, 24_000_000L)) {
            interval = frameInterval
            deadline = started
            // A few frames per sleep avoid sub-millisecond timer waits at high speed.
            batchSize = (8_000_000L + interval - 1) / interval
            remainingInBatch = batchSize
        }
        deadline += interval
        if (--remainingInBatch > 0) return 0L
        remainingInBatch = batchSize
        return (deadline - now).coerceAtLeast(0L)
    }
}

internal class GameSpeed {
    private var dialog: AlertDialog? = null
    private var dialogActivity: Activity? = null
    @Volatile var picking = false
        private set
    @Volatile var current = PlaybackSpeed.NORMAL
        private set
    var base = PlaybackSpeed.NORMAL
        private set
    var toggled = false
        private set
    private var holding = false

    val fastForward: Boolean get() = toggled || holding
    val pickerIndex: Int get() = base.ordinal

    fun press() {
        holding = true
        updateCurrent()
    }

    fun release(heldMillis: Long, tapTimeoutMillis: Long) {
        if (!holding) return
        holding = false
        if (heldMillis < tapTimeoutMillis) toggled = !toggled
        updateCurrent()
    }

    fun cancelHold() {
        holding = false
        updateCurrent()
    }

    fun select(speed: PlaybackSpeed) {
        base = speed
        toggled = false
        updateCurrent()
    }

    private fun updateCurrent() {
        current = if (fastForward) PlaybackSpeed.UNLIMITED else base
    }

    fun pick(activity: Activity, onSelected: () -> Unit) {
        if (dialog != null) return
        picking = true
        dialogActivity = activity
        val options = PlaybackSpeed.entries.filter { it != PlaybackSpeed.UNLIMITED }
        val labels = options.map { it.label }.toTypedArray()
        dialog = AlertDialog.Builder(activity)
            .setTitle("Game speed")
            .setSingleChoiceItems(labels, pickerIndex) { dialog, index ->
                select(options[index])
                onSelected()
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
