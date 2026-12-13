package org.nostyra.launcher

import android.app.Activity
import android.content.Context
import android.graphics.Bitmap
import android.graphics.Color
import android.hardware.input.InputManager
import android.media.AudioAttributes
import android.media.AudioFormat
import android.media.AudioTrack
import android.os.Bundle
import android.view.Gravity
import android.view.KeyEvent
import android.view.SurfaceHolder
import android.view.SurfaceView
import android.view.View
import android.widget.Button
import android.widget.FrameLayout
import android.widget.LinearLayout
import android.widget.Toast
import java.util.concurrent.CountDownLatch
import java.util.concurrent.LinkedBlockingQueue
import java.util.concurrent.TimeUnit

/** A Surface and audio track owned independently of the launcher WebView. */
class GameActivity : Activity(), SurfaceHolder.Callback {
    companion object {
        // The worker and its native core outlive Activity recreation in this process.
        @Volatile private var owner: GameActivity? = null
        @Volatile private var currentActivity: GameActivity? = null

        fun restoreDetachedSession(activity: Activity) {
            val session = owner ?: return
            if (!activity.hasWindowFocus() || currentActivity?.hasWindowFocus() == true) return
            val intent = android.content.Intent(activity, GameActivity::class.java)
            session.intent.extras?.let { intent.putExtras(it) }
            activity.startActivity(intent)
        }
    }
    private val sessionOwner: GameActivity get() = owner ?: this
    private lateinit var surface: SurfaceView
    private lateinit var pauseButton: Button
    private val buttons = GameControls()
    @Volatile internal var renderedFrames = 0
    private val inputListener = object : InputManager.InputDeviceListener {
        override fun onInputDeviceAdded(deviceId: Int) {}
        override fun onInputDeviceChanged(deviceId: Int) {}
        override fun onInputDeviceRemoved(deviceId: Int) { sessionOwner.buttons.set("device:$deviceId", 0) }
    }
    private data class Command(val action: String, val done: CountDownLatch? = null)
    private val commands = LinkedBlockingQueue<Command>()
    @Volatile private var visible = false
    @Volatile private var surfaceReady = false
    @Volatile private var manualPaused = false
    private var worker: Thread? = null

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        val firstActivity = owner == null
        if (firstActivity) owner = this
        currentActivity = this
        surface = SurfaceView(this).also { it.holder.addCallback(this) }
        val root = FrameLayout(this)
        root.addView(surface)
        val controls = LinearLayout(this).apply {
            gravity = Gravity.BOTTOM or Gravity.CENTER_HORIZONTAL
            orientation = LinearLayout.VERTICAL
        }
        val first = LinearLayout(this).apply { gravity = Gravity.CENTER }
        val second = LinearLayout(this).apply { gravity = Gravity.CENTER }
        val dpadHeight = (56 * resources.displayMetrics.density).toInt()
        first.addView(
            DpadView(this) { sessionOwner.buttons.set("touch:dpad", it) },
            LinearLayout.LayoutParams(0, dpadHeight, 2f)
        )
        for ((label, bit) in listOf("B" to 0, "A" to 8, "Y" to 1, "X" to 9)) addButton(first, label, bit)
        for ((label, bit) in listOf("L" to 10, "R" to 11, "Select" to 2, "Start" to 3)) addButton(second, label, bit)
        val pause = Button(this).apply {
            textSize = 12f; isAllCaps = false; isSingleLine = true
            text = if (sessionOwner.manualPaused) "Resume" else "Pause"
            setOnClickListener {
                val session = sessionOwner
                session.manualPaused = !session.manualPaused
                text = if (session.manualPaused) "Resume" else "Pause"
                if (session.manualPaused) session.commands.offer(Command("pause"))
            }
        }
        pauseButton = pause
        second.addView(pause)
        val exit = Button(this).apply { textSize = 12f; isAllCaps = false; isSingleLine = true; text = "Exit"; setOnClickListener { sessionOwner.commands.offer(Command("exit")) } }
        second.addView(exit)
        controls.addView(first); controls.addView(second)
        root.addView(controls, FrameLayout.LayoutParams(-1, -1))
        setContentView(root)
        (getSystemService(Context.INPUT_SERVICE) as InputManager).registerInputDeviceListener(inputListener, null)
        val values = listOf("core", "rom", "system", "save", "journal").map { intent.getStringExtra(it) }
        if (values.any { it.isNullOrBlank() }) { finish(); return }
        @Suppress("UNCHECKED_CAST") val args = values as List<String>
        if (firstActivity) worker = Thread({ runGame(args) }, "nostyra-emulation").also { it.start() }
    }

    private fun addButton(row: LinearLayout, label: String, bit: Int) {
        val button = Button(this).apply { text = label; textSize = 12f; isAllCaps = false; isSingleLine = true; setPadding(0, 0, 0, 0); setTextColor(Color.WHITE); setBackgroundColor(0x88505050.toInt()) }
        button.setOnTouchListener { _, event ->
            when (event.actionMasked) {
                android.view.MotionEvent.ACTION_DOWN, android.view.MotionEvent.ACTION_POINTER_DOWN -> sessionOwner.buttons.setBit("touch:$bit", bit, true)
                android.view.MotionEvent.ACTION_UP, android.view.MotionEvent.ACTION_CANCEL -> sessionOwner.buttons.setBit("touch:$bit", bit, false)
            }; true
        }
        row.addView(button, LinearLayout.LayoutParams(0, -2, 1f))
    }

    private fun runGame(args: List<String>) {
        var audio: AudioTrack? = null
        var opened = false
        try {
            GameSession.nativeOpen(args[0], args[1], args[2], args[3], args[4])
            opened = true
            if (GameSession.nativeRecovered()) showError("An interrupted save was restored.")
            val sampleRate = GameSession.nativeRate().toInt().coerceIn(8000, 192000)
            val size = AudioTrack.getMinBufferSize(sampleRate, AudioFormat.CHANNEL_OUT_STEREO, AudioFormat.ENCODING_PCM_16BIT).coerceAtLeast(sampleRate / 5 * 4)
            audio = AudioTrack.Builder().setAudioAttributes(AudioAttributes.Builder().setUsage(AudioAttributes.USAGE_GAME).setContentType(AudioAttributes.CONTENT_TYPE_MUSIC).build()).setAudioFormat(AudioFormat.Builder().setSampleRate(sampleRate).setChannelMask(AudioFormat.CHANNEL_OUT_STEREO).setEncoding(AudioFormat.ENCODING_PCM_16BIT).build()).setTransferMode(AudioTrack.MODE_STREAM).setBufferSizeInBytes(size).build()
            var running = true
            var playing = false
            var lastFlush = System.nanoTime()
            while (running) {
                val command = commands.poll()
                if (command != null) {
                    var saved = false
                    try { GameSession.nativeFlush(); saved = true } catch (error: Exception) { showError("Could not save: ${error.message}") } finally { command.done?.countDown() }
                    if (playing) { audio.pause(); audio.flush(); playing = false }
                    if (command.action == "exit" && saved) { running = false; continue }
                    if (!saved) {
                        manualPaused = true
                        val activity = currentActivity
                        activity?.runOnUiThread { activity.pauseButton.text = "Resume" }
                    }
                }
                if (!visible || !surfaceReady || manualPaused) { GameSession.nativeAchievementIdle(); GameSession.nativeAchievementNotice()?.let { showError(it) }; if (playing) { audio.pause(); audio.flush(); playing = false }; Thread.sleep(30); continue }
                if (!playing) { audio.play(); playing = true }
                val started = System.nanoTime()
                val pixels = GameSession.nativeFrame(buttons.buttons()).also { renderedFrames++ }
                GameSession.nativeAchievementNotice()?.let { showError(it) }
                val width = GameSession.nativeWidth(); val height = GameSession.nativeHeight()
                if (width > 0 && height > 0 && pixels.size == width * height) {
                    val bitmap = Bitmap.createBitmap(pixels, width, height, Bitmap.Config.ARGB_8888)
                    val canvas = surface.holder.lockCanvas()
                    if (canvas != null) { try { canvas.drawColor(Color.BLACK); val scale = minOf(canvas.width.toFloat() / width, canvas.height.toFloat() / height); val w = width * scale; val h = height * scale; canvas.drawBitmap(bitmap, null, android.graphics.RectF((canvas.width-w)/2, (canvas.height-h)/2, (canvas.width+w)/2, (canvas.height+h)/2), null) } finally { surface.holder.unlockCanvasAndPost(canvas) } }
                    bitmap.recycle()
                }
                val samples = GameSession.nativeAudio(); if (samples.isNotEmpty()) audio.write(samples, 0, samples.size, AudioTrack.WRITE_BLOCKING)
                if (System.nanoTime() - lastFlush >= TimeUnit.SECONDS.toNanos(5)) {
                    try { GameSession.nativeFlush() } catch (error: Exception) { showError("Could not save: ${error.message}") }
                    lastFlush = System.nanoTime()
                }
                val fps = GameSession.nativeFps().coerceIn(1.0, 240.0)
                val remaining = (1_000_000_000.0 / fps).toLong() - (System.nanoTime() - started)
                if (remaining > 0) TimeUnit.NANOSECONDS.sleep(remaining)
            }
        } catch (error: Exception) { showError(error.message ?: "Could not start game") }
        finally {
            audio?.release()
            // Keep the core and its dirty memory alive until a failed write can be retried.
            if (opened) {
                var saved = false
                while (!saved) {
                    try { GameSession.nativeFlush(); saved = true }
                    catch (error: Exception) {
                        showError("Could not save: ${error.message}. Tap Exit to retry.")
                        manualPaused = true
                        val activity = currentActivity
                        activity?.runOnUiThread { activity.pauseButton.text = "Resume" }
                        commands.take().done?.countDown()
                    }
                }
            }
            GameSession.nativeClose()
            val activity = currentActivity
            owner = null
            activity?.runOnUiThread { activity.finish() }
        }
    }

    private fun showError(message: String) {
        val activity = currentActivity ?: return
        activity.runOnUiThread { Toast.makeText(activity, message, Toast.LENGTH_LONG).show() }
    }
    override fun onResume() { super.onResume(); sessionOwner.visible = true }
    override fun onPause() {
        val session = owner
        if (session == null) { super.onPause(); return }
        session.visible = false
        session.buttons.clear()
        val done = CountDownLatch(1)
        session.commands.offer(Command("pause", done))
        done.await(2, TimeUnit.SECONDS)
        super.onPause()
    }
    override fun onDestroy() {
        (getSystemService(Context.INPUT_SERVICE) as InputManager).unregisterInputDeviceListener(inputListener)
        if (currentActivity === this) currentActivity = null
        super.onDestroy()
    }
    override fun onBackPressed() { sessionOwner.commands.offer(Command("exit")) }
    override fun surfaceCreated(holder: SurfaceHolder) {
        val session = sessionOwner
        session.surface = surface
        session.surfaceReady = true
    }
    override fun surfaceChanged(holder: SurfaceHolder, format: Int, width: Int, height: Int) {
        val session = sessionOwner
        session.surface = surface
        session.surfaceReady = true
    }
    override fun surfaceDestroyed(holder: SurfaceHolder) {
        val session = sessionOwner
        if (session.surface.holder === holder) session.surfaceReady = false
    }
    override fun dispatchKeyEvent(event: KeyEvent): Boolean {
        val bit = when (event.keyCode) { KeyEvent.KEYCODE_DPAD_UP -> 4; KeyEvent.KEYCODE_DPAD_DOWN -> 5; KeyEvent.KEYCODE_DPAD_LEFT -> 6; KeyEvent.KEYCODE_DPAD_RIGHT -> 7; KeyEvent.KEYCODE_BUTTON_A -> 0; KeyEvent.KEYCODE_BUTTON_B -> 8; KeyEvent.KEYCODE_BUTTON_X -> 1; KeyEvent.KEYCODE_BUTTON_Y -> 9; KeyEvent.KEYCODE_BUTTON_SELECT -> 2; KeyEvent.KEYCODE_BUTTON_START -> 3; KeyEvent.KEYCODE_BUTTON_L1 -> 10; KeyEvent.KEYCODE_BUTTON_R1 -> 11; else -> return super.dispatchKeyEvent(event) }
        if (event.action == KeyEvent.ACTION_DOWN) sessionOwner.buttons.setBit("device:${event.deviceId}", bit, true) else if (event.action == KeyEvent.ACTION_UP) sessionOwner.buttons.setBit("device:${event.deviceId}", bit, false)
        return true
    }
}
